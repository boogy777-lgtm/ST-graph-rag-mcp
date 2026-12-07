use std::collections::HashSet;

use regex::{Regex, RegexBuilder};
use rusqlite::{Connection, params};

use super::{
    AdvancedSearchRow, DbState, EntityCategory, JobControl, ResolvedEntity, SearchHit, SearchMode,
    SearchRequest, SearchResult, StoreError, StoreResult,
};

enum Matcher {
    SqlLike(String),
    SensitiveLike(Vec<char>),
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
            Self::SensitiveLike(pattern.chars().collect())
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
        }
    }
}

fn sensitive_like(pattern: &[char], subject: &str) -> bool {
    let subject: Vec<char> = subject.chars().collect();
    let (mut pattern_offset, mut subject_offset) = (0, 0);
    let (mut wildcard, mut retry) = (None, 0);
    while subject_offset < subject.len() {
        if pattern_offset < pattern.len() && pattern[pattern_offset] == '%' {
            wildcard = Some(pattern_offset);
            pattern_offset += 1;
            retry = subject_offset;
        } else if pattern_offset < pattern.len()
            && (pattern[pattern_offset] == '_'
                || pattern[pattern_offset] == subject[subject_offset])
        {
            pattern_offset += 1;
            subject_offset += 1;
        } else if let Some(position) = wildcard {
            retry += 1;
            subject_offset = retry;
            pattern_offset = position + 1;
        } else {
            return false;
        }
    }
    while pattern_offset < pattern.len() && pattern[pattern_offset] == '%' {
        pattern_offset += 1;
    }
    pattern_offset == pattern.len()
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
            let name: String = row.get(1)?;
            if !matcher.matches(&name) {
                continue;
            }
            result.push(SearchHit {
                id: row.get(0)?,
                category,
                name,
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
    let mut seen = HashSet::new();
    let mut scanned = 0;
    while let Some(row) = rows.next()? {
        if scanned % 128 == 0 {
            control.check()?;
        }
        scanned += 1;
        let id: String = row.get(0)?;
        if seen.contains(&id) {
            continue;
        }
        let name: String = row.get(1)?;
        let var_name: Option<String> = row.get(8)?;
        if !request.query.is_empty()
            && !matcher.matches(&name)
            && !var_name
                .as_deref()
                .is_some_and(|name| matcher.matches(name))
        {
            continue;
        }
        seen.insert(id.clone());
        if request.limit == 0 || (result.len() as u64) < request.limit {
            result.push(AdvancedSearchRow {
                id,
                name,
                pou_type: row.get(2)?,
                file_path: row.get(3)?,
                start_line: row.get(4)?,
                end_line: row.get(5)?,
                namespace: row.get(6)?,
                var_id: row.get(7)?,
                var_name,
                direction: row.get(9)?,
                var_type: row.get(10)?,
                default_value: row.get(11)?,
            });
        }
    }
    Ok((result, seen.len()))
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
            let resolved = resolved_row(row)?;
            if matcher.matches(&resolved.name) {
                result.push(resolved);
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
