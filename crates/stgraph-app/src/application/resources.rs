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
                let resolved = db
                    .search(
                        SearchRequest {
                            query: name.clone(),
                            limit: 1,
                            mode: SearchMode::Resolve,
                            ..Default::default()
                        },
                        token.clone(),
                    )
                    .await?;
                let entity = match resolved {
                    SearchResult::Resolve(mut entities) => {
                        if entities.is_empty() {
                            None
                        } else {
                            Some(entities.remove(0))
                        }
                    }
                    _ => None,
                };
                let details = db.pou_details(name.clone(), token).await?;
                ResourceData::Entity(name, entity, details)
            }
            ResourceQuery::Calls(name) => {
                let details = db.pou_details(name.clone(), token.clone()).await?;
                let chain = db.call_chain(name.clone(), 5, 0, token).await?;
                ResourceData::Calls(name, details, chain.total)
            }
            ResourceQuery::Statechart(name, view) => {
                let candidates = db.fsm_candidates(Some(name.clone()), token).await?;
                ResourceData::Statechart(name, view, candidates)
            }
        })
    }
}
