use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::Deserialize;

use super::read::{LIST_COLUMNS, collect, count, list_row};
use super::{
    CallChain, CallChainRow, CloneEntity, CloneGroup, CloneScope, CodeMetrics, ConnectedEntity,
    DataFlow, DataFlowRow, DbState, DependentRow, FbInstance, FileCounts, GraphHealth,
    GraphHealthExtended, GraphStats, HealthReport, HealthStats, HotspotMetric, HotspotRow,
    ImpactAnalysis, InheritanceDirection, InheritanceRow, InterfaceImplementer, JobControl,
    LimitedRows, OrphanEntity, PouMetricsRow, StaleFile, StoreError, StoreResult,
    TransitiveDependentRow, TypeCount, TypeCounts, VariableListRow,
};

fn validate_limit(limit: u64) -> StoreResult<()> {
    if limit <= 9_007_199_254_740_991 {
        Ok(())
    } else {
        Err(StoreError::InvalidInput(
            "Expected an integer between 0 and 9007199254740991".to_owned(),
        ))
    }
}

fn limited<T>(mut rows: Vec<T>, limit: u64) -> LimitedRows<T> {
    let total = rows.len();
    if limit != 0 && limit < rows.len() as u64 {
        rows.truncate(limit as usize);
    }
    LimitedRows { rows, total }
}

fn pou_id(connection: &Connection, name: &str) -> StoreResult<Option<String>> {
    Ok(connection
        .prepare_cached("SELECT id FROM st_pous WHERE name=?1 LIMIT 1")?
        .query_row([name], |row| row.get(0))
        .optional()?)
}

fn entity_id(connection: &Connection, name: &str) -> StoreResult<Option<String>> {
    match pou_id(connection, name)? {
        Some(id) => Ok(Some(id)),
        None => Ok(connection
            .prepare_cached("SELECT id FROM st_types WHERE name=?1 LIMIT 1")?
            .query_row([name], |row| row.get(0))
            .optional()?),
    }
}

pub(super) fn fb_instances(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<Vec<FbInstance>> {
    collect(
        &state.connection,
        "SELECT p.name,p.pou_type,p.file_path,v.name,v.direction,v.start_line FROM st_variables v INNER JOIN st_pous p ON v.pou_id=p.id WHERE v.var_type=?1 ORDER BY p.name,v.name",
        [name],
        control,
        |row| {
            Ok(FbInstance {
                pou_name: row.get(0)?,
                pou_type: row.get(1)?,
                file: row.get(2)?,
                var_name: row.get(3)?,
                direction: row.get(4)?,
                line: row.get(5)?,
            })
        },
    )
}

pub(super) const CALL_CHAIN_SQL: &str = "WITH RECURSIVE callers(id,depth) AS (
    SELECT ?1,1 UNION SELECT r.to_id,c.depth+1 FROM callers c
    CROSS JOIN st_relationships r INDEXED BY idx_st_rel_from ON r.from_id=c.id
    WHERE r.type='CALLS' AND c.depth<?2)
 SELECT from_id,to_id,file_path,line,depth,COUNT(*) OVER() FROM (
    SELECT DISTINCT r.from_id,r.to_id,r.file_path,r.line,c.depth FROM callers c
    CROSS JOIN st_relationships r INDEXED BY idx_st_rel_from ON r.from_id=c.id WHERE r.type='CALLS')
 ORDER BY depth,from_id,to_id,file_path,line LIMIT ?3";

pub(super) fn call_chain(
    state: &mut DbState,
    name: String,
    max_depth: u64,
    limit: u64,
    control: &JobControl,
) -> StoreResult<CallChain> {
    let transaction = state.connection.transaction()?;
    let result = call_chain_from(&transaction, &name, max_depth, limit, control)?;
    control.check()?;
    transaction.commit()?;
    Ok(result)
}

pub(super) fn call_chain_from(
    connection: &Connection,
    name: &str,
    max_depth: u64,
    limit: u64,
    control: &JobControl,
) -> StoreResult<CallChain> {
    validate_limit(limit)?;
    if !(1..=100).contains(&max_depth) {
        return Err(StoreError::InvalidInput(
            "maxDepth must be between 1 and 100".to_owned(),
        ));
    }
    let pou_id = pou_id(connection, name)?;
    let mut total = 0;
    let rows = if let Some(id) = &pou_id {
        collect(
            connection,
            CALL_CHAIN_SQL,
            params![
                id,
                max_depth as i64,
                if limit == 0 { -1 } else { limit as i64 }
            ],
            control,
            |row| {
                total = count(row, 5)? as usize;
                Ok(CallChainRow {
                    caller: row.get(0)?,
                    callee: row.get(1)?,
                    file: row.get(2)?,
                    line: row.get(3)?,
                    depth: count(row, 4)?,
                })
            },
        )?
    } else {
        Vec::new()
    };
    Ok(CallChain {
        pou_id,
        rows,
        total,
    })
}

pub(super) fn inheritance(
    state: &mut DbState,
    id: String,
    direction: InheritanceDirection,
    max_depth: u64,
    control: &JobControl,
) -> StoreResult<Vec<InheritanceRow>> {
    if !(1..=100).contains(&max_depth) {
        return Err(StoreError::InvalidInput(
            "maxDepth must be between 1 and 100".to_owned(),
        ));
    }
    let (source, target, index) = match direction {
        InheritanceDirection::Ancestors => ("from_id", "to_id", "idx_st_rel_from"),
        InheritanceDirection::Descendants => ("to_id", "from_id", "idx_st_rel_to"),
    };
    collect(
        &state.connection,
        &format!(
            "WITH RECURSIVE relatives(id,depth) AS (
                SELECT p.id,1 FROM st_relationships r INDEXED BY {index} CROSS JOIN st_pous p ON p.id=r.{target}
                WHERE r.{source}=?1 AND r.type='EXTENDS'
                UNION SELECT p.id,a.depth+1 FROM relatives a
                CROSS JOIN st_relationships r INDEXED BY {index} ON r.{source}=a.id
                CROSS JOIN st_pous p ON p.id=r.{target}
                WHERE r.type='EXTENDS' AND a.depth<?2)
             SELECT p.id,p.name,p.file_path,a.depth FROM relatives a
             CROSS JOIN st_pous p ON p.id=a.id ORDER BY a.depth,p.id"
        ),
        params![id, max_depth as i64],
        control,
        |row| {
            Ok(InheritanceRow {
                id: row.get(0)?,
                name: row.get(1)?,
                file_path: row.get(2)?,
                depth: count(row, 3)?,
            })
        },
    )
}

pub(super) fn interface_implementers(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<Vec<InterfaceImplementer>> {
    collect(
        &state.connection,
        "SELECT p.id,p.name,p.file_path,p.pou_type FROM st_pous p
         INNER JOIN st_relationships r ON r.from_id=p.id
         WHERE r.type='IMPLEMENTS' AND r.to_id=(SELECT id FROM st_types WHERE name=?1 LIMIT 1)
         ORDER BY p.name",
        [name],
        control,
        |row| {
            Ok(InterfaceImplementer {
                id: row.get(0)?,
                name: row.get(1)?,
                file_path: row.get(2)?,
                pou_type: row.get(3)?,
            })
        },
    )
}

pub(super) fn global_variables(
    state: &mut DbState,
    name: Option<String>,
    limit: u64,
    control: &JobControl,
) -> StoreResult<LimitedRows<VariableListRow>> {
    validate_limit(limit)?;
    let pattern = name.filter(|name| !name.is_empty()).map(|name| {
        if name.contains('%') || name.contains('_') {
            name
        } else {
            format!("%{name}%")
        }
    });
    let mut total = 0;
    let rows = collect(
        &state.connection,
        &format!(
            "SELECT {LIST_COLUMNS},COUNT(*) OVER() FROM st_variable_lists WHERE direction='VAR_GLOBAL' AND (?1 IS NULL OR name LIKE ?1) ORDER BY name LIMIT ?2"
        ),
        params![pattern, if limit == 0 { -1 } else { limit as i64 }],
        control,
        |row| {
            total = count(row, 6)? as usize;
            list_row(row)
        },
    )?;
    Ok(LimitedRows { rows, total })
}

fn dependent_row(row: &Row<'_>) -> rusqlite::Result<DependentRow> {
    Ok(DependentRow {
        id: row.get(0)?,
        name: row.get(1)?,
        pou_type: row.get(2)?,
        file_path: row.get(3)?,
        rel_type: row.get(4)?,
    })
}

pub(super) fn impact_analysis(
    state: &mut DbState,
    name: String,
    limit: u64,
    control: &JobControl,
) -> StoreResult<ImpactAnalysis> {
    validate_limit(limit)?;
    let transaction = state.connection.transaction()?;
    let id = entity_id(&transaction, &name)?;
    let mut direct = Vec::new();
    let mut transitive = Vec::new();
    if let Some(id) = id {
        direct = collect(
            &transaction,
            "SELECT p.id,p.name,p.pou_type,p.file_path,r.type FROM st_pous p INNER JOIN st_relationships r ON r.from_id=p.id WHERE r.to_id=?1 ORDER BY r.type,p.name",
            [&id],
            control,
            dependent_row,
        )?;
        let mut visited = HashSet::from([id.clone()]);
        let mut emitted = HashSet::new();
        let mut frontier = vec![id.clone()];
        for depth in 1..=20 {
            if frontier.is_empty() {
                break;
            }
            let mut next = Vec::new();
            for chunk in frontier.chunks(500) {
                control.check()?;
                let placeholders = vec!["?"; chunk.len()].join(",");
                let extra = if depth == 1 {
                    ""
                } else {
                    " AND r.type<>'CONTAINS'"
                };
                let rows = collect(
                    &transaction,
                    &format!(
                        "SELECT DISTINCT p.id,p.name,p.pou_type,p.file_path,r.type FROM st_relationships r INNER JOIN st_pous p ON p.id=r.from_id WHERE r.to_id IN ({placeholders}){extra}"
                    ),
                    params_from_iter(chunk),
                    control,
                    dependent_row,
                )?;
                for (index, row) in rows.into_iter().enumerate() {
                    if index % 128 == 0 {
                        control.check()?;
                    }
                    if row.id == id {
                        continue;
                    }
                    if emitted.insert((row.id.clone(), row.rel_type.clone())) {
                        transitive.push(TransitiveDependentRow {
                            dependent: row.clone(),
                            depth,
                        });
                    }
                    if visited.insert(row.id.clone()) {
                        next.push(row.id);
                    }
                }
            }
            frontier = next;
        }
        transitive.sort_by(|left, right| {
            left.depth
                .cmp(&right.depth)
                .then_with(|| {
                    left.dependent
                        .name
                        .encode_utf16()
                        .cmp(right.dependent.name.encode_utf16())
                })
                .then_with(|| {
                    left.dependent
                        .id
                        .encode_utf16()
                        .cmp(right.dependent.id.encode_utf16())
                })
                .then_with(|| {
                    left.dependent
                        .rel_type
                        .encode_utf16()
                        .cmp(right.dependent.rel_type.encode_utf16())
                })
        });
    }
    control.check()?;
    transaction.commit()?;
    Ok(ImpactAnalysis {
        direct: limited(direct, limit),
        transitive: limited(transitive, limit),
    })
}

const METRICS_SELECT: &str = "SELECT p.id,p.name,p.pou_type,p.file_path,
    COALESCE(p.end_line,p.start_line)-p.start_line+1,
    (SELECT COUNT(*) FROM st_variables v WHERE v.pou_id=p.id AND v.direction='VAR_INPUT'),
    (SELECT COUNT(*) FROM st_variables v WHERE v.pou_id=p.id AND v.direction='VAR_OUTPUT'),
    (SELECT COUNT(*) FROM st_variables v WHERE v.pou_id=p.id AND v.direction NOT IN ('VAR_INPUT','VAR_OUTPUT')),
    (SELECT COUNT(*) FROM st_variables v WHERE v.pou_id=p.id),
    (SELECT COUNT(*) FROM st_relationships r WHERE r.from_id=p.id AND r.type='CALLS')";

fn metrics_row(row: &Row<'_>) -> rusqlite::Result<PouMetricsRow> {
    Ok(PouMetricsRow {
        id: row.get(0)?,
        name: row.get(1)?,
        pou_type: row.get(2)?,
        file_path: row.get(3)?,
        lines: row.get(4)?,
        input_vars: count(row, 5)?,
        output_vars: count(row, 6)?,
        internal_vars: count(row, 7)?,
        total_vars: count(row, 8)?,
        calls: count(row, 9)?,
    })
}

pub(super) fn pou_metrics(
    state: &mut DbState,
    name: Option<String>,
    file_path: Option<String>,
    limit: u64,
    control: &JobControl,
) -> StoreResult<LimitedRows<PouMetricsRow>> {
    validate_limit(limit)?;
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        let rows = collect(
            &state.connection,
            &format!("{METRICS_SELECT} FROM st_pous p WHERE p.name=?1 LIMIT 1"),
            [name],
            control,
            metrics_row,
        )?;
        return Ok(limited(rows, 0));
    }
    let file_pattern = file_path
        .filter(|path| !path.is_empty())
        .map(|path| format!("%{path}%"));
    let mut total = 0;
    let rows = collect(
        &state.connection,
        &format!(
            "{METRICS_SELECT},COUNT(*) OVER() FROM st_pous p WHERE (?1 IS NULL OR p.file_path LIKE ?1) ORDER BY p.file_path,p.start_line LIMIT ?2"
        ),
        params![file_pattern, if limit == 0 { -1 } else { limit as i64 }],
        control,
        |row| {
            total = count(row, 10)? as usize;
            metrics_row(row)
        },
    )?;
    Ok(LimitedRows { rows, total })
}

pub(super) fn hotspots(
    state: &mut DbState,
    metric: HotspotMetric,
    limit: u64,
    control: &JobControl,
) -> StoreResult<Vec<HotspotRow>> {
    validate_limit(limit)?;
    let (score, having) = match metric {
        HotspotMetric::Dependents => ("dependents", "WHERE dependents>0"),
        HotspotMetric::Complexity | HotspotMetric::Variables => ("variables", "WHERE variables>0"),
        HotspotMetric::Combined => ("dependents+variables", ""),
    };
    collect(
        &state.connection,
        &format!(
            "SELECT name,pou_type,file_path,{score},dependents,variables FROM (
            SELECT p.name,p.pou_type,p.file_path,COUNT(DISTINCT r.from_id) AS dependents,
            (SELECT COUNT(*) FROM st_variables v WHERE v.pou_id=p.id) AS variables
            FROM st_pous p LEFT JOIN st_relationships r ON r.to_id=p.id GROUP BY p.id)
            {having} ORDER BY 4 DESC LIMIT ?1"
        ),
        [if limit == 0 { 10 } else { limit as i64 }],
        control,
        |row| {
            Ok(HotspotRow {
                name: row.get(0)?,
                entity_type: row.get(1)?,
                file: row.get(2)?,
                score: count(row, 3)?,
                dependents: count(row, 4)?,
                variables: count(row, 5)?,
            })
        },
    )
}

pub(super) fn data_flow(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<DataFlow> {
    let transaction = state.connection.transaction()?;
    let pou_exists = pou_id(&transaction, &name)?.is_some();
    let rows = collect(
        &transaction,
        "SELECT p_caller.name,v_out.name,p_callee.name,v_in.name FROM st_pous p_caller
         INNER JOIN st_variables v_out ON v_out.pou_id=p_caller.id AND v_out.direction='VAR_OUTPUT'
         INNER JOIN st_relationships r ON r.from_id=p_caller.id AND r.type='CALLS'
         INNER JOIN st_pous p_callee ON r.to_id=p_callee.id
         INNER JOIN st_variables v_in ON v_in.pou_id=p_callee.id AND v_in.direction='VAR_INPUT'
         WHERE p_caller.name=?1 ORDER BY p_callee.name,v_out.name,v_in.name",
        [name],
        control,
        |row| {
            Ok(DataFlowRow {
                from_pou: row.get(0)?,
                from_var: row.get(1)?,
                to_pou: row.get(2)?,
                to_var: row.get(3)?,
            })
        },
    )?;
    control.check()?;
    transaction.commit()?;
    Ok(DataFlow { pou_exists, rows })
}

#[derive(Deserialize)]
struct TypeDefinition {
    fields: Vec<TypeField>,
}

#[derive(Deserialize)]
struct TypeField {
    name: String,
    #[serde(rename = "type")]
    field_type: String,
}

pub(super) fn clones(
    state: &mut DbState,
    min_variables: u64,
    scope: CloneScope,
    control: &JobControl,
) -> StoreResult<Vec<CloneGroup>> {
    validate_limit(min_variables)?;
    let mut groups = Vec::<CloneGroup>::new();
    let mut indices = HashMap::<String, usize>::new();
    let mut add = |signature: String, entity: CloneEntity| {
        let index = *indices.entry(signature.clone()).or_insert_with(|| {
            let index = groups.len();
            groups.push(CloneGroup {
                signature,
                entities: Vec::new(),
            });
            index
        });
        groups[index].entities.push(entity);
    };
    if scope == CloneScope::Type {
        let rows = collect(
            &state.connection,
            "SELECT name,file_path,definition FROM st_types WHERE type_kind='STRUCT' AND definition IS NOT NULL",
            [],
            control,
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?;
        for (name, file, definition) in rows {
            control.check()?;
            if let Ok(definition) = serde_json::from_str::<TypeDefinition>(&definition)
                && definition.fields.len() as u64 >= min_variables
            {
                let mut fields: Vec<_> = definition
                    .fields
                    .into_iter()
                    .map(|field| format!("{}:{}", field.name, field.field_type))
                    .collect();
                fields.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
                add(
                    fields.join(";"),
                    CloneEntity {
                        name,
                        entity_type: "STRUCT".to_owned(),
                        file,
                    },
                );
            }
        }
    } else {
        let filter = if scope == CloneScope::Pou {
            "WHERE p.pou_type IN ('FUNCTION_BLOCK','PROGRAM','FUNCTION')"
        } else {
            ""
        };
        let rows = collect(&state.connection,
            &format!("SELECT p.name,p.pou_type,p.file_path,COALESCE(GROUP_CONCAT(v.name||':'||v.var_type,';'),'') AS signature
                FROM st_pous p LEFT JOIN st_variables v ON v.pou_id=p.id AND v.direction IN ('VAR_INPUT','VAR_OUTPUT','VAR_IN_OUT')
                {filter} GROUP BY p.id HAVING COUNT(v.id)>=?1 ORDER BY signature,p.name"),
            [min_variables as i64], control, |row| Ok((CloneEntity { name:row.get(0)?,entity_type:row.get(1)?,file:row.get(2)? },row.get::<_,String>(3)?)))?;
        for (entity, signature) in rows {
            add(signature, entity);
        }
    }
    groups.retain(|group| group.entities.len() >= 2);
    groups.sort_by_key(|group| std::cmp::Reverse(group.entities.len()));
    Ok(groups)
}

fn round_average(total: u64, items: u64) -> f64 {
    if items == 0 {
        0.0
    } else {
        ((total as f64 / items as f64) * 100.0).round() / 100.0
    }
}

pub(super) fn call_depth(edges: Vec<(String, String)>, control: &JobControl) -> StoreResult<u64> {
    control.check()?;
    #[derive(Default)]
    struct Node {
        incoming: usize,
        outgoing_start: usize,
        outgoing_end: usize,
        depth: u64,
    }

    fn intern(id: String, indices: &mut HashMap<String, usize>, nodes: &mut Vec<Node>) -> usize {
        *indices.entry(id).or_insert_with(|| {
            let index = nodes.len();
            nodes.push(Node::default());
            index
        })
    }

    let mut indices = HashMap::new();
    let mut nodes = Vec::new();
    let mut indexed_edges = Vec::with_capacity(edges.len());
    for (index, (from, to)) in edges.into_iter().enumerate() {
        if index % 128 == 0 {
            control.check()?;
        }
        let from = intern(from, &mut indices, &mut nodes);
        let to = intern(to, &mut indices, &mut nodes);
        nodes[from].outgoing_end += 1;
        nodes[to].incoming += 1;
        indexed_edges.push((from, to));
    }
    drop(indices);
    let mut outgoing = vec![0; indexed_edges.len()];
    let mut queue = Vec::with_capacity(nodes.len());
    let mut offset = 0;
    for (index, node) in nodes.iter_mut().enumerate() {
        if index % 128 == 0 {
            control.check()?;
        }
        let count = node.outgoing_end;
        node.outgoing_start = offset;
        node.outgoing_end = offset;
        offset += count;
        if node.incoming == 0 {
            queue.push(index);
        }
    }
    for (index, (from, to)) in indexed_edges.into_iter().enumerate() {
        if index % 128 == 0 {
            control.check()?;
        }
        outgoing[nodes[from].outgoing_end] = to;
        nodes[from].outgoing_end += 1;
    }
    let mut processed = 0;
    let mut maximum = 0;
    while processed < queue.len() {
        if processed % 128 == 0 {
            control.check()?;
        }
        let node = &nodes[queue[processed]];
        let depth = node.depth;
        let targets = &outgoing[node.outgoing_start..node.outgoing_end];
        processed += 1;
        for (index, &target) in targets.iter().enumerate() {
            if index % 128 == 0 {
                control.check()?;
            }
            let next = &mut nodes[target];
            next.depth = next.depth.max(depth + 1);
            maximum = maximum.max(next.depth);
            if maximum >= 50 {
                return Ok(50);
            }
            next.incoming -= 1;
            if next.incoming == 0 {
                queue.push(target);
            }
        }
    }
    Ok(if processed < nodes.len() { 50 } else { maximum })
}

pub(super) fn health_report(
    state: &mut DbState,
    now_ms: i64,
    control: &JobControl,
) -> StoreResult<HealthReport> {
    let transaction = state.connection.transaction()?;
    let entity_types = collect(
        &transaction,
        "SELECT pou_type,COUNT(*) FROM st_pous GROUP BY pou_type UNION ALL SELECT type_kind,COUNT(*) FROM st_types GROUP BY type_kind ORDER BY 2 DESC",
        [],
        control,
        |row| {
            Ok(TypeCount {
                entity_type: row.get(0)?,
                count: count(row, 1)?,
            })
        },
    )?;
    let relationship_types = collect(
        &transaction,
        "SELECT type,COUNT(*) FROM st_relationships GROUP BY type ORDER BY 2 DESC",
        [],
        control,
        |row| {
            Ok(TypeCount {
                entity_type: row.get(0)?,
                count: count(row, 1)?,
            })
        },
    )?;
    let mut entities_by_type = BTreeMap::new();
    for row in &entity_types {
        *entities_by_type.entry(row.entity_type.clone()).or_insert(0) += row.count;
    }
    let edges_by_type: BTreeMap<_, _> = relationship_types
        .iter()
        .map(|row| (row.entity_type.clone(), row.count))
        .collect();
    let entities_total = entity_types.iter().map(|row| row.count).sum();
    let edges_total = relationship_types.iter().map(|row| row.count).sum();
    let (total_files, last_indexed) = transaction.query_row(
        "SELECT COUNT(*),MAX(last_indexed) FROM st_files",
        [],
        |row| Ok((count(row, 0)?, row.get(1)?)),
    )?;
    let basic = GraphHealth {
        status: if entities_total > 0 { "ready" } else { "empty" }.to_owned(),
        entities: TypeCounts {
            total: entities_total,
            by_type: entities_by_type,
        },
        edges: TypeCounts {
            total: edges_total,
            by_type: edges_by_type,
        },
        files: FileCounts {
            total: total_files,
            last_indexed,
        },
    };
    let total_pous =
        transaction.query_row("SELECT COUNT(*) FROM st_pous", [], |row| count(row, 0))?;
    let total_types =
        transaction.query_row("SELECT COUNT(*) FROM st_types", [], |row| count(row, 0))?;
    let total_variables =
        transaction.query_row("SELECT COUNT(*) FROM st_variables", [], |row| count(row, 0))?;
    let metrics = CodeMetrics {
        total_files,
        total_pous,
        total_types,
        total_variables,
        total_relationships: edges_total,
        avg_variables_per_pou: round_average(total_variables, total_pous),
    };
    let mut orphan_entities = collect(
        &transaction,
        "SELECT v.id,v.name,v.pou_id,'variable' FROM st_variables v LEFT JOIN st_pous p ON v.pou_id=p.id WHERE p.id IS NULL",
        [],
        control,
        |row| {
            Ok(OrphanEntity {
                id: row.get(0)?,
                name: row.get(1)?,
                file_path: row.get(2)?,
                entity_type: row.get(3)?,
            })
        },
    )?;
    orphan_entities.extend(collect(&transaction,
        "SELECT r.id,r.type,r.file_path,'relationship' FROM st_relationships r LEFT JOIN st_pous p ON r.from_id=p.id WHERE p.id IS NULL", [], control,
        |row| Ok(OrphanEntity { id:row.get(0)?,name:row.get(1)?,file_path:row.get(2)?,entity_type:row.get(3)?, }))?);
    let stale_files = collect(
        &transaction,
        "SELECT path,last_indexed FROM st_files WHERE last_indexed<?1 ORDER BY last_indexed",
        [now_ms.saturating_sub(86_400_000)],
        control,
        |row| {
            Ok(StaleFile {
                path: row.get(0)?,
                last_indexed: row.get(1)?,
            })
        },
    )?;
    let call_edges = collect(
        &transaction,
        "SELECT from_id,to_id FROM st_relationships WHERE type='CALLS'",
        [],
        control,
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    let total_calls = call_edges.len() as u64;
    let stats = HealthStats {
        avg_vars_per_pou: round_average(total_variables, total_pous),
        avg_calls_per_pou: round_average(total_calls, total_pous),
        max_call_depth: call_depth(call_edges, control)?,
    };
    let extended = GraphHealthExtended {
        basic: basic.clone(),
        orphan_entities,
        stale_files,
        stats,
    };
    let most_connected = collect(&transaction,
        "SELECT name,connections FROM (
            SELECT p.name,COUNT(DISTINCT r.from_id)+COUNT(DISTINCT r.to_id) AS connections FROM st_pous p LEFT JOIN st_relationships r ON r.from_id=p.id OR r.to_id=p.id GROUP BY p.id
            UNION ALL SELECT t.name,COUNT(DISTINCT r.from_id)+COUNT(DISTINCT r.to_id) FROM st_types t LEFT JOIN st_relationships r ON r.from_id=t.id OR r.to_id=t.id GROUP BY t.id)
         ORDER BY connections DESC LIMIT 10",[],control,|row| Ok(ConnectedEntity { name:row.get(0)?,connections:count(row,1)? }))?;
    let stats = GraphStats {
        entity_types,
        relationship_types,
        most_connected,
    };
    control.check()?;
    transaction.commit()?;
    Ok(HealthReport {
        basic,
        extended,
        metrics,
        stats,
    })
}
