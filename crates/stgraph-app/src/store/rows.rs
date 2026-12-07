use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::FileRow;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StoreStatistics {
    pub pous: u64,
    pub variables: u64,
    pub types: u64,
    pub relationships: u64,
    pub files: u64,
    pub db_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct PouRow {
    pub id: String,
    pub name: String,
    pub pou_type: String,
    pub file_path: String,
    pub start_line: i64,
    pub end_line: Option<i64>,
    pub namespace: Option<String>,
    pub extends: Option<String>,
    pub implements: Option<String>,
    pub signature: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct VariableRow {
    pub id: String,
    pub pou_id: String,
    pub name: String,
    pub direction: String,
    pub var_type: String,
    pub default_value: Option<String>,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct VariableListRow {
    pub id: String,
    pub file_path: String,
    pub name: String,
    pub direction: String,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct TypeRow {
    pub id: String,
    pub name: String,
    pub type_kind: String,
    pub file_path: String,
    pub start_line: i64,
    pub end_line: Option<i64>,
    pub definition: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct FieldRow {
    pub id: String,
    pub parent_type_id: String,
    pub name: String,
    pub field_type: String,
    pub default_value: Option<String>,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
    pub file_path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct RelationshipRow {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    #[serde(rename = "type")]
    pub relationship_type: String,
    pub file_path: String,
    pub line: Option<i64>,
    pub metadata: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct SymbolicReferenceRow {
    pub id: String,
    pub from_id: String,
    pub target_name: String,
    pub target_kind: String,
    pub target_file: Option<String>,
    #[serde(rename = "type")]
    pub relationship_type: String,
    pub file_path: String,
    pub line: Option<i64>,
    pub metadata: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct DiagnosticRow {
    pub id: String,
    pub file_path: String,
    pub line: i64,
    pub column: Option<i64>,
    pub severity: Option<i64>,
    pub code: Option<String>,
    pub message: String,
    pub source: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilePublication {
    pub file: FileRow,
    pub pous: Vec<PouRow>,
    pub variables: Vec<VariableRow>,
    pub variable_lists: Vec<VariableListRow>,
    pub types: Vec<TypeRow>,
    pub fields: Vec<FieldRow>,
    pub relationships: Vec<RelationshipRow>,
    pub symbolic_references: Vec<SymbolicReferenceRow>,
    pub diagnostics: Vec<DiagnosticRow>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishCounts {
    pub skipped_vars: usize,
    pub skipped_rels: usize,
    pub skipped_fields: usize,
    pub revision: u64,
    pub entity_count: u64,
    pub edge_count: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalCounts {
    pub removed_entities: u64,
    pub removed_relationships: u64,
    pub removed_files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GraphSnapshot {
    pub revision: u64,
    pub files: Vec<FileRow>,
    pub pous: Vec<PouRow>,
    pub variables: Vec<VariableRow>,
    pub variable_lists: Vec<VariableListRow>,
    pub types: Vec<TypeRow>,
    pub fields: Vec<FieldRow>,
    pub relationships: Vec<RelationshipRow>,
    pub symbolic_references: Vec<SymbolicReferenceRow>,
    pub diagnostics: Vec<DiagnosticRow>,
    pub metadata: BTreeMap<String, String>,
}
