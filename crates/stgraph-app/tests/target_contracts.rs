use regex::{Regex, RegexBuilder};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

const FIXTURE: &str = include_str!("../../../test/fixtures/rust-migration/target-contracts.json");
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
struct TargetContracts {
    search: SearchContracts,
    pagination: PaginationContracts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchContracts {
    limits: RegexLimits,
    cases: Vec<SearchCase>,
    invalid_regex: Vec<String>,
    filter_before_limit: FilterCase,
    resolve: ResolveCase,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegexLimits {
    pattern_utf8_bytes: usize,
    compiled_bytes: usize,
    dfa_cache_bytes: usize,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SearchMode {
    #[default]
    Basic,
    Advanced,
    ResolveFallback,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchCase {
    name: String,
    query: String,
    subject: String,
    use_regex: bool,
    case_sensitive: bool,
    mode: SearchMode,
    expected_match: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilterCase {
    candidates: Vec<Candidate>,
    query: String,
    use_regex: bool,
    case_sensitive: bool,
    #[serde(rename = "type")]
    kind: String,
    limit: usize,
    expected_names: Vec<String>,
}

#[derive(Deserialize)]
struct Candidate {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveCase {
    query: String,
    use_regex: bool,
    case_sensitive: bool,
    candidates: Vec<String>,
    expected_names: Vec<String>,
}

enum ReferenceMatcher {
    NativeLike(String),
    Regex(Regex),
}

impl ReferenceMatcher {
    fn compile(
        database: &Connection,
        query: &str,
        use_regex: bool,
        case_sensitive: bool,
        mode: SearchMode,
        limits: &RegexLimits,
    ) -> Result<Self, String> {
        let pattern = match use_regex {
            true => {
                if query.len() > limits.pattern_utf8_bytes {
                    return Err("Regex pattern byte budget exceeded".into());
                }
                query.to_owned()
            }
            false => {
                let prepared = match mode {
                    SearchMode::Basic if query.contains(['%', '_']) => query.to_owned(),
                    _ => format!("%{query}%"),
                };
                if prepared.len() > native_like_limit(database) {
                    return Err("LIKE prepared pattern byte budget exceeded".into());
                }
                if !case_sensitive {
                    return Ok(Self::NativeLike(prepared));
                }
                let mut expression = String::from(r"\A(?s:");
                for character in prepared.chars() {
                    match character {
                        '%' => expression.push_str(".*"),
                        '_' => expression.push('.'),
                        literal => expression.push_str(&regex::escape(&literal.to_string())),
                    }
                }
                expression.push_str(r")\z");
                expression
            }
        };
        RegexBuilder::new(&pattern)
            .case_insensitive(!case_sensitive)
            .size_limit(limits.compiled_bytes)
            .dfa_size_limit(limits.dfa_cache_bytes)
            .build()
            .map(Self::Regex)
            .map_err(|error| error.to_string())
    }

    fn matches(&self, database: &Connection, subject: &str) -> rusqlite::Result<bool> {
        match self {
            Self::NativeLike(pattern) => {
                database.query_row("SELECT ?1 LIKE ?2", params![subject, pattern], |row| {
                    row.get(0)
                })
            }
            Self::Regex(expression) => Ok(expression.is_match(subject)),
        }
    }
}

fn contracts() -> TargetContracts {
    serde_json::from_str(FIXTURE).expect("normative target contracts")
}

fn native_like_limit(database: &Connection) -> usize {
    let option: String = database
        .query_row(
            "SELECT compile_options FROM pragma_compile_options WHERE compile_options LIKE 'MAX_LIKE_PATTERN_LENGTH=%'",
            [],
            |row| row.get(0),
        )
        .expect("bundled SQLite declares its LIKE limit");
    option
        .split_once('=')
        .expect("compile option assignment")
        .1
        .parse()
        .expect("numeric LIKE limit")
}

#[test]
fn reference_probe_selected_sqlite_and_regex_engines_match_four_mode_fixtures() {
    let fixture = contracts().search;
    let database = Connection::open_in_memory().unwrap();
    for case in fixture.cases {
        let matcher = ReferenceMatcher::compile(
            &database,
            &case.query,
            case.use_regex,
            case.case_sensitive,
            case.mode,
            &fixture.limits,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert_eq!(
            matcher.matches(&database, &case.subject).unwrap(),
            case.expected_match,
            "{}",
            case.name
        );
    }
}

#[test]
fn reference_probe_regex_syntax_and_budgets_are_errors_without_like_fallback() {
    let fixture = contracts().search;
    let database = Connection::open_in_memory().unwrap();
    for pattern in fixture.invalid_regex {
        assert!(
            ReferenceMatcher::compile(
                &database,
                &pattern,
                true,
                false,
                SearchMode::Basic,
                &fixture.limits,
            )
            .is_err(),
            "{pattern}"
        );
    }
    let oversized = "x".repeat(fixture.limits.pattern_utf8_bytes + 1);
    assert!(matches!(
        ReferenceMatcher::compile(&database, &oversized, true, false, SearchMode::Basic, &fixture.limits),
        Err(error) if error == "Regex pattern byte budget exceeded"
    ));
    assert!(matches!(
        RegexBuilder::new(r"\p{L}{100000}")
            .size_limit(fixture.limits.compiled_bytes)
            .dfa_size_limit(fixture.limits.dfa_cache_bytes)
            .build(),
        Err(regex::Error::CompiledTooBig(_))
    ));
}

#[test]
fn reference_probe_native_like_limit_counts_prepared_pattern_bytes() {
    let fixture = contracts().search;
    let database = Connection::open_in_memory().unwrap();
    let limit = native_like_limit(&database);
    assert_eq!(limit, 50_000);
    let maximum = "x".repeat(limit);
    assert!(
        database
            .query_row("SELECT ?1 LIKE ?2", params![maximum, maximum], |row| {
                row.get::<_, bool>(0)
            })
            .unwrap()
    );
    let oversized = "x".repeat(limit + 1);
    assert!(matches!(
        database.query_row("SELECT ?1 LIKE ?2", params![oversized, oversized], |row| {
            row.get::<_, bool>(0)
        }),
        Err(rusqlite::Error::SqliteFailure(_, _))
    ));
    for sensitive in [false, true] {
        assert!(matches!(
            ReferenceMatcher::compile(&database, &maximum, false, sensitive, SearchMode::Basic, &fixture.limits),
            Err(error) if error == "LIKE prepared pattern byte budget exceeded"
        ));
    }
}

#[test]
fn reference_probe_filters_precede_limit_and_binary_exact_resolve_precedes_regex() {
    let fixture = contracts().search;
    let database = Connection::open_in_memory().unwrap();
    let case = fixture.filter_before_limit;
    let matcher = ReferenceMatcher::compile(
        &database,
        &case.query,
        case.use_regex,
        case.case_sensitive,
        SearchMode::Advanced,
        &fixture.limits,
    )
    .unwrap();
    let selected: Vec<_> = case
        .candidates
        .iter()
        .filter(|candidate| candidate.kind == case.kind)
        .filter(|candidate| matcher.matches(&database, &candidate.name).unwrap())
        .take(case.limit)
        .map(|candidate| candidate.name.clone())
        .collect();
    assert_eq!(selected, case.expected_names);

    database
        .execute("CREATE TABLE candidates(name TEXT NOT NULL)", [])
        .unwrap();
    let case = fixture.resolve;
    for name in &case.candidates {
        database
            .execute("INSERT INTO candidates(name) VALUES (?1)", [name])
            .unwrap();
    }
    let exact = database
        .prepare("SELECT name FROM candidates WHERE name = ?1 COLLATE BINARY ORDER BY rowid")
        .unwrap()
        .query_map([&case.query], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let selected = match exact.is_empty() {
        false => exact,
        true => {
            let matcher = ReferenceMatcher::compile(
                &database,
                &case.query,
                case.use_regex,
                case.case_sensitive,
                SearchMode::ResolveFallback,
                &fixture.limits,
            )
            .unwrap();
            case.candidates
                .into_iter()
                .filter(|name| matcher.matches(&database, name).unwrap())
                .collect()
        }
    };
    assert_eq!(selected, case.expected_names);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaginationContracts {
    input_nodes: Vec<Node>,
    ordered_ids: Vec<String>,
    pages: Vec<PageCase>,
    cursors: Vec<CursorCase>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    name: String,
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageCase {
    offset: u64,
    limit: u64,
    include_types: Vec<String>,
    expected: Page,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Page {
    ids: Vec<String>,
    total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct CursorCase {
    input: String,
    offset: Option<u64>,
    error: Option<String>,
}

fn reference_cursor(text: &str) -> Result<u64, &'static str> {
    if text.is_empty() {
        return Ok(0);
    }
    let digits = text.strip_prefix("g1:").unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Invalid graph cursor");
    }
    digits
        .parse::<u64>()
        .ok()
        .filter(|offset| *offset <= MAX_SAFE_INTEGER)
        .ok_or("Invalid graph cursor")
}

const MERGED: &str = "WITH merged AS (
    SELECT id, name, 'POU' AS kind FROM probe_pous WHERE ?1
    UNION ALL SELECT id, name, 'TYPE' AS kind FROM probe_types WHERE ?2
)";

fn reference_page(database: &Connection, offset: u64, limit: u64, kinds: &[String]) -> Page {
    assert!(limit > 0 && limit <= MAX_SAFE_INTEGER && offset <= MAX_SAFE_INTEGER);
    let include_pou = kinds.iter().any(|kind| kind == "POU");
    let include_type = kinds.iter().any(|kind| kind == "TYPE");
    let total: i64 = database
        .query_row(
            &format!("{MERGED} SELECT COUNT(*) FROM merged"),
            params![include_pou, include_type],
            |row| row.get(0),
        )
        .unwrap();
    let total = u64::try_from(total).expect("nonnegative row count");
    let ids = database
        .prepare(&format!("{MERGED} SELECT id FROM merged ORDER BY name COLLATE BINARY, kind COLLATE BINARY, id COLLATE BINARY LIMIT ?3 OFFSET ?4"))
        .unwrap()
        .query_map(params![include_pou, include_type, i64::try_from(limit).unwrap(), i64::try_from(offset).unwrap()], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let after = offset.checked_add(ids.len() as u64).unwrap();
    Page {
        ids,
        total,
        next_cursor: (after < total).then(|| format!("g1:{after}")),
    }
}

#[test]
fn reference_probe_sqlite_union_binary_order_and_shared_pagination_match_fixtures() {
    let fixture = contracts().pagination;
    let database = Connection::open_in_memory().unwrap();
    database
        .execute_batch("CREATE TABLE probe_pous(id TEXT PRIMARY KEY, name TEXT NOT NULL); CREATE TABLE probe_types(id TEXT PRIMARY KEY, name TEXT NOT NULL);")
        .unwrap();
    for node in &fixture.input_nodes {
        let table = match node.kind.as_str() {
            "POU" => "probe_pous",
            "TYPE" => "probe_types",
            other => panic!("unknown fixture kind {other}"),
        };
        database
            .execute(
                &format!("INSERT INTO {table}(id,name) VALUES (?1,?2)"),
                params![node.id, node.name],
            )
            .unwrap();
    }
    for case in fixture.pages {
        assert_eq!(
            reference_page(&database, case.offset, case.limit, &case.include_types),
            case.expected
        );
    }
    let kinds = ["POU".to_owned(), "TYPE".to_owned()];
    for limit in 1..=fixture.input_nodes.len() as u64 + 1 {
        let mut offset = 0;
        let mut ids = Vec::new();
        loop {
            let page = reference_page(&database, offset, limit, &kinds);
            ids.extend(page.ids);
            match page.next_cursor {
                Some(cursor) => offset = reference_cursor(&cursor).unwrap(),
                None => break,
            }
        }
        assert_eq!(ids, fixture.ordered_ids, "page size {limit}");
    }
}

#[test]
fn reference_probe_graph_cursor_grammar_keeps_safe_offsets_and_rejects_junk() {
    for case in contracts().pagination.cursors {
        let actual = reference_cursor(&case.input);
        match case.offset {
            Some(offset) => assert_eq!(actual, Ok(offset), "{}", case.input),
            None => assert_eq!(actual.unwrap_err(), case.error.unwrap(), "{}", case.input),
        }
    }
}
