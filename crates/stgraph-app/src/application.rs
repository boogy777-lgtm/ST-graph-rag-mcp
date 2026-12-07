pub mod batch;
pub mod dashboard;
pub mod requests;
pub mod resources;
pub mod response;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    indexing::{IndexOptions, ProgressSink},
    store::{self, CallDirection, CallHierarchy, FileRow, References, StoreError},
    workspace::{Workspace, WorkspaceError, WorkspaceManager},
};

#[derive(Clone, Debug)]
pub struct EntityRequest {
    pub entity_name: String,
    pub directory: Option<String>,
}

pub struct WorkspaceResult<T> {
    pub workspace: PathBuf,
    pub source_workspace: Option<PathBuf>,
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
    batches: Arc<batch::BatchSessions>,
    telemetry: Option<crate::telemetry::Telemetry>,
    http_index_start: Arc<tokio::sync::Mutex<()>>,
}

impl Application {
    pub fn new(root: PathBuf) -> Self {
        Self {
            workspaces: Arc::new(WorkspaceManager::new(root)),
            batches: Arc::new(batch::BatchSessions::default()),
            telemetry: None,
            http_index_start: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn with_telemetry(mut self, bus: crate::telemetry::Telemetry) -> Self {
        self.telemetry = Some(bus);
        self
    }
    pub fn telemetry(&self) -> Option<crate::telemetry::Telemetry> {
        self.telemetry.clone()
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
        let workspace = self.workspaces.get_captured(logical_root.clone()).await?;
        let value = workspace
            .db()
            .references(request.entity_name, token)
            .await?;
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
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
        let workspace = self.workspaces.get_captured(logical_root.clone()).await?;
        let value = workspace
            .db()
            .call_hierarchy(request.entity_name, direction, token)
            .await?;
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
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
        let batches = self
            .batches
            .shutdown()
            .await
            .map_err(WorkspaceError::Shutdown);
        let workspaces = self.workspaces.shutdown().await;
        batches.and(workspaces)
    }

    pub fn root(&self) -> &Path {
        self.workspaces.root()
    }

    pub fn active_workspace(&self) -> Result<PathBuf, WorkspaceError> {
        self.workspaces.resolve_directory(None)
    }

    pub async fn snapshot(
        &self,
        directory: Option<&str>,
        token: CancellationToken,
    ) -> Result<WorkspaceResult<store::GraphSnapshot>, WorkspaceError> {
        let (logical, workspace) = self.capture(directory, &token).await?;
        let value = workspace.db().snapshot(token).await?;
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
            workspace: logical,
            value,
        })
    }

    pub async fn capture(
        &self,
        directory: Option<&str>,
        token: &CancellationToken,
    ) -> Result<(PathBuf, Arc<Workspace>), WorkspaceError> {
        ensure_active(token)?;
        let logical = self.workspaces.resolve_directory(directory)?;
        let workspace = self.workspaces.get_captured(logical.clone()).await?;
        ensure_active(token)?;
        Ok((logical, workspace))
    }

    pub async fn index_action(
        &self,
        directory: Option<String>,
        mode: &str,
        token: CancellationToken,
    ) -> Result<WorkspaceResult<response::Response>, WorkspaceError> {
        if !matches!(mode, "incremental" | "full" | "wipe") {
            return Err(WorkspaceError::Operation(
                "Unsupported indexing mode".into(),
            ));
        }
        let (logical, workspace) = self.capture(directory.as_deref(), &token).await?;
        let _starting = self.http_index_start.lock().await;
        ensure_active(&token)?;
        if self
            .batches
            .list(workspace.root())
            .iter()
            .any(|session| matches!(session.status.as_str(), "running" | "idle"))
        {
            return Err(WorkspaceError::Operation(
                "Indexing is already running. Wait for it to finish before starting another run."
                    .into(),
            ));
        }
        let options = IndexOptions {
            incremental: mode == "incremental",
            force_reindex: mode != "incremental",
            reset: mode == "wipe",
            ..Default::default()
        };
        let progress = self
            .telemetry
            .as_ref()
            .map(|bus| bus.index_sink(logical.to_string_lossy().into_owned()));
        let session = self
            .batches
            .start(workspace.clone(), None, options, progress)
            .await
            .map_err(WorkspaceError::Operation)?;
        self.workspaces.set_active(logical.clone());
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
            workspace: logical,
            value: response::Response::Batch(session),
        })
    }

    pub async fn export_action(
        &self,
        directory: Option<String>,
        args: requests::ExportArgs,
        token: CancellationToken,
    ) -> Result<WorkspaceResult<response::Response>, WorkspaceError> {
        let (logical, workspace) = self.capture(directory.as_deref(), &token).await?;
        let options = crate::export::ExportOptions {
            vault_path: if args.vault_path.is_empty() {
                logical.join("obsidian-vault")
            } else {
                PathBuf::from(args.vault_path)
            },
            mode: if args.mode == requests::ExportMode::Full {
                crate::export::ExportMode::Full
            } else {
                crate::export::ExportMode::Incremental
            },
            include_mermaid: args.include_mermaid,
        };
        let stats = workspace.export(options, token).await?;
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
            workspace: logical,
            value: response::Response::Export(stats),
        })
    }

    pub async fn execute(
        &self,
        invocation: requests::Invocation,
        token: CancellationToken,
        progress: Option<ProgressSink>,
    ) -> Result<WorkspaceResult<response::Response>, WorkspaceError> {
        use requests::Invocation as I;
        use response::Response as R;
        ensure_active(&token)?;
        let directory = match &invocation {
            I::Index(a) => a.directory.as_deref(),
            I::Search(a) => a.directory.as_deref(),
            I::Batch(a) => a.directory.as_deref(),
            I::References(a)
            | I::Calls(a, _)
            | I::VariableFlow(a)
            | I::FbInstances(a)
            | I::CallChain(a, _, _)
            | I::Impact(a, _)
            | I::DataFlow(a) => a.directory.as_deref(),
            I::Health(_, d)
            | I::GlobalVars(_, _, d)
            | I::StateMachine(_, d)
            | I::FileEntities(_, _, d)
            | I::Graph(_, _, _, d)
            | I::Clones(_, _, d) => d.as_deref(),
            I::Metrics(a) => a.directory.as_deref(),
            I::Source(a) => a.directory.as_deref(),
            _ => None,
        };
        let logical = self.workspaces.resolve_directory(directory)?;
        if matches!(invocation, I::Version) {
            return Ok(WorkspaceResult {
                source_workspace: None,
                workspace: logical,
                value: R::Version,
            });
        }
        let workspace = self.workspaces.get_captured(logical.clone()).await?;
        ensure_active(&token)?;
        if let I::Batch(args) = &invocation {
            if args.abort {
                let result = match &args.session_id {
                    Some(id) => self.batches.abort_in(id, workspace.root()).await,
                    None => Err("sessionId is required for abort".into()),
                };
                return Ok(WorkspaceResult {
                    source_workspace: Some(workspace.root().to_path_buf()),
                    workspace: logical,
                    value: result.map_or_else(R::BusinessError, R::Batch),
                });
            }
            if args.status_only
                && let Some(id) = &args.session_id
            {
                return Ok(WorkspaceResult {
                    source_workspace: Some(workspace.root().to_path_buf()),
                    workspace: logical,
                    value: self
                        .batches
                        .status_in(id, workspace.root())
                        .map_or_else(R::BusinessError, R::Batch),
                });
            }
        }
        let db = workspace.db();
        let progress = if matches!(&invocation, I::Index(_) | I::Batch(_)) {
            match (progress, self.telemetry.as_ref()) {
                (Some(upstream), Some(bus)) => {
                    let telemetry = bus.index_sink(logical.to_string_lossy().into_owned());
                    Some(Arc::new(move |event: crate::indexing::IndexEvent| {
                        upstream(event.clone());
                        telemetry(event);
                    }) as ProgressSink)
                }
                (None, Some(bus)) => Some(bus.index_sink(logical.to_string_lossy().into_owned())),
                (sink, None) => sink,
            }
        } else {
            progress
        };
        let result = match invocation {
            I::Version => R::Version,
            I::Index(a) => {
                let options = IndexOptions {
                    file_paths: a
                        .file_paths
                        .filter(|v| !v.is_empty())
                        .map(|paths| paths.into_iter().map(PathBuf::from).collect()),
                    incremental: a.incremental,
                    force_reindex: a.force_reindex,
                    lsp_path: a.lsp_path.filter(|s| !s.is_empty()).map(PathBuf::from),
                    ..Default::default()
                };
                let stats = workspace.index(options, token, progress).await?;
                self.workspaces.set_active(logical.clone());
                R::Index(stats)
            }
            I::Batch(a) => {
                if a.status_only {
                    R::Sessions(self.batches.list(workspace.root()))
                } else {
                    let options = IndexOptions {
                        exclude_patterns: a.exclude_patterns,
                        incremental: a.incremental,
                        force_reindex: a.full_scan,
                        reset: a.reset,
                        max_files_per_batch: usize::try_from(a.max_files_per_batch)
                            .unwrap_or(usize::MAX),
                        ..Default::default()
                    };
                    self.workspaces.set_active(logical.clone());
                    self.batches
                        .start(workspace.clone(), a.session_id, options, progress)
                        .await
                        .map_or_else(R::BusinessError, R::Batch)
                }
            }
            I::Search(a) => {
                let query = store::SearchRequest {
                    query: a.query.clone(),
                    entity_type: a.entity_type.clone(),
                    limit: a.limit,
                    var_type: a.var_type.clone(),
                    direction: a.direction.clone(),
                    pou_type: a.pou_type.clone(),
                    file_path: None,
                    case_sensitive: a.case_sensitive,
                    use_regex: a.use_regex,
                    mode: a.mode,
                };
                R::Search(a, db.search(query, token).await?)
            }
            I::References(a) => R::References(db.references(a.entity_name, token).await?),
            I::Calls(a, d) => R::Calls(db.call_hierarchy(a.entity_name, d, token).await?),
            I::Reset(force) => {
                if !force {
                    R::Reset(ResetResult {
                        success: false,
                        deleted_entities: 0,
                        deleted_relationships: 0,
                        message:
                            "WARNING: This will delete all graph data. Set force=true to confirm."
                                .into(),
                    })
                } else {
                    let counts = workspace.reset(token).await?;
                    R::Reset(ResetResult {
                        success: true,
                        deleted_entities: counts.deleted_entities,
                        deleted_relationships: counts.deleted_relationships,
                        message: format!(
                            "Graph reset complete. Deleted {} entities and {} relationships.",
                            counts.deleted_entities, counts.deleted_relationships
                        ),
                    })
                }
            }
            I::Health(mode, _) => R::Health(
                mode,
                Box::new(db.health_report(now_ms(), token).await?),
                workspace.last_stats(),
            ),
            I::VariableFlow(a) => R::VariableFlow(
                a.entity_name.clone(),
                db.variable_flow(a.entity_name, token).await?,
            ),
            I::FbInstances(a) => R::FbInstances(
                a.entity_name.clone(),
                db.fb_instances(a.entity_name, token).await?,
            ),
            I::CallChain(a, depth, limit) => R::CallChain(
                a.entity_name.clone(),
                depth,
                limit,
                db.call_chain(a.entity_name, depth, limit, token).await?,
            ),
            I::GlobalVars(name, limit, _) => R::Globals(
                name.clone(),
                limit,
                db.global_variables(name, limit, token).await?,
            ),
            I::Impact(a, limit) => R::Impact(
                a.entity_name.clone(),
                limit,
                db.impact_analysis(a.entity_name, limit, token).await?,
            ),
            I::Metrics(a) => {
                if a.mode == requests::MetricsMode::Hotspots {
                    R::Hotspots(
                        a.metric,
                        db.hotspots(a.metric, if a.limit == 0 { 10 } else { a.limit }, token)
                            .await?,
                    )
                } else {
                    let data = db
                        .pou_metrics(a.pou_name.clone(), a.file_path.clone(), a.limit, token)
                        .await?;
                    R::Metrics(a, data)
                }
            }
            I::StateMachine(name, _) => {
                R::StateMachine(name.clone(), db.fsm_candidates(name, token).await?)
            }
            I::DataFlow(a) => R::DataFlow(
                a.entity_name.clone(),
                db.data_flow(a.entity_name, token).await?,
            ),
            I::FileEntities(path, types, _) => {
                let stored = if Path::new(&path).is_absolute() {
                    PathBuf::from(&path)
                } else {
                    workspace.root().join(&path)
                };
                let stored = std::path::absolute(stored)?;
                let rows = db
                    .file_entities(
                        stored.to_string_lossy().into_owned(),
                        categories(types, true),
                        token,
                    )
                    .await?;
                R::FileEntities(path, rows)
            }
            I::Graph(limit, cursor, types, _) => R::Graph(
                db.graph_page(
                    store::GraphPageRequest {
                        limit,
                        cursor,
                        include_types: categories(types, false),
                    },
                    token,
                )
                .await?,
            ),
            I::Source(a) => {
                let entity = db
                    .entity_location(
                        a.entity_name.clone(),
                        a.entity_type.filter(|s| !s.is_empty()),
                        token.clone(),
                    )
                    .await?;
                let value = if let Some(entity) = entity {
                    let context = a.context_lines;
                    Some(
                        tokio::task::spawn_blocking(move || read_entity_source(entity, context))
                            .await??,
                    )
                } else {
                    None
                };
                ensure_active(&token)?;
                R::Source(a.entity_name, value)
            }
            I::Clones(min, scope, _) => R::Clones(db.clones(min, scope, token).await?),
            I::Export(args) => {
                let options = crate::export::ExportOptions {
                    vault_path: PathBuf::from(args.vault_path),
                    mode: if args.mode == requests::ExportMode::Full {
                        crate::export::ExportMode::Full
                    } else {
                        crate::export::ExportMode::Incremental
                    },
                    include_mermaid: args.include_mermaid,
                };
                R::Export(workspace.export(options, token).await?)
            }
        };
        Ok(WorkspaceResult {
            source_workspace: Some(workspace.root().to_path_buf()),
            workspace: logical,
            value: result,
        })
    }
}

fn ensure_active(token: &CancellationToken) -> Result<(), WorkspaceError> {
    if token.is_cancelled() {
        Err(StoreError::Cancelled.into())
    } else {
        Ok(())
    }
}

fn categories(types: Option<Vec<String>>, variables: bool) -> Vec<store::EntityCategory> {
    use store::EntityCategory as C;
    types
        .map(|types| {
            types
                .into_iter()
                .filter_map(|s| match s.as_str() {
                    "POU" => Some(C::Pou),
                    "TYPE" => Some(C::Type),
                    "VAR_GLOBAL" if variables => Some(C::VariableList),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_else(|| {
            if variables {
                vec![C::Pou, C::Type, C::VariableList]
            } else {
                vec![C::Pou, C::Type]
            }
        })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn read_entity_source(
    entity: store::EntityLocation,
    context: u64,
) -> Result<response::EntitySource, WorkspaceError> {
    let source =
        match crate::source::read_source_snapshot(Path::new(&entity.file_path), 4 * 1024 * 1024) {
            Ok(source) => source,
            Err(crate::source::SourceReadError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(response::EntitySource {
                    source: format!("// File not found: {}", entity.file_path),
                    start_line: entity.start_line.max(1) as usize,
                    end_line: entity.end_line.unwrap_or(entity.start_line).max(1) as usize,
                    entity,
                });
            }
            Err(error) => return Err(WorkspaceError::Operation(error.to_string())),
        };
    let lines = source.text().split('\n').collect::<Vec<_>>();
    let context = usize::try_from(context)
        .unwrap_or(usize::MAX)
        .min(lines.len());
    let declared_start = usize::try_from(entity.start_line.saturating_sub(1))
        .unwrap_or(0)
        .min(lines.len());
    let declared_end = usize::try_from(entity.end_line.unwrap_or(entity.start_line))
        .unwrap_or(0)
        .min(lines.len());
    let start = declared_start.saturating_sub(context);
    let end = declared_end
        .saturating_add(context)
        .min(lines.len())
        .max(start);
    Ok(response::EntitySource {
        entity,
        source: lines[start..end].join("\n"),
        start_line: start + 1,
        end_line: end,
    })
}
