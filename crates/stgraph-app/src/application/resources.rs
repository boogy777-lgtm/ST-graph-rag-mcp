use super::Application;
use crate::{store::*, workspace::WorkspaceError};
use tokio_util::sync::CancellationToken;

pub enum ResourceQuery {
    Files,
    Globals,
    Entity(String),
    Calls(String),
    Statechart(String, String),
}
pub enum ResourceData {
    Files(Vec<FileRow>),
    Globals(Vec<VariableListRow>),
    Entity(String, Option<ResolvedEntity>, PouDetails),
    Calls(String, PouDetails, usize),
    Statechart(String, String, Vec<FsmCandidate>),
}
impl Application {
    pub async fn read_resource(
        &self,
        request: ResourceQuery,
        token: CancellationToken,
    ) -> Result<ResourceData, WorkspaceError> {
        let (_, workspace) = self.capture(None, &token).await?;
        let db = workspace.db();
        Ok(match request {
            ResourceQuery::Files => ResourceData::Files(db.files(token).await?),
            ResourceQuery::Globals => {
                ResourceData::Globals(db.global_variables(None, 50, token).await?.rows)
            }
            ResourceQuery::Entity(name) => {
                let overview = db.entity_overview(name.clone(), token).await?;
                ResourceData::Entity(name, overview.entity, overview.details)
            }
            ResourceQuery::Calls(name) => {
                let overview = db.calls_overview(name.clone(), token).await?;
                ResourceData::Calls(name, overview.details, overview.chain_length)
            }
            ResourceQuery::Statechart(name, view) => {
                let candidates = db.fsm_candidates(Some(name.clone()), token).await?;
                ResourceData::Statechart(name, view, candidates)
            }
        })
    }
}
