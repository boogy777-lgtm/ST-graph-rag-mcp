use serde::Serialize;
use serde_json::{Value, json};

use super::registry::TOOLS;
use crate::{
    application::{requests::*, response::Response},
    buildinfo,
    store::*,
};

fn value(input: impl Serialize) -> Value {
    serde_json::to_value(input).expect("finite typed result")
}
fn optional_limit(mut output: Value, limit: u64) -> Value {
    if limit > 0 {
        output["limit"] = json!(limit);
    }
    output
}
fn metric(row: PouMetricsRow) -> Value {
    json!({"name":row.name,"type":row.pou_type,"file":row.file_path,"lines":row.lines,"inputVars":row.input_vars,"outputVars":row.output_vars,"internalVars":row.internal_vars,"totalVars":row.total_vars,"calls":row.calls})
}
fn dependent(row: DependentRow) -> Value {
    json!({"name":row.name,"type":row.pou_type,"file":row.file_path,"relType":row.rel_type})
}
fn nonempty(input: Option<&str>, fallback: &str) -> String {
    input
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

pub fn render(response: Response) -> (Value, bool) {
    let preserve_ids = matches!(
        &response,
        Response::Graph(_) | Response::FileEntities(_, _) | Response::StateMachine(_, _)
    );
    let output = match response {
        Response::Version => {
            json!({"version":buildinfo::VERSION,"stTools":true,"features":TOOLS.iter().map(|t|t.name()).collect::<Vec<_>>(),"contractVersion":"rust-v1"})
        }
        Response::References(rows) => value(rows),
        Response::Calls(rows) => value(rows),
        Response::Reset(rows) => value(rows),
        Response::Index(stats) => {
            let mut output = json!({"success":stats.errors==0&&!stats.aborted,"message":format!("Indexed {}/{} ST files; {} unchanged; {} failed",stats.indexed_files,stats.total_files,stats.skipped_files,stats.errors)});
            if stats.errors > 0 {
                output["error"] = json!(format!("{} file(s) could not be indexed", stats.errors));
            }
            output["stats"] = json!({"totalFiles":stats.total_files,"indexedFiles":stats.indexed_files,"skippedFiles":stats.skipped_files,"totalEntities":stats.total_entities,"totalEdges":stats.total_edges,"totalTimeMs":stats.total_time,"errors":stats.errors,"failedFiles":stats.failed_files,"removedFiles":stats.removed_files,"aborted":stats.aborted});
            output
        }
        Response::Batch(status) => value(status),
        Response::Sessions(sessions) => json!({"count":sessions.len(),"sessions":sessions}),
        Response::BusinessError(error) => json!({"error":error}),
        Response::Search(args, rows) => match rows {
            SearchResult::Basic(rows) => {
                let rows=rows.into_iter().map(|r|{
                    let mut e=json!({"name":r.name,"type":r.entity_type,"file":r.file,"line":r.line,"parent":r.parent});
                    match r.category {EntityCategory::Pou=>e["signature"]=json!(r.signature),EntityCategory::Type=>e["definition"]=json!(r.definition),EntityCategory::Field=>e["dataType"]=json!(r.data_type),_=>{}}
                    e
                }).collect::<Vec<_>>();
                optional_limit(
                    json!({"method":"basic_search","query":args.query,"type":nonempty(args.entity_type.as_deref(),"all"),"count":rows.len(),"entities":rows}),
                    args.limit,
                )
            }
            SearchResult::Resolve(rows) => {
                let entities=rows.into_iter().map(|r|json!({"name":r.name,"type":r.entity_type,"file":r.file,"line":r.line,"description":r.description})).collect::<Vec<_>>();
                json!({"name":args.query,"entityType":nonempty(args.entity_type.as_deref(),"all"),"entityCount":entities.len(),"entities":entities})
            }
            SearchResult::Advanced { rows, total } => {
                let mut pous = Vec::<Value>::new();
                let mut indices = std::collections::HashMap::<String, usize>::new();
                for row in rows {
                    let next = pous.len();
                    let index=*indices.entry(row.id).or_insert_with(||{pous.push(json!({"name":row.name,"type":row.pou_type,"file":row.file_path,"line":row.start_line,"variableCount":0,"variables":[]}));next});
                    if row.var_name.as_ref().is_some_and(|s| !s.is_empty()) {
                        let variables = pous[index]["variables"]
                            .as_array_mut()
                            .expect("variables array");
                        variables.push(json!({"name":row.var_name,"direction":row.direction,"type":row.var_type,"defaultValue":row.default_value}));
                        let count = variables.len();
                        pous[index]["variableCount"] = json!(count);
                    }
                }
                let mut filters = json!({});
                if let Some(v) = args.var_type {
                    filters["varType"] = json!(v);
                }
                if let Some(v) = args.direction {
                    filters["direction"] = json!(v);
                }
                if let Some(v) = args.pou_type {
                    filters["pouType"] = json!(v);
                }
                filters["query"] = json!(args.query);
                optional_limit(
                    json!({"method":"advanced_search","filters":filters,"resultCount":pous.len(),"totalCount":total,"hasMore":args.limit>0&&total as u64>args.limit,"pous":pous}),
                    args.limit,
                )
            }
        },
        Response::Health(mode, report, last_stats) => {
            let mut output = value(report.basic);
            output["lastStats"] = value(last_stats);
            if matches!(mode, HealthMode::Extended | HealthMode::Full) {
                output["extended"] = json!({"orphanEntities":report.extended.orphan_entities,"staleFiles":report.extended.stale_files,"stats":report.extended.stats});
            }
            if matches!(mode, HealthMode::Metrics | HealthMode::Full) {
                output["metrics"] = value(report.metrics);
            }
            if matches!(mode, HealthMode::Stats | HealthMode::Full) {
                let mut stats = report.stats;
                stats.most_connected.retain(|row| row.connections > 0);
                output["stats"] = value(stats);
            }
            output
        }
        Response::VariableFlow(name, data) => {
            if let Some(pou) = data.pou {
                let mut inputs = Vec::new();
                let mut outputs = Vec::new();
                let mut internals = Vec::new();
                for v in data.variables {
                    let mut row = json!({"name":v.name,"type":v.var_type,"line":v.start_line});
                    match v.direction.as_str() {
                        "VAR_INPUT" => inputs.push(row),
                        "VAR_OUTPUT" => outputs.push(row),
                        "VAR" | "VAR_TEMP" | "VAR_IN_OUT" => {
                            row["direction"] = json!(v.direction);
                            internals.push(row)
                        }
                        _ => {}
                    }
                }
                json!({"pouName":name,"pouType":pou.pou_type,"file":pou.file_path,"inputCount":inputs.len(),"outputCount":outputs.len(),"internalCount":internals.len(),"inputs":inputs,"outputs":outputs,"internals":internals})
            } else {
                json!({"pouName":name,"inputs":[],"outputs":[],"internals":[],"message":format!("POU '{name}' not found in database")})
            }
        }
        Response::FbInstances(name, rows) => {
            json!({"fbName":name,"instanceCount":rows.len(),"instances":rows})
        }
        Response::CallChain(name, depth, limit, data) => {
            if let Some(id) = data.pou_id {
                optional_limit(
                    json!({"pouName":name,"pouId":id,"maxDepth":depth,"chainLength":data.rows.len(),"totalCount":data.total,"hasMore":limit>0&&data.total as u64>limit,"chain":data.rows}),
                    limit,
                )
            } else {
                json!({"pouName":name,"chain":[],"message":format!("POU '{name}' not found in database")})
            }
        }
        Response::Globals(name, limit, data) => {
            let rows=data.rows.into_iter().map(|r|json!({"name":r.name,"type":r.direction,"file":if r.file_path.is_empty(){"unknown".to_owned()}else{r.file_path},"line":r.start_line})).collect::<Vec<_>>();
            optional_limit(
                json!({"filter":name.filter(|s|!s.is_empty()),"count":rows.len(),"totalCount":data.total,"hasMore":limit>0&&data.total as u64>limit,"globals":rows}),
                limit,
            )
        }
        Response::Impact(name, limit, data) => {
            let direct = data
                .direct
                .rows
                .into_iter()
                .map(dependent)
                .collect::<Vec<_>>();
            let transitive = data
                .transitive
                .rows
                .into_iter()
                .map(|row| {
                    let mut result = dependent(row.dependent);
                    result["depth"] = json!(row.depth);
                    result
                })
                .collect::<Vec<_>>();
            optional_limit(
                json!({"entityName":name,"directDependentCount":direct.len(),"transitiveDependentCount":transitive.len(),"totalDirectDependents":data.direct.total,"totalTransitiveDependents":data.transitive.total,"hasMore":limit>0&&(data.direct.total as u64>limit||data.transitive.total as u64>limit),"directDependents":direct,"transitiveDependents":transitive}),
                limit,
            )
        }
        Response::Metrics(args, data) => {
            let rows = data.rows.into_iter().map(metric).collect::<Vec<_>>();
            if let Some(name) = args.pou_name.filter(|s| !s.is_empty()) {
                if rows.is_empty() {
                    json!({"pouName":name,"message":format!("POU '{name}' not found in database")})
                } else {
                    json!({"metrics":rows})
                }
            } else {
                optional_limit(
                    json!({"filter":nonempty(args.file_path.as_deref(),"all"),"count":rows.len(),"totalCount":data.total,"hasMore":args.limit>0&&data.total as u64>args.limit,"metrics":rows}),
                    args.limit,
                )
            }
        }
        Response::Hotspots(metric, rows) => {
            json!({"metric":metric,"hotspotCount":rows.len(),"hotspots":rows})
        }
        Response::StateMachine(name, rows) => {
            let mut output = json!({"pouName":nonempty(name.as_deref(),"all"),"stateMachineCount":rows.len(),"stateMachines":rows});
            if !output["stateMachines"]
                .as_array()
                .expect("candidates")
                .is_empty()
            {
                output["note"] = json!(
                    "CASE...END_CASE parsing requires source file access. Use startLine/endLine to extract and parse manually."
                );
            }
            output
        }
        Response::DataFlow(name, data) => {
            if data.rows.is_empty() {
                json!({"startPou":name,"flow":[],"message":if data.pou_exists{format!("No data flow found from '{name}'. POU may have no VAR_OUTPUT or no CALLS relationships.")}else{format!("POU '{name}' not found in database")}})
            } else {
                json!({"startPou":name,"flowCount":data.rows.len(),"flow":data.rows})
            }
        }
        Response::FileEntities(path, rows) => {
            json!({"file":path,"entityCount":rows.len(),"entities":rows})
        }
        Response::Graph(page) => {
            let nodes = page.nodes.into_iter().map(|node| json!({"id":node.id,"name":node.name,"type":node.node_type,"file":node.file})).collect::<Vec<_>>();
            let mut output = json!({"nodes":nodes,"edges":page.edges,"total":page.total});
            if let Some(cursor) = page.next_cursor {
                output["nextCursor"] = json!(cursor);
            }
            output
        }
        Response::Source(name, data) => {
            if let Some(data) = data {
                json!({"entity":{"name":data.entity.name,"type":data.entity.entity_type,"file":data.entity.file_path,"line":data.entity.start_line},"source":data.source,"startLine":data.start_line,"endLine":data.end_line})
            } else {
                json!({"entityName":name,"message":format!("Entity '{name}' not found in database")})
            }
        }
        Response::Clones(groups) => {
            let total = groups.iter().map(|g| g.entities.len()).sum::<usize>();
            let groups=groups.into_iter().map(|g|json!({"signature":g.signature,"entityCount":g.entities.len(),"entities":g.entities})).collect::<Vec<_>>();
            json!({"cloneGroupCount":groups.len(),"totalCloneEntities":total,"clones":groups})
        }
        Response::Export(stats) => {
            let mut result = json!({"success":true});
            result
                .as_object_mut()
                .unwrap()
                .extend(value(stats).as_object().unwrap().clone());
            result
        }
    };
    (output, preserve_ids)
}
