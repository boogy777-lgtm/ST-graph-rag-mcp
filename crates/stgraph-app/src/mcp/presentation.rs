use std::path::Path;

use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;
use serde_json::{Value, json};

pub fn tool_result(value: Value, error: bool) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(value.to_string())]);
    result.result_type = None;
    result.is_error = error.then_some(true);
    result
}

pub fn tool_error(message: String) -> CallToolResult {
    tool_result(json!({"success":false,"error":message}), true)
}

pub fn present<T: Serialize>(
    value: T,
    workspace: &Path,
    absolute_paths: bool,
) -> Result<Value, serde_json::Error> {
    let mut value = serde_json::to_value(value)?;
    if !absolute_paths {
        normalize_paths(
            &mut value,
            &format!("{}/", workspace.to_string_lossy().replace('\\', "/")),
        );
    }
    strip_fields(&mut value, 0, false);
    Ok(value)
}

fn normalize_paths(value: &mut Value, prefix: &str) {
    match value {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| normalize_paths(value, prefix)),
        Value::Object(object) => {
            for value in object.values_mut() {
                match value {
                    Value::String(text) => {
                        if let Some(relative) = text.replace('\\', "/").strip_prefix(prefix) {
                            *text = relative.to_owned();
                        }
                    }
                    value => normalize_paths(value, prefix),
                }
            }
        }
        _ => {}
    }
}

fn strip_fields(value: &mut Value, depth: usize, preserve_ids: bool) {
    match value {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| strip_fields(value, depth + 1, preserve_ids)),
        Value::Object(object) => {
            object.retain(|key, value| {
                depth == 0
                    || preserve_ids
                    || !matches!(key.as_str(), "id" | "from_id" | "to_id")
                        && !(key == "kind" && value.is_number())
            });
            for (key, value) in object.iter_mut() {
                if key == "type"
                    && let Some(short) = value.as_str().and_then(compact_type)
                {
                    *value = Value::String(short.into());
                }
                strip_fields(value, depth + 1, preserve_ids);
            }
        }
        _ => {}
    }
}

fn compact_type(value: &str) -> Option<&'static str> {
    Some(match value {
        "FUNCTION_BLOCK" => "FB",
        "PROGRAM" => "PRG",
        "FUNCTION" => "FC",
        "METHOD" => "METH",
        "PROPERTY" => "PROP",
        "VARIABLE" => "VAR",
        "TYPE" => "UDT",
        "ENUM" => "ENUM",
        "ENUM_MEMBER" => "ENUM_VAL",
        "INTERFACE" => "ITF",
        _ => return None,
    })
}

pub fn present_response(
    response: crate::application::response::Response,
    workspace: &Path,
    absolute_paths: bool,
) -> Value {
    present_response_roots(response, workspace, workspace, absolute_paths)
}

pub fn present_response_roots(
    response: crate::application::response::Response,
    source_workspace: &Path,
    workspace: &Path,
    absolute_paths: bool,
) -> Value {
    let (mut value, preserve_ids) = super::results::render(response);
    let source_prefix = format!("{}/", source_workspace.to_string_lossy().replace('\\', "/"));
    if source_workspace != workspace {
        rewrite_prefix(
            &mut value,
            &source_prefix,
            &format!("{}/", workspace.to_string_lossy().replace('\\', "/")),
        );
    }
    if !absolute_paths {
        normalize_paths(
            &mut value,
            &format!("{}/", workspace.to_string_lossy().replace('\\', "/")),
        );
    }
    strip_fields(&mut value, 0, preserve_ids);
    value
}

fn rewrite_prefix(value: &mut Value, source: &str, destination: &str) {
    match value {
        Value::Array(values) => {
            for value in values {
                rewrite_prefix(value, source, destination);
            }
        }
        Value::Object(object) => {
            for value in object.values_mut() {
                rewrite_prefix(value, source, destination);
            }
        }
        Value::String(text) => {
            if let Some(relative) = text.replace('\\', "/").strip_prefix(source) {
                *text = format!("{destination}{relative}");
            }
        }
        _ => {}
    }
}
