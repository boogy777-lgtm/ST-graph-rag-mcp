use std::sync::Arc;

use rmcp::model::Tool;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolKind {
    References,
    CallHierarchy,
    GetVersion,
    ResetGraph,
}

pub const TOOLS: [ToolKind; 4] = [
    ToolKind::References,
    ToolKind::CallHierarchy,
    ToolKind::GetVersion,
    ToolKind::ResetGraph,
];

impl ToolKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::References => "references",
            Self::CallHierarchy => "call_hierarchy",
            Self::GetVersion => "get_version",
            Self::ResetGraph => "reset_graph",
        }
    }

    pub fn find(name: &str) -> Option<Self> {
        TOOLS.into_iter().find(|tool| tool.name() == name)
    }

    pub fn definition(self) -> Tool {
        let (description, properties, required) = match self {
            Self::References => (
                "References(entityName) → edges(usage). Req: index.",
                json!({"entityName":{"type":"string","description":"entity name for references"}}),
                Some(json!(["entityName"])),
            ),
            Self::CallHierarchy => (
                "CallHierarchy(entityName, direction?) → incoming|outgoing calls. Req: index.",
                json!({"entityName":{"type":"string","description":"entity name"},"direction":{"type":"string","enum":["incoming","outgoing","both"],"default":"both"}}),
                Some(json!(["entityName"])),
            ),
            Self::GetVersion => (
                "Version() → server version, features list.",
                json!({}),
                None,
            ),
            Self::ResetGraph => (
                "Reset(force?) → clear all. DESTRUCTIVE.",
                json!({"force":{"type":"boolean","default":false}}),
                None,
            ),
        };
        let mut schema = serde_json::Map::new();
        schema.insert("type".into(), Value::String("object".into()));
        schema.insert("properties".into(), properties);
        if let Some(required) = required {
            schema.insert("required".into(), required);
        }
        schema.insert("additionalProperties".into(), Value::Bool(false));
        schema.insert(
            "$schema".into(),
            Value::String("http://json-schema.org/draft-07/schema#".into()),
        );
        let mut tool = Tool::default();
        tool.name = self.name().into();
        tool.description = Some(description.into());
        tool.input_schema = Arc::new(schema);
        tool
    }
}
