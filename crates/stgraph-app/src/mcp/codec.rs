use serde_json::{Map, Value, json};

use super::registry::ToolKind;
use crate::{application::EntityRequest, store::CallDirection};

pub use crate::application::requests::*;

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
    let args = validate(kind, arguments)?;
    let optional = |field: &str| args.get(field).and_then(Value::as_str).map(str::to_owned);
    let string = |field: &str| optional(field).expect("validated required string");
    let number = |field: &str| args[field].as_u64().expect("validated integer");
    let strings = |field: &str| {
        args.get(field).and_then(Value::as_array).map(|items| {
            items
                .iter()
                .map(|x| x.as_str().expect("validated string item").to_owned())
                .collect()
        })
    };
    let entity = |field: &str| EntityRequest {
        entity_name: string(field),
        directory: optional("directory"),
    };
    let deserialize = Value::Object(args.clone());
    let decoded = match kind {
        ToolKind::Index => {
            Invocation::Index(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
        ToolKind::Search => {
            Invocation::Search(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
        ToolKind::References => Invocation::References(entity("entityName")),
        ToolKind::CallHierarchy => Invocation::Calls(
            entity("entityName"),
            match string("direction").as_str() {
                "incoming" => CallDirection::Incoming,
                "outgoing" => CallDirection::Outgoing,
                _ => CallDirection::Both,
            },
        ),
        ToolKind::BatchIndex => {
            Invocation::Batch(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
        ToolKind::Health => Invocation::Health(
            serde_json::from_value(args["mode"].clone()).map_err(internal_decode)?,
            optional("directory"),
        ),
        ToolKind::VariableFlow => Invocation::VariableFlow(entity("pouName")),
        ToolKind::FbInstances => Invocation::FbInstances(entity("fbName")),
        ToolKind::CallChain => {
            Invocation::CallChain(entity("pouName"), number("maxDepth"), number("limit"))
        }
        ToolKind::GlobalVars => {
            Invocation::GlobalVars(optional("varName"), number("limit"), optional("directory"))
        }
        ToolKind::ImpactAnalysis => Invocation::Impact(entity("entityName"), number("limit")),
        ToolKind::Metrics => {
            Invocation::Metrics(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
        ToolKind::StateMachine => {
            Invocation::StateMachine(optional("pouName"), optional("directory"))
        }
        ToolKind::DataFlowGraph => Invocation::DataFlow(entity("startPou")),
        ToolKind::GetVersion => Invocation::Version,
        ToolKind::ResetGraph => {
            Invocation::Reset(args["force"].as_bool().expect("validated boolean"))
        }
        ToolKind::ListFileEntities => Invocation::FileEntities(
            string("filePath"),
            strings("entityTypes"),
            optional("directory"),
        ),
        ToolKind::GetGraph => Invocation::Graph(
            number("limit"),
            optional("cursor"),
            strings("includeTypes"),
            optional("directory"),
        ),
        ToolKind::GetEntitySource => {
            Invocation::Source(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
        ToolKind::DetectCodeClones => Invocation::Clones(
            number("minVariables"),
            serde_json::from_value(args["scope"].clone()).map_err(internal_decode)?,
            optional("directory"),
        ),
        ToolKind::ObsidianExport => {
            Invocation::Export(serde_json::from_value(deserialize).map_err(internal_decode)?)
        }
    };
    Ok(decoded)
}

fn internal_decode(error: serde_json::Error) -> String {
    format!("Validated argument conversion failed: {error}")
}

fn validate(kind: ToolKind, input: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let schema = kind.schema();
    let props = schema["properties"].as_object().expect("schema properties");
    let mut output = Map::new();
    let mut issues = Vec::new();
    for (name, property) in props {
        let value = input.get(name).or_else(|| property.get("default"));
        let required = schema["required"]
            .as_array()
            .is_some_and(|required| required.iter().any(|entry| entry == name));
        if value.is_none() && !required {
            continue;
        }
        if let Some(value) = validate_field(value, property, &[json!(name)], &mut issues) {
            output.insert(name.clone(), value);
        }
    }
    if matches!(kind, ToolKind::Index | ToolKind::ObsidianExport) {
        let extra = input
            .keys()
            .filter(|name| !props.contains_key(*name))
            .collect::<Vec<_>>();
        if !extra.is_empty() {
            let listed = extra
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ");
            issues.push(json!({"code":"unrecognized_keys","keys":extra,"path":[],"message":format!("Unrecognized key(s) in object: {listed}")}));
        }
    }
    if issues.is_empty() {
        Ok(output)
    } else {
        Err(issues_text(issues))
    }
}

fn validate_field(
    value: Option<&Value>,
    schema: &Value,
    path: &[Value],
    issues: &mut Vec<Value>,
) -> Option<Value> {
    let expected = schema["type"].as_str().unwrap_or("string");
    if let Some(options) = schema["enum"].as_array() {
        if let Some(Value::String(value)) = value {
            if options.iter().any(|option| option == value) {
                return Some(json!(value));
            }
            let expected = options
                .iter()
                .map(|v| format!("'{}'", v.as_str().unwrap()))
                .collect::<Vec<_>>()
                .join(" | ");
            issues.push(json!({"received":value,"code":"invalid_enum_value","options":options,"path":path,"message":format!("Invalid enum value. Expected {expected}, received '{value}'")}));
        } else {
            let expected = options
                .iter()
                .map(|v| format!("'{}'", v.as_str().unwrap()))
                .collect::<Vec<_>>()
                .join(" | ");
            let received = value_type(value);
            issues.push(json!({"expected":expected,"received":received,"code":"invalid_type","path":path,"message":if value.is_none(){"Required".to_owned()}else{format!("Expected {expected}, received {received}")}}));
        }
        return None;
    }
    let valid = matches!(
        (expected, value),
        ("string", Some(Value::String(_)))
            | ("boolean", Some(Value::Bool(_)))
            | ("number" | "integer", Some(Value::Number(_)))
            | ("array", Some(Value::Array(_)))
    );
    if !valid {
        let expected = if expected == "integer" {
            "number"
        } else {
            expected
        };
        let received = value_type(value);
        issues.push(json!({"code":"invalid_type","expected":expected,"received":received,"path":path,"message":if value.is_none(){"Required".to_owned()}else{format!("Expected {expected}, received {received}")}}));
        return None;
    }
    let value = value.expect("validated value");
    if expected == "integer" {
        let number = value.as_f64().expect("number");
        let min = schema["minimum"].as_u64().unwrap_or(0);
        let max = schema["maximum"].as_u64().unwrap_or(9_007_199_254_740_991);
        let field = path.first().and_then(Value::as_str).unwrap_or("");
        let previous_issues = issues.len();
        if matches!(field, "maxDepth" | "maxFilesPerBatch") && number.fract() != 0.0 {
            issues.push(json!({"code":"invalid_type","expected":"integer","received":"float","message":"Expected integer, received float","path":path}));
        }
        if field == "maxDepth" && (number < 1.0 || number > 100.0) {
            let too_small = number < 1.0;
            issues.push(if too_small{json!({"code":"too_small","minimum":1,"type":"number","inclusive":true,"exact":false,"message":"Number must be greater than or equal to 1","path":path})}else{json!({"code":"too_big","maximum":100,"type":"number","inclusive":true,"exact":false,"message":"Number must be less than or equal to 100","path":path})});
        }
        if field == "maxFilesPerBatch" && number <= 0.0 {
            issues.push(json!({"code":"too_small","minimum":0,"type":"number","inclusive":false,"exact":false,"message":"Number must be greater than 0","path":path}));
        }
        if issues.len() != previous_issues {
            return None;
        }
        if !number.is_finite()
            || number.fract() != 0.0
            || number < min as f64
            || number > max as f64
        {
            issues.push(json!({"code":"custom","path":path,"message":format!("Expected an integer between {min} and {max}")}));
            return None;
        }
        return Some(json!(number as u64));
    }
    if let Some(text) = value.as_str()
        && let Some(min) = schema["minLength"].as_u64()
        && (text.encode_utf16().count() as u64) < min
    {
        issues.push(json!({"code":"too_small","minimum":min,"type":"string","inclusive":true,"exact":false,"message":format!("String must contain at least {min} character(s)"),"path":path}));
        return None;
    }
    if let Some(items) = value.as_array() {
        for (index, item) in items.iter().enumerate() {
            let mut path = path.to_vec();
            path.push(json!(index));
            validate_field(Some(item), &schema["items"], &path, issues);
        }
    }
    Some(value.clone())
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
    json!({"code":"invalid_type","expected":expected,"received":received,"path":path,"message":if value.is_none(){"Required".to_owned()}else{format!("Expected {expected}, received {received}")}})
}
fn issues_text(issues: Vec<Value>) -> String {
    serde_json::to_string_pretty(&issues).expect("JSON validation issues")
}
