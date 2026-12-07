use std::{
    collections::BTreeMap,
    future::Future,
    path::{Component, Path, PathBuf},
    sync::{Arc, OnceLock},
};

use futures_util::{FutureExt, future::BoxFuture, future::Shared};
use tokio::{
    sync::{Mutex, Notify, mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

use crate::store::{DbHandle, DbOwner, ResetCounts, StoreError};

const MAX_WORKSPACES: usize = 8;
const QUEUE_CAPACITY: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("Workspace manager is shutting down")]
    Closed,
    #[error("Too many open workspaces (maximum {MAX_WORKSPACES})")]
    Capacity,
    #[error("Workspace startup failed: {0}")]
    Startup(String),
    #[error("Workspace shutdown failed: {0}")]
    Shutdown(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("Workspace task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

type OpenResult = Result<Arc<Workspace>, String>;
type ShutdownResult = Result<(), Arc<str>>;
type ShutdownFuture = Shared<BoxFuture<'static, ShutdownResult>>;

fn owned_shutdown(
    operation: impl Future<Output = Result<(), WorkspaceError>> + Send + 'static,
) -> ShutdownFuture {
    tokio::spawn(operation)
        .map(|result| match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(Arc::from(error.to_string())),
            Err(error) => Err(Arc::from(format!("shutdown task failed: {error}"))),
        })
        .boxed()
        .shared()
}

#[derive(Default)]
struct Startup {
    result: OnceLock<OpenResult>,
    ready: Notify,
}

impl Startup {
    async fn wait(&self) -> OpenResult {
        loop {
            let ready = self.ready.notified();
            tokio::pin!(ready);
            ready.as_mut().enable();
            if let Some(result) = self.result.get() {
                return result.clone();
            }
            ready.await;
        }
    }
}

struct WorkspaceEntry {
    startup: Arc<Startup>,
    task: JoinHandle<()>,
}

#[derive(Default)]
struct Registry {
    entries: BTreeMap<PathBuf, WorkspaceEntry>,
}

#[derive(Default)]
struct ManagerState {
    registry: Mutex<Registry>,
    closing: CancellationToken,
    shutdown: OnceLock<ShutdownFuture>,
}

pub struct WorkspaceManager {
    root: PathBuf,
    state: Arc<ManagerState>,
}

impl WorkspaceManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            state: Arc::new(ManagerState::default()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn resolve_directory(&self, directory: Option<&str>) -> Result<PathBuf, WorkspaceError> {
        let requested = match directory.filter(|value| !value.is_empty()) {
            Some(value) => self.root.join(value),
            None => self.root.clone(),
        };
        let absolute = std::path::absolute(requested)?;
        let mut logical = PathBuf::new();
        for component in absolute.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    logical.pop();
                }
                other => logical.push(other.as_os_str()),
            }
        }
        Ok(logical)
    }

    pub async fn get(&self, directory: Option<&str>) -> Result<Arc<Workspace>, WorkspaceError> {
        self.check_open()?;
        let requested = self.resolve_directory(directory)?;
        tokio::fs::create_dir_all(&requested).await?;
        let physical = tokio::fs::canonicalize(requested).await?;
        self.check_open()?;
        let (startup, finished) = {
            let mut registry = self.state.registry.lock().await;
            self.check_open()?;
            let failures = registry
                .entries
                .iter()
                .filter(|(_, entry)| matches!(entry.startup.result.get(), Some(Err(_))))
                .map(|(root, _)| root.clone())
                .collect::<Vec<_>>();
            let finished = failures
                .into_iter()
                .filter_map(|root| registry.entries.remove(&root).map(|entry| entry.task))
                .collect::<Vec<_>>();
            let startup = if let Some(entry) = registry.entries.get(&physical) {
                entry.startup.clone()
            } else {
                if registry.entries.len() >= MAX_WORKSPACES {
                    return Err(WorkspaceError::Capacity);
                }
                let startup = Arc::new(Startup::default());
                let pending = startup.clone();
                let root = physical.clone();
                let task = tokio::spawn(async move {
                    let result = std::panic::AssertUnwindSafe(Workspace::open(root))
                        .catch_unwind()
                        .await
                        .map_err(|_| "workspace startup task panicked".to_owned())
                        .and_then(|result| result.map(Arc::new).map_err(|error| error.to_string()));
                    let _ = pending.result.set(result);
                    pending.ready.notify_waiters();
                });
                registry.entries.insert(
                    physical.clone(),
                    WorkspaceEntry {
                        startup: startup.clone(),
                        task,
                    },
                );
                startup
            };
            (startup, finished)
        };
        for task in finished {
            task.await?;
        }
        let result = startup.wait().await;
        self.check_open()?;
        match result {
            Ok(workspace) => Ok(workspace),
            Err(error) => {
                let failed = {
                    let mut registry = self.state.registry.lock().await;
                    if registry
                        .entries
                        .get(&physical)
                        .is_some_and(|entry| Arc::ptr_eq(&entry.startup, &startup))
                    {
                        registry.entries.remove(&physical)
                    } else {
                        None
                    }
                };
                if let Some(failed) = failed {
                    failed.task.await?;
                }
                Err(WorkspaceError::Startup(error))
            }
        }
    }

    fn check_open(&self) -> Result<(), WorkspaceError> {
        if self.state.closing.is_cancelled() {
            Err(WorkspaceError::Closed)
        } else {
            Ok(())
        }
    }

    pub async fn shutdown(&self) -> Result<(), WorkspaceError> {
        self.state.closing.cancel();
        let completion = self
            .state
            .shutdown
            .get_or_init(|| {
                let state = self.state.clone();
                owned_shutdown(async move { state.close_all().await })
            })
            .clone();
        completion
            .await
            .map_err(|error| WorkspaceError::Shutdown(error.to_string()))
    }
}

impl Drop for WorkspaceManager {
    fn drop(&mut self) {
        self.state.closing.cancel();
    }
}

impl ManagerState {
    async fn close_all(&self) -> Result<(), WorkspaceError> {
        let entries = {
            let mut registry = self.registry.lock().await;
            std::mem::take(&mut registry.entries)
        };
        for entry in entries.values() {
            if let Some(Ok(workspace)) = entry.startup.result.get() {
                drop(workspace.start_shutdown());
            }
        }
        let mut failure = None;
        for entry in entries.into_values() {
            if let Err(error) = entry.task.await {
                failure.get_or_insert(WorkspaceError::Task(error));
            }
            if let Some(Ok(workspace)) = entry.startup.result.get()
                && let Err(error) = workspace.shutdown().await
            {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

enum Mutation {
    Reset {
        token: CancellationToken,
        reply: oneshot::Sender<Result<ResetCounts, StoreError>>,
    },
}

type WorkspaceOwner = Arc<Mutex<Option<(DbOwner, JoinHandle<()>)>>>;

pub struct Workspace {
    root: PathBuf,
    db: DbHandle,
    closing: CancellationToken,
    mutations: mpsc::Sender<Mutation>,
    owner: WorkspaceOwner,
    shutdown: OnceLock<ShutdownFuture>,
}

impl Workspace {
    async fn open(root: PathBuf) -> Result<Self, WorkspaceError> {
        let owner = DbOwner::open(root.join(".code-graph-rag/st-graph.db"), QUEUE_CAPACITY).await?;
        let db = owner.handle();
        let closing = CancellationToken::new();
        let (mutations, mut receiver) = mpsc::channel::<Mutation>(QUEUE_CAPACITY);
        let work_db = db.clone();
        let work_closing = closing.clone();
        let task = tokio::spawn(async move {
            loop {
                let command = tokio::select! {
                    biased;
                    () = work_closing.cancelled() => { receiver.close(); None }
                    command = receiver.recv() => command,
                };
                let Some(command) = command else {
                    break;
                };
                match command {
                    Mutation::Reset { token, reply } => {
                        let _ = reply.send(work_db.reset(token).await);
                    }
                }
            }
            while let Some(Mutation::Reset { reply, .. }) = receiver.recv().await {
                let _ = reply.send(Err(StoreError::Closed));
            }
        });
        Ok(Self {
            root,
            db,
            closing,
            mutations,
            owner: Arc::new(Mutex::new(Some((owner, task)))),
            shutdown: OnceLock::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn db(&self) -> &DbHandle {
        &self.db
    }

    pub async fn reset(&self, token: CancellationToken) -> Result<ResetCounts, WorkspaceError> {
        let (reply, result) = oneshot::channel();
        tokio::select! {
            biased;
            () = self.closing.cancelled() => return Err(WorkspaceError::Closed),
            () = token.cancelled() => return Err(StoreError::Cancelled.into()),
            permit = self.mutations.reserve() => {
                permit.map_err(|_| WorkspaceError::Closed)?.send(Mutation::Reset { token, reply });
            }
        }
        result
            .await
            .map_err(|_| WorkspaceError::Closed)?
            .map_err(Into::into)
    }

    fn start_shutdown(&self) -> ShutdownFuture {
        self.closing.cancel();
        self.shutdown
            .get_or_init(|| {
                let owner = self.owner.clone();
                owned_shutdown(async move {
                    let owned = owner.lock().await.take();
                    if let Some((owner, task)) = owned {
                        let db_result = owner.shutdown().await;
                        let task_result = task.await;
                        db_result?;
                        task_result?;
                    }
                    Ok(())
                })
            })
            .clone()
    }

    async fn shutdown(&self) -> Result<(), WorkspaceError> {
        self.start_shutdown()
            .await
            .map_err(|error| WorkspaceError::Shutdown(error.to_string()))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.closing.cancel();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rusqlite::Connection;

    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_waits_for_startup_and_survives_cancelled_waiter() {
        let directory = tempfile::tempdir().unwrap();
        let storage = directory.path().join(".code-graph-rag");
        std::fs::create_dir_all(&storage).unwrap();
        let path = storage.join("st-graph.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE st_files (
                     path TEXT PRIMARY KEY, hash TEXT NOT NULL, last_indexed INTEGER NOT NULL,
                     pou_count INTEGER NOT NULL DEFAULT 0, var_count INTEGER NOT NULL DEFAULT 0);
                 BEGIN IMMEDIATE;",
            )
            .unwrap();
        let manager = Arc::new(WorkspaceManager::new(directory.path().to_path_buf()));
        let getter = manager.clone();
        let opening = tokio::spawn(async move { getter.get(None).await });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if !manager.state.registry.lock().await.entries.is_empty() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let first = manager.clone();
        let waiting = tokio::spawn(async move { first.shutdown().await });
        manager.state.closing.cancelled().await;
        let second = manager.clone();
        let mut surviving = tokio::spawn(async move { second.shutdown().await });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut surviving)
                .await
                .is_err()
        );
        waiting.abort();
        assert!(waiting.await.unwrap_err().is_cancelled());
        connection.execute_batch("COMMIT").unwrap();
        connection.close().unwrap();
        tokio::time::timeout(Duration::from_secs(3), surviving)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(matches!(
            opening.await.unwrap(),
            Err(WorkspaceError::Closed)
        ));
        manager.shutdown().await.unwrap();
        let moved = storage.join("closed.db");
        std::fs::rename(path, &moved).unwrap();
        std::fs::remove_file(moved).unwrap();
    }

    #[tokio::test]
    async fn shutdown_failure_is_shared_and_database_is_still_closed() {
        let directory = tempfile::tempdir().unwrap();
        let manager = WorkspaceManager::new(directory.path().to_path_buf());
        let workspace = manager.get(None).await.unwrap();
        {
            let owned = workspace.owner.lock().await;
            owned.as_ref().unwrap().1.abort();
        }
        let (first, second) = tokio::join!(workspace.shutdown(), workspace.shutdown());
        let first = first.unwrap_err().to_string();
        let second = second.unwrap_err().to_string();
        assert_eq!(first, second);
        assert!(first.contains("cancelled"));
        assert_eq!(workspace.shutdown().await.unwrap_err().to_string(), first);
        assert!(matches!(
            workspace.db().files(CancellationToken::new()).await,
            Err(StoreError::Closed)
        ));
        assert!(manager.shutdown().await.is_err());
    }
}
