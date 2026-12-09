use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_EVENTS: usize = 1_000;
pub const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, Serialize)]
pub struct Resource<T> {
    pub data: Option<T>,
    pub error: Option<String>,
    pub loading: bool,
    pub updated_at: Option<f64>,
    pub stale: bool,
    pub no_workspace: bool,
    pub revision: u64,
    pub scope_revision: u64,
}

impl<T> Default for Resource<T> {
    fn default() -> Self {
        Self {
            data: None,
            error: None,
            loading: false,
            updated_at: None,
            stale: false,
            no_workspace: false,
            revision: 0,
            scope_revision: 0,
        }
    }
}

impl<T> Resource<T> {
    pub(crate) fn begin(&mut self) {
        self.loading = true;
    }

    pub(crate) fn loaded(&mut self, data: T, now_ms: f64)
    where
        T: PartialEq,
    {
        if self.data.as_ref() != Some(&data) {
            self.revision = self.revision.wrapping_add(1);
        }
        self.data = Some(data);
        self.error = None;
        self.loading = false;
        self.updated_at = Some(now_ms);
        self.stale = false;
        self.no_workspace = false;
    }

    pub(crate) fn failed(&mut self, error: String, no_workspace: bool) {
        if no_workspace && !self.no_workspace {
            self.scope_revision = self.scope_revision.wrapping_add(1);
        }
        self.error = Some(error);
        self.loading = false;
        self.stale = self.data.is_some();
        self.no_workspace = no_workspace;
        if no_workspace {
            if self.data.is_some() {
                self.revision = self.revision.wrapping_add(1);
            }
            self.data = None;
            self.updated_at = None;
            self.stale = false;
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.loading = false;
        self.stale = self.data.is_some();
    }

    fn reset(&mut self) {
        let revision = self.revision.wrapping_add(1);
        let scope_revision = self.scope_revision.wrapping_add(1);
        *self = Self {
            revision,
            scope_revision,
            ..Self::default()
        };
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DashboardModel {
    pub telemetry: TelemetryState,
    pub graph: Resource<GraphSnapshot>,
    pub connectivity: Resource<Connectivity>,
    pub hotspots: Resource<Vec<Hotspot>>,
    pub probe: Resource<ServerHealth>,
    pub action: ActionState,
}

impl DashboardModel {
    pub fn actions_enabled(&self) -> bool {
        self.telemetry.connection.is_open()
            && self.action.pending.is_none()
            && !self.action.awaiting_progress
            && !self
                .telemetry
                .index_run
                .as_ref()
                .is_some_and(|run| run.status == RunStatus::Running)
    }

    pub(crate) fn invalidate(&mut self) {
        self.graph.invalidate();
        self.connectivity.invalidate();
        self.hotspots.invalidate();
    }

    pub(crate) fn reset_endpoint(&mut self) {
        self.telemetry = TelemetryState::default();
        self.action = ActionState::default();
        self.reset_workspace();
        self.probe.reset();
    }

    pub(crate) fn reset_workspace(&mut self) {
        self.graph.reset();
        self.connectivity.reset();
        self.hotspots.reset();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ConnectionState {
    #[default]
    Connecting,
    Open {
        since: f64,
    },
    Closed {
        reason: String,
    },
    Error {
        message: String,
    },
}

impl ConnectionState {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum IndexMode {
    Incremental,
    Full,
    Wipe,
}

impl IndexMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incremental => "incremental",
            Self::Full => "full",
            Self::Wipe => "wipe",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Action {
    Index(IndexMode),
    ExportObsidian,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum NoticeTone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActionNotice {
    pub tone: NoticeTone,
    pub message: String,
    pub retry: Option<Action>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ActionState {
    pub pending: Option<Action>,
    pub awaiting_progress: bool,
    pub progress_delayed: bool,
    pub notice: Option<ActionNotice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GraphSnapshot {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub omitted_edges: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub node_type: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub relation: String,
}

impl GraphSnapshot {
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        let nodes = value
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or("The server returned an invalid graph snapshot.")?;
        let edges = value
            .get("edges")
            .and_then(Value::as_array)
            .ok_or("The server returned an invalid graph snapshot.")?;
        let mut result = Self::default();
        let mut positions = HashMap::with_capacity(nodes.len());
        for node in nodes {
            let id = identifier(&node["id"])
                .ok_or("The graph contains an entity without a valid identifier.")?;
            let label = node["data"]["label"]
                .as_str()
                .ok_or("The graph contains an entity without a valid name.")?;
            let data = GraphNode {
                label: if label.is_empty() {
                    id.clone()
                } else {
                    label.to_owned()
                },
                node_type: node["data"]["type"]
                    .as_str()
                    .unwrap_or("UNKNOWN")
                    .to_owned(),
                id: id.clone(),
            };
            if let Some(&index) = positions.get(&id) {
                result.nodes[index] = data;
            } else {
                positions.insert(id, result.nodes.len());
                result.nodes.push(data);
            }
        }
        let mut edge_positions = HashMap::with_capacity(edges.len());
        for edge in edges {
            let source = identifier(&edge["source"])
                .ok_or("The graph contains a relationship without valid endpoints.")?;
            let target = identifier(&edge["target"])
                .ok_or("The graph contains a relationship without valid endpoints.")?;
            if !positions.contains_key(&source) || !positions.contains_key(&target) {
                result.omitted_edges += 1;
                continue;
            }
            let relation = edge["label"].as_str().unwrap_or("RELATED").to_owned();
            let id = identifier(&edge["id"]).unwrap_or_else(|| {
                serde_json::to_string(&[&source, &target, &relation]).unwrap_or_default()
            });
            let data = GraphEdge {
                id: id.clone(),
                source,
                target,
                relation,
            };
            if let Some(&index) = edge_positions.get(&id) {
                result.edges[index] = data;
            } else {
                edge_positions.insert(id, result.edges.len());
                result.edges.push(data);
            }
        }
        Ok(result)
    }
}

fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::String(value) if !value.is_empty() => Some(value.clone()),
        Value::Number(value) => value.as_f64().map(|value| value.to_string()),
        _ => None,
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connectivity {
    pub total_nodes: u64,
    pub isolated_nodes: u64,
    pub fb_count: u64,
    pub prg_count: u64,
}

impl Connectivity {
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        let result: Self = serde_json::from_value(value)
            .map_err(|_| "The server returned invalid connectivity data.")?;
        if result.isolated_nodes > result.total_nodes {
            return Err("The server returned invalid connectivity data.".to_owned());
        }
        Ok(result)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Hotspot {
    pub name: String,
    pub dependents_count: u64,
}

pub(crate) fn parse_hotspots(value: Value) -> Result<Vec<Hotspot>, String> {
    let mut rows: Vec<Hotspot> =
        serde_json::from_value(value).map_err(|_| "The server returned invalid reference data.")?;
    rows.truncate(10);
    rows.sort_by_key(|row| std::cmp::Reverse(row.dependents_count));
    Ok(rows)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ServerHealth {
    pub ok: bool,
    pub clients: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SqliteStats {
    pub pous: u64,
    pub variables: u64,
    pub types: u64,
    pub relationships: u64,
    pub files: u64,
    pub db_bytes: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub application_version: String,
    pub revision: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RuntimeInfo {
    pub kind: String,
    pub version: String,
    pub build: Option<BuildInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum RunStatus {
    Running,
    Completed,
    Failed,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IndexRun {
    pub workspace: String,
    pub total_files: u64,
    pub indexed_files: u64,
    pub skipped_files: u64,
    pub failed_files: u64,
    pub total_entities: u64,
    pub total_edges: u64,
    pub total_time_ms: f64,
    pub status: RunStatus,
    pub current_file: Option<String>,
    pub stage: Option<String>,
    pub aborted: bool,
    pub error: Option<String>,
}

impl IndexRun {
    pub fn progress(&self) -> f32 {
        if self.status == RunStatus::Completed {
            return 1.0;
        }
        if self.total_files == 0 {
            return 0.0;
        }
        let processed = self
            .indexed_files
            .saturating_add(self.skipped_files)
            .saturating_add(self.failed_files);
        (processed as f64 / self.total_files as f64).clamp(0.0, 1.0) as f32
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolCall {
    pub call_id: String,
    pub tool: String,
    pub started_at: f64,
    pub args_preview: String,
    pub duration_ms: Option<f64>,
    pub status: RunStatus,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    LspProgress,
    LspDiagnostic,
    SqliteStats,
    IndexStarted,
    IndexFileStarted,
    IndexFileDone,
    IndexFileFailed,
    IndexDone,
    IndexCompleted,
    IndexFailed,
    FileIndexed,
    ServerStarted,
    ServerStopped,
    ToolStarted,
    ToolCompleted,
    ToolFailed,
    Other(String),
}

impl Serialize for EventKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl EventKind {
    fn parse(value: &str) -> Self {
        match value {
            "lsp_progress" => Self::LspProgress,
            "lsp_diagnostic" => Self::LspDiagnostic,
            "sqlite_stats" => Self::SqliteStats,
            "index_started" => Self::IndexStarted,
            "index_file_started" => Self::IndexFileStarted,
            "index_file_done" => Self::IndexFileDone,
            "index_file_failed" => Self::IndexFileFailed,
            "index_done" => Self::IndexDone,
            "index_completed" => Self::IndexCompleted,
            "index_failed" => Self::IndexFailed,
            "file_indexed" => Self::FileIndexed,
            "server_started" => Self::ServerStarted,
            "server_stopped" => Self::ServerStopped,
            "tool_started" => Self::ToolStarted,
            "tool_completed" => Self::ToolCompleted,
            "tool_failed" => Self::ToolFailed,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::LspProgress => "lsp_progress",
            Self::LspDiagnostic => "lsp_diagnostic",
            Self::SqliteStats => "sqlite_stats",
            Self::IndexStarted => "index_started",
            Self::IndexFileStarted => "index_file_started",
            Self::IndexFileDone => "index_file_done",
            Self::IndexFileFailed => "index_file_failed",
            Self::IndexDone => "index_done",
            Self::IndexCompleted => "index_completed",
            Self::IndexFailed => "index_failed",
            Self::FileIndexed => "file_indexed",
            Self::ServerStarted => "server_started",
            Self::ServerStopped => "server_stopped",
            Self::ToolStarted => "tool_started",
            Self::ToolCompleted => "tool_completed",
            Self::ToolFailed => "tool_failed",
            Self::Other(kind) => kind,
        }
    }

    fn is_index_marker(&self) -> bool {
        matches!(
            self,
            Self::IndexStarted | Self::IndexDone | Self::IndexCompleted | Self::IndexFailed
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TelemetryEvent {
    pub id: u64,
    pub ts: f64,
    pub kind: EventKind,
    pub raw: String,
    #[serde(skip)]
    fields: EventFields,
}

#[derive(Clone, Debug, Default, Serialize)]
struct EventFields {
    workspace: Option<String>,
    file: Option<String>,
    stage: Option<String>,
    total_files: Option<u64>,
    total: Option<u64>,
    indexed_files: Option<u64>,
    skipped_files: Option<u64>,
    total_entities: Option<u64>,
    total_edges: Option<u64>,
    entities: Option<u64>,
    edges: Option<u64>,
    failed_files: Option<u64>,
    errors: Option<u64>,
    total_time_ms: Option<f64>,
    duration_ms: Option<f64>,
    duration: Option<f64>,
    aborted: bool,
    call_id: Option<String>,
    tool: Option<String>,
    args_preview: Option<String>,
    error: Option<String>,
    sqlite: Option<SqliteStats>,
    runtime: Option<RuntimeInfo>,
}

impl TelemetryEvent {
    fn parse(value: Value) -> Option<Self> {
        let id = event_id(value.get("id")?)?;
        let ts = value
            .get("ts")?
            .as_f64()
            .filter(|value| value.is_finite() && value.abs() <= 8.64e15)?;
        let kind = EventKind::parse(value.get("kind")?.as_str()?);
        let text = |name| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let count = |name| value.get(name).and_then(event_id);
        let time = |name| {
            value
                .get(name)
                .and_then(Value::as_f64)
                .filter(|number| number.is_finite() && *number >= 0.0)
        };
        let sqlite = if kind == EventKind::SqliteStats {
            serde_json::from_value(value.clone()).ok()
        } else {
            None
        };
        let runtime = if kind == EventKind::ServerStarted {
            parse_runtime(&value)
        } else {
            None
        };
        let fields = EventFields {
            workspace: text("workspace"),
            file: text("file"),
            stage: text("stage"),
            total_files: count("totalFiles"),
            total: count("total"),
            indexed_files: count("indexedFiles"),
            skipped_files: count("skippedFiles"),
            total_entities: count("totalEntities"),
            total_edges: count("totalEdges"),
            entities: count("entities"),
            edges: count("edges"),
            failed_files: count("failedFiles"),
            errors: count("errors"),
            total_time_ms: time("totalTimeMs"),
            duration_ms: time("durationMs"),
            duration: time("duration"),
            aborted: value
                .get("aborted")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            call_id: text("callId"),
            tool: text("tool"),
            args_preview: text("argsPreview"),
            error: text("error"),
            sqlite,
            runtime,
        };
        Some(Self {
            id,
            ts,
            kind,
            fields,
            raw: serde_json::to_string(&value).ok()?,
        })
    }
}

fn parse_runtime(value: &Value) -> Option<RuntimeInfo> {
    if value.get("schemaVersion").and_then(Value::as_u64) == Some(2) {
        let runtime = value.get("runtime")?;
        if runtime.get("kind")?.as_str()? != "rust" {
            return None;
        }
        let build = runtime.get("build");
        let field = |key| {
            build
                .and_then(|build| build.get(key))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or("unknown")
                .to_owned()
        };
        Some(RuntimeInfo {
            kind: "rust".to_owned(),
            version: runtime.get("version")?.as_str()?.to_owned(),
            build: Some(BuildInfo {
                application_version: field("applicationVersion"),
                revision: field("revision"),
                target: field("target"),
            }),
        })
    } else if value.get("schemaVersion").is_none() {
        Some(RuntimeInfo {
            kind: "bun".to_owned(),
            version: value.get("bunVersion")?.as_str()?.to_owned(),
            build: None,
        })
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TelemetryGap {
    pub stream_id: String,
    pub first_dropped_id: u64,
    pub last_dropped_id: u64,
    pub oldest_available_id: u64,
    pub newest_available_id: u64,
    pub reason: String,
}

enum ServerMessage {
    Events {
        stream_id: Option<String>,
        events: Vec<TelemetryEvent>,
    },
    Reset(String),
    Gap(TelemetryGap),
    Hello,
}

fn parse_message(text: &str) -> Option<ServerMessage> {
    if text.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let mut value: Value = serde_json::from_str(text).ok()?;
    match value.get("type")?.as_str()? {
        "events" => {
            let stream_id = if let Some(schema) = value.get("schemaVersion") {
                if schema.as_u64() != Some(2) {
                    return None;
                }
                Some(valid_stream(value.get("streamId")?)?.to_owned())
            } else {
                None
            };
            let raw = value.get_mut("events")?.as_array_mut()?;
            let events = std::mem::take(raw)
                .into_iter()
                .filter_map(TelemetryEvent::parse)
                .collect();
            Some(ServerMessage::Events { stream_id, events })
        }
        "telemetry_reset"
            if value.get("schemaVersion")?.as_u64()? == 2
                && value.get("reason")?.as_str()? == "stream_changed" =>
        {
            Some(ServerMessage::Reset(
                valid_stream(value.get("streamId")?)?.to_owned(),
            ))
        }
        "telemetry_gap" if value.get("schemaVersion")?.as_u64()? == 2 => {
            let gap = TelemetryGap {
                stream_id: valid_stream(value.get("streamId")?)?.to_owned(),
                first_dropped_id: event_id(value.get("firstDroppedId")?)?,
                last_dropped_id: event_id(value.get("lastDroppedId")?)?,
                oldest_available_id: event_id(value.get("oldestAvailableId")?)?,
                newest_available_id: event_id(value.get("newestAvailableId")?)?,
                reason: value.get("reason")?.as_str()?.to_owned(),
            };
            if gap.first_dropped_id > gap.last_dropped_id
                || !matches!(
                    gap.reason.as_str(),
                    "replay_overflow" | "pending_overflow" | "event_too_large"
                )
            {
                return None;
            }
            Some(ServerMessage::Gap(gap))
        }
        "hello" if value.get("serverVersion")?.is_string() => Some(ServerMessage::Hello),
        _ => None,
    }
}

fn valid_stream(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| {
        value.len() == 32
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn event_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .filter(|number| *number <= MAX_SAFE_INTEGER)
        .or_else(|| {
            value
                .as_f64()
                .filter(|number| {
                    number.is_finite()
                        && *number >= 0.0
                        && *number <= MAX_SAFE_INTEGER as f64
                        && number.fract() == 0.0
                })
                .map(|number| number as u64)
        })
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TelemetryState {
    pub events: VecDeque<TelemetryEvent>,
    pub connection: ConnectionState,
    pub index_run: Option<IndexRun>,
    pub sqlite: Option<SqliteStats>,
    pub tools: Vec<ToolCall>,
    pub runtime: Option<RuntimeInfo>,
    pub workspace: Option<String>,
    pub stream_id: Option<String>,
    pub last_gap: Option<TelemetryGap>,
    pub snapshot_version: u64,
    pub last_event_id: u64,
    pub last_index_event_id: u64,
    event_bytes: usize,
    awaiting_snapshot: bool,
}

impl TelemetryState {
    pub fn clear_events(&mut self) {
        self.events.clear();
        self.event_bytes = 0;
        self.last_event_id = 0;
        self.last_index_event_id = 0;
        self.index_run = None;
        self.tools.clear();
    }

    pub fn export_events(&self) -> String {
        let mut output = String::with_capacity(self.event_bytes + self.events.len() + 2);
        output.push('[');
        for (index, event) in self.events.iter().enumerate() {
            if index != 0 {
                output.push(',');
            }
            output.push_str(&event.raw);
        }
        output.push(']');
        output
    }

    pub(crate) fn connecting(&mut self) {
        self.connection = ConnectionState::Connecting;
        self.awaiting_snapshot = true;
    }

    pub(crate) fn replay_request(&self) -> String {
        let mut request = serde_json::json!({"type":"replay","sinceId":self.last_event_id});
        if let Some(stream) = &self.stream_id {
            request["streamId"] = Value::String(stream.clone());
        }
        request.to_string()
    }

    pub fn ingest(&mut self, text: &str) -> bool {
        let Some(message) = parse_message(text) else {
            return false;
        };
        match message {
            ServerMessage::Reset(stream) => self.reset_stream(Some(stream)),
            ServerMessage::Gap(gap) => {
                if self.stream_id.as_deref() != Some(gap.stream_id.as_str()) {
                    self.reset_stream(Some(gap.stream_id.clone()));
                }
                self.last_gap = Some(gap);
                self.snapshot_version = self.snapshot_version.wrapping_add(1);
            }
            ServerMessage::Events { stream_id, events } => {
                if self.stream_id != stream_id {
                    self.reset_stream(stream_id.clone());
                }
                if stream_id.is_some() {
                    self.awaiting_snapshot = false;
                }
                if self.awaiting_snapshot {
                    self.clear_events();
                }
                self.awaiting_snapshot = false;
                for event in events {
                    match self
                        .events
                        .binary_search_by_key(&event.id, |event| event.id)
                    {
                        Ok(index) => {
                            self.event_bytes -= self.events[index].raw.len();
                            self.event_bytes += event.raw.len();
                            self.events[index] = event;
                        }
                        Err(index) => {
                            self.event_bytes += event.raw.len();
                            self.events.insert(index, event);
                        }
                    }
                    while self.events.len() > MAX_EVENTS || self.event_bytes > MAX_EVENT_BYTES {
                        if let Some(event) = self.events.pop_front() {
                            self.event_bytes -= event.raw.len();
                        }
                    }
                }
                self.last_event_id = self.events.back().map_or(0, |event| event.id);
                self.derive();
            }
            ServerMessage::Hello => {}
        }
        true
    }

    fn reset_stream(&mut self, stream_id: Option<String>) {
        if self.stream_id != stream_id || stream_id.is_none() {
            self.clear_events();
            self.runtime = None;
            self.sqlite = None;
            self.workspace = None;
        }
        self.stream_id = stream_id;
        self.last_gap = None;
        self.awaiting_snapshot = false;
        self.snapshot_version = self.snapshot_version.wrapping_add(1);
    }

    fn derive(&mut self) {
        for event in &self.events {
            if let Some(runtime) = &event.fields.runtime {
                self.runtime = Some(runtime.clone());
            }
            if let Some(sqlite) = &event.fields.sqlite {
                self.sqlite = Some(sqlite.clone());
            }
            if let Some(workspace) = &event.fields.workspace {
                self.workspace = Some(workspace.clone());
            }
            if event.kind.is_index_marker() {
                self.last_index_event_id = event.id;
            }
        }
        self.index_run = derive_index_run(&self.events);
        self.tools = derive_tools(&self.events);
    }
}

fn derive_index_run(events: &VecDeque<TelemetryEvent>) -> Option<IndexRun> {
    let mut run = IndexRun {
        workspace: "Workspace not reported".to_owned(),
        total_files: 0,
        indexed_files: 0,
        skipped_files: 0,
        failed_files: 0,
        total_entities: 0,
        total_edges: 0,
        total_time_ms: 0.0,
        status: RunStatus::Running,
        current_file: None,
        stage: None,
        aborted: false,
        error: None,
    };
    let mut observed = false;
    let mut terminal = false;
    let mut total = None;
    let mut started = None;
    let mut last_time = 0.0;
    let mut terminal_time = None;
    let mut explicit_failure = false;
    for event in events {
        let fields = &event.fields;
        match event.kind {
            EventKind::IndexStarted => {
                observed = true;
                terminal = false;
                explicit_failure = false;
                total = fields.total_files;
                started = Some(event.ts);
                last_time = event.ts;
                terminal_time = None;
                run.workspace = fields
                    .workspace
                    .clone()
                    .unwrap_or_else(|| "Workspace not reported".to_owned());
                run.indexed_files = 0;
                run.skipped_files = 0;
                run.failed_files = 0;
                run.total_entities = 0;
                run.total_edges = 0;
                run.stage = None;
                run.current_file = None;
                run.error = None;
                run.aborted = false;
            }
            EventKind::IndexDone | EventKind::IndexCompleted | EventKind::IndexFailed => {
                observed = true;
                terminal = true;
                explicit_failure = event.kind == EventKind::IndexFailed;
                run.indexed_files = fields.indexed_files.unwrap_or(run.indexed_files);
                run.skipped_files = fields.skipped_files.unwrap_or(run.skipped_files);
                run.total_entities = fields.total_entities.unwrap_or(run.total_entities);
                run.total_edges = fields.total_edges.unwrap_or(run.total_edges);
                run.failed_files = run
                    .failed_files
                    .max(fields.failed_files.or(fields.errors).unwrap_or(0));
                run.aborted = fields.aborted;
                run.error = fields.error.clone();
                run.stage = None;
                run.current_file = None;
                total = fields.total_files.or(total);
                if started.is_none() {
                    run.workspace = fields.workspace.clone().unwrap_or(run.workspace);
                }
                last_time = event.ts;
                terminal_time = fields
                    .total_time_ms
                    .or(fields.duration_ms)
                    .or(fields.duration);
            }
            EventKind::IndexFileDone | EventKind::FileIndexed if !terminal => {
                observed = true;
                run.indexed_files = run.indexed_files.saturating_add(1);
                run.total_entities = run
                    .total_entities
                    .saturating_add(fields.entities.unwrap_or(0));
                run.total_edges = run.total_edges.saturating_add(fields.edges.unwrap_or(0));
                total = fields.total.or(total);
                last_time = event.ts;
                run.current_file = fields.file.clone();
            }
            EventKind::IndexFileFailed if !terminal => {
                observed = true;
                run.failed_files = run.failed_files.saturating_add(1);
                total = fields.total.or(total);
                last_time = event.ts;
                run.current_file = fields.file.clone();
            }
            EventKind::IndexFileStarted if !terminal => {
                observed = true;
                total = fields.total.or(total);
                last_time = event.ts;
                run.current_file = fields.file.clone();
            }
            EventKind::LspProgress if !terminal => {
                run.stage = fields.stage.clone();
                run.current_file = fields.file.clone();
            }
            _ => {}
        }
    }
    if !observed {
        return None;
    }
    let completed = run.indexed_files.saturating_add(run.skipped_files);
    run.total_files = total.unwrap_or_else(|| completed.saturating_add(run.failed_files));
    run.total_time_ms = terminal_time
        .unwrap_or_else(|| started.map_or(0.0, |started| (last_time - started).max(0.0)));
    run.status = if !terminal {
        RunStatus::Running
    } else if explicit_failure
        || run.aborted
        || run.failed_files > 0
        || total.is_some_and(|total| completed < total)
    {
        RunStatus::Failed
    } else {
        RunStatus::Completed
    };
    Some(run)
}

fn derive_tools(events: &VecDeque<TelemetryEvent>) -> Vec<ToolCall> {
    let mut rows: Vec<ToolCall> = Vec::new();
    let mut positions = HashMap::new();
    for event in events {
        if !matches!(
            event.kind,
            EventKind::ToolStarted | EventKind::ToolCompleted | EventKind::ToolFailed
        ) {
            continue;
        }
        let fields = &event.fields;
        let (Some(call_id), Some(tool)) = (&fields.call_id, &fields.tool) else {
            continue;
        };
        let duration = fields.duration_ms;
        let index = *positions.entry(call_id.as_str()).or_insert_with(|| {
            let index = rows.len();
            rows.push(ToolCall {
                call_id: call_id.clone(),
                tool: tool.clone(),
                started_at: event.ts - duration.unwrap_or(0.0),
                args_preview: String::new(),
                duration_ms: None,
                status: RunStatus::Running,
                error: None,
            });
            index
        });
        let row = &mut rows[index];
        row.tool.clone_from(tool);
        if event.kind == EventKind::ToolStarted {
            row.started_at = event.ts;
            row.args_preview = fields.args_preview.clone().unwrap_or_default();
        } else {
            row.duration_ms = duration;
            row.status = if event.kind == EventKind::ToolFailed {
                RunStatus::Failed
            } else {
                RunStatus::Completed
            };
            row.error = if row.status == RunStatus::Failed {
                Some(
                    fields
                        .error
                        .clone()
                        .unwrap_or_else(|| "(unknown error)".to_owned()),
                )
            } else {
                None
            };
        }
    }
    rows.sort_by(|a, b| b.started_at.total_cmp(&a.started_at));
    rows.truncate(50);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const STREAM_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const STREAM_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn event(id: u64, kind: &str, fields: Value) -> Value {
        let mut value = json!({"id":id,"ts":id * 1000,"kind":kind});
        value
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        value
    }

    fn ingest(state: &mut TelemetryState, stream: &str, events: Vec<Value>) {
        assert!(
            state.ingest(
                &json!({"type":"events","schemaVersion":2,"streamId":stream,"events":events})
                    .to_string()
            )
        );
    }

    #[test]
    fn replay_deduplicates_sorts_and_replaces_event_payloads() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![event(3, "other", json!({})), event(1, "other", json!({}))],
        );
        ingest(
            &mut state,
            STREAM_A,
            vec![
                event(2, "other", json!({})),
                event(3, "other", json!({"replacement":true})),
            ],
        );
        assert_eq!(
            state
                .events
                .iter()
                .map(|event| event.id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(state.events.back().unwrap().raw.contains("replacement"));
        assert_eq!(state.last_event_id, 3);
        assert_eq!(
            serde_json::from_str::<Value>(&state.replay_request()).unwrap(),
            json!({"type":"replay","sinceId":3,"streamId":STREAM_A})
        );
    }

    #[test]
    fn reconnect_preserves_current_stream_but_restart_resets_derived_state() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![event(
                100,
                "index_started",
                json!({"workspace":"first","totalFiles":1}),
            )],
        );
        state.connecting();
        ingest(
            &mut state,
            STREAM_A,
            vec![event(101, "index_file_done", json!({"entities":2}))],
        );
        assert_eq!(state.events.len(), 2);
        ingest(&mut state, STREAM_B, vec![event(1, "other", json!({}))]);
        assert_eq!(state.events.len(), 1);
        assert!(state.index_run.is_none());
        assert!(state.workspace.is_none());
        assert_eq!(state.last_event_id, 1);
    }

    #[test]
    fn repeated_stream_announcement_does_not_destroy_replay_history() {
        let mut state = TelemetryState::default();
        ingest(&mut state, STREAM_A, vec![event(1, "other", json!({}))]);
        assert!(state.ingest(&json!({"type":"telemetry_reset","schemaVersion":2,"streamId":STREAM_A,"reason":"stream_changed"}).to_string()));
        assert_eq!(state.events.len(), 1);
    }

    #[test]
    fn malformed_and_oversized_messages_do_not_mutate_state() {
        let mut state = TelemetryState::default();
        for message in [
            "not json".to_owned(),
            json!({"type":"events","schemaVersion":3,"streamId":STREAM_A,"events":[]}).to_string(),
            " ".repeat(MAX_MESSAGE_BYTES + 1),
        ] {
            assert!(!state.ingest(&message));
        }
        ingest(
            &mut state,
            STREAM_A,
            vec![
                json!({"id":-1,"ts":0,"kind":"other"}),
                json!({"id":1,"ts":9e15,"kind":"other"}),
                event(2, "future_kind", json!({"nested":[1,2]})),
            ],
        );
        assert_eq!(state.events.len(), 1);
        assert_eq!(state.events[0].kind.as_str(), "future_kind");
    }

    #[test]
    fn event_storage_is_bounded_by_count_and_serialized_bytes() {
        let mut state = TelemetryState::default();
        for id in 1..=MAX_EVENTS as u64 + 20 {
            ingest(&mut state, STREAM_A, vec![event(id, "other", json!({}))]);
        }
        assert_eq!(state.events.len(), MAX_EVENTS);
        assert_eq!(state.events.front().unwrap().id, 21);
        for id in 2000..2060 {
            ingest(
                &mut state,
                STREAM_A,
                vec![event(id, "other", json!({"text":"я".repeat(40000)}))],
            );
        }
        assert!(state.event_bytes <= MAX_EVENT_BYTES);
        assert!(state.events.len() < 60);
        assert_eq!(state.events.back().unwrap().id, 2059);
        assert!(
            serde_json::from_str::<Value>(&state.export_events())
                .unwrap()
                .is_array()
        );
    }

    #[test]
    fn gap_requests_snapshot_refresh_without_clearing_current_events() {
        let mut state = TelemetryState::default();
        ingest(&mut state, STREAM_A, vec![event(5, "other", json!({}))]);
        let version = state.snapshot_version;
        assert!(state.ingest(&json!({"type":"telemetry_gap","schemaVersion":2,"streamId":STREAM_A,"firstDroppedId":1,"lastDroppedId":4,"oldestAvailableId":5,"newestAvailableId":5,"reason":"replay_overflow"}).to_string()));
        assert_eq!(state.snapshot_version, version + 1);
        assert_eq!(state.events.len(), 1);
        assert_eq!(state.last_gap.as_ref().unwrap().last_dropped_id, 4);
    }

    #[test]
    fn file_failure_keeps_run_running_and_terminal_totals_are_authoritative() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![
                event(
                    1,
                    "index_started",
                    json!({"workspace":"project","totalFiles":3}),
                ),
                event(2, "index_file_failed", json!({"file":"bad.st","total":3})),
                event(3, "index_file_started", json!({"file":"next.st","total":3})),
            ],
        );
        assert_eq!(state.index_run.as_ref().unwrap().status, RunStatus::Running);
        assert_eq!(state.index_run.as_ref().unwrap().failed_files, 1);
        ingest(
            &mut state,
            STREAM_A,
            vec![event(
                4,
                "index_done",
                json!({"indexedFiles":1,"skippedFiles":1,"totalEntities":7,"totalEdges":4,"totalTimeMs":2500}),
            )],
        );
        let run = state.index_run.unwrap();
        assert_eq!(run.status, RunStatus::Failed);
        assert_eq!(
            (run.total_entities, run.total_edges, run.failed_files),
            (7, 4, 1)
        );
        assert_eq!(run.total_time_ms, 2500.0);
    }

    #[test]
    fn new_empty_incremental_run_clears_previous_failure_and_finishes() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![
                event(1, "index_started", json!({"totalFiles":20})),
                event(2, "index_failed", json!({"error":"Analyzer stopped"})),
                event(3, "index_started", json!({"totalFiles":0})),
                event(4, "index_done", json!({"indexedFiles":0,"skippedFiles":12})),
            ],
        );
        let run = state.index_run.unwrap();
        assert_eq!(run.status, RunStatus::Completed);
        assert_eq!(run.failed_files, 0);
        assert_eq!(run.progress(), 1.0);
    }

    #[test]
    fn partial_replay_keeps_reported_errors_and_abort_is_not_success() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![event(
                9,
                "index_done",
                json!({"workspace":"project","indexedFiles":4,"errors":2}),
            )],
        );
        let run = state.index_run.as_ref().unwrap();
        assert_eq!((run.total_files, run.failed_files), (6, 2));
        assert_eq!(run.status, RunStatus::Failed);
        ingest(
            &mut state,
            STREAM_B,
            vec![event(
                1,
                "index_done",
                json!({"indexedFiles":0,"aborted":true}),
            )],
        );
        assert_eq!(state.index_run.unwrap().status, RunStatus::Failed);
    }

    #[test]
    fn tools_join_by_call_id_and_survive_terminal_only_replay() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![
                event(
                    1,
                    "tool_started",
                    json!({"callId":"a","tool":"search","argsPreview":"query"}),
                ),
                event(
                    2,
                    "tool_completed",
                    json!({"callId":"a","tool":"search","durationMs":10}),
                ),
                event(
                    3,
                    "tool_failed",
                    json!({"callId":"b","tool":"index","durationMs":20,"error":"failure"}),
                ),
            ],
        );
        assert_eq!(state.tools.len(), 2);
        assert_eq!(state.tools[0].status, RunStatus::Failed);
        assert_eq!(state.tools[1].args_preview, "query");
        assert_eq!(state.tools[1].started_at, 1000.0);
    }

    #[test]
    fn graph_snapshot_deduplicates_and_omits_dangling_relationships() {
        let graph=GraphSnapshot::parse(json!({"nodes":[{"id":"a","data":{"label":"old"}},{"id":2,"data":{"label":"target","type":"PROGRAM"}},{"id":"a","data":{"label":"new","type":"FUNCTION_BLOCK"}}],"edges":[{"source":"a","target":2,"label":"CALLS"},{"source":"a","target":"missing"}]})).unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[0].label, "new");
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.omitted_edges, 1);
        assert!(GraphSnapshot::parse(json!({"nodes":[{"id":"a","data":{}}],"edges":[]})).is_err());
    }

    #[test]
    fn resource_distinguishes_stale_failure_empty_and_missing_workspace() {
        let mut resource = Resource::default();
        resource.loaded(GraphSnapshot::default(), 10.0);
        resource.begin();
        assert!(resource.loading && resource.data.is_some());
        resource.failed("Offline".to_owned(), false);
        assert!(resource.stale && resource.data.is_some() && !resource.loading);
        resource.failed("No active workspace".to_owned(), true);
        assert!(resource.no_workspace && resource.data.is_none() && !resource.stale);
    }

    #[test]
    fn endpoint_reset_never_reuses_previous_snapshot_revision() {
        let mut model = DashboardModel::default();
        model.graph.loaded(GraphSnapshot::default(), 10.0);
        let first = model.graph.revision;
        let scope = model.graph.scope_revision;
        model.graph.loaded(GraphSnapshot::default(), 11.0);
        assert_eq!(model.graph.revision, first);
        assert_eq!(model.graph.scope_revision, scope);
        model.reset_endpoint();
        assert!(model.graph.revision > first);
        assert!(model.graph.scope_revision > scope);
        let endpoint_scope = model.graph.scope_revision;
        model.graph.loaded(GraphSnapshot::default(), 12.0);
        assert!(model.graph.revision > first + 1);
        assert_eq!(model.graph.scope_revision, endpoint_scope);
    }

    #[test]
    fn missing_workspace_changes_scope_once_and_late_success_retains_the_new_scope() {
        let mut resource = Resource::default();
        resource.loaded(GraphSnapshot::default(), 10.0);
        let scope = resource.scope_revision;
        resource.failed("Offline".to_owned(), false);
        assert_eq!(resource.scope_revision, scope);
        resource.failed("No active workspace".to_owned(), true);
        let missing_scope = resource.scope_revision;
        assert!(missing_scope > scope);
        resource.failed("No active workspace".to_owned(), true);
        assert_eq!(resource.scope_revision, missing_scope);
        resource.loaded(GraphSnapshot::default(), 11.0);
        assert_eq!(resource.scope_revision, missing_scope);
    }

    #[test]
    fn reported_duration_does_not_replace_authoritative_tool_start() {
        let mut state = TelemetryState::default();
        ingest(
            &mut state,
            STREAM_A,
            vec![
                event(1, "tool_started", json!({"callId":"a","tool":"search"})),
                event(
                    2,
                    "tool_completed",
                    json!({"callId":"a","tool":"search","durationMs":5000}),
                ),
            ],
        );
        assert_eq!(state.tools[0].started_at, 1000.0);
        assert_eq!(state.tools[0].duration_ms, Some(5000.0));
    }
}
