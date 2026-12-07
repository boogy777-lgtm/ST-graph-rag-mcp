use serde_json::{Map, Value, json};

use super::registry::ToolKind;
use crate::{application::EntityRequest, store::CallDirection};

#[derive(Debug)]
pub enum Invocation {
    References(EntityRequest),
    Calls(EntityRequest, CallDirection),
    Version,
    Reset(bool),
}

pub fn decode(
    kind: ToolKind,
    arguments: Option<&Map<String, Value>>,
) -> Result<Invocation, String> {
    if kind == ToolKind::GetVersion {
        return Ok(Invocation::Version);
    }
    let Some(arguments) = arguments else {
        return Err(issues_text(vec![invalid_type(None, "object", &[])]));
    };
    let mut issues = Vec::new();
    let invocation = match kind {
        ToolKind::GetVersion => Invocation::Version,
        ToolKind::ResetGraph => {
            let force = match arguments.get("force") {
                None => false,
                Some(Value::Bool(value)) => *value,
                value => {
                    issues.push(invalid_type(value, "boolean", &["force"]));
                    false
                }
            };
            Invocation::Reset(force)
        }
        ToolKind::References | ToolKind::CallHierarchy => {
            let entity_name =
                string_field(arguments.get("entityName"), "entityName", true, &mut issues)
                    .unwrap_or_default();
            let direction = if kind == ToolKind::CallHierarchy {
                direction(arguments.get("direction"), &mut issues)
            } else {
                CallDirection::Both
            };
            let directory =
                string_field(arguments.get("directory"), "directory", false, &mut issues);
            let request = EntityRequest {
                entity_name,
                directory,
            };
            match kind {
                ToolKind::References => Invocation::References(request),
                _ => Invocation::Calls(request, direction),
            }
        }
    };
    if issues.is_empty() {
        Ok(invocation)
    } else {
        Err(issues_text(issues))
    }
}

fn string_field(
    value: Option<&Value>,
    name: &str,
    required: bool,
    issues: &mut Vec<Value>,
) -> Option<String> {
    match value {
        None if !required => None,
        Some(Value::String(value)) => Some(value.clone()),
        value => {
            issues.push(invalid_type(value, "string", &[name]));
            None
        }
    }
}

fn direction(value: Option<&Value>, issues: &mut Vec<Value>) -> CallDirection {
    match value {
        None => CallDirection::Both,
        Some(Value::String(value)) if value == "incoming" => CallDirection::Incoming,
        Some(Value::String(value)) if value == "outgoing" => CallDirection::Outgoing,
        Some(Value::String(value)) if value == "both" => CallDirection::Both,
        Some(Value::String(value)) => {
            issues.push(json!({"received":value,"code":"invalid_enum_value","options":["incoming","outgoing","both"],"path":["direction"],"message":format!("Invalid enum value. Expected 'incoming' | 'outgoing' | 'both', received '{value}'")}));
            CallDirection::Both
        }
        value => {
            let received = value_type(value);
            issues.push(json!({"expected":"'incoming' | 'outgoing' | 'both'","received":received,"code":"invalid_type","path":["direction"],"message":format!("Expected 'incoming' | 'outgoing' | 'both', received {received}")}));
            CallDirection::Both
        }
    }
}

fn value_type(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn invalid_type(value: Option<&Value>, expected: &str, path: &[&str]) -> Value {
    let received = value_type(value);
    let message = if value.is_none() {
        "Required".to_owned()
    } else {
        format!("Expected {expected}, received {received}")
    };
    json!({"code":"invalid_type","expected":expected,"received":received,"path":path,"message":message})
}

fn issues_text(issues: Vec<Value>) -> String {
    serde_json::to_string_pretty(&issues).expect("JSON validation issues")
}
