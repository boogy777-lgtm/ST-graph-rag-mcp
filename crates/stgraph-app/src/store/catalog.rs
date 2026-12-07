use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params, params_from_iter};

use super::read::{
    DIAGNOSTIC_COLUMNS, POU_COLUMNS, REL_COLUMNS, VARIABLE_COLUMNS, collect, count, diagnostic_row,
    pou_row, relationship_row, variable_row,
};
use super::{
    DbState, DiagnosticFilter, DiagnosticRow, EntityCategory, EntityLocation, FileEntity,
    FsmCandidate, GraphEdge, GraphNode, GraphPage, GraphPageRequest, JobControl, PouDetails,
    StoreError, StoreResult, VariableFlow,
};

fn cursor_offset(cursor: Option<&str>) -> StoreResult<u64> {
    match cursor {
        None | Some("") => Ok(0),
        Some(cursor) => {
            let digits = cursor.strip_prefix("g1:").unwrap_or(cursor);
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(StoreError::InvalidInput(
                    "Expected cursor g1:<offset> or an ASCII decimal offset".to_owned(),
                ));
            }
            digits
                .parse::<u64>()
                .ok()
                .filter(|value| *value <= 9_007_199_254_740_991)
                .ok_or_else(|| {
                    StoreError::InvalidInput(
                        "Cursor offset must be between 0 and 9007199254740991".to_owned(),
                    )
                })
        }
    }
}

pub(super) fn graph_page(
    state: &mut DbState,
    request: GraphPageRequest,
    control: &JobControl,
) -> StoreResult<GraphPage> {
    if request.limit == 0 || request.limit > 9_007_199_254_740_991 {
        return Err(StoreError::InvalidInput(
            "Expected an integer between 1 and 9007199254740991".to_owned(),
        ));
    }
    let offset = cursor_offset(request.cursor.as_deref())?;
    let pous = request.include_types.contains(&EntityCategory::Pou);
    let types = request.include_types.contains(&EntityCategory::Type);
    let transaction = state.connection.transaction()?;
    let total = transaction.query_row(
        "SELECT (SELECT COUNT(*) FROM st_pous WHERE ?1) + (SELECT COUNT(*) FROM st_types WHERE ?2)",
        params![pous, types],
        |row| count(row, 0),
    )?;
    let nodes = collect(&transaction,
        "SELECT id,name,type,file,category FROM (
            SELECT id,name,pou_type AS type,file_path AS file,'POU' AS category FROM st_pous WHERE ?1
            UNION ALL SELECT id,name,type_kind,file_path,'TYPE' FROM st_types WHERE ?2)
         ORDER BY name COLLATE BINARY,category COLLATE BINARY,id COLLATE BINARY LIMIT ?3 OFFSET ?4",
        params![pous,types,request.limit as i64,offset as i64], control, |row| {
            Ok(GraphNode { id:row.get(0)?,name:row.get(1)?,node_type:row.get(2)?,file:row.get(3)?,
                category: if row.get::<_,String>(4)? == "POU" { EntityCategory::Pou } else { EntityCategory::Type } })
        })?;
    let ids: Vec<_> = nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut edges = Vec::new();
    for chunk in ids.chunks(500) {
        control.check()?;
        let placeholders = vec!["?"; chunk.len()].join(",");
        edges.extend(collect(&transaction, &format!("SELECT from_id,to_id,type FROM st_relationships WHERE from_id IN ({placeholders}) ORDER BY from_id,type"),
            params_from_iter(chunk), control, |row| Ok(GraphEdge { source:row.get(0)?,target:row.get(1)?,relationship_type:row.get(2)? }))?);
    }
    edges.sort_by(|left, right| {
        (&left.source, &left.relationship_type).cmp(&(&right.source, &right.relationship_type))
    });
    let next = offset + nodes.len() as u64;
    let next_cursor = if next < total {
        if next > 9_007_199_254_740_991 {
            return Err(StoreError::InvalidInput(
                "Graph cursor exceeds safe integer range".to_owned(),
            ));
        }
        Some(format!("g1:{next}"))
    } else {
        None
    };
    control.check()?;
    transaction.commit()?;
    Ok(GraphPage {
        nodes,
        edges,
        total,
        next_cursor,
    })
}

pub(super) fn entity_location(
    state: &mut DbState,
    name: String,
    category: Option<String>,
    control: &JobControl,
) -> StoreResult<Option<EntityLocation>> {
    let transaction = state.connection.transaction()?;
    let mut result = None;
    for (eligible, sql) in [
        (
            category.as_deref().is_none_or(|value| value == "POU"),
            "SELECT id,name,pou_type,file_path,start_line,end_line FROM st_pous WHERE name=?1 LIMIT 1",
        ),
        (
            category.as_deref().is_none_or(|value| value == "TYPE"),
            "SELECT id,name,type_kind,file_path,start_line,end_line FROM st_types WHERE name=?1 LIMIT 1",
        ),
    ] {
        if !eligible {
            continue;
        }
        result = transaction
            .prepare_cached(sql)?
            .query_row([&name], |row| {
                Ok(EntityLocation {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: row.get(2)?,
                    file_path: row.get(3)?,
                    start_line: row.get(4)?,
                    end_line: row.get(5)?,
                })
            })
            .optional()?;
        if result.is_some() {
            break;
        }
    }
    control.check()?;
    transaction.commit()?;
    Ok(result)
}

pub(super) fn file_entities(
    state: &mut DbState,
    path: String,
    categories: Vec<EntityCategory>,
    control: &JobControl,
) -> StoreResult<Vec<FileEntity>> {
    let transaction = state.connection.transaction()?;
    let mut result = Vec::new();
    for (category, sql) in [
        (
            EntityCategory::Pou,
            "SELECT id,name,pou_type,start_line FROM st_pous WHERE file_path=?1 ORDER BY start_line",
        ),
        (
            EntityCategory::Type,
            "SELECT id,name,type_kind,start_line FROM st_types WHERE file_path=?1 ORDER BY start_line",
        ),
        (
            EntityCategory::VariableList,
            "SELECT id,name,direction,start_line FROM st_variable_lists WHERE file_path=?1 ORDER BY start_line",
        ),
    ] {
        if categories.contains(&category) {
            result.extend(collect(&transaction, sql, [&path], control, |row| {
                Ok(FileEntity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: row.get(2)?,
                    line: row.get(3)?,
                })
            })?);
        }
    }
    result.sort_by_key(|row| row.line.unwrap_or(0));
    control.check()?;
    transaction.commit()?;
    Ok(result)
}

pub(super) fn diagnostics(
    state: &mut DbState,
    filter: DiagnosticFilter,
    control: &JobControl,
) -> StoreResult<Vec<DiagnosticRow>> {
    collect(
        &state.connection,
        &format!(
            "SELECT {DIAGNOSTIC_COLUMNS} FROM st_diagnostics WHERE (?1 IS NULL OR file_path=?1) AND (?2 IS NULL OR severity=?2) ORDER BY file_path,line,column"
        ),
        params![filter.file_path, filter.severity],
        control,
        diagnostic_row,
    )
}

pub(super) fn fsm_candidates(
    state: &mut DbState,
    name: Option<String>,
    control: &JobControl,
) -> StoreResult<Vec<FsmCandidate>> {
    collect(
        &state.connection,
        "SELECT name,id,file_path,pou_type,start_line,end_line FROM st_pous WHERE pou_type IN ('FUNCTION_BLOCK','PROGRAM') AND (?1 IS NULL OR ?1='' OR name=?1) ORDER BY file_path,start_line",
        [name],
        control,
        |row| {
            Ok(FsmCandidate {
                pou_name: row.get(0)?,
                pou_id: row.get(1)?,
                file_path: row.get(2)?,
                pou_type: row.get(3)?,
                start_line: row.get(4)?,
                end_line: row.get(5)?,
            })
        },
    )
}

pub(super) fn pou_details(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<PouDetails> {
    let transaction = state.connection.transaction()?;
    let pou = transaction
        .prepare_cached(&format!(
            "SELECT {POU_COLUMNS} FROM st_pous WHERE name=?1 LIMIT 1"
        ))?
        .query_row([name], pou_row)
        .optional()?;
    let mut variables = Vec::new();
    let mut incoming = Vec::new();
    let mut outgoing = Vec::new();
    if let Some(pou) = &pou {
        variables = collect(
            &transaction,
            &format!(
                "SELECT {VARIABLE_COLUMNS} FROM st_variables WHERE pou_id=?1 ORDER BY direction,name"
            ),
            [&pou.id],
            control,
            variable_row,
        )?;
        incoming = collect(
            &transaction,
            &format!("SELECT {REL_COLUMNS} FROM st_relationships WHERE to_id=?1 AND type='CALLS'"),
            [&pou.id],
            control,
            relationship_row,
        )?;
        outgoing = collect(
            &transaction,
            &format!(
                "SELECT {REL_COLUMNS} FROM st_relationships WHERE from_id=?1 AND type='CALLS'"
            ),
            [&pou.id],
            control,
            relationship_row,
        )?;
    }
    control.check()?;
    transaction.commit()?;
    Ok(PouDetails {
        pou,
        variables,
        incoming,
        outgoing,
    })
}

pub(super) fn variable_flow(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<VariableFlow> {
    let details = pou_details(state, name, control)?;
    Ok(VariableFlow {
        pou: details.pou,
        variables: details.variables,
    })
}
