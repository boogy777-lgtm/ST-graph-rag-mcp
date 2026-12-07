use std::sync::{Arc, OnceLock};

use rmcp::model::Tool;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolKind {
    Index,
    Search,
    References,
    CallHierarchy,
    BatchIndex,
    Health,
    VariableFlow,
    FbInstances,
    CallChain,
    GlobalVars,
    ImpactAnalysis,
    Metrics,
    StateMachine,
    DataFlowGraph,
    GetVersion,
    ResetGraph,
    ListFileEntities,
    GetGraph,
    GetEntitySource,
    DetectCodeClones,
    ObsidianExport,
}

pub const TOOLS: [ToolKind; 21] = [
    ToolKind::Index,
    ToolKind::Search,
    ToolKind::References,
    ToolKind::CallHierarchy,
    ToolKind::BatchIndex,
    ToolKind::Health,
    ToolKind::VariableFlow,
    ToolKind::FbInstances,
    ToolKind::CallChain,
    ToolKind::GlobalVars,
    ToolKind::ImpactAnalysis,
    ToolKind::Metrics,
    ToolKind::StateMachine,
    ToolKind::DataFlowGraph,
    ToolKind::GetVersion,
    ToolKind::ResetGraph,
    ToolKind::ListFileEntities,
    ToolKind::GetGraph,
    ToolKind::GetEntitySource,
    ToolKind::DetectCodeClones,
    ToolKind::ObsidianExport,
];

fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("catalog.json")).expect("embedded tool catalog")
    })
}

pub fn instructions() -> &'static str {
    catalog()["instructions"]
        .as_str()
        .expect("catalog instructions")
}

impl ToolKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Search => "search",
            Self::References => "references",
            Self::CallHierarchy => "call_hierarchy",
            Self::BatchIndex => "batch_index",
            Self::Health => "health",
            Self::VariableFlow => "variable_flow",
            Self::FbInstances => "fb_instances",
            Self::CallChain => "call_chain",
            Self::GlobalVars => "global_vars",
            Self::ImpactAnalysis => "impact_analysis",
            Self::Metrics => "metrics",
            Self::StateMachine => "state_machine",
            Self::DataFlowGraph => "data_flow_graph",
            Self::GetVersion => "get_version",
            Self::ResetGraph => "reset_graph",
            Self::ListFileEntities => "list_file_entities",
            Self::GetGraph => "get_graph",
            Self::GetEntitySource => "get_entity_source",
            Self::DetectCodeClones => "detect_code_clones",
            Self::ObsidianExport => "obsidian_export",
        }
    }

    pub fn find(name: &str) -> Option<Self> {
        TOOLS.into_iter().find(|tool| tool.name() == name)
    }

    pub fn schema(self) -> &'static Value {
        &catalog()["tools"]
            .as_array()
            .expect("catalog tools")
            .iter()
            .find(|tool| tool["name"] == self.name())
            .expect("registered catalog tool")["inputSchema"]
    }

    pub fn definition(self) -> Tool {
        let entry = catalog()["tools"]
            .as_array()
            .expect("catalog tools")
            .iter()
            .find(|tool| tool["name"] == self.name())
            .expect("registered catalog tool");
        let mut tool = Tool::default();
        tool.name = self.name().into();
        tool.description = Some(
            entry["description"]
                .as_str()
                .expect("tool description")
                .to_owned()
                .into(),
        );
        tool.input_schema = Arc::new(self.schema().as_object().expect("tool schema").clone());
        tool
    }
}
