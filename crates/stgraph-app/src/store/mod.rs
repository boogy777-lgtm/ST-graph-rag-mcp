mod analysis;
mod analysis_types;
mod api;
mod catalog;
mod projections;
mod query;
mod query_types;
mod read;
mod rows;
mod schema;
mod search;
mod types;
mod write;

use std::path::PathBuf;
use std::thread::JoinHandle;

use api::ReadCommand;
use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub use analysis_types::*;
pub use projections::{CallsOverview, DashboardHealth, DashboardHotspot, EntityOverview};
pub use query_types::*;
pub use rows::*;
pub use types::{
    CallDirection, CallHierarchy, CallLocation, FileRow, Reference, References, ResetCounts,
    SqliteInfo,
};

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Database job cancelled")]
    Cancelled,
    #[error("Database owner is closed")]
    Closed,
    #[error("Database queue capacity must be positive")]
    InvalidCapacity,
    #[error("Database owner thread panicked")]
    WorkerPanicked,
    #[error("Database owner join failed: {0}")]
    Join(String),
    #[error("SQLite backup could not finish within its busy budget")]
    BackupBusy,
    #[error("SQLite backup returned an unsupported step result")]
    BackupStep,
    #[error("{0}")]
    InvalidInput(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

struct DbState {
    connection: Connection,
    migration_warnings: Vec<String>,
    hook_failure: Option<rusqlite::Error>,
}

struct JobControl {
    request: CancellationToken,
    closing: CancellationToken,
}

impl JobControl {
    fn check(&self) -> StoreResult<()> {
        if self.closing.is_cancelled() {
            Err(StoreError::Closed)
        } else if self.request.is_cancelled() {
            Err(StoreError::Cancelled)
        } else {
            Ok(())
        }
    }
}

struct Job<T> {
    token: CancellationToken,
    reply: oneshot::Sender<StoreResult<T>>,
}

impl<T> Job<T> {
    fn run(
        self,
        state: &mut DbState,
        closing: &CancellationToken,
        operation: impl FnOnce(&mut DbState, &JobControl) -> StoreResult<T>,
    ) {
        let control = JobControl {
            request: self.token,
            closing: closing.clone(),
        };
        let result =
            control.check().and_then(|()| {
                let request = control.request.clone();
                let closing = closing.clone();
                if let Err(error) = state.connection.progress_handler(
                    1000,
                    Some(move || request.is_cancelled() || closing.is_cancelled()),
                ) {
                    control.closing.cancel();
                    return Err(StoreError::Sqlite(error));
                }
                let result = operation(state, &control);
                if let Err(error) = state.connection.progress_handler(0, None::<fn() -> bool>) {
                    state.hook_failure = Some(error);
                    control.closing.cancel();
                }
                match result {
                    Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(code, _)))
                        if code.code == rusqlite::ErrorCode::OperationInterrupted =>
                    {
                        control.check().and(Err(StoreError::Sqlite(
                            rusqlite::Error::SqliteFailure(code, None),
                        )))
                    }
                    other => other,
                }
            });
        let _ = self.reply.send(result);
    }

    fn reject(self) {
        let _ = self.reply.send(Err(StoreError::Closed));
    }
}

enum Command {
    Read(ReadCommand),
    References(String, Job<References>),
    Calls(String, CallDirection, Job<CallHierarchy>),
    Files(Job<Vec<FileRow>>),
    File(String, Job<Option<FileRow>>),
    Snapshot(Job<GraphSnapshot>),
    PublishFile(FilePublication, Job<PublishCounts>),
    RemoveFiles(Vec<String>, Job<RemovalCounts>),
    MarkFileDirty(String, Job<()>),
    ConfigureAnalyzer(String, Job<()>),
    GetMeta(String, Job<Option<String>>),
    SetMeta(String, String, Job<()>),
    Reset(Job<ResetCounts>),
    Info(Job<SqliteInfo>),
    Backup(PathBuf, Job<()>),
    Shutdown,
    #[cfg(test)]
    Test(TestCommand),
}

impl Command {
    fn run(self, state: &mut DbState, closing: &CancellationToken) {
        match self {
            Self::Read(command) => command.run(state, closing),
            Self::References(name, job) => {
                job.run(state, closing, |state, _| query::references(state, name));
            }
            Self::Calls(name, direction, job) => {
                job.run(state, closing, |state, _| {
                    query::call_hierarchy(state, name, direction)
                });
            }
            Self::Files(job) => job.run(state, closing, |state, _| query::files(state)),
            Self::File(path, job) => job.run(state, closing, |state, _| read::file(state, path)),
            Self::Snapshot(job) => job.run(state, closing, read::snapshot),
            Self::PublishFile(publication, job) => job.run(state, closing, |state, control| {
                write::publish_file(state, publication, control)
            }),
            Self::RemoveFiles(paths, job) => job.run(state, closing, |state, control| {
                write::remove_files(state, paths, control)
            }),
            Self::MarkFileDirty(path, job) => job.run(state, closing, |state, control| {
                write::mark_file_dirty(state, path, control)
            }),
            Self::ConfigureAnalyzer(path, job) => job.run(state, closing, |state, control| {
                write::configure_analyzer(state, path, control)
            }),
            Self::GetMeta(key, job) => {
                job.run(state, closing, |state, _| read::get_meta(state, key))
            }
            Self::SetMeta(key, value, job) => job.run(state, closing, |state, control| {
                write::set_meta(state, key, value, control)
            }),
            Self::Reset(job) => job.run(state, closing, query::reset),
            Self::Info(job) => job.run(state, closing, |state, _| query::info(state)),
            Self::Backup(path, job) => {
                job.run(state, closing, |state, control| {
                    query::backup(state, &path, control)
                });
            }
            Self::Shutdown => {}
            #[cfg(test)]
            Self::Test(command) => command.run(state, closing),
        }
    }

    fn reject(self) {
        match self {
            Self::Read(command) => command.reject(),
            Self::References(_, job) => job.reject(),
            Self::Calls(_, _, job) => job.reject(),
            Self::Files(job) => job.reject(),
            Self::File(_, job) => job.reject(),
            Self::Snapshot(job) => job.reject(),
            Self::PublishFile(_, job) => job.reject(),
            Self::RemoveFiles(_, job) => job.reject(),
            Self::MarkFileDirty(_, job) => job.reject(),
            Self::ConfigureAnalyzer(_, job) => job.reject(),
            Self::GetMeta(_, job) => job.reject(),
            Self::SetMeta(_, _, job) => job.reject(),
            Self::Reset(job) => job.reject(),
            Self::Info(job) => job.reject(),
            Self::Backup(_, job) => job.reject(),
            Self::Shutdown => {}
            #[cfg(test)]
            Self::Test(command) => command.reject(),
        }
    }
}

#[derive(Clone)]
pub struct DbHandle {
    sender: mpsc::Sender<Command>,
    closing: CancellationToken,
}

impl DbHandle {
    async fn submit<T>(
        &self,
        token: CancellationToken,
        command: impl FnOnce(Job<T>) -> Command,
    ) -> StoreResult<T> {
        let permit = tokio::select! {
            biased;
            () = self.closing.cancelled() => return Err(StoreError::Closed),
            () = token.cancelled() => return Err(StoreError::Cancelled),
            permit = self.sender.reserve() => permit.map_err(|_| StoreError::Closed)?,
        };
        JobControl {
            request: token.clone(),
            closing: self.closing.clone(),
        }
        .check()?;
        let (reply, result) = oneshot::channel();
        permit.send(command(Job { token, reply }));
        result.await.map_err(|_| StoreError::Closed)?
    }

    pub async fn references(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<References> {
        self.submit(token, |job| Command::References(name, job))
            .await
    }

    pub async fn call_hierarchy(
        &self,
        name: String,
        direction: CallDirection,
        token: CancellationToken,
    ) -> StoreResult<CallHierarchy> {
        self.submit(token, |job| Command::Calls(name, direction, job))
            .await
    }

    pub async fn files(&self, token: CancellationToken) -> StoreResult<Vec<FileRow>> {
        self.submit(token, Command::Files).await
    }

    pub async fn file(
        &self,
        path: String,
        token: CancellationToken,
    ) -> StoreResult<Option<FileRow>> {
        self.submit(token, |job| Command::File(path, job)).await
    }

    pub async fn snapshot(&self, token: CancellationToken) -> StoreResult<GraphSnapshot> {
        self.submit(token, Command::Snapshot).await
    }

    pub async fn publish_file(
        &self,
        publication: FilePublication,
        token: CancellationToken,
    ) -> StoreResult<PublishCounts> {
        self.submit(token, |job| Command::PublishFile(publication, job))
            .await
    }

    pub async fn remove_files(
        &self,
        paths: Vec<String>,
        token: CancellationToken,
    ) -> StoreResult<RemovalCounts> {
        self.submit(token, |job| Command::RemoveFiles(paths, job))
            .await
    }

    pub async fn mark_file_dirty(&self, path: String, token: CancellationToken) -> StoreResult<()> {
        self.submit(token, |job| Command::MarkFileDirty(path, job))
            .await
    }

    pub async fn configure_analyzer(
        &self,
        path: String,
        token: CancellationToken,
    ) -> StoreResult<()> {
        self.submit(token, |job| Command::ConfigureAnalyzer(path, job))
            .await
    }

    pub async fn get_meta(
        &self,
        key: String,
        token: CancellationToken,
    ) -> StoreResult<Option<String>> {
        self.submit(token, |job| Command::GetMeta(key, job)).await
    }

    pub async fn set_meta(
        &self,
        key: String,
        value: String,
        token: CancellationToken,
    ) -> StoreResult<()> {
        self.submit(token, |job| Command::SetMeta(key, value, job))
            .await
    }

    pub async fn reset(&self, token: CancellationToken) -> StoreResult<ResetCounts> {
        self.submit(token, Command::Reset).await
    }

    pub async fn info(&self, token: CancellationToken) -> StoreResult<SqliteInfo> {
        self.submit(token, Command::Info).await
    }

    pub async fn backup(&self, path: PathBuf, token: CancellationToken) -> StoreResult<()> {
        self.submit(token, |job| Command::Backup(path, job)).await
    }
}

pub struct DbOwner {
    handle: DbHandle,
    thread: Option<JoinHandle<StoreResult<()>>>,
}

impl DbOwner {
    pub async fn open(path: PathBuf, capacity: usize) -> StoreResult<Self> {
        if capacity == 0 {
            return Err(StoreError::InvalidCapacity);
        }
        let (sender, receiver) = mpsc::channel(capacity);
        let closing = CancellationToken::new();
        let worker_closing = closing.clone();
        let (ready, result) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("stgraph-sqlite".to_owned())
            .spawn(move || {
                let state = open_database(path);
                match state {
                    Ok(state) => {
                        if ready.send(Ok(())).is_err() {
                            return close_database(state);
                        }
                        run_owner(state, receiver, worker_closing)
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        Ok(())
                    }
                }
            })?;
        let owner = Self {
            handle: DbHandle { sender, closing },
            thread: Some(thread),
        };
        match result.await {
            Ok(Ok(())) => Ok(owner),
            Ok(Err(error)) => {
                owner.shutdown().await?;
                Err(error)
            }
            Err(_) => {
                owner.shutdown().await?;
                Err(StoreError::Closed)
            }
        }
    }

    pub fn handle(&self) -> DbHandle {
        self.handle.clone()
    }

    pub async fn shutdown(mut self) -> StoreResult<()> {
        self.request_shutdown();
        if let Some(thread) = self.thread.take() {
            tokio::task::spawn_blocking(move || {
                thread.join().map_err(|_| StoreError::WorkerPanicked)?
            })
            .await
            .map_err(|error| StoreError::Join(error.to_string()))??;
        }
        Ok(())
    }

    fn request_shutdown(&self) {
        self.handle.closing.cancel();
        let _ = self.handle.sender.try_send(Command::Shutdown);
    }
}

impl Drop for DbOwner {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}

fn open_database(path: PathBuf) -> StoreResult<DbState> {
    if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut connection = Connection::open(path)?;
    let migration_warnings = schema::initialize(&mut connection)?;
    Ok(DbState {
        connection,
        migration_warnings,
        hook_failure: None,
    })
}

fn close_database(state: DbState) -> StoreResult<()> {
    state.connection.flush_prepared_statement_cache();
    state.connection.close().map_err(|(_, error)| error)?;
    if let Some(error) = state.hook_failure {
        return Err(StoreError::Sqlite(error));
    }
    Ok(())
}

fn run_owner(
    mut state: DbState,
    mut receiver: mpsc::Receiver<Command>,
    closing: CancellationToken,
) -> StoreResult<()> {
    while let Some(command) = receiver.blocking_recv() {
        if matches!(command, Command::Shutdown) || closing.is_cancelled() {
            command.reject();
            receiver.close();
            while let Some(pending) = receiver.blocking_recv() {
                pending.reject();
            }
            break;
        }
        command.run(&mut state, &closing);
        if closing.is_cancelled() {
            receiver.close();
            while let Some(pending) = receiver.blocking_recv() {
                pending.reject();
            }
            break;
        }
    }
    close_database(state)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::TestCommand;
