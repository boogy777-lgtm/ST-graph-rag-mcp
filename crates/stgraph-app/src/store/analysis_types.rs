use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{PouRow, RelationshipRow, VariableRow};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LimitedRows<T> {
    pub rows: Vec<T>,
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VariableFlow {
    pub pou: Option<PouRow>,
    pub variables: Vec<VariableRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FbInstance {
    pub pou_name: String,
    pub pou_type: String,
    pub file: String,
    pub var_name: String,
    pub direction: String,
    pub line: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallChainRow {
    pub caller: String,
    pub callee: String,
    pub depth: u64,
    pub file: String,
    pub line: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallChain {
    pub pou_id: Option<String>,
    pub rows: Vec<CallChainRow>,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InheritanceDirection {
    Ancestors,
    Descendants,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InterfaceImplementer {
    pub id: String,
    pub name: String,
    pub file_path: String,
    pub pou_type: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DependentRow {
    pub id: String,
    pub name: String,
    pub pou_type: String,
    pub file_path: String,
    pub rel_type: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TransitiveDependentRow {
    #[serde(flatten)]
    pub dependent: DependentRow,
    pub depth: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImpactAnalysis {
    pub direct: LimitedRows<DependentRow>,
    pub transitive: LimitedRows<TransitiveDependentRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PouMetricsRow {
    pub id: String,
    pub name: String,
    pub pou_type: String,
    pub file_path: String,
    pub lines: i64,
    pub input_vars: u64,
    pub output_vars: u64,
    pub internal_vars: u64,
    pub total_vars: u64,
    pub calls: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HotspotRow {
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub file: String,
    pub score: u64,
    pub dependents: u64,
    pub variables: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HotspotMetric {
    Dependents,
    Complexity,
    Variables,
    #[default]
    Combined,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataFlowRow {
    pub from_pou: String,
    pub from_var: String,
    pub to_pou: String,
    pub to_var: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DataFlow {
    pub pou_exists: bool,
    pub rows: Vec<DataFlowRow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneScope {
    #[default]
    All,
    Pou,
    Type,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CloneEntity {
    pub name: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CloneGroup {
    pub signature: String,
    pub entities: Vec<CloneEntity>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TypeCounts {
    pub total: u64,
    #[serde(rename = "byType")]
    pub by_type: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FileCounts {
    pub total: u64,
    #[serde(rename = "lastIndexed", skip_serializing_if = "Option::is_none")]
    pub last_indexed: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphHealth {
    pub status: String,
    pub entities: TypeCounts,
    pub edges: TypeCounts,
    pub files: FileCounts,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanEntity {
    pub id: String,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub name: String,
    pub file_path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleFile {
    pub path: String,
    pub last_indexed: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HealthStats {
    #[serde(rename = "avgVarsPerPOU")]
    pub avg_vars_per_pou: f64,
    #[serde(rename = "avgCallsPerPOU")]
    pub avg_calls_per_pou: f64,
    #[serde(rename = "maxCallDepth")]
    pub max_call_depth: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphHealthExtended {
    #[serde(flatten)]
    pub basic: GraphHealth,
    pub orphan_entities: Vec<OrphanEntity>,
    pub stale_files: Vec<StaleFile>,
    pub stats: HealthStats,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMetrics {
    pub total_files: u64,
    pub total_pous: u64,
    pub total_types: u64,
    pub total_variables: u64,
    pub total_relationships: u64,
    pub avg_variables_per_pou: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TypeCount {
    #[serde(rename = "type")]
    pub entity_type: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConnectedEntity {
    pub name: String,
    pub connections: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphStats {
    pub entity_types: Vec<TypeCount>,
    pub relationship_types: Vec<TypeCount>,
    pub most_connected: Vec<ConnectedEntity>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HealthReport {
    pub basic: GraphHealth,
    pub extended: GraphHealthExtended,
    pub metrics: CodeMetrics,
    pub stats: GraphStats,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InheritanceRow {
    pub id: String,
    pub name: String,
    pub file_path: String,
    pub depth: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PouDetails {
    pub pou: Option<PouRow>,
    pub variables: Vec<VariableRow>,
    pub incoming: Vec<RelationshipRow>,
    pub outgoing: Vec<RelationshipRow>,
}
