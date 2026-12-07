use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    indexing::{IndexEvent, IndexOptions, IndexStats, ProgressSink},
    workspace::Workspace,
};

const MAX_SESSIONS: usize = 64;
type Completion = Shared<BoxFuture<'static, Result<BatchResponse, Arc<str>>>>;
type ShutdownCompletion = Shared<BoxFuture<'static, Result<(), Arc<str>>>>;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchProgress {
    total_files: usize,
    processed_files: usize,
    current_file: String,
    percent: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchResult {
    indexed_files: usize,
    skipped_files: usize,
    errors: usize,
    duration: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    failed_files: Option<Vec<crate::indexing::FailedFile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    removed_files: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchResponse {
    pub session_id: String,
    pub status: String,
    pub progress: BatchProgress,
    pub result: BatchResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

struct Entry {
    workspace: PathBuf,
    response: BatchResponse,
    cancel: CancellationToken,
    active: bool,
    ordinal: u64,
    completion: Completion,
}

#[derive(Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    closed: bool,
    failure: Option<Arc<str>>,
}

#[derive(Default)]
pub struct BatchSessions {
    state: Arc<Mutex<State>>,
    sequence: AtomicU64,
    shutdown: OnceLock<ShutdownCompletion>,
}

impl BatchSessions {
    pub fn status(&self, id: &str) -> Result<BatchResponse, String> {
        self.status_for(id, None)
    }

    pub fn status_in(&self, id: &str, workspace: &Path) -> Result<BatchResponse, String> {
        self.status_for(id, Some(workspace))
    }

    fn status_for(&self, id: &str, workspace: Option<&Path>) -> Result<BatchResponse, String> {
        let completion = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .get(id)
            .filter(|entry| workspace.is_none_or(|workspace| entry.workspace == workspace))
            .map(|entry| entry.completion.clone())
            .ok_or_else(|| format!("Session '{id}' not found"))?;
        if let Some(Err(error)) = completion.now_or_never() {
            tracing::warn!(%error, "batch task failed");
        }
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .get(id)
            .filter(|entry| workspace.is_none_or(|workspace| entry.workspace == workspace))
            .map(|entry| entry.response.clone())
            .ok_or_else(|| format!("Session '{id}' not found"))
    }

    pub fn list(&self, workspace: &Path) -> Vec<BatchResponse> {
        self.poll_completions();
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let mut entries: Vec<_> = state
            .entries
            .values()
            .filter(|entry| entry.workspace == workspace)
            .collect();
        entries.sort_by_key(|entry| entry.ordinal);
        entries
            .into_iter()
            .map(|entry| entry.response.clone())
            .collect()
    }

    pub async fn abort(&self, id: &str) -> Result<BatchResponse, String> {
        self.abort_for(id, None).await
    }

    pub async fn abort_in(&self, id: &str, workspace: &Path) -> Result<BatchResponse, String> {
        self.abort_for(id, Some(workspace)).await
    }

    async fn abort_for(&self, id: &str, workspace: Option<&Path>) -> Result<BatchResponse, String> {
        let completion = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let entry = state
                .entries
                .get(id)
                .filter(|entry| workspace.is_none_or(|workspace| entry.workspace == workspace))
                .ok_or_else(|| format!("Session '{id}' not found"))?;
            if entry.active {
                entry.cancel.cancel();
            }
            entry.completion.clone()
        };
        completion.await.map_err(|error| error.to_string())
    }

    pub async fn start(
        &self,
        workspace: Arc<Workspace>,
        requested: Option<String>,
        options: IndexOptions,
        progress: Option<ProgressSink>,
    ) -> Result<BatchResponse, String> {
        if options.max_files_per_batch == 0 {
            return Err("maxFilesPerBatch must be a positive integer".into());
        }
        let ordinal = self
            .sequence
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| "Batch session ID space exhausted".to_owned())?;
        let id = requested
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("batch-{}-{ordinal}", std::process::id()));
        self.poll_completions();
        loop {
            let retire = {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.closed {
                    return Err("Workspace manager is shutting down".into());
                }
                if let Some(entry) = state.entries.get(&id) {
                    if entry.workspace != workspace.root() {
                        return Err(format!(
                            "BatchIndexer workspace mismatch: expected '{}', got '{}'",
                            entry.workspace.display(),
                            workspace.root().display()
                        ));
                    }
                    if entry.active {
                        let mut response = entry.response.clone();
                        response.error = Some("Session is still active. Wait for its current file to finish before reusing the ID.".into());
                        return Ok(response);
                    }
                    Some((id.clone(), entry.ordinal, entry.completion.clone()))
                } else if state.entries.len() >= MAX_SESSIONS {
                    let Some((id, entry)) = state
                        .entries
                        .iter()
                        .filter(|(_, entry)| !entry.active)
                        .min_by_key(|(_, entry)| entry.ordinal)
                    else {
                        return Err(format!(
                            "Too many active batch sessions (maximum {MAX_SESSIONS})"
                        ));
                    };
                    Some((id.clone(), entry.ordinal, entry.completion.clone()))
                } else {
                    return Ok(start_job(
                        &mut state,
                        self.state.clone(),
                        workspace,
                        id,
                        ordinal,
                        options,
                        progress,
                    ));
                }
            };
            if let Some((retired_id, retired_ordinal, completion)) = retire {
                if let Err(error) = completion.await {
                    tracing::warn!(%error, "joining failed batch task before retirement");
                }
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state
                    .entries
                    .get(&retired_id)
                    .is_some_and(|entry| entry.ordinal == retired_ordinal && !entry.active)
                {
                    state.entries.remove(&retired_id);
                }
            }
        }
    }

    fn poll_completions(&self) {
        let completions: Vec<_> = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .values()
            .map(|entry| entry.completion.clone())
            .collect();
        for completion in completions {
            if let Some(Err(error)) = completion.now_or_never() {
                tracing::warn!(%error, "batch task failed");
            }
        }
    }

    pub async fn shutdown(&self) -> Result<(), String> {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.closed = true;
            for entry in state.entries.values() {
                if entry.active {
                    entry.cancel.cancel();
                }
            }
        }
        let completion = self
            .shutdown
            .get_or_init(|| {
                let state = self.state.clone();
                tokio::spawn(async move {
                    let completions: Vec<_> = state
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .entries
                        .values()
                        .map(|entry| entry.completion.clone())
                        .collect();
                    let mut failure = None;
                    for completion in completions {
                        if let Err(error) = completion.await {
                            failure.get_or_insert(error);
                        }
                    }
                    let stored = state
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .failure
                        .clone();
                    failure.or(stored).map_or(Ok(()), Err)
                })
                .map(|result| {
                    result.unwrap_or_else(|error| {
                        Err(Arc::from(format!("batch shutdown task failed: {error}")))
                    })
                })
                .boxed()
                .shared()
            })
            .clone();
        completion.await.map_err(|error| error.to_string())
    }
}

impl Drop for BatchSessions {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.closed = true;
        for entry in state.entries.values() {
            if entry.active {
                entry.cancel.cancel();
            }
        }
    }
}

fn start_job(
    state: &mut State,
    shared: Arc<Mutex<State>>,
    workspace: Arc<Workspace>,
    id: String,
    ordinal: u64,
    options: IndexOptions,
    progress: Option<ProgressSink>,
) -> BatchResponse {
    let response = BatchResponse {
        session_id: id.clone(),
        status: "running".into(),
        progress: BatchProgress::default(),
        result: BatchResult::default(),
        error: None,
    };
    let cancel = CancellationToken::new();
    let updates = shared.clone();
    let progress_id = id.clone();
    let started = Instant::now();
    let sink: ProgressSink = Arc::new(move |event| {
        {
            let mut state = updates.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(entry) = state
                .entries
                .get_mut(&progress_id)
                .filter(|entry| entry.ordinal == ordinal)
            {
                match &event {
                    IndexEvent::Started { total_files } => {
                        entry.response.progress.total_files = *total_files
                    }
                    IndexEvent::Progress {
                        total_files,
                        processed_files,
                        current_file,
                        indexed_files,
                        skipped_files,
                        errors,
                    } => {
                        entry.response.progress = BatchProgress {
                            total_files: *total_files,
                            processed_files: *processed_files,
                            current_file: current_file.clone(),
                            percent: if *total_files == 0 {
                                0
                            } else {
                                (((*processed_files as u128) * 100 + (*total_files as u128) / 2)
                                    / (*total_files as u128)) as u64
                            },
                        };
                        entry.response.result = BatchResult {
                            indexed_files: *indexed_files,
                            skipped_files: *skipped_files,
                            errors: *errors,
                            duration: elapsed_ms(started),
                            ..BatchResult::default()
                        };
                    }
                    _ => {}
                }
            }
        }
        if let Some(progress) = &progress {
            progress(event);
        }
    });
    let task_state = shared.clone();
    let task_id = id.clone();
    let task_cancel = cancel.clone();
    let root = workspace.root().to_path_buf();
    let task = tokio::spawn(async move {
        let result = workspace
            .index(options, task_cancel.clone(), Some(sink))
            .await;
        let mut state = task_state.lock().unwrap_or_else(|error| error.into_inner());
        let entry = state
            .entries
            .get_mut(&task_id)
            .expect("active batch entry remains owned");
        match result {
            Ok(stats) => complete(&mut entry.response, stats),
            Err(error) => {
                entry.response.status = if task_cancel.is_cancelled() {
                    "aborted"
                } else {
                    "error"
                }
                .into();
                entry.response.error = Some(error.to_string());
                entry.response.result.errors += 1;
                entry.response.result.duration = elapsed_ms(started);
            }
        }
        entry.active = false;
        entry.response.clone()
    });
    let weak = Arc::downgrade(&shared);
    let completion_id = id.clone();
    let completion = async move {
        match task.await {
            Ok(response) => Ok(response),
            Err(error) => {
                let error: Arc<str> = Arc::from(format!("batch task failed: {error}"));
                if let Some(shared) = weak.upgrade() {
                    let mut state = shared.lock().unwrap_or_else(|error| error.into_inner());
                    state.failure.get_or_insert_with(|| error.clone());
                    if let Some(entry) = state
                        .entries
                        .get_mut(&completion_id)
                        .filter(|entry| entry.ordinal == ordinal)
                    {
                        entry.active = false;
                        entry.response.status = "error".into();
                        entry.response.error = Some(error.to_string());
                        entry.response.result.errors += 1;
                    }
                }
                Err(error)
            }
        }
    }
    .boxed()
    .shared();
    state.entries.insert(
        id,
        Entry {
            workspace: root,
            response: response.clone(),
            cancel,
            active: true,
            ordinal,
            completion,
        },
    );
    response
}

fn complete(response: &mut BatchResponse, stats: IndexStats) {
    response.result = BatchResult {
        indexed_files: stats.indexed_files,
        skipped_files: stats.skipped_files,
        errors: stats.errors,
        duration: stats.total_time,
        failed_files: Some(stats.failed_files),
        removed_files: Some(stats.removed_files),
    };
    response.progress.total_files = stats.total_files;
    response.progress.current_file.clear();
    if stats.aborted {
        response.status = "aborted".into();
        response.error = Some("Indexing aborted by user".into());
    } else {
        response.progress.percent = 100;
        response.progress.processed_files = stats.total_files;
        if stats.errors > 0 {
            response.status = "error".into();
            response.error = Some(format!("{} file(s) could not be indexed", stats.errors));
        } else {
            response.status = "completed".into();
            response.error = None;
        }
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}
