use std::{path::PathBuf, sync::Arc};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    store::{CallDirection, CallHierarchy, FileRow, References, StoreError},
    workspace::{WorkspaceError, WorkspaceManager},
};

#[derive(Clone, Debug)]
pub struct EntityRequest {
    pub entity_name: String,
    pub directory: Option<String>,
}

pub struct WorkspaceResult<T> {
    pub workspace: PathBuf,
    pub value: T,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetResult {
    success: bool,
    deleted_entities: u64,
    deleted_relationships: u64,
    message: String,
}

#[derive(Clone)]
pub struct Application {
    workspaces: Arc<WorkspaceManager>,
}

impl Application {
    pub fn new(root: PathBuf) -> Self {
        Self {
            workspaces: Arc::new(WorkspaceManager::new(root)),
        }
    }

    pub async fn references(
        &self,
        request: EntityRequest,
        token: CancellationToken,
    ) -> Result<WorkspaceResult<References>, WorkspaceError> {
        ensure_active(&token)?;
        let logical_root = self
            .workspaces
            .resolve_directory(request.directory.as_deref())?;
        let workspace = self.workspaces.get(request.directory.as_deref()).await?;
        let value = workspace
            .db()
            .references(request.entity_name, token)
            .await?;
        Ok(WorkspaceResult {
            workspace: logical_root,
            value,
        })
    }

    pub async fn calls(
        &self,
        request: EntityRequest,
        direction: CallDirection,
        token: CancellationToken,
    ) -> Result<WorkspaceResult<CallHierarchy>, WorkspaceError> {
        ensure_active(&token)?;
        let logical_root = self
            .workspaces
            .resolve_directory(request.directory.as_deref())?;
        let workspace = self.workspaces.get(request.directory.as_deref()).await?;
        let value = workspace
            .db()
            .call_hierarchy(request.entity_name, direction, token)
            .await?;
        Ok(WorkspaceResult {
            workspace: logical_root,
            value,
        })
    }

    pub async fn reset(
        &self,
        force: bool,
        token: CancellationToken,
    ) -> Result<ResetResult, WorkspaceError> {
        ensure_active(&token)?;
        let workspace = self.workspaces.get(None).await?;
        if !force {
            return Ok(ResetResult {
                success: false,
                deleted_entities: 0,
                deleted_relationships: 0,
                message: "WARNING: This will delete all graph data. Set force=true to confirm."
                    .to_owned(),
            });
        }
        let counts = workspace.reset(token).await?;
        Ok(ResetResult {
            success: true,
            deleted_entities: counts.deleted_entities,
            deleted_relationships: counts.deleted_relationships,
            message: format!(
                "Graph reset complete. Deleted {} entities and {} relationships.",
                counts.deleted_entities, counts.deleted_relationships
            ),
        })
    }

    pub async fn files(&self, token: CancellationToken) -> Result<Vec<FileRow>, WorkspaceError> {
        ensure_active(&token)?;
        let workspace = self.workspaces.get(None).await?;
        Ok(workspace.db().files(token).await?)
    }

    pub async fn shutdown(&self) -> Result<(), WorkspaceError> {
        self.workspaces.shutdown().await
    }
}

fn ensure_active(token: &CancellationToken) -> Result<(), WorkspaceError> {
    if token.is_cancelled() {
        Err(StoreError::Cancelled.into())
    } else {
        Ok(())
    }
}
