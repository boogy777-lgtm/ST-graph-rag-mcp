use regex::{Regex, RegexBuilder};
use rusqlite::{Connection, Row, params, types::ValueRef};

use super::{
    AdvancedSearchRow, DbState, EntityCategory, JobControl, ResolvedEntity, SearchHit, SearchMode,
    SearchRequest, SearchResult, StoreError, StoreResult,
};

enum Matcher {
    SqlLike(String),
    SensitiveLike(String),
    SensitiveContains(String),
    Regex(Regex),
}

impl Matcher {
    fn new(request: &SearchRequest, basic: bool) -> StoreResult<Self> {
        if request.use_regex {
            if request.query.len() > 65_536 {
                return Err(StoreError::InvalidInput(
                    "Regex pattern exceeds 65536 UTF-8 bytes".to_owned(),
                ));
            }
            return RegexBuilder::new(&request.query)
                .case_insensitive(!request.case_sensitive)
                .size_limit(8 * 1024 * 1024)
                .dfa_size_limit(2 * 1024 * 1024)
                .build()
                .map(Self::Regex)
                .map_err(|error| StoreError::InvalidInput(format!("Invalid regex: {error}")));
        }
        let pattern = if basic && (request.query.contains('%') || request.query.contains('_')) {
            request.query.clone()
        } else {
            format!("%{}%", request.query)
        };
        if pattern.len() > 50_000 {
            return Err(StoreError::InvalidInput(
                "LIKE pattern exceeds 50000 UTF-8 bytes".to_owned(),
            ));
        }
        Ok(if request.case_sensitive {
            match pattern
                .strip_prefix('%')
                .and_then(|pattern| pattern.strip_suffix('%'))
                .filter(|pattern| !pattern.contains(['%', '_']))
            {
                Some(literal) => Self::SensitiveContains(literal.to_owned()),
                None => Self::SensitiveLike(pattern),
            }
        } else {
            Self::SqlLike(pattern)
        })
    }

    fn sql_pattern(&self) -> Option<&str> {
        match self {
            Self::SqlLike(pattern) => Some(pattern),
            _ => None,
        }
    }

    fn matches(&self, name: &str) -> bool {
        match self {
            Self::SqlLike(_) => true,
            Self::Regex(regex) => regex.is_match(name),
            Self::SensitiveLike(pattern) => sensitive_like(pattern, name),
            Self::SensitiveContains(literal) => name.contains(literal),
        }
    }
}

fn sensitive_like(mut pattern: &str, mut subject: &str) -> bool {
    let (mut wildcard, mut retry) = (None, subject);
    while let Some(subject_character) = subject.chars().next() {
        match pattern.chars().next() {
            Some('%') => {
                pattern = &pattern[1..];
                wildcard = Some(pattern);
                retry = subject;
            }
            Some(character) if character == '_' || character == subject_character => {
                pattern = &pattern[character.len_utf8()..];
                subject = &subject[subject_character.len_utf8()..];
            }
            _ => match wildcard {
                Some(resume) => {
                    let character = retry
                        .chars()
                        .next()
                        .expect("wildcard has an unread character");
                    retry = &retry[character.len_utf8()..];
                    subject = retry;
                    pattern = resume;
                }
                None => return false,
            },
        }
    }
    pattern.bytes().all(|byte| byte == b'%')
}

fn text_column<'row>(row: &'row Row<'_>, index: usize) -> rusqlite::Result<&'row str> {
    match row.get_ref(index)? {
        ValueRef::Text(bytes) => {
            std::str::from_utf8(bytes).map_err(|error| rusqlite::Error::Utf8Error(index, error))
        }
        value => Err(rusqlite::Error::InvalidColumnType(
            index,
            row.as_ref().column_name(index)?.to_owned(),
            value.data_type(),
        )),
    }
}

fn optional_text_column<'row>(
    row: &'row Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<&'row str>> {
    if row.get_ref(index)? == ValueRef::Null {
        Ok(None)
    } else {
        text_column(row, index).map(Some)
    }
}

pub(super) fn search(
    state: &mut DbState,
    request: SearchRequest,
    control: &JobControl,
) -> StoreResult<SearchResult> {
    if request.limit > 9_007_199_254_740_991 {
        return Err(StoreError::InvalidInput(
            "Expected an integer between 0 and 9007199254740991".to_owned(),
        ));
    }
    let advanced =
        request.var_type.is_some() || request.direction.is_some() || request.pou_type.is_some();
    let matcher = Matcher::new(&request, request.mode == SearchMode::Search && !advanced)?;
    let transaction = state.connection.transaction()?;
    let result = if request.mode == SearchMode::Resolve {
        SearchResult::Resolve(resolve(&transaction, &request, &matcher, control)?)
    } else if advanced {
        let (rows, total) = advanced_search(&transaction, &request, &matcher, control)?;
        SearchResult::Advanced { rows, total }
    } else {
        SearchResult::Basic(basic_search(&transaction, &request, &matcher, control)?)
    };
    control.check()?;
    transaction.commit()?;
    Ok(result)
}

pub(super) fn resolve_entity(
    connection: &Connection,
    name: String,
    control: &JobControl,
) -> StoreResult<Option<ResolvedEntity>> {
    let request = SearchRequest {
        query: name,
        limit: 1,
        mode: SearchMode::Resolve,
        ..Default::default()
    };
    let matcher = Matcher::new(&request, false)?;
    Ok(resolve(connection, &request, &matcher, control)?
        .into_iter()
        .next())
}

fn basic_search(
    connection: &Connection,
    request: &SearchRequest,
    matcher: &Matcher,
    control: &JobControl,
) -> StoreResult<Vec<SearchHit>> {
    let mut result = Vec::new();
    for (category, sql, default_limit) in [
        (
            EntityCategory::Pou,
            if request.entity_type.is_some() {
                "SELECT id,name,pou_type,file_path,start_line,namespace,signature,NULL,NULL FROM st_pous WHERE (?1 IS NULL OR name LIKE ?1) AND (?2 IS NULL OR pou_type=?2) ORDER BY file_path"
            } else {
                "SELECT id,name,pou_type,file_path,start_line,namespace,signature,NULL,NULL FROM st_pous WHERE (?1 IS NULL OR name LIKE ?1) AND (?2 IS NULL OR pou_type=?2) ORDER BY pou_type,file_path"
            },
            100,
        ),
        (
            EntityCategory::Type,
            "SELECT id,name,type_kind,file_path,start_line,NULL,NULL,definition,NULL FROM st_types WHERE (?1 IS NULL OR name LIKE ?1) AND (?2 IS NULL OR type_kind=?2) ORDER BY type_kind,file_path",
            100,
        ),
        (
            EntityCategory::Field,
            "SELECT id,name,'FIELD',file_path,start_line,parent_type_id,NULL,NULL,field_type FROM st_fields WHERE (?1 IS NULL OR name LIKE ?1) AND (?2 IS NULL OR ?2='FIELD')",
            50,
        ),
    ] {
        let family_limit = if request.limit == 0 {
            default_limit
        } else {
            request.limit
        };
        let mut statement = connection.prepare_cached(sql)?;
        let mut rows = statement.query(params![matcher.sql_pattern(), request.entity_type])?;
        let mut scanned = 0;
        let mut added = 0;
        while let Some(row) = rows.next()? {
            if scanned % 128 == 0 {
                control.check()?;
            }
            scanned += 1;
            let name = text_column(row, 1)?;
            if !matcher.matches(name) {
                continue;
            }
            result.push(SearchHit {
                id: row.get(0)?,
                category,
                name: name.to_owned(),
                entity_type: row.get(2)?,
                file: row.get(3)?,
                line: row.get(4)?,
                parent: row.get(5)?,
                signature: row.get(6)?,
                definition: row.get(7)?,
                data_type: row.get(8)?,
            });
            added += 1;
            if request.limit != 0 && result.len() as u64 >= request.limit {
                return Ok(result);
            }
            if added >= family_limit {
                break;
            }
        }
    }
    Ok(result)
}

fn advanced_search(
    connection: &Connection,
    request: &SearchRequest,
    matcher: &Matcher,
    control: &JobControl,
) -> StoreResult<(Vec<AdvancedSearchRow>, usize)> {
    let var_type = request
        .var_type
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!("%{value}%"));
    let direction = request
        .direction
        .as_deref()
        .filter(|value| !value.is_empty());
    let pou_type = request
        .pou_type
        .as_deref()
        .filter(|value| !value.is_empty());
    let file_path = request
        .file_path
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!("%{value}%"));
    let sql = "SELECT p.id,p.name,p.pou_type,p.file_path,p.start_line,p.end_line,p.namespace,
        v.id,v.name,v.direction,v.var_type,v.default_value FROM st_pous p LEFT JOIN st_variables v ON v.pou_id=p.id
        WHERE (?1 IS NULL OR v.direction=?1) AND (?2 IS NULL OR v.var_type LIKE ?2)
        AND (?3 IS NULL OR p.pou_type=?3) AND (?4 IS NULL OR p.name LIKE ?4 OR v.name LIKE ?4)
        AND (?5 IS NULL OR p.file_path LIKE ?5) AND (?6 IS NULL OR p.pou_type=?6)
        ORDER BY p.file_path,p.start_line,p.id";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params![
        direction,
        var_type,
        pou_type,
        if request.query.is_empty() {
            None
        } else {
            matcher.sql_pattern()
        },
        file_path,
        request.entity_type
    ])?;
    let mut result = Vec::new();
    let mut previous_id = None::<String>;
    let mut total = 0;
    let mut scanned = 0;
    while let Some(row) = rows.next()? {
        if scanned % 128 == 0 {
            control.check()?;
        }
        scanned += 1;
        let id = text_column(row, 0)?;
        if previous_id.as_deref() == Some(id) {
            continue;
        }
        let name = text_column(row, 1)?;
        let var_name = optional_text_column(row, 8)?;
        if !request.query.is_empty()
            && !matcher.matches(name)
            && !var_name.is_some_and(|name| matcher.matches(name))
        {
            continue;
        }
        let previous = previous_id.get_or_insert_default();
        previous.clear();
        previous.push_str(id);
        total += 1;
        if request.limit == 0 || (result.len() as u64) < request.limit {
            result.push(AdvancedSearchRow {
                id: id.to_owned(),
                name: name.to_owned(),
                pou_type: row.get(2)?,
                file_path: row.get(3)?,
                start_line: row.get(4)?,
                end_line: row.get(5)?,
                namespace: row.get(6)?,
                var_id: row.get(7)?,
                var_name: var_name.map(str::to_owned),
                direction: row.get(9)?,
                var_type: row.get(10)?,
                default_value: row.get(11)?,
            });
        }
    }
    Ok((result, total))
}

fn resolve(
    connection: &Connection,
    request: &SearchRequest,
    matcher: &Matcher,
    control: &JobControl,
) -> StoreResult<Vec<ResolvedEntity>> {
    let limit = if request.limit == 0 {
        10
    } else {
        request.limit
    };
    let mut result = Vec::new();
    for (pou, table, kind, description) in [
        (true, "st_pous", "pou_type", "signature"),
        (false, "st_types", "type_kind", "definition"),
    ] {
        let requested = request.entity_type.as_deref();
        let allowed = requested.is_none()
            || if pou {
                matches!(
                    requested,
                    Some("POU" | "FUNCTION_BLOCK" | "PROGRAM" | "FUNCTION" | "METHOD" | "CLASS")
                )
            } else {
                matches!(requested, Some("TYPE" | "STRUCT" | "ENUM" | "ARRAY"))
            };
        if !allowed {
            continue;
        }
        let kind_filter = requested.filter(|kind| *kind != "POU" && *kind != "TYPE");
        let exact_sql = format!(
            "SELECT id,name,{kind},file_path,start_line,{description} FROM {table} WHERE name=?1 COLLATE BINARY AND (?2 IS NULL OR {kind}=?2) ORDER BY {kind},file_path"
        );
        let mut exact_statement = connection.prepare_cached(&exact_sql)?;
        let mut exact_rows = exact_statement.query(params![request.query, kind_filter])?;
        let before = result.len();
        while let Some(row) = exact_rows.next()? {
            if result.len() % 128 == 0 {
                control.check()?;
            }
            result.push(resolved_row(row)?);
            if result.len() as u64 >= limit {
                return Ok(result);
            }
        }
        if result.len() != before {
            continue;
        }
        let fallback_sql = format!(
            "SELECT id,name,{kind},file_path,start_line,{description} FROM {table} WHERE (?1 IS NULL OR name LIKE ?1) AND (?2 IS NULL OR {kind}=?2) ORDER BY {kind},file_path"
        );
        let mut fallback_statement = connection.prepare_cached(&fallback_sql)?;
        let mut fallback_rows =
            fallback_statement.query(params![matcher.sql_pattern(), kind_filter])?;
        let mut scanned = 0;
        while let Some(row) = fallback_rows.next()? {
            if scanned % 128 == 0 {
                control.check()?;
            }
            scanned += 1;
            if matcher.matches(text_column(row, 1)?) {
                result.push(resolved_row(row)?);
            }
            if result.len() as u64 >= limit {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

fn resolved_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ResolvedEntity> {
    Ok(ResolvedEntity {
        id: row.get(0)?,
        name: row.get(1)?,
        entity_type: row.get(2)?,
        file: row.get(3)?,
        line: row.get(4)?,
        description: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(alphabet: &[char], length: usize) -> Vec<String> {
        let mut words = vec![String::new()];
        let mut start = 0;
        for _ in 0..length {
            let end = words.len();
            for index in start..end {
                for character in alphabet {
                    let mut word = words[index].clone();
                    word.push(*character);
                    words.push(word);
                }
            }
            start = end;
        }
        words
    }

    fn reference_like(pattern: &str, subject: &str) -> bool {
        let subject: Vec<_> = subject.chars().collect();
        let mut reachable = vec![false; subject.len() + 1];
        reachable[0] = true;
        for character in pattern.chars() {
            if character == '%' {
                for index in 1..reachable.len() {
                    reachable[index] |= reachable[index - 1];
                }
            } else {
                for index in (1..reachable.len()).rev() {
                    reachable[index] = reachable[index - 1]
                        && (character == '_' || character == subject[index - 1]);
                }
                reachable[0] = false;
            }
        }
        reachable[subject.len()]
    }

    #[test]
    fn sensitive_like_preserves_unicode_scalar_wildcards_and_backtracking() {
        let subjects = words(&['a', 'b', 'é', '😀'], 3);
        for pattern in words(&['a', 'b', 'é', '😀', '%', '_'], 4) {
            for subject in &subjects {
                assert_eq!(
                    sensitive_like(&pattern, subject),
                    reference_like(&pattern, subject),
                    "{pattern:?} / {subject:?}",
                );
            }
        }
        for (pattern, subject) in [
            ("%a_a%b%", "ababa😀ab"),
            ("%é_é", "é😀é"),
            ("__", "😀\n"),
            ("a%b", "a\0\r\nb"),
            ("%\\%", "a\\b"),
        ] {
            assert_eq!(
                sensitive_like(pattern, subject),
                reference_like(pattern, subject),
                "{pattern:?} / {subject:?}",
            );
        }
    }

    #[test]
    fn sensitive_contains_dispatch_preserves_like_patterns() {
        for query in ["", "%", "%%", "%😀%", "é", "A_B", "%A_%", "A%B", "\\"] {
            for basic in [false, true] {
                let matcher = Matcher::new(
                    &SearchRequest {
                        query: query.to_owned(),
                        case_sensitive: true,
                        ..SearchRequest::default()
                    },
                    basic,
                )
                .unwrap();
                let pattern = if basic && query.contains(['%', '_']) {
                    query.to_owned()
                } else {
                    format!("%{query}%")
                };
                for subject in ["", "😀", "é", "xxéxx", "AAAB", "A😀B", "x\\y"] {
                    assert_eq!(
                        matcher.matches(subject),
                        reference_like(&pattern, subject),
                        "{query:?} / {subject:?} / {basic}",
                    );
                }
            }
        }
    }

    #[test]
    fn borrowed_columns_preserve_text_null_and_conversion_errors() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .query_row("SELECT '😀', NULL, 42, CAST(X'80' AS TEXT)", [], |row| {
                assert_eq!(text_column(row, 0)?, "😀");
                assert_eq!(optional_text_column(row, 0)?, Some("😀"));
                assert_eq!(optional_text_column(row, 1)?, None);
                for index in [1, 2, 3] {
                    assert_eq!(
                        text_column(row, index).unwrap_err().to_string(),
                        row.get::<_, String>(index).unwrap_err().to_string(),
                    );
                }
                Ok(())
            })
            .unwrap();
    }
}
