use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchMode {
    #[default]
    Search,
    Resolve,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchRequest {
    pub query: String,
    pub entity_type: Option<String>,
    pub limit: u64,
    pub var_type: Option<String>,
    pub direction: Option<String>,
    pub pou_type: Option<String>,
    pub file_path: Option<String>,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub mode: SearchMode,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            entity_type: None,
            limit: 100,
            var_type: None,
            direction: None,
            pou_type: None,
            file_path: None,
            case_sensitive: false,
            use_regex: false,
            mode: SearchMode::Search,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum EntityCategory {
    #[serde(rename = "POU")]
    Pou,
    #[serde(rename = "TYPE")]
    Type,
    #[serde(rename = "FIELD")]
    Field,
    #[serde(rename = "VAR_GLOBAL")]
    VariableList,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SearchHit {
    pub id: String,
    pub category: EntityCategory,
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub file: String,
    pub line: Option<i64>,
    pub parent: Option<String>,
    pub signature: Option<String>,
    pub definition: Option<String>,
    #[serde(rename = "dataType")]
    pub data_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AdvancedSearchRow {
    pub id: String,
    pub name: String,
    pub pou_type: String,
    pub file_path: String,
    pub start_line: i64,
    pub end_line: Option<i64>,
    pub namespace: Option<String>,
    pub var_id: Option<String>,
    pub var_name: Option<String>,
    pub direction: Option<String>,
    pub var_type: Option<String>,
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResolvedEntity {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub file: String,
    pub line: i64,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SearchResult {
    Basic(Vec<SearchHit>),
    Advanced {
        rows: Vec<AdvancedSearchRow>,
        total: usize,
    },
    Resolve(Vec<ResolvedEntity>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphPageRequest {
    pub limit: u64,
    pub cursor: Option<String>,
    pub include_types: Vec<EntityCategory>,
}

impl Default for GraphPageRequest {
    fn default() -> Self {
        Self {
            limit: 100,
            cursor: None,
            include_types: vec![EntityCategory::Pou, EntityCategory::Type],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub file: String,
    pub category: EntityCategory,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    #[serde(rename = "type")]
    pub relationship_type: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphPage {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FileEntity {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub line: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EntityLocation {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub file_path: String,
    pub start_line: i64,
    pub end_line: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticFilter {
    pub file_path: Option<String>,
    pub severity: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FsmCandidate {
    pub pou_name: String,
    #[serde(rename = "id")]
    pub pou_id: String,
    pub file_path: String,
    pub pou_type: String,
    pub start_line: i64,
    pub end_line: Option<i64>,
}
