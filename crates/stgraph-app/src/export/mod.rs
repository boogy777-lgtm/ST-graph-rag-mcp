mod filesystem;
mod model;
mod names;
mod render;

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::store::{DbHandle, StoreError};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportMode {
    Full,
    #[default]
    Incremental,
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub vault_path: PathBuf,
    pub mode: ExportMode,
    pub include_mermaid: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStats {
    pub vault_path: String,
    pub mode: ExportMode,
    pub pous_exported: usize,
    pub types_exported: usize,
    pub files_written: usize,
    pub files_skipped: usize,
    pub duration_ms: u64,
    pub index_written: bool,
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("Export cancelled")]
    Cancelled,
    #[error("Vault is busy: {0}")]
    Busy(PathBuf),
    #[error("Export conflict: {reason}; paths: {paths:?}")]
    Conflict { reason: String, paths: Vec<String> },
    #[error("Source no longer matches the indexed revision: {path}")]
    SourceConflict { path: String },
    #[error("Export resource limit: {0}")]
    ResourceLimit(String),
    #[error("Export filesystem operation failed at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Export store read failed: {0}")]
    Store(#[from] StoreError),
    #[error("Export serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("Export rendering failed: {0}")]
    Template(#[from] askama::Error),
    #[error("Export worker failed: {0}")]
    Worker(String),
}

pub async fn export(
    db: &DbHandle,
    workspace: &Path,
    options: ExportOptions,
    cancellation: CancellationToken,
) -> Result<ExportStats, ExportError> {
    let started = Instant::now();
    check_cancelled(&cancellation)?;
    let vault = absolute_path(&options.vault_path)?;
    let workspace = workspace.to_path_buf();
    let open_token = cancellation.clone();
    let mut session = tokio::task::spawn_blocking(move || {
        let mut session = filesystem::VaultSession::open(vault)?;
        session.recover(&open_token)?;
        Ok::<_, ExportError>(session)
    })
    .await
    .map_err(|error| ExportError::Worker(error.to_string()))??;
    check_cancelled(&cancellation)?;
    let snapshot = db.snapshot(cancellation.clone()).await?;
    let mut stats = tokio::task::spawn_blocking(move || {
        let rendering = render::RenderSnapshot::capture(snapshot, &workspace, &cancellation)?;
        let mapping = names::PageMapping::build(&rendering.graph, &session.manifest)?;
        let plans = rendering.prepare(&mapping, &options, &session, &cancellation)?;
        session.publish(plans, &rendering, &mapping, &options, &cancellation)
    })
    .await
    .map_err(|error| ExportError::Worker(error.to_string()))??;
    stats.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(stats)
}

fn absolute_path(path: &Path) -> Result<PathBuf, ExportError> {
    let absolute = std::path::absolute(path).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    Ok(normalized)
}

fn check_cancelled(token: &CancellationToken) -> Result<(), ExportError> {
    if token.is_cancelled() {
        Err(ExportError::Cancelled)
    } else {
        Ok(())
    }
}

fn conflict(reason: impl Into<String>, paths: Vec<String>) -> ExportError {
    ExportError::Conflict {
        reason: reason.into(),
        paths,
    }
}

fn io_error(path: impl Into<PathBuf>, source: std::io::Error) -> ExportError {
    ExportError::Io {
        path: path.into(),
        source,
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests;
