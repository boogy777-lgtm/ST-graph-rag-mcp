use crate::application::resources::{ResourceData, ResourceQuery};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn parse(uri: &str) -> Result<ResourceQuery, String> {
    let mut split = uri.split('?');
    let path = split.next().unwrap_or(uri);
    let query = split.next().unwrap_or("");
    let parts = path
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if parts.len() < 2 {
        return Err(format!("Unknown resource: {uri}"));
    }
    let base = format!("st://{}", parts[1]);
    let template = matches!(
        base.as_str(),
        "st://entity" | "st://calls" | "st://statechart"
    );
    if !template && parts.len() > 2 {
        return match format!("st://{}", parts[1..].join("/")).as_str() {
            "st://files/list" => Ok(ResourceQuery::Files),
            other => Err(format!("Unknown resource: {other}")),
        };
    }
    let name = if template {
        percent_decode(&parts[2..].join("/"))?
    } else {
        String::new()
    };
    let mut values = BTreeMap::new();
    for pair in query.split('&') {
        let mut fields = pair.split('=');
        let key = fields.next().unwrap_or("");
        if !key.is_empty()
            && let Some(value) = fields.next()
        {
            values.insert(key, percent_decode(value)?);
        }
    }
    if !template {
        return match base.as_str() {
            "st://globals" => Ok(ResourceQuery::Globals),
            other => Err(format!("Unknown resource: {other}")),
        };
    }
    if name.is_empty() {
        return Err(if base == "st://entity" {
            "Entity name is required"
        } else {
            "POU name is required"
        }
        .into());
    }
    match base.as_str() {
        "st://entity" => Ok(ResourceQuery::Entity(name)),
        "st://calls" => Ok(ResourceQuery::Calls(name)),
        _ => {
            let view = values
                .get("view")
                .filter(|s| !s.is_empty())
                .or_else(|| values.get("v"))
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| "full".into());
            Ok(ResourceQuery::Statechart(name, view))
        }
    }
}

fn percent_decode(text: &str) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut source = text.as_bytes().iter().copied();
    while let Some(byte) = source.next() {
        if byte == b'%' {
            let a = source
                .next()
                .and_then(hex)
                .ok_or_else(|| "URI malformed".to_owned())?;
            let b = source
                .next()
                .and_then(hex)
                .ok_or_else(|| "URI malformed".to_owned())?;
            bytes.push(a * 16 + b);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).map_err(|_| "URI malformed".to_owned())
}
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn render(data: ResourceData) -> Result<Value, String> {
    Ok(match data {
        ResourceData::Files(rows) => {
            let mut files = Vec::new();
            let mut total = 0_i64;
            for row in rows.into_iter().take(50) {
                let timestamp = jiff::Timestamp::from_millisecond(row.last_indexed)
                    .map_err(|e| e.to_string())?;
                let date = jiff::fmt::temporal::DateTimePrinter::new()
                    .precision(Some(3))
                    .timestamp_to_string(&timestamp);
                total = total
                    .checked_add(row.pou_count)
                    .ok_or("POU count overflow")?;
                files.push(json!({"path":row.path,"hash":row.hash,"lastIndexed":date,"pouCount":row.pou_count,"varCount":row.var_count}));
            }
            json!({"uri":"st://files/list","totalFiles":files.len(),"totalPOUs":total,"files":files})
        }
        ResourceData::Globals(rows) => {
            let globals = rows
                .into_iter()
                .take(50)
                .map(|row| json!({"name":row.name,"type":row.direction,"line":row.start_line}))
                .collect::<Vec<_>>();
            json!({"uri":"st://globals","count":globals.len(),"globals":globals})
        }
        ResourceData::Entity(name, entity, details) => {
            if let Some(entity) = entity {
                let variables=details.variables.into_iter().map(|row|json!({"name":row.name,"direction":row.direction,"varType":row.var_type})).collect::<Vec<_>>();
                json!({"uri":format!("st://entity/{name}"),"id":entity.id,"name":entity.name,"type":entity.entity_type,"file":entity.file,"line":entity.line,"description":entity.description,"variables":variables,"calls":details.outgoing.into_iter().map(|r|r.to_id).collect::<Vec<_>>(),"calledBy":details.incoming.into_iter().map(|r|r.from_id).collect::<Vec<_>>()})
            } else {
                json!({"error":format!("Entity '{name}' not found")})
            }
        }
        ResourceData::Calls(name, details, depth) => {
            if let Some(pou) = details.pou {
                let incoming = details
                    .incoming
                    .into_iter()
                    .take(50)
                    .map(|r| json!({"caller":r.from_id,"file":r.file_path,"line":r.line}))
                    .collect::<Vec<_>>();
                let outgoing = details
                    .outgoing
                    .into_iter()
                    .take(50)
                    .map(|r| json!({"callee":r.to_id,"file":r.file_path,"line":r.line}))
                    .collect::<Vec<_>>();
                json!({"uri":format!("st://calls/{name}"),"pouName":name,"pouType":pou.pou_type,"file":pou.file_path,"incomingCount":incoming.len(),"outgoingCount":outgoing.len(),"limit":50,"incoming":incoming,"outgoing":outgoing,"callChainDepth":depth})
            } else {
                json!({"error":format!("POU '{name}' not found")})
            }
        }
        ResourceData::Statechart(name, view, rows) => {
            let uri = format!("st://statechart/{name}");
            if let Some(machine) = rows.into_iter().next() {
                let note = "State extraction is not implemented for this candidate";
                match view.as_str() {
                    "full" => {
                        json!({"uri":uri,"view":view,"id":machine.pou_id,"pouName":machine.pou_name,"pouType":machine.pou_type,"filePath":machine.file_path,"startLine":machine.start_line,"endLine":machine.end_line,"analysisLevel":"candidate","states":[],"transitions":[],"metrics":null,"note":note})
                    }
                    "flat" | "tree" | "transitions" | "dot" | "mermaid" => {
                        json!({"error":note,"uri":uri,"view":view,"analysisLevel":"candidate"})
                    }
                    _ => {
                        json!({"error":format!("Unknown statechart view: {view}"),"uri":uri,"view":view})
                    }
                }
            } else {
                json!({"error":format!("POU '{name}' not found or does not contain state machine"),"uri":uri,"view":view})
            }
        }
    })
}
