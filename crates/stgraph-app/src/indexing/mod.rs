mod publication;
mod scan;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use lsp_types::{Position, Range};
use serde::{Deserialize, Serialize};
use stgraph_core::{
    extraction::{collect_call_references, extract_file, is_standard_call_name},
    facts::{FileFacts, SemanticCall},
    planning::INDEX_FORMAT_VERSION,
    source::SourceSnapshot,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    lsp::{
        AnalyzerGeneration, DocumentTicket, LspSession, SessionError, SessionPolicy, source_range,
    },
    source::{SourceReadError, read_source_snapshot},
    store::{DbHandle, FileRow, PublishCounts, ResetCounts, StoreError},
};

use publication::ReadySnapshot;
use scan::{missing_files, path_string, relative_path, scan_files, selected_files};

pub use scan::DEFAULT_EXCLUDES;

#[derive(Clone, Debug)]
pub struct IndexConfig {
    pub lsp_path: Option<PathBuf>,
    pub lsp_arguments: Vec<String>,
    pub session: SessionPolicy,
    pub max_source_bytes: usize,
    pub max_files: usize,
    pub max_call_sites: usize,
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self {
            lsp_path: None,
            lsp_arguments: vec!["--stdio".into()],
            session: SessionPolicy::default(),
            max_source_bytes: 4 * 1024 * 1024,
            max_files: 100_000,
            max_call_sites: 250_000,
        }
    }
}

pub fn resolve_lsp_path(explicit: Option<&Path>, stored: Option<&str>) -> PathBuf {
    let environment = std::env::var_os("TRUST_LSP_PATH");
    let executable = std::env::current_exe().ok();
    select_lsp_path(
        explicit,
        environment.as_deref(),
        stored,
        executable.as_deref(),
    )
}

fn select_lsp_path(
    explicit: Option<&Path>,
    environment: Option<&std::ffi::OsStr>,
    stored: Option<&str>,
    executable: Option<&Path>,
) -> PathBuf {
    explicit
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            environment
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| stored.filter(|value| !value.is_empty()).map(PathBuf::from))
        .or_else(|| {
            executable
                .and_then(Path::parent)
                .map(|parent| parent.join(format!("trust-lsp{}", std::env::consts::EXE_SUFFIX)))
                .filter(|candidate| candidate.is_file())
        })
        .unwrap_or_else(|| PathBuf::from(format!("trust-lsp{}", std::env::consts::EXE_SUFFIX)))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IndexOptions {
    pub file_paths: Option<Vec<PathBuf>>,
    pub exclude_patterns: Option<Vec<String>>,
    pub incremental: bool,
    pub force_reindex: bool,
    pub reset: bool,
    pub max_files_per_batch: usize,
    pub lsp_path: Option<PathBuf>,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            file_paths: None,
            exclude_patterns: None,
            incremental: true,
            force_reindex: false,
            reset: false,
            max_files_per_batch: 25,
            lsp_path: None,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStats {
    pub total_files: usize,
    pub indexed_files: usize,
    pub skipped_files: usize,
    pub total_entities: u64,
    pub total_edges: u64,
    pub total_time: u64,
    pub errors: usize,
    pub failed_files: Vec<FailedFile>,
    /// Absolute persisted source paths, matching the index and batch statistics contract.
    pub removed_files: Vec<String>,
    pub aborted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FailedFile {
    pub file: String,
    pub error: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum IndexEvent {
    Started {
        total_files: usize,
    },
    Progress {
        total_files: usize,
        processed_files: usize,
        current_file: String,
        indexed_files: usize,
        skipped_files: usize,
        errors: usize,
    },
    Stage {
        file: String,
        current: usize,
        total: usize,
        stage: String,
    },
    Diagnostic {
        file: String,
        line: u32,
        severity: Option<i64>,
        message: String,
    },
    FileDone {
        file: String,
        index: usize,
        total: usize,
        entities: u64,
        edges: u64,
        duration_ms: u64,
    },
    FileFailed {
        file: String,
        index: usize,
        total: usize,
        error: String,
    },
    StorageStats {
        pous: u64,
        variables: u64,
        types: u64,
        relationships: u64,
        files: u64,
        db_bytes: u64,
    },
    Completed {
        stats: IndexStats,
    },
}

pub type ProgressSink = Arc<dyn Fn(IndexEvent) + Send + Sync>;

#[derive(Debug, Error)]
pub enum IndexError {
    #[error("indexing cancelled")]
    Cancelled,
    #[error(transparent)]
    Lsp(#[from] SessionError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Source(#[from] SourceReadError),
    #[error("{0}")]
    InvalidOptions(String),
    #[error("source scan failed: {0}")]
    Scan(String),
    #[error("source worker failed: {0}")]
    Worker(String),
    #[error("symbols, calls, diagnostics and source belong to different document snapshots")]
    SnapshotMismatch,
    #[error("{operation}; document cleanup failed: {cleanup}")]
    Cleanup {
        operation: Box<IndexError>,
        cleanup: String,
    },
    #[error("analyzer generation space exhausted")]
    GenerationExhausted,
}

impl IndexError {
    pub fn is_cancelled(&self) -> bool {
        match self {
            Self::Cancelled | Self::Store(StoreError::Cancelled) => true,
            Self::Lsp(error) => error.is_cancelled(),
            Self::Cleanup { operation, .. } => operation.is_cancelled(),
            _ => false,
        }
    }
}

pub struct IndexEngine {
    root: PathBuf,
    db: DbHandle,
    config: IndexConfig,
    selected_lsp_path: Option<PathBuf>,
    session: Option<LspSession>,
    generation: u64,
}

impl IndexEngine {
    pub fn new(root: PathBuf, db: DbHandle, config: IndexConfig) -> Self {
        Self {
            root,
            db,
            config,
            selected_lsp_path: None,
            session: None,
            generation: 0,
        }
    }

    pub fn lsp_process_id(&self) -> Option<u32> {
        self.session.as_ref().map(LspSession::process_id)
    }

    pub async fn set_lsp_path(
        &mut self,
        path: PathBuf,
        cancel: CancellationToken,
    ) -> Result<(), IndexError> {
        check_cancel(&cancel)?;
        if self.selected_lsp_path.as_ref() != Some(&path) {
            self.stop_lsp().await?;
            self.config.lsp_path = Some(path);
            self.selected_lsp_path = None;
        }
        self.configure(&cancel).await
    }

    pub async fn index(
        &mut self,
        options: IndexOptions,
        cancel: CancellationToken,
        progress: Option<ProgressSink>,
    ) -> Result<IndexStats, IndexError> {
        if options.max_files_per_batch == 0 {
            return Err(IndexError::InvalidOptions(
                "maxFilesPerBatch must be a positive integer".into(),
            ));
        }
        if !self.root.is_absolute()
            || self.config.max_source_bytes == 0
            || self.config.max_files == 0
            || self.config.max_call_sites == 0
            || self.config.session.initial_poll_delay.is_zero()
            || self.config.session.readiness_timeout.is_zero()
        {
            return Err(IndexError::InvalidOptions(
                "indexing requires an absolute workspace and positive resource budgets".into(),
            ));
        }
        let started = Instant::now();
        let mut stats = IndexStats::default();
        let result = self
            .run(options, &cancel, progress.as_ref(), &mut stats)
            .await;
        if let Err(error) = result {
            if error.is_cancelled() {
                stats.aborted = true;
            } else {
                return Err(error);
            }
        }
        stats.total_time = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if progress.is_some() {
            match self.db.statistics(CancellationToken::new()).await {
                Ok(storage) => emit(
                    progress.as_ref(),
                    IndexEvent::StorageStats {
                        pous: storage.pous,
                        variables: storage.variables,
                        types: storage.types,
                        relationships: storage.relationships,
                        files: storage.files,
                        db_bytes: storage.db_bytes,
                    },
                ),
                Err(error) => {
                    tracing::warn!(%error, "index result preserved; storage telemetry could not be collected")
                }
            }
        }
        emit(
            progress.as_ref(),
            IndexEvent::Completed {
                stats: stats.clone(),
            },
        );
        Ok(stats)
    }

    async fn run(
        &mut self,
        options: IndexOptions,
        cancel: &CancellationToken,
        progress: Option<&ProgressSink>,
        stats: &mut IndexStats,
    ) -> Result<(), IndexError> {
        check_cancel(cancel)?;
        if let Some(path) = options.lsp_path {
            self.set_lsp_path(path, cancel.clone()).await?;
        } else {
            self.configure(cancel).await?;
        }
        let files = match options.file_paths {
            Some(paths) => selected_files(&self.root, paths, self.config.max_files)?,
            None => {
                scan_files(
                    self.root.clone(),
                    options.exclude_patterns,
                    self.config.max_files,
                    cancel.clone(),
                )
                .await?
            }
        };
        stats.total_files = files.len();
        emit(
            progress,
            IndexEvent::Started {
                total_files: files.len(),
            },
        );
        emit_progress(progress, stats, 0, String::new());
        let known = if options.reset {
            self.reset(cancel.clone()).await?;
            Vec::new()
        } else {
            let mut known = self.db.files(cancel.clone()).await?;
            let removed = missing_files(
                known.iter().map(|file| file.path.clone()).collect(),
                cancel.clone(),
            )
            .await?;
            if !removed.is_empty() {
                self.stop_lsp().await?;
                let result = self.db.remove_files(removed, cancel.clone()).await?;
                stats.removed_files = result.removed_files;
                known = self.db.files(cancel.clone()).await?;
            }
            known
        };
        let rebuild = options.reset || options.force_reindex || !options.incremental;
        let known = if rebuild {
            HashMap::new()
        } else {
            known
                .into_iter()
                .map(|file| (file.path.clone(), file))
                .collect()
        };
        for (index, path) in files.into_iter().enumerate() {
            check_cancel(cancel)?;
            let relative = relative_path(&self.root, &path);
            let file_started = Instant::now();
            emit_progress(progress, stats, index, relative.clone());
            let result = self
                .index_file(&path, &known, cancel, progress, index, stats.total_files)
                .await;
            match result {
                Ok(None) => stats.skipped_files += 1,
                Ok(Some(result)) => {
                    stats.indexed_files += 1;
                    stats.total_entities += result.counts.entity_count;
                    stats.total_edges += result.counts.edge_count;
                    emit(
                        progress,
                        IndexEvent::FileDone {
                            file: relative.clone(),
                            index: index + 1,
                            total: stats.total_files,
                            entities: result.counts.entity_count,
                            edges: result.counts.edge_count,
                            duration_ms: u64::try_from(file_started.elapsed().as_millis())
                                .unwrap_or(u64::MAX),
                        },
                    );
                    if let Some(cleanup) = result.cleanup_error {
                        stats.errors += 1;
                        let error = format!("snapshot committed; {cleanup}");
                        emit(
                            progress,
                            IndexEvent::FileFailed {
                                file: relative.clone(),
                                index: index + 1,
                                total: stats.total_files,
                                error: error.clone(),
                            },
                        );
                        stats.failed_files.push(FailedFile {
                            file: relative.clone(),
                            error,
                        });
                        self.stop_lsp().await?;
                    }
                }
                Err(error) => {
                    let dirty = self
                        .db
                        .mark_file_dirty(path_string(&path)?, CancellationToken::new())
                        .await;
                    let error = match dirty {
                        Ok(()) => error,
                        Err(dirty) => IndexError::Cleanup {
                            operation: Box::new(error),
                            cleanup: format!("failed to mark source dirty: {dirty}"),
                        },
                    };
                    if self
                        .session
                        .as_ref()
                        .is_some_and(|session| !session.is_usable())
                        && let Err(cleanup) = self.stop_lsp().await
                    {
                        return Err(IndexError::Cleanup {
                            operation: Box::new(error),
                            cleanup: cleanup.to_string(),
                        });
                    }
                    if error.is_cancelled() {
                        stats.aborted = true;
                        break;
                    }
                    stats.errors += 1;
                    emit(
                        progress,
                        IndexEvent::FileFailed {
                            file: relative.clone(),
                            index: index + 1,
                            total: stats.total_files,
                            error: error.to_string(),
                        },
                    );
                    stats.failed_files.push(FailedFile {
                        file: relative.clone(),
                        error: error.to_string(),
                    });
                }
            }
            emit_progress(progress, stats, index + 1, relative);
            if (index + 1) % options.max_files_per_batch == 0 {
                tokio::task::yield_now().await;
            }
        }
        Ok(())
    }

    async fn configure(&mut self, cancel: &CancellationToken) -> Result<(), IndexError> {
        if self.selected_lsp_path.is_some() {
            return Ok(());
        }
        let stored = self.db.get_meta("lspPath".into(), cancel.clone()).await?;
        let selected = resolve_lsp_path(self.config.lsp_path.as_deref(), stored.as_deref());
        let selected_text = path_string(&selected)?;
        if stored.as_deref() != Some(&selected_text) {
            self.db
                .configure_analyzer(selected_text, cancel.clone())
                .await?;
        }
        self.selected_lsp_path = Some(selected);
        Ok(())
    }

    async fn start_lsp(&mut self, cancel: &CancellationToken) -> Result<(), IndexError> {
        if self.session.as_ref().is_some_and(LspSession::is_usable) {
            return Ok(());
        }
        self.stop_lsp().await?;
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or(IndexError::GenerationExhausted)?;
        let executable = self
            .selected_lsp_path
            .as_ref()
            .ok_or_else(|| IndexError::InvalidOptions("LSP executable was not selected".into()))?;
        self.session = Some(
            LspSession::start(
                &self.root,
                executable,
                &self.config.lsp_arguments,
                AnalyzerGeneration(self.generation),
                self.config.session.clone(),
                cancel,
            )
            .await?,
        );
        Ok(())
    }

    async fn index_file(
        &mut self,
        path: &Path,
        known: &HashMap<String, FileRow>,
        cancel: &CancellationToken,
        progress: Option<&ProgressSink>,
        index: usize,
        total: usize,
    ) -> Result<Option<IndexedFile>, IndexError> {
        let file_path = path_string(path)?;
        let read_path = path.to_path_buf();
        let max_bytes = self.config.max_source_bytes;
        let source =
            tokio::task::spawn_blocking(move || read_source_snapshot(&read_path, max_bytes))
                .await
                .map_err(|error| IndexError::Worker(error.to_string()))??;
        check_cancel(cancel)?;
        if known.get(&file_path).is_some_and(|file| {
            file.hash == source.revision().to_string()
                && file.index_version == i64::from(INDEX_FORMAT_VERSION)
        }) {
            return Ok(None);
        }
        let progress = FileProgress {
            sink: progress,
            file: relative_path(&self.root, path),
            index: index + 1,
            total,
        };
        progress.stage("preparing");
        self.start_lsp(cancel).await?;
        let session = self.session.as_mut().expect("start_lsp supplied session");
        progress.stage("lsp_open");
        let document = session.open_document(path, &source, cancel).await?;
        let result = analyze_and_publish(
            session,
            &self.db,
            PreparedFile { source, file_path },
            &document,
            self.config.max_call_sites,
            cancel,
            &progress,
        )
        .await;
        progress.stage("cleanup");
        let cleanup = session.close_document(&document).await;
        match (result, cleanup) {
            (Ok(counts), cleanup) => {
                progress.stage("done");
                Ok(Some(IndexedFile {
                    counts,
                    cleanup_error: cleanup.err().map(|error| error.to_string()),
                }))
            }
            (Err(error), Ok(())) => Err(error),
            (Err(error), Err(cleanup)) => Err(IndexError::Cleanup {
                operation: Box::new(error),
                cleanup: cleanup.to_string(),
            }),
        }
    }

    pub async fn reset(&mut self, cancel: CancellationToken) -> Result<ResetCounts, IndexError> {
        check_cancel(&cancel)?;
        self.stop_lsp().await?;
        Ok(self.db.reset(cancel).await?)
    }

    async fn stop_lsp(&mut self) -> Result<(), IndexError> {
        if let Some(session) = self.session.take() {
            let exit = session.shutdown().await?;
            if let Some(issue) = exit.protocol_issue {
                tracing::warn!(
                    process_id = exit.process_id,
                    forced = exit.forced,
                    issue,
                    "analyzer stopped with a protocol issue"
                );
            }
        }
        Ok(())
    }

    pub async fn shutdown(mut self) -> Result<(), IndexError> {
        self.stop_lsp().await
    }
}

struct IndexedFile {
    counts: PublishCounts,
    cleanup_error: Option<String>,
}

struct ConfirmedCalls {
    document: DocumentTicket,
    items: Vec<SemanticCall>,
}

struct PreparedFile {
    source: SourceSnapshot,
    file_path: String,
}

struct FileProgress<'a> {
    sink: Option<&'a ProgressSink>,
    file: String,
    index: usize,
    total: usize,
}

impl FileProgress<'_> {
    fn stage(&self, stage: &str) {
        emit(
            self.sink,
            IndexEvent::Stage {
                file: self.file.clone(),
                current: self.index,
                total: self.total,
                stage: stage.into(),
            },
        );
    }
}

async fn analyze_and_publish(
    session: &mut LspSession,
    db: &DbHandle,
    prepared: PreparedFile,
    document: &DocumentTicket,
    max_call_sites: usize,
    cancel: &CancellationToken,
    progress: &FileProgress<'_>,
) -> Result<PublishCounts, IndexError> {
    let symbols = session.stable_symbols(document, cancel).await?;
    progress.stage("parsing");
    check_cancel(cancel)?;
    let (facts, symbols) = tokio::task::spawn_blocking(move || {
        (
            extract_file(prepared.file_path, prepared.source, symbols.symbols()),
            symbols,
        )
    })
    .await
    .map_err(|error| IndexError::Worker(error.to_string()))?;
    check_cancel(cancel)?;
    progress.stage("extracting");
    progress.stage("building_edges");
    progress.stage("resolving");
    let calls = collect_calls(session, &facts, document, max_call_sites, cancel).await?;
    let (facts, calls) = tokio::task::spawn_blocking(move || {
        let mut facts = facts;
        facts
            .references
            .extend(collect_call_references(&facts, &calls.items));
        (facts, calls)
    })
    .await
    .map_err(|error| IndexError::Worker(error.to_string()))?;
    check_cancel(cancel)?;
    let diagnostics = session.diagnostics(document, cancel).await?;
    for diagnostic in diagnostics.items() {
        emit(
            progress.sink,
            IndexEvent::Diagnostic {
                file: progress.file.clone(),
                line: diagnostic.range.start.line.saturating_add(1),
                severity: diagnostic
                    .severity
                    .and_then(|severity| serde_json::json!(severity).as_i64()),
                message: diagnostic.message.clone(),
            },
        );
    }
    let ready = ReadySnapshot::new(facts, &symbols, &calls, diagnostics)?;
    progress.stage("persisting");
    check_cancel(cancel)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| IndexError::Worker(error.to_string()))?;
    let now =
        i64::try_from(now.as_millis()).map_err(|error| IndexError::Worker(error.to_string()))?;
    Ok(db
        .publish_file(ready.publication(now), cancel.clone())
        .await?)
}

async fn collect_calls(
    session: &mut LspSession,
    facts: &FileFacts,
    document: &DocumentTicket,
    max_call_sites: usize,
    cancel: &CancellationToken,
) -> Result<ConfirmedCalls, IndexError> {
    let lines: Vec<_> = facts.source.text().split('\n').collect();
    let mut items = Vec::new();
    let mut sites = 0_usize;
    for pou in &facts.pous {
        check_cancel(cancel)?;
        let line = pou.start_line.saturating_sub(1);
        let source_line = lines.get(line as usize).copied().unwrap_or("");
        let column = source_line
            .find(&pou.name)
            .map(|offset| source_line[..offset].encode_utf16().count())
            .unwrap_or(0);
        let position = Position {
            line,
            character: u32::try_from(column)
                .map_err(|error| IndexError::Worker(error.to_string()))?,
        };
        for prepared in session.prepare_calls(document, position, cancel).await? {
            for outgoing in session.outgoing_calls(document, prepared, cancel).await? {
                let name = outgoing
                    .to
                    .name
                    .split(" (")
                    .next()
                    .unwrap_or(&outgoing.to.name)
                    .to_owned();
                if is_standard_call_name(&name) {
                    continue;
                }
                sites = sites.saturating_add(outgoing.from_ranges.len().max(1));
                if sites > max_call_sites {
                    return Err(IndexError::InvalidOptions(format!(
                        "LSP call sites exceed the {max_call_sites}-site file budget"
                    )));
                }
                let (target_name, target_file) = call_target(name, outgoing.to.uri.as_str());
                let ranges = if outgoing.from_ranges.is_empty() {
                    let start = Position { line, character: 0 };
                    vec![source_range(Range { start, end: start })]
                } else {
                    outgoing.from_ranges.into_iter().map(source_range).collect()
                };
                items.push(SemanticCall {
                    caller_id: pou.id.clone(),
                    target_name,
                    target_file,
                    ranges,
                });
            }
        }
    }
    Ok(ConfirmedCalls {
        document: document.clone(),
        items,
    })
}

fn call_target(name: String, uri: &str) -> (Option<String>, Option<String>) {
    if !uri.starts_with("file:") {
        return (Some(name), None);
    }
    let target = Url::parse(uri)
        .ok()
        .filter(|uri| {
            let bytes = uri.path().as_bytes();
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == b'%' {
                    let Some(encoded) = bytes.get(index + 1..index + 3) else {
                        return false;
                    };
                    if !encoded.iter().all(u8::is_ascii_hexdigit) {
                        return false;
                    }
                    if encoded.eq_ignore_ascii_case(b"2f")
                        || cfg!(windows) && encoded.eq_ignore_ascii_case(b"5c")
                    {
                        return false;
                    }
                }
            }
            true
        })
        .and_then(|uri| uri.to_file_path().ok())
        .and_then(|path| path.to_str().map(str::to_owned));
    match target {
        Some(path) => (Some(name), Some(path)),
        None => (None, None),
    }
}

fn emit(progress: Option<&ProgressSink>, event: IndexEvent) {
    if let Some(progress) = progress {
        progress(event);
    }
}

fn emit_progress(
    progress: Option<&ProgressSink>,
    stats: &IndexStats,
    processed_files: usize,
    current_file: String,
) {
    emit(
        progress,
        IndexEvent::Progress {
            total_files: stats.total_files,
            processed_files,
            current_file,
            indexed_files: stats.indexed_files,
            skipped_files: stats.skipped_files,
            errors: stats.errors,
        },
    );
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), IndexError> {
    if cancel.is_cancelled() {
        Err(IndexError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, path::Path};

    use super::select_lsp_path;

    #[test]
    fn packaged_analyzer_is_selected_without_cwd_or_path_lookup() {
        let package = tempfile::tempdir().unwrap();
        let executable = package
            .path()
            .join(format!("st-graph-rag-mcp{}", std::env::consts::EXE_SUFFIX));
        let sibling = package
            .path()
            .join(format!("trust-lsp{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&sibling, []).unwrap();
        assert_eq!(
            select_lsp_path(None, None, None, Some(&executable)),
            sibling
        );
        assert_eq!(
            select_lsp_path(
                Some(Path::new("")),
                Some(OsStr::new("")),
                Some(""),
                Some(&executable)
            ),
            sibling
        );
        std::fs::remove_file(&sibling).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        assert_eq!(
            select_lsp_path(None, None, None, Some(&executable)),
            sibling.file_name().unwrap()
        );
    }

    #[test]
    fn configured_analyzer_precedence_does_not_fall_back_when_missing() {
        let package = tempfile::tempdir().unwrap();
        let executable = package.path().join("app");
        let sibling = package
            .path()
            .join(format!("trust-lsp{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(sibling, []).unwrap();
        let explicit = Path::new("missing/explicit-analyzer");
        let environment = OsStr::new("missing/environment-analyzer");
        let stored = "missing/stored-analyzer";
        assert_eq!(
            select_lsp_path(
                Some(explicit),
                Some(environment),
                Some(stored),
                Some(&executable)
            ),
            explicit
        );
        assert_eq!(
            select_lsp_path(None, Some(environment), Some(stored), Some(&executable)),
            Path::new(environment)
        );
        assert_eq!(
            select_lsp_path(None, None, Some(stored), Some(&executable)),
            Path::new(stored)
        );
    }
}
