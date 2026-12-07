use super::EntityRequest;
use crate::store::{CallDirection, CloneScope, HotspotMetric, SearchMode};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexArgs {
    pub directory: Option<String>,
    pub lsp_path: Option<String>,
    pub incremental: bool,
    pub force_reindex: bool,
    pub file_paths: Option<Vec<String>>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchArgs {
    pub session_id: Option<String>,
    pub directory: Option<String>,
    pub exclude_patterns: Option<Vec<String>>,
    pub incremental: bool,
    pub full_scan: bool,
    pub reset: bool,
    pub max_files_per_batch: u64,
    pub status_only: bool,
    pub abort: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArgs {
    pub query: String,
    #[serde(rename = "type")]
    pub entity_type: Option<String>,
    pub limit: u64,
    pub var_type: Option<String>,
    pub direction: Option<String>,
    pub pou_type: Option<String>,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub mode: SearchMode,
    pub directory: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum HealthMode {
    Basic,
    Extended,
    Metrics,
    Stats,
    Full,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum MetricsMode {
    Metrics,
    Hotspots,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsArgs {
    pub pou_name: Option<String>,
    pub file_path: Option<String>,
    pub limit: u64,
    pub mode: MetricsMode,
    pub metric: HotspotMetric,
    pub directory: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceArgs {
    pub entity_name: String,
    pub entity_type: Option<String>,
    pub context_lines: u64,
    pub directory: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportArgs {
    pub vault_path: String,
    pub mode: ExportMode,
    pub include_mermaid: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ExportMode {
    Full,
    Incremental,
}

#[derive(Debug)]
pub enum Invocation {
    Index(IndexArgs),
    Search(SearchArgs),
    References(EntityRequest),
    Calls(EntityRequest, CallDirection),
    Batch(BatchArgs),
    Health(HealthMode, Option<String>),
    VariableFlow(EntityRequest),
    FbInstances(EntityRequest),
    CallChain(EntityRequest, u64, u64),
    GlobalVars(Option<String>, u64, Option<String>),
    Impact(EntityRequest, u64),
    Metrics(MetricsArgs),
    StateMachine(Option<String>, Option<String>),
    DataFlow(EntityRequest),
    Version,
    Reset(bool),
    FileEntities(String, Option<Vec<String>>, Option<String>),
    Graph(u64, Option<String>, Option<Vec<String>>, Option<String>),
    Source(SourceArgs),
    Clones(u64, CloneScope, Option<String>),
    Export(ExportArgs),
}
