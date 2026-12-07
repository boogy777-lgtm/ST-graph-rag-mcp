use super::{ResetResult, batch::BatchResponse, requests::*};
use crate::{indexing::IndexStats, store::*};

pub enum Response {
    Version,
    Index(IndexStats),
    Search(SearchArgs, SearchResult),
    References(References),
    Calls(CallHierarchy),
    Reset(ResetResult),
    Batch(BatchResponse),
    Sessions(Vec<BatchResponse>),
    Health(HealthMode, Box<HealthReport>, Option<IndexStats>),
    VariableFlow(String, VariableFlow),
    FbInstances(String, Vec<FbInstance>),
    CallChain(String, u64, u64, CallChain),
    Globals(Option<String>, u64, LimitedRows<VariableListRow>),
    Impact(String, u64, ImpactAnalysis),
    Metrics(MetricsArgs, LimitedRows<PouMetricsRow>),
    Hotspots(HotspotMetric, Vec<HotspotRow>),
    StateMachine(Option<String>, Vec<FsmCandidate>),
    DataFlow(String, DataFlow),
    FileEntities(String, Vec<FileEntity>),
    Graph(GraphPage),
    Source(String, Option<EntitySource>),
    Clones(Vec<CloneGroup>),
    Export(crate::export::ExportStats),
    BusinessError(String),
}

pub struct EntitySource {
    pub entity: EntityLocation,
    pub source: String,
    pub start_line: usize,
    pub end_line: usize,
}
