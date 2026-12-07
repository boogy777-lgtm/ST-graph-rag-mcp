use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub application_version: String,
    pub revision: String,
    pub target: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RuntimeInfo {
    pub kind: String,
    pub version: String,
    pub build: BuildInfo,
}

#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EventDraft {
    LspProgress {
        file: String,
        current: usize,
        total: usize,
        stage: String,
    },
    LspDiagnostic {
        file: String,
        line: u32,
        severity: String,
        message: String,
    },
    SqliteStats {
        pous: u64,
        variables: u64,
        types: u64,
        relationships: u64,
        files: u64,
        db_bytes: u64,
    },
    IndexStarted {
        workspace: String,
        total_files: usize,
    },
    IndexFileStarted {
        file: String,
        index: usize,
        total: usize,
    },
    IndexFileDone {
        file: String,
        index: usize,
        total: usize,
        entities: u64,
        edges: u64,
        duration_ms: u64,
    },
    IndexFileFailed {
        file: String,
        index: usize,
        total: usize,
        error: String,
    },
    IndexDone {
        workspace: String,
        indexed_files: usize,
        skipped_files: usize,
        total_entities: u64,
        total_edges: u64,
        total_time_ms: u64,
        errors: usize,
        aborted: bool,
    },
    WsClientConnected {
        remote: String,
    },
    WsClientDisconnected {
        remote: String,
    },
    ServerStarted {
        schema_version: u8,
        pid: u32,
        ui_port: u16,
        runtime: RuntimeInfo,
    },
    ServerStopped {
        reason: String,
    },
    ToolStarted {
        call_id: String,
        tool: String,
        args_preview: String,
    },
    ToolCompleted {
        call_id: String,
        tool: String,
        duration_ms: u64,
        ok: bool,
    },
    ToolFailed {
        call_id: String,
        tool: String,
        duration_ms: u64,
        ok: bool,
        error: String,
    },
}

#[derive(Serialize)]
pub(super) struct Event<'a> {
    pub id: u64,
    pub ts: u64,
    #[serde(flatten)]
    pub draft: &'a EventDraft,
}
