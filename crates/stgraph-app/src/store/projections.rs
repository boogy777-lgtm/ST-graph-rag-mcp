use serde::Serialize;

use super::{
    DbState, JobControl, PouDetails, ResolvedEntity, StoreResult, analysis, catalog,
    read::{collect, count},
    search,
};

#[derive(Clone, Debug, PartialEq)]
pub struct EntityOverview {
    pub entity: Option<ResolvedEntity>,
    pub details: PouDetails,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallsOverview {
    pub details: PouDetails,
    pub chain_length: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DashboardHotspot {
    pub name: String,
    pub dependents_count: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardHealth {
    pub score: u64,
    pub fb_count: u64,
    pub prg_count: u64,
    pub total_nodes: u64,
    pub isolated_nodes: u64,
}

pub(super) fn entity_overview(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<EntityOverview> {
    let transaction = state.connection.transaction()?;
    let entity = search::resolve_entity(&transaction, name.clone(), control)?;
    let details = catalog::pou_details_from(&transaction, &name, control)?;
    control.check()?;
    transaction.commit()?;
    Ok(EntityOverview { entity, details })
}

pub(super) fn calls_overview(
    state: &mut DbState,
    name: String,
    control: &JobControl,
) -> StoreResult<CallsOverview> {
    let transaction = state.connection.transaction()?;
    let details = catalog::pou_details_from(&transaction, &name, control)?;
    let chain_length = analysis::call_chain_from(&transaction, &name, 5, 1, control)?.total;
    control.check()?;
    transaction.commit()?;
    Ok(CallsOverview {
        details,
        chain_length,
    })
}

pub(super) fn dashboard_hotspots(
    state: &mut DbState,
    control: &JobControl,
) -> StoreResult<Vec<DashboardHotspot>> {
    collect(
        &state.connection,
        "SELECT to_id,COUNT(from_id) AS dependents_count FROM st_relationships
         GROUP BY to_id ORDER BY dependents_count DESC,to_id COLLATE BINARY LIMIT 10",
        [],
        control,
        |row| {
            Ok(DashboardHotspot {
                name: row.get(0)?,
                dependents_count: count(row, 1)?,
            })
        },
    )
}

pub(super) fn dashboard_health(state: &mut DbState) -> StoreResult<DashboardHealth> {
    let mut health = state.connection.query_row(
        "SELECT COALESCE(SUM(p.pou_type='FUNCTION_BLOCK'),0),
                COALESCE(SUM(p.pou_type='PROGRAM'),0),COUNT(*),
                COALESCE(SUM(NOT EXISTS (
                    SELECT 1 FROM st_relationships r WHERE r.from_id=p.id OR r.to_id=p.id)),0)
         FROM st_pous p",
        [],
        |row| {
            Ok(DashboardHealth {
                score: 100,
                fb_count: count(row, 0)?,
                prg_count: count(row, 1)?,
                total_nodes: count(row, 2)?,
                isolated_nodes: count(row, 3)?,
            })
        },
    )?;
    if health.total_nodes != 0 {
        health.score = (((health.total_nodes - health.isolated_nodes) as f64
            / health.total_nodes as f64)
            * 100.0)
            .round() as u64;
    }
    Ok(health)
}
