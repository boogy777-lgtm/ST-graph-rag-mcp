use tokio_util::sync::CancellationToken;

use super::Application;
use crate::{store, workspace::WorkspaceError};

pub enum DashboardQuery {
    Hotspots,
    Health,
    Graph,
}

pub enum DashboardData {
    Hotspots(Vec<store::DashboardHotspot>),
    Health(store::DashboardHealth),
    Graph(Box<store::GraphSnapshot>),
}

impl Application {
    pub async fn dashboard(
        &self,
        directory: Option<&str>,
        query: DashboardQuery,
        token: CancellationToken,
    ) -> Result<DashboardData, WorkspaceError> {
        let (_, workspace) = self.capture(directory, &token).await?;
        let db = workspace.db();
        Ok(match query {
            DashboardQuery::Hotspots => {
                DashboardData::Hotspots(db.dashboard_hotspots(token).await?)
            }
            DashboardQuery::Health => DashboardData::Health(db.dashboard_health(token).await?),
            DashboardQuery::Graph => DashboardData::Graph(Box::new(db.snapshot(token).await?)),
        })
    }
}
