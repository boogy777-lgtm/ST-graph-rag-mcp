use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CallDirection {
    Incoming,
    Outgoing,
    #[default]
    Both,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reference {
    #[serde(rename = "type")]
    pub relationship_type: String,
    pub file: String,
    pub line: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct References {
    pub entity_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    pub reference_count: usize,
    pub references: Vec<Reference>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallLocation {
    pub file: String,
    pub line: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallHierarchy {
    pub entity_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    pub direction: CallDirection,
    pub incoming_count: usize,
    pub outgoing_count: usize,
    pub incoming: Vec<CallLocation>,
    pub outgoing: Vec<CallLocation>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct FileRow {
    pub path: String,
    pub hash: String,
    pub last_indexed: i64,
    pub pou_count: i64,
    pub var_count: i64,
    pub index_version: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetCounts {
    pub deleted_entities: u64,
    pub deleted_relationships: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SqliteInfo {
    pub version: String,
    pub source_id: String,
    pub compile_options: Vec<String>,
    pub journal_mode: String,
    pub foreign_keys: bool,
    pub synchronous: i64,
    pub cache_size: i64,
    pub busy_timeout_ms: i64,
    pub migration_warnings: Vec<String>,
}
