use std::{
    collections::VecDeque,
    ops::ControlFlow,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use ewebsock::{WsEvent, WsMessage};
use serde_json::Value;

use crate::model::{
    Action, ActionNotice, ConnectionState, Connectivity, DashboardModel, GraphSnapshot,
    MAX_MESSAGE_BYTES, NoticeTone, ServerHealth, parse_hotspots,
};

const MAX_QUEUED_MESSAGES: usize = 64;
const MAX_QUEUED_BYTES: usize = 4 * 1024 * 1024;
const POLL_MESSAGES: usize = 32;
const POLL_BYTES: usize = 1024 * 1024;
const MAX_HTTP_BYTES: usize = 32 * 1024 * 1024;
const READ_TIMEOUT_MS: f64 = 15_000.0;
const PROBE_TIMEOUT_MS: f64 = 8_000.0;
const ACTION_TIMEOUT_MS: f64 = 15.0 * 60.0 * 1000.0;
const REFRESH_MS: f64 = 10_000.0;

#[derive(Default)]
struct SocketInbox {
    messages: VecDeque<WsEvent>,
    bytes: usize,
    overflow: bool,
    cancelled: bool,
}

impl SocketInbox {
    fn push(&mut self, event: WsEvent) -> ControlFlow<()> {
        if self.cancelled || self.overflow {
            return ControlFlow::Break(());
        }
        let bytes = message_size(&event);
        if bytes > MAX_MESSAGE_BYTES
            || self.messages.len() >= MAX_QUEUED_MESSAGES
            || bytes > MAX_QUEUED_BYTES.saturating_sub(self.bytes)
        {
            self.messages.clear();
            self.bytes = 0;
            self.overflow = true;
            return ControlFlow::Break(());
        }
        self.bytes += bytes;
        self.messages.push_back(event);
        ControlFlow::Continue(())
    }

    fn drain(&mut self) -> Vec<WsEvent> {
        let mut batch = Vec::new();
        let mut bytes = 0;
        while let Some(event) = self.messages.front() {
            let size = message_size(event);
            if batch.len() >= POLL_MESSAGES || (!batch.is_empty() && bytes + size > POLL_BYTES) {
                break;
            }
            bytes += size;
            self.bytes -= size;
            batch.push(self.messages.pop_front().unwrap());
        }
        batch
    }
}

fn message_size(event: &WsEvent) -> usize {
    match event {
        WsEvent::Message(WsMessage::Text(text) | WsMessage::Unknown(text))
        | WsEvent::Error(text) => text.len(),
        WsEvent::Message(
            WsMessage::Binary(bytes) | WsMessage::Ping(bytes) | WsMessage::Pong(bytes),
        ) => bytes.len(),
        WsEvent::Opened | WsEvent::Closed => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestKind {
    Graph,
    Connectivity,
    Hotspots,
    Probe,
    Action(Action),
}

impl RequestKind {
    fn index(self) -> usize {
        match self {
            Self::Graph => 0,
            Self::Connectivity => 1,
            Self::Hotspots => 2,
            Self::Probe => 3,
            Self::Action(_) => 4,
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Graph => "/api/graph/snapshot",
            Self::Connectivity => "/api/analytics/health",
            Self::Hotspots => "/api/analytics/hotspots",
            Self::Probe => "/healthz",
            Self::Action(Action::Index(_)) => "/api/actions/index",
            Self::Action(Action::ExportObsidian) => "/api/actions/obsidian",
        }
    }

    fn timeout(self) -> f64 {
        match self {
            Self::Probe => PROBE_TIMEOUT_MS,
            Self::Action(_) => ACTION_TIMEOUT_MS,
            _ => READ_TIMEOUT_MS,
        }
    }

    fn byte_limit(self) -> usize {
        match self {
            Self::Graph => MAX_HTTP_BYTES,
            Self::Probe => 64 * 1024,
            _ => MAX_MESSAGE_BYTES,
        }
    }
}

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

#[derive(Debug)]
struct HttpError {
    message: String,
    no_workspace: bool,
}

impl HttpError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            no_workspace: false,
        }
    }
}

type HttpResult = Result<HttpResponse, String>;
type HttpCell = Arc<Mutex<Option<HttpResult>>>;

struct HttpControl {
    cancelled: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    agent: Option<ureq::Agent>,
    #[cfg(target_arch = "wasm32")]
    abort: Option<web_sys::AbortController>,
}

impl HttpControl {
    fn cancel(&self) {
        if self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(agent) = &self.agent {
            agent.clone().shutdown();
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(abort) = &self.abort {
            abort.abort();
        }
    }
}

impl Drop for HttpControl {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Clone)]
struct ProgressMarker {
    stream_id: Option<String>,
    last_event_id: u64,
    last_timestamp: f64,
    since: f64,
}

struct PendingRequest {
    kind: RequestKind,
    endpoint_generation: u64,
    data_generation: u64,
    deadline: f64,
    timed_out: bool,
    result: HttpCell,
    control: HttpControl,
    marker: Option<ProgressMarker>,
}

#[derive(Default)]
struct RequestSlot {
    pending: Option<PendingRequest>,
    wanted: bool,
    next_refresh: Option<f64>,
}

pub struct Client {
    endpoint: String,
    websocket_url: String,
    context: egui::Context,
    socket: Option<Socket>,
    socket_inbox: Option<Arc<Mutex<SocketInbox>>>,
    connecting_since: Option<f64>,
    next_connect: Option<f64>,
    reconnect_attempt: u32,
    random: u64,
    socket_workers: Arc<AtomicUsize>,
    requests: [RequestSlot; 5],
    endpoint_generation: u64,
    data_generation: u64,
    observed_snapshot: u64,
    observed_index: u64,
    observed_workspace: Option<String>,
    awaiting_progress: Option<ProgressMarker>,
}

impl Client {
    pub fn new(base_url: &str, context: egui::Context) -> Result<Self, String> {
        let (endpoint, websocket_url) = endpoint_urls(base_url)?;
        Ok(Self {
            endpoint,
            websocket_url,
            context,
            socket: None,
            socket_inbox: None,
            connecting_since: None,
            next_connect: Some(0.0),
            reconnect_attempt: 0,
            random: 0x9e3779b97f4a7c15,
            socket_workers: Arc::new(AtomicUsize::new(0)),
            requests: std::array::from_fn(|_| RequestSlot::default()),
            endpoint_generation: 0,
            data_generation: 0,
            observed_snapshot: 0,
            observed_index: 0,
            observed_workspace: None,
            awaiting_progress: None,
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn poll(&mut self, model: &mut DashboardModel, now_ms: f64) {
        if !now_ms.is_finite() {
            return;
        }
        self.poll_socket(model, now_ms);
        let workspace_changed = model
            .telemetry
            .workspace
            .as_ref()
            .is_some_and(|workspace| self.observed_workspace.as_ref() != Some(workspace));
        if workspace_changed {
            model.reset_workspace();
            self.observed_workspace
                .clone_from(&model.telemetry.workspace);
        }
        if model.telemetry.snapshot_version != self.observed_snapshot
            || model.telemetry.last_index_event_id != self.observed_index
            || workspace_changed
        {
            self.observed_snapshot = model.telemetry.snapshot_version;
            self.observed_index = model.telemetry.last_index_event_id;
            self.invalidate_snapshots(model);
        }
        self.poll_requests(model, now_ms);
        self.check_progress(model, now_ms);
        if self.next_connect.is_some_and(|deadline| deadline <= now_ms) {
            self.open_socket(model, now_ms);
        }
        for kind in [
            RequestKind::Graph,
            RequestKind::Connectivity,
            RequestKind::Hotspots,
            RequestKind::Probe,
        ] {
            let slot = &self.requests[kind.index()];
            let due = slot.wanted || slot.next_refresh.is_some_and(|deadline| deadline <= now_ms);
            if due
                && slot.pending.is_none()
                && (kind == RequestKind::Probe || model.telemetry.connection.is_open())
            {
                self.start_request(model, kind, now_ms, None);
            }
        }
        self.schedule_wakeup(model, now_ms);
    }

    pub fn refresh_graph(&mut self, model: &mut DashboardModel, now_ms: f64) {
        self.requests[RequestKind::Graph.index()].wanted = true;
        self.poll(model, now_ms);
    }

    pub fn refresh_analytics(&mut self, model: &mut DashboardModel, now_ms: f64) {
        self.requests[RequestKind::Connectivity.index()].wanted = true;
        self.requests[RequestKind::Hotspots.index()].wanted = true;
        self.poll(model, now_ms);
    }

    pub fn probe(&mut self, model: &mut DashboardModel, now_ms: f64) {
        self.requests[RequestKind::Probe.index()].wanted = true;
        self.poll(model, now_ms);
    }

    pub fn reconnect(&mut self, model: &mut DashboardModel, now_ms: f64) {
        self.stop_socket();
        self.reconnect_attempt = 0;
        self.next_connect = Some(now_ms);
        model.telemetry.connecting();
        self.invalidate_snapshots(model);
        self.poll(model, now_ms);
    }

    pub fn set_endpoint(
        &mut self,
        model: &mut DashboardModel,
        base_url: &str,
        now_ms: f64,
    ) -> Result<(), String> {
        let (endpoint, websocket_url) = endpoint_urls(base_url)?;
        self.stop_socket();
        for slot in &mut self.requests {
            if let Some(pending) = &slot.pending {
                pending.control.cancel();
            }
            slot.wanted = false;
            slot.next_refresh = None;
        }
        self.endpoint = endpoint;
        self.websocket_url = websocket_url;
        self.endpoint_generation = self.endpoint_generation.wrapping_add(1);
        self.data_generation = self.data_generation.wrapping_add(1);
        self.observed_snapshot = 0;
        self.observed_index = 0;
        self.observed_workspace = None;
        self.awaiting_progress = None;
        model.reset_endpoint();
        self.requests[RequestKind::Probe.index()].wanted = true;
        self.reconnect(model, now_ms);
        Ok(())
    }

    pub fn run_action(
        &mut self,
        model: &mut DashboardModel,
        action: Action,
        now_ms: f64,
    ) -> Result<(), String> {
        if !model.actions_enabled() {
            return Err("Reconnect and wait for the current indexing request before starting another workspace action.".to_owned());
        }
        if self.requests[4].pending.is_some() {
            return Err(
                "The previous workspace request is still closing. Wait for it before retrying."
                    .to_owned(),
            );
        }
        let marker = ProgressMarker {
            stream_id: model.telemetry.stream_id.clone(),
            last_event_id: model.telemetry.last_event_id,
            last_timestamp: model
                .telemetry
                .events
                .back()
                .map_or(now_ms, |event| event.ts),
            since: now_ms,
        };
        model.action.pending = Some(action);
        model.action.awaiting_progress = false;
        model.action.progress_delayed = false;
        model.action.notice = Some(ActionNotice {
            tone: NoticeTone::Info,
            message: match action {
                Action::ExportObsidian => "Exporting the indexed workspace to Obsidian…",
                Action::Index(_) => "Starting workspace indexing…",
            }
            .to_owned(),
            retry: None,
        });
        self.start_request(model, RequestKind::Action(action), now_ms, Some(marker));
        self.context.request_repaint();
        Ok(())
    }

    fn invalidate_snapshots(&mut self, model: &mut DashboardModel) {
        self.data_generation = self.data_generation.wrapping_add(1);
        model.invalidate();
        for slot in &mut self.requests[..3] {
            slot.wanted = true;
            if let Some(pending) = &slot.pending {
                pending.control.cancel();
            }
        }
    }

    fn open_socket(&mut self, model: &mut DashboardModel, now_ms: f64) {
        if self.socket_workers.load(Ordering::Acquire) >= 4 {
            model.telemetry.connection = ConnectionState::Error {
                message: "Waiting for previous connection attempts to close before reconnecting."
                    .to_owned(),
            };
            self.next_connect = Some(now_ms + 1_000.0);
            return;
        }
        self.next_connect = None;
        self.connecting_since = Some(now_ms);
        model.telemetry.connecting();
        let inbox = Arc::new(Mutex::new(SocketInbox::default()));
        let callback_inbox = inbox.clone();
        let context = self.context.clone();
        let callback = Box::new(move |event| {
            let result = callback_inbox
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
            context.request_repaint();
            result
        });
        self.socket_inbox = Some(inbox);
        match Socket::connect(
            self.websocket_url.clone(),
            self.socket_workers.clone(),
            callback,
        ) {
            Ok(socket) => self.socket = Some(socket),
            Err(error) => self.socket_failed(model, error, now_ms),
        }
    }

    fn poll_socket(&mut self, model: &mut DashboardModel, now_ms: f64) {
        if self
            .connecting_since
            .is_some_and(|started| now_ms - started >= READ_TIMEOUT_MS)
        {
            self.socket_failed(
                model,
                "The telemetry connection timed out. Check that the MCP server is running."
                    .to_owned(),
                now_ms,
            );
            return;
        }
        let Some(inbox) = &self.socket_inbox else {
            return;
        };
        let (batch, overflow, remaining) = {
            let mut inbox = inbox.lock().unwrap_or_else(|error| error.into_inner());
            let batch = inbox.drain();
            (batch, inbox.overflow, !inbox.messages.is_empty())
        };
        if overflow {
            self.socket_failed(
                model,
                "The live event buffer filled up. Reconnecting to replay retained events."
                    .to_owned(),
                now_ms,
            );
            return;
        }
        for event in batch {
            match event {
                WsEvent::Opened => {
                    self.connecting_since = None;
                    self.reconnect_attempt = 0;
                    model.telemetry.connection = ConnectionState::Open { since: now_ms };
                    if let Some(socket) = &mut self.socket {
                        socket.send(model.telemetry.replay_request());
                    }
                    self.invalidate_snapshots(model);
                    self.requests[RequestKind::Probe.index()].wanted = true;
                }
                WsEvent::Message(WsMessage::Text(text)) => {
                    model.telemetry.ingest(&text);
                }
                WsEvent::Closed => {
                    self.stop_socket();
                    model.telemetry.connection = ConnectionState::Closed {
                        reason: "The server closed the connection.".to_owned(),
                    };
                    self.invalidate_snapshots(model);
                    self.schedule_reconnect(now_ms);
                    break;
                }
                WsEvent::Error(error) => {
                    self.socket_failed(model, error, now_ms);
                    break;
                }
                WsEvent::Message(_) => {}
            }
        }
        if remaining {
            self.context.request_repaint();
        }
    }

    fn socket_failed(&mut self, model: &mut DashboardModel, message: String, now_ms: f64) {
        self.stop_socket();
        model.telemetry.connection = ConnectionState::Error {
            message: message.chars().take(500).collect(),
        };
        self.invalidate_snapshots(model);
        self.schedule_reconnect(now_ms);
        self.context.request_repaint();
    }

    fn schedule_reconnect(&mut self, now_ms: f64) {
        self.reconnect_attempt = self.reconnect_attempt.saturating_add(1);
        self.random ^= now_ms.to_bits();
        let delay = reconnect_delay(self.reconnect_attempt, &mut self.random);
        self.next_connect = Some(now_ms + delay);
    }

    fn stop_socket(&mut self) {
        if let Some(inbox) = self.socket_inbox.take() {
            let mut inbox = inbox.lock().unwrap_or_else(|error| error.into_inner());
            inbox.cancelled = true;
            inbox.messages.clear();
            inbox.bytes = 0;
        }
        self.socket = None;
        self.connecting_since = None;
    }

    fn start_request(
        &mut self,
        model: &mut DashboardModel,
        kind: RequestKind,
        now_ms: f64,
        marker: Option<ProgressMarker>,
    ) {
        let slot = &mut self.requests[kind.index()];
        if slot.pending.is_some() {
            slot.wanted = true;
            return;
        }
        slot.wanted = false;
        slot.next_refresh = None;
        match kind {
            RequestKind::Graph => model.graph.begin(),
            RequestKind::Connectivity => model.connectivity.begin(),
            RequestKind::Hotspots => model.hotspots.begin(),
            RequestKind::Probe => model.probe.begin(),
            RequestKind::Action(_) => {}
        }
        let url = format!("{}{}", self.endpoint, kind.path());
        let mut request = match kind {
            RequestKind::Action(Action::Index(mode)) => ehttp::Request::post(
                url,
                serde_json::json!({"mode":mode.as_str()})
                    .to_string()
                    .into_bytes(),
            ),
            RequestKind::Action(Action::ExportObsidian) => ehttp::Request::post(url, Vec::new()),
            _ => ehttp::Request::get(url),
        };
        request.headers.insert("Accept", "application/json");
        request.headers.insert("Cache-Control", "no-cache");
        if matches!(kind, RequestKind::Action(_)) {
            request.headers.insert("Content-Type", "application/json");
        }
        request.timeout = Some(Duration::from_secs_f64(kind.timeout() / 1000.0));
        let result = Arc::new(Mutex::new(None));
        let control = launch_http(
            request,
            kind.byte_limit(),
            result.clone(),
            self.context.clone(),
        );
        slot.pending = Some(PendingRequest {
            kind,
            endpoint_generation: self.endpoint_generation,
            data_generation: self.data_generation,
            deadline: now_ms + kind.timeout(),
            timed_out: false,
            result,
            control,
            marker,
        });
    }

    fn poll_requests(&mut self, model: &mut DashboardModel, now_ms: f64) {
        for index in 0..self.requests.len() {
            let Some(pending) = &self.requests[index].pending else {
                continue;
            };
            let result = pending
                .result
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
            let current = pending.endpoint_generation == self.endpoint_generation
                && (index >= 3 || pending.data_generation == self.data_generation);
            if let Some(result) = result {
                let pending = self.requests[index].pending.take().unwrap();
                if current && !pending.timed_out {
                    self.finish_request(model, pending.kind, result, pending.marker, now_ms);
                }
                if index < 3 {
                    self.requests[index].next_refresh = Some(now_ms + REFRESH_MS);
                }
                self.context.request_repaint();
            } else if current && !pending.timed_out && now_ms >= pending.deadline {
                let pending = self.requests[index].pending.as_mut().unwrap();
                pending.timed_out = true;
                pending.control.cancel();
                let message = if matches!(pending.kind, RequestKind::Action(_)) {
                    "The server did not confirm the workspace action before the deadline. The accepted operation may still be running; check Activity before retrying."
                } else {
                    "The request timed out. Check that the MCP server is running, then retry."
                };
                apply_failure(model, pending.kind, HttpError::new(message));
                self.context.request_repaint();
            }
        }
    }

    fn finish_request(
        &mut self,
        model: &mut DashboardModel,
        kind: RequestKind,
        result: HttpResult,
        marker: Option<ProgressMarker>,
        now_ms: f64,
    ) {
        let result = result.map_err(HttpError::new).and_then(read_response);
        let result = result.and_then(|value| match kind {
            RequestKind::Graph => { model.graph.loaded(GraphSnapshot::parse(value).map_err(HttpError::new)?, now_ms); Ok(()) }
            RequestKind::Connectivity => { model.connectivity.loaded(Connectivity::parse(value).map_err(HttpError::new)?, now_ms); Ok(()) }
            RequestKind::Hotspots => { model.hotspots.loaded(parse_hotspots(value).map_err(HttpError::new)?, now_ms); Ok(()) }
            RequestKind::Probe => {
                let health: ServerHealth = serde_json::from_value(value).map_err(|_| HttpError::new("The server returned an invalid health response."))?;
                if !health.ok { return Err(HttpError::new("The HTTP server reported an unhealthy state.")); }
                model.probe.loaded(health, now_ms);
                Ok(())
            }
            RequestKind::Action(action) => {
                if value.get("ok").and_then(Value::as_bool) != Some(true) {
                    return Err(HttpError::new("The server did not confirm the action."));
                }
                model.action.pending = None;
                match action {
                    Action::ExportObsidian => {
                        let written = value.get("filesWritten").and_then(Value::as_u64).ok_or_else(|| HttpError::new("The export response did not include file counts."))?;
                        let skipped = value.get("filesSkipped").and_then(Value::as_u64).ok_or_else(|| HttpError::new("The export response did not include file counts."))?;
                        let location = value.get("vaultPath").and_then(Value::as_str).map_or(String::new(), |path| format!(" Saved to {path}."));
                        model.action.notice = Some(ActionNotice { tone: NoticeTone::Success, message: format!("Export complete: {written} files written, {skipped} unchanged.{location}"), retry: None });
                    }
                    Action::Index(_) => {
                        self.awaiting_progress = marker;
                        model.action.awaiting_progress = true;
                        model.action.progress_delayed = false;
                        model.action.notice = Some(ActionNotice { tone: NoticeTone::Info, message: "Index request accepted. Waiting for progress from the server…".to_owned(), retry: None });
                    }
                }
                self.invalidate_snapshots(model);
                Ok(())
            }
        });
        if let Err(error) = result {
            apply_failure(model, kind, error);
        }
    }

    fn check_progress(&mut self, model: &mut DashboardModel, now_ms: f64) {
        let Some(marker) = &self.awaiting_progress else {
            return;
        };
        let restarted = model.telemetry.stream_id != marker.stream_id;
        let newer = model.telemetry.events.iter().rev().find(|event| {
            matches!(
                event.kind,
                crate::model::EventKind::IndexStarted
                    | crate::model::EventKind::IndexDone
                    | crate::model::EventKind::IndexCompleted
                    | crate::model::EventKind::IndexFailed
            ) && (event.ts > marker.last_timestamp
                || (event.ts == marker.last_timestamp && event.id > marker.last_event_id))
        });
        if restarted || newer.is_some() {
            let message = if restarted {
                "The server restarted before indexing was confirmed. Check the workspace before starting another sync."
            } else if newer.is_some_and(|event| event.kind == crate::model::EventKind::IndexStarted)
            {
                "Indexing started. Progress is shown below."
            } else {
                "The indexing run has finished. Review its result below."
            };
            self.awaiting_progress = None;
            model.action.awaiting_progress = false;
            model.action.progress_delayed = false;
            model.action.notice = Some(ActionNotice {
                tone: NoticeTone::Info,
                message: message.to_owned(),
                retry: None,
            });
            self.context.request_repaint();
        } else if !model.action.progress_delayed && now_ms - marker.since >= READ_TIMEOUT_MS {
            model.action.progress_delayed = true;
            self.context.request_repaint();
        }
    }

    fn schedule_wakeup(&self, model: &DashboardModel, now_ms: f64) {
        let mut deadline = self.next_connect;
        let mut add = |value: f64| {
            deadline = Some(deadline.map_or(value, |current| current.min(value)));
        };
        if let Some(started) = self.connecting_since {
            add(started + READ_TIMEOUT_MS);
        }
        for (index, slot) in self.requests.iter().enumerate() {
            if let Some(pending) = &slot.pending {
                if !pending.timed_out
                    && pending.endpoint_generation == self.endpoint_generation
                    && (index >= 3 || pending.data_generation == self.data_generation)
                {
                    add(pending.deadline);
                }
            } else if index == 3 || model.telemetry.connection.is_open() {
                if slot.wanted {
                    add(now_ms);
                }
                if let Some(next) = slot.next_refresh {
                    add(next);
                }
            }
        }
        if let Some(marker) = &self.awaiting_progress
            && !model.action.progress_delayed
        {
            add(marker.since + READ_TIMEOUT_MS);
        }
        if let Some(deadline) = deadline {
            self.context.request_repaint_after(Duration::from_secs_f64(
                ((deadline - now_ms).max(10.0) / 1000.0).min(60.0),
            ));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop_socket();
    }
}

fn endpoint_urls(input: &str) -> Result<(String, String), String> {
    let url = url::Url::parse(input.trim())
        .map_err(|_| "Enter an HTTP or HTTPS server URL, including its port.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Use an HTTP or HTTPS server URL without embedded credentials.".to_owned());
    }
    let endpoint = url.origin().ascii_serialization();
    let websocket = format!(
        "{}://{}/ws",
        if url.scheme() == "https" { "wss" } else { "ws" },
        &endpoint[endpoint.find("://").unwrap() + 3..]
    );
    Ok((endpoint, websocket))
}

fn reconnect_delay(attempt: u32, random: &mut u64) -> f64 {
    *random ^= *random << 13;
    *random ^= *random >> 7;
    *random ^= *random << 17;
    if *random == 0 {
        *random = 0x9e3779b97f4a7c15;
    }
    let cap = (1_000u64.saturating_mul(1u64 << attempt.min(5))).min(30_000);
    (*random % cap) as f64
}

fn read_response(response: HttpResponse) -> Result<Value, HttpError> {
    let success = (200..300).contains(&response.status);
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| {
        HttpError::new(if success {
            "The server returned an unreadable response.".to_owned()
        } else {
            format!("The server returned HTTP {}.", response.status)
        })
    })?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        let lower = error.to_ascii_lowercase();
        if lower.contains("no active workspace") {
            return Err(HttpError {
                message: "Open a workspace in your MCP client, then try again.".to_owned(),
                no_workspace: true,
            });
        }
        if lower.contains("no db") || lower.contains("not initialized") {
            return Err(HttpError::new(
                "The workspace index is not ready. Index its ST files, then refresh.",
            ));
        }
        return Err(HttpError::new(error.chars().take(300).collect::<String>()));
    }
    if !success {
        return Err(HttpError::new(format!(
            "The server returned HTTP {}. Try again when it is available.",
            response.status
        )));
    }
    Ok(value)
}

fn apply_failure(model: &mut DashboardModel, kind: RequestKind, error: HttpError) {
    match kind {
        RequestKind::Graph => model.graph.failed(error.message, error.no_workspace),
        RequestKind::Connectivity => model.connectivity.failed(error.message, error.no_workspace),
        RequestKind::Hotspots => model.hotspots.failed(error.message, error.no_workspace),
        RequestKind::Probe => model.probe.failed(error.message, false),
        RequestKind::Action(action) => {
            model.action.pending = None;
            model.action.awaiting_progress = false;
            model.action.progress_delayed = false;
            model.action.notice = Some(ActionNotice {
                tone: NoticeTone::Error,
                message: error.message,
                retry: Some(action),
            });
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Socket(ewebsock::WsSender);

#[cfg(not(target_arch = "wasm32"))]
impl Socket {
    fn connect(
        url: String,
        workers: Arc<AtomicUsize>,
        callback: Box<dyn Fn(WsEvent) -> ControlFlow<()> + Send>,
    ) -> Result<Self, String> {
        struct Permit(Arc<AtomicUsize>);
        impl Drop for Permit {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }
        workers.fetch_add(1, Ordering::AcqRel);
        let permit = Permit(workers);
        let callback = Box::new(move |event| {
            let _permit = &permit;
            callback(event)
        });
        ewebsock::ws_connect(
            url,
            ewebsock::Options {
                max_incoming_frame_size: MAX_MESSAGE_BYTES,
                ..Default::default()
            },
            callback,
        )
        .map(Self)
    }

    fn send(&mut self, text: String) {
        self.0.send(WsMessage::Text(text));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn launch_http(
    request: ehttp::Request,
    limit: usize,
    result: HttpCell,
    context: egui::Context,
) -> HttpControl {
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel = cancelled.clone();
    let agent = native_agent(&request, cancelled.clone());
    let worker_agent = agent.clone();
    let output = Arc::downgrade(&result);
    let wake = context.clone();
    let spawned = std::thread::Builder::new()
        .name("stgraph-ui-http".to_owned())
        .spawn(move || {
            let response = native_http(request, limit, &cancel, &worker_agent);
            if let Some(output) = output.upgrade() {
                *output.lock().unwrap_or_else(|error| error.into_inner()) = Some(response);
                wake.request_repaint();
            }
        });
    if let Err(error) = spawned {
        *result.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(Err(format!("Could not start HTTP request: {error}")));
        context.request_repaint();
    }
    HttpControl {
        cancelled,
        agent: Some(agent),
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct OwnedResolver(Arc<AtomicBool>);

#[cfg(not(target_arch = "wasm32"))]
impl ureq::unversioned::resolver::Resolver for OwnedResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        _config: &ureq::config::Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        use std::net::ToSocketAddrs;
        if self.0.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Request superseded.",
            )
            .into());
        }
        let host = uri
            .scheme()
            .zip(uri.authority())
            .and_then(|(scheme, authority)| {
                ureq::unversioned::resolver::DefaultResolver::host_and_port(scheme, authority)
            })
            .ok_or(ureq::Error::HostNotFound)?;
        let mut addresses = self.empty();
        for address in host.to_socket_addrs()?.take(16) {
            addresses.push(address);
        }
        if addresses.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(addresses)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_agent(request: &ehttp::Request, cancelled: Arc<AtomicBool>) -> ureq::Agent {
    use ureq::unversioned::transport::{ConnectProxyConnector, Connector, RustlsConnector};

    #[expect(
        deprecated,
        reason = "The pinned ehttp transport uses the same ring provider."
    )]
    let provider = rustls::crypto::ring::default_provider();
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    let mut config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(request.timeout)
        .timeout_connect(Some(Duration::from_secs(15)))
        .tls_config(tls);
    let loopback = url::Url::parse(&request.url)
        .ok()
        .is_some_and(|url| match url.host() {
            Some(url::Host::Ipv4(address)) => address.is_loopback(),
            Some(url::Host::Ipv6(address)) => address.is_loopback(),
            Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            None => false,
        });
    if loopback {
        config = config.proxy(None);
    }
    ureq::Agent::with_parts(
        config.build(),
        ().chain(ConnectProxyConnector::default())
            .chain(native_io::TcpConnector(cancelled.clone()))
            .chain(RustlsConnector::default()),
        OwnedResolver(cancelled),
    )
}

#[cfg(not(target_arch = "wasm32"))]
mod native_io {
    use std::{
        io::{self, Read, Write},
        net::TcpStream,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    use ureq::unversioned::transport::{
        Buffers, ConnectionDetails, Connector, LazyBuffers, NextTimeout, ShutdownHandle, Transport,
    };

    const WAIT_INTERVAL: Duration = Duration::from_millis(10);

    fn check_cancel(cancelled: &AtomicBool) -> Result<(), ureq::Error> {
        if cancelled.load(Ordering::Acquire) {
            return Err(
                io::Error::new(io::ErrorKind::ConnectionAborted, "Request superseded.").into(),
            );
        }
        Ok(())
    }

    fn remaining(timeout: NextTimeout, started: Instant) -> Result<Option<Duration>, ureq::Error> {
        if timeout.after.is_not_happening() {
            return Ok(None);
        }
        let left = timeout.after.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(ureq::Error::Timeout(timeout.reason));
        }
        Ok(Some(left))
    }

    fn wait(timeout: NextTimeout, started: Instant) -> Result<(), ureq::Error> {
        let delay =
            remaining(timeout, started)?.map_or(WAIT_INTERVAL, |left| left.min(WAIT_INTERVAL));
        std::thread::park_timeout(delay);
        Ok(())
    }

    fn write_output(
        writer: &mut impl Write,
        output: &[u8],
        cancelled: &AtomicBool,
        timeout: NextTimeout,
    ) -> Result<(), ureq::Error> {
        let timeout = timeout.for_write();
        let started = Instant::now();
        let mut offset = 0;
        while offset < output.len() {
            check_cancel(cancelled)?;
            remaining(timeout, started)?;
            match writer.write(&output[offset..]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(written) => offset += written,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => wait(timeout, started)?,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
        }
        check_cancel(cancelled)
    }

    #[derive(Debug)]
    pub(super) struct TcpConnector(pub(super) Arc<AtomicBool>);

    impl<In: Transport> Connector<In> for TcpConnector {
        type Out = Box<dyn Transport>;

        fn connect(
            &self,
            details: &ConnectionDetails,
            chained: Option<In>,
        ) -> Result<Option<Self::Out>, ureq::Error> {
            check_cancel(&self.0)?;
            if let Some(transport) = chained {
                return Ok(Some(Box::new(transport)));
            }
            let started = match details.now {
                ureq::unversioned::transport::time::Instant::Exact(started) => started,
                _ => Instant::now(),
            };
            let mut last_error = ureq::Error::HostNotFound;
            for (index, address) in details.addrs.iter().enumerate() {
                check_cancel(&self.0)?;
                let addresses_left = (details.addrs.len() - index) as u32;
                let budget = remaining(details.timeout, started)?.map(|left| {
                    (left / addresses_left)
                        .max(Duration::from_millis(10))
                        .min(left)
                });
                let stream = match budget {
                    Some(budget) => TcpStream::connect_timeout(address, budget),
                    None => TcpStream::connect(address),
                };
                check_cancel(&self.0)?;
                remaining(details.timeout, started)?;
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(error) => {
                        last_error = if matches!(
                            error.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        ) {
                            ureq::Error::Timeout(ureq::Timeout::Connect)
                        } else {
                            error.into()
                        };
                        continue;
                    }
                };
                stream.set_nonblocking(true)?;
                if details.config.no_delay() {
                    stream.set_nodelay(true)?;
                }
                let stream = Arc::new(stream);
                (details.register_shutdown)(
                    Arc::downgrade(&stream) as std::sync::Weak<dyn ShutdownHandle>
                )?;
                return Ok(Some(Box::new(TcpTransport {
                    stream,
                    buffers: LazyBuffers::new(
                        details.config.input_buffer_size(),
                        details.config.output_buffer_size(),
                    ),
                    cancelled: self.0.clone(),
                })));
            }
            Err(last_error)
        }
    }

    #[derive(Debug)]
    struct TcpTransport {
        stream: Arc<TcpStream>,
        buffers: LazyBuffers,
        cancelled: Arc<AtomicBool>,
    }

    impl Transport for TcpTransport {
        fn buffers(&mut self) -> &mut dyn Buffers {
            &mut self.buffers
        }

        fn transmit_output(
            &mut self,
            amount: usize,
            timeout: NextTimeout,
        ) -> Result<(), ureq::Error> {
            write_output(
                &mut &*self.stream,
                &self.buffers.output()[..amount],
                &self.cancelled,
                timeout,
            )
        }

        fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
            let timeout = timeout.for_read();
            let started = Instant::now();
            loop {
                check_cancel(&self.cancelled)?;
                remaining(timeout, started)?;
                match (&*self.stream).read(self.buffers.input_append_buf()) {
                    Ok(amount) => {
                        check_cancel(&self.cancelled)?;
                        self.buffers.input_appended(amount);
                        return Ok(amount > 0);
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        wait(timeout, started)?
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error.into()),
                }
            }
        }

        fn is_open(&mut self) -> bool {
            !self.cancelled.load(Ordering::Acquire)
                && matches!(
                    self.stream.peek(&mut [0]),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock
                )
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        struct PartialWriter<'a> {
            bytes: Vec<u8>,
            calls: usize,
            cancel_after_first_write: Option<&'a AtomicBool>,
        }

        impl Write for PartialWriter<'_> {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.calls += 1;
                let amount = match self.calls {
                    1 => {
                        if let Some(cancelled) = self.cancel_after_first_write {
                            cancelled.store(true, Ordering::Release);
                        }
                        bytes.len().min(2)
                    }
                    2 => return Err(io::ErrorKind::WouldBlock.into()),
                    3 => return Err(io::ErrorKind::Interrupted.into()),
                    _ => bytes.len(),
                };
                self.bytes.extend_from_slice(&bytes[..amount]);
                Ok(amount)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        #[test]
        fn partial_write_retries_only_unsent_bytes_and_honors_cancellation() {
            for cancel_during_write in [false, true] {
                let cancelled = AtomicBool::new(false);
                let mut writer = PartialWriter {
                    bytes: Vec::new(),
                    calls: 0,
                    cancel_after_first_write: cancel_during_write.then_some(&cancelled),
                };
                let result = write_output(
                    &mut writer,
                    b"POST payload",
                    &cancelled,
                    NextTimeout {
                        after: Duration::from_secs(1).into(),
                        reason: ureq::Timeout::Global,
                        ..Default::default()
                    },
                );
                if cancel_during_write {
                    assert!(
                        matches!(result, Err(ureq::Error::Io(error)) if error.kind() == io::ErrorKind::ConnectionAborted)
                    );
                    assert_eq!(writer.bytes, b"PO");
                    assert_eq!(writer.calls, 1);
                } else {
                    result.unwrap();
                    assert_eq!(writer.bytes, b"POST payload");
                    assert_eq!(writer.calls, 4);
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_http(
    request: ehttp::Request,
    limit: usize,
    cancelled: &AtomicBool,
    agent: &ureq::Agent,
) -> HttpResult {
    use std::io::Read;
    if cancelled.load(Ordering::Acquire) {
        return Err("Request superseded.".to_owned());
    }
    let mut builder = ureq::http::Request::builder()
        .method(request.method.as_str())
        .uri(request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let request = builder
        .body(request.body)
        .map_err(|error| error.to_string())?;
    let mut response = agent.run(request).map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    let mut reader = response.body_mut().as_reader();
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err("Request superseded.".to_owned());
        }
        let size = reader.read(&mut chunk).map_err(|error| error.to_string())?;
        if cancelled.load(Ordering::Acquire) {
            return Err("Request superseded.".to_owned());
        }
        if size == 0 {
            break;
        }
        if size > limit.saturating_sub(bytes.len()) {
            return Err("The HTTP response exceeds the dashboard memory limit.".to_owned());
        }
        bytes.extend_from_slice(&chunk[..size]);
    }
    Ok(HttpResponse {
        status,
        body: bytes,
    })
}

#[cfg(target_arch = "wasm32")]
struct Socket {
    socket: web_sys::WebSocket,
    _opened: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    _message: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::MessageEvent)>,
    _error: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    _closed: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
}

#[cfg(target_arch = "wasm32")]
impl Socket {
    fn connect(
        url: String,
        _workers: Arc<AtomicUsize>,
        callback: Box<dyn Fn(WsEvent) -> ControlFlow<()> + Send>,
    ) -> Result<Self, String> {
        use std::rc::Rc;
        use wasm_bindgen::{JsCast, closure::Closure};
        let socket = web_sys::WebSocket::new(&url).map_err(js_error)?;
        let callback: Rc<dyn Fn(WsEvent) -> ControlFlow<()> + Send> = callback.into();
        let callback_open = callback.clone();
        let socket_open = socket.clone();
        let opened = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if callback_open(WsEvent::Opened).is_break() {
                let _ = socket_open.close();
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        let callback_message = callback.clone();
        let socket_message = socket.clone();
        let message = Closure::wrap(Box::new(move |event: web_sys::MessageEvent| {
            if let Some(text) = event.data().as_string()
                && callback_message(WsEvent::Message(WsMessage::Text(text))).is_break()
            {
                let _ = socket_message.close();
            }
        }) as Box<dyn FnMut(web_sys::MessageEvent)>);
        let callback_error = callback.clone();
        let error = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let _ = callback_error(WsEvent::Error(
                "The telemetry connection failed. Check that the server is running.".to_owned(),
            ));
        }) as Box<dyn FnMut(web_sys::Event)>);
        let closed = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let _ = callback(WsEvent::Closed);
        }) as Box<dyn FnMut(web_sys::Event)>);
        socket.set_onopen(Some(opened.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
        socket.set_onerror(Some(error.as_ref().unchecked_ref()));
        socket.set_onclose(Some(closed.as_ref().unchecked_ref()));
        Ok(Self {
            socket,
            _opened: opened,
            _message: message,
            _error: error,
            _closed: closed,
        })
    }

    fn send(&mut self, text: String) {
        let _ = self.socket.send_with_str(&text);
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

#[cfg(target_arch = "wasm32")]
fn js_error(error: wasm_bindgen::JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

#[cfg(target_arch = "wasm32")]
fn launch_http(
    request: ehttp::Request,
    limit: usize,
    result: HttpCell,
    context: egui::Context,
) -> HttpControl {
    let cancelled = Arc::new(AtomicBool::new(false));
    let abort = match web_sys::AbortController::new() {
        Ok(abort) => abort,
        Err(error) => {
            *result.lock().unwrap_or_else(|error| error.into_inner()) = Some(Err(js_error(error)));
            context.request_repaint();
            return HttpControl {
                cancelled,
                abort: None,
            };
        }
    };
    let cancel = cancelled.clone();
    let controller = abort.clone();
    let output = Arc::downgrade(&result);
    wasm_bindgen_futures::spawn_local(async move {
        let response = web_http(request, limit, &controller, &cancel).await;
        if let Some(output) = output.upgrade() {
            *output.lock().unwrap_or_else(|error| error.into_inner()) = Some(response);
            context.request_repaint();
        }
    });
    HttpControl {
        cancelled,
        abort: Some(abort),
    }
}

#[cfg(target_arch = "wasm32")]
async fn web_http(
    request: ehttp::Request,
    limit: usize,
    abort: &web_sys::AbortController,
    cancelled: &AtomicBool,
) -> HttpResult {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window().ok_or("The browser window is unavailable.")?;
    let timeout_abort = abort.clone();
    let timeout = Closure::wrap(Box::new(move || timeout_abort.abort()) as Box<dyn FnMut()>);
    let timeout_ms = request
        .timeout
        .unwrap_or(Duration::from_secs(15))
        .as_millis()
        .min(i32::MAX as u128) as i32;
    let timer = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            timeout.as_ref().unchecked_ref(),
            timeout_ms,
        )
        .map_err(js_error)?;
    let response: HttpResult = async {
        let options = web_sys::RequestInit::new();
        options.set_method(request.method.as_str());
        options.set_signal(Some(&abort.signal()));
        options.set_credentials(request.credentials.into());
        options.set_mode(request.mode.into());
        if !request.body.is_empty() {
            options.set_body(&js_sys::Uint8Array::from(request.body.as_slice()));
        }
        let fetch_request =
            web_sys::Request::new_with_str_and_init(&request.url, &options).map_err(js_error)?;
        for (name, value) in &request.headers {
            fetch_request.headers().set(name, value).map_err(js_error)?;
        }
        let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&fetch_request))
            .await
            .map_err(js_error)?
            .dyn_into()
            .map_err(js_error)?;
        let status = response.status();
        let body = response.body().ok_or("The HTTP response has no body.")?;
        let reader: web_sys::ReadableStreamDefaultReader = body
            .get_reader()
            .dyn_into()
            .map_err(|error: js_sys::Object| js_error(error.into()))?;
        let mut bytes = Vec::new();
        loop {
            if cancelled.load(Ordering::Acquire) {
                abort.abort();
                return Err("Request superseded.".to_owned());
            }
            let chunk = JsFuture::from(reader.read()).await.map_err(js_error)?;
            if js_sys::Reflect::get(&chunk, &JsValue::from_str("done"))
                .map_err(js_error)?
                .as_bool()
                == Some(true)
            {
                break;
            }
            let value =
                js_sys::Reflect::get(&chunk, &JsValue::from_str("value")).map_err(js_error)?;
            let chunk = js_sys::Uint8Array::new(&value);
            if chunk.length() as usize > limit.saturating_sub(bytes.len()) {
                abort.abort();
                return Err("The HTTP response exceeds the dashboard memory limit.".to_owned());
            }
            let start = bytes.len();
            bytes.resize(start + chunk.length() as usize, 0);
            chunk.copy_to(&mut bytes[start..]);
        }
        Ok(HttpResponse {
            status,
            body: bytes,
        })
    }
    .await;
    window.clear_timeout_with_handle(timer);
    drop(timeout);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphNode, IndexMode};
    use serde_json::json;

    fn response(status: u16, value: Value) -> HttpResponse {
        HttpResponse {
            status,
            body: value.to_string().into_bytes(),
        }
    }

    fn client() -> Client {
        Client::new("http://127.0.0.1:61131", egui::Context::default()).unwrap()
    }

    #[test]
    fn endpoints_preserve_https_and_ipv6_and_reject_credentials() {
        assert_eq!(
            endpoint_urls("https://example.test:444/path#graph").unwrap(),
            (
                "https://example.test:444".to_owned(),
                "wss://example.test:444/ws".to_owned()
            )
        );
        assert_eq!(
            endpoint_urls("http://[::1]:61131/").unwrap().1,
            "ws://[::1]:61131/ws"
        );
        assert!(endpoint_urls("file:///local").is_err());
        assert!(endpoint_urls("http://user:password@localhost").is_err());
    }

    #[test]
    fn socket_queue_has_byte_count_and_frame_bounds() {
        let mut inbox = SocketInbox::default();
        for _ in 0..MAX_QUEUED_MESSAGES {
            assert!(inbox.push(WsEvent::Opened).is_continue());
        }
        assert!(inbox.push(WsEvent::Opened).is_break());
        assert!(inbox.overflow && inbox.messages.is_empty());
        let mut inbox = SocketInbox::default();
        for _ in 0..4 {
            assert!(
                inbox
                    .push(WsEvent::Message(WsMessage::Text(
                        "x".repeat(MAX_MESSAGE_BYTES)
                    )))
                    .is_continue()
            );
        }
        assert!(
            inbox
                .push(WsEvent::Message(WsMessage::Text("x".to_owned())))
                .is_break()
        );
        let mut inbox = SocketInbox::default();
        assert!(
            inbox
                .push(WsEvent::Message(WsMessage::Text(
                    "x".repeat(MAX_MESSAGE_BYTES + 1)
                )))
                .is_break()
        );
    }

    #[test]
    fn socket_poll_budget_leaves_remaining_messages_queued() {
        let mut inbox = SocketInbox::default();
        for _ in 0..40 {
            let _ = inbox.push(WsEvent::Opened);
        }
        assert_eq!(inbox.drain().len(), POLL_MESSAGES);
        assert_eq!(inbox.messages.len(), 8);
        let mut inbox = SocketInbox::default();
        for _ in 0..3 {
            let _ = inbox.push(WsEvent::Message(WsMessage::Text("x".repeat(600_000))));
        }
        assert_eq!(inbox.drain().len(), 1);
        assert_eq!(inbox.bytes, 1_200_000);
    }

    #[test]
    fn reconnect_delay_is_jittered_and_capped() {
        let mut random = 7;
        let mut delays = Vec::new();
        for attempt in 1..100 {
            let delay = reconnect_delay(attempt, &mut random);
            assert!((0.0..30_000.0).contains(&delay));
            if attempt == 1 {
                assert!(delay < 2000.0);
            }
            delays.push(delay as u64);
        }
        delays.sort_unstable();
        delays.dedup();
        assert!(delays.len() > 90);
    }

    #[test]
    fn response_errors_are_not_presented_as_success() {
        assert!(read_response(response(500, json!({"ok":true}))).is_err());
        let error =
            read_response(response(400, json!({"error":"No active workspace"}))).unwrap_err();
        assert!(error.no_workspace);
        assert!(
            read_response(HttpResponse {
                status: 200,
                body: b"not json".to_vec()
            })
            .is_err()
        );
        assert!(read_response(response(200, json!({"error":"Broken"}))).is_err());
    }

    #[test]
    fn invalid_snapshot_preserves_data_and_marks_it_stale() {
        let mut client = client();
        let mut model = DashboardModel::default();
        model.graph.loaded(
            GraphSnapshot {
                nodes: vec![GraphNode {
                    id: "a".to_owned(),
                    label: "A".to_owned(),
                    node_type: "PROGRAM".to_owned(),
                }],
                ..Default::default()
            },
            1.0,
        );
        client.finish_request(
            &mut model,
            RequestKind::Graph,
            Ok(response(200, json!({"nodes":[]}))),
            None,
            2.0,
        );
        assert!(model.graph.stale);
        assert_eq!(model.graph.data.as_ref().unwrap().nodes.len(), 1);
        assert!(model.graph.error.is_some());
    }

    #[test]
    fn export_requires_authoritative_file_counts() {
        let mut client = client();
        let mut model = DashboardModel::default();
        client.finish_request(
            &mut model,
            RequestKind::Action(Action::ExportObsidian),
            Ok(response(200, json!({"ok":true}))),
            None,
            2.0,
        );
        assert_eq!(
            model.action.notice.as_ref().unwrap().tone,
            NoticeTone::Error
        );
        client.finish_request(
            &mut model,
            RequestKind::Action(Action::ExportObsidian),
            Ok(response(
                200,
                json!({"ok":true,"filesWritten":4,"filesSkipped":3,"vaultPath":"vault"}),
            )),
            None,
            3.0,
        );
        assert_eq!(
            model.action.notice.as_ref().unwrap().tone,
            NoticeTone::Success
        );
        assert!(
            model
                .action
                .notice
                .unwrap()
                .message
                .contains("4 files written, 3 unchanged")
        );
    }

    #[test]
    fn action_waits_for_new_progress_and_reports_delay() {
        let mut client = client();
        let mut model = DashboardModel::default();
        let stream = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        model.telemetry.ingest(&json!({"type":"events","schemaVersion":2,"streamId":stream,"events":[{"id":1,"ts":1000,"kind":"index_done","indexedFiles":1}]}).to_string());
        let marker = ProgressMarker {
            stream_id: Some(stream.to_owned()),
            last_event_id: 1,
            last_timestamp: 1000.0,
            since: 2000.0,
        };
        client.finish_request(
            &mut model,
            RequestKind::Action(Action::Index(IndexMode::Incremental)),
            Ok(response(200, json!({"ok":true}))),
            Some(marker),
            3000.0,
        );
        client.check_progress(&mut model, 18_000.0);
        assert!(model.action.awaiting_progress && model.action.progress_delayed);
        model.telemetry.ingest(&json!({"type":"events","schemaVersion":2,"streamId":stream,"events":[{"id":2,"ts":3000,"kind":"index_done","indexedFiles":0,"skippedFiles":1}]}).to_string());
        client.check_progress(&mut model, 18_001.0);
        assert!(!model.action.awaiting_progress && !model.action.progress_delayed);
    }

    #[test]
    fn stale_http_completion_cannot_replace_new_workspace_data() {
        let mut client = client();
        let mut model = DashboardModel::default();
        let result = Arc::new(Mutex::new(Some(Ok(response(
            200,
            json!({"nodes":[],"edges":[]}),
        )))));
        client.requests[0].pending = Some(PendingRequest {
            kind: RequestKind::Graph,
            endpoint_generation: 0,
            data_generation: 0,
            deadline: 500.0,
            timed_out: false,
            result,
            control: HttpControl {
                cancelled: Arc::new(AtomicBool::new(false)),
                #[cfg(not(target_arch = "wasm32"))]
                agent: None,
                #[cfg(target_arch = "wasm32")]
                abort: None,
            },
            marker: None,
        });
        client.data_generation = 1;
        client.poll_requests(&mut model, 10.0);
        assert!(model.graph.data.is_none());
        assert!(client.requests[0].pending.is_none());
    }

    #[test]
    fn workspace_identity_resets_same_ids_without_losing_same_workspace_refresh() {
        let mut client = client();
        client.next_connect = None;
        let mut model = DashboardModel::default();
        let graph = GraphSnapshot {
            nodes: vec![GraphNode {
                id: "shared-id".to_owned(),
                label: "Shared POU name".to_owned(),
                node_type: "PROGRAM".to_owned(),
            }],
            ..Default::default()
        };
        model.telemetry.workspace = Some("workspace-a".to_owned());
        client.poll(&mut model, 1.0);
        model.graph.loaded(graph.clone(), 2.0);
        let revision = model.graph.revision;
        let scope = model.graph.scope_revision;
        model.telemetry.last_index_event_id = 1;
        client.poll(&mut model, 3.0);
        assert_eq!(model.graph.data.as_ref(), Some(&graph));
        assert!(model.graph.stale);
        assert_eq!(model.graph.scope_revision, scope);
        model.graph.loaded(graph.clone(), 4.0);
        assert_eq!(model.graph.revision, revision);
        assert_eq!(model.graph.scope_revision, scope);

        model.telemetry.workspace = None;
        model.telemetry.snapshot_version += 1;
        client.poll(&mut model, 5.0);
        assert_eq!(model.graph.data.as_ref(), Some(&graph));
        assert!(model.graph.stale);
        assert_eq!(model.graph.scope_revision, scope);
        assert_eq!(client.observed_workspace.as_deref(), Some("workspace-a"));
        model.telemetry.workspace = Some("workspace-a".to_owned());
        model.telemetry.snapshot_version += 1;
        client.poll(&mut model, 6.0);
        assert_eq!(model.graph.scope_revision, scope);
        assert_eq!(model.graph.data.as_ref(), Some(&graph));

        let cancelled = Arc::new(AtomicBool::new(false));
        client.requests[0].pending = Some(PendingRequest {
            kind: RequestKind::Graph,
            endpoint_generation: client.endpoint_generation,
            data_generation: client.data_generation,
            deadline: 500.0,
            timed_out: false,
            result: Arc::new(Mutex::new(Some(Ok(response(
                200,
                json!({"nodes": [{"id": "shared-id", "data": {"label": "Shared POU name", "type": "PROGRAM"}}], "edges": []}),
            ))))),
            control: HttpControl {
                cancelled: cancelled.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                agent: None,
                #[cfg(target_arch = "wasm32")]
                abort: None,
            },
            marker: None,
        });
        model.telemetry.workspace = Some("workspace-b".to_owned());
        client.poll(&mut model, 7.0);
        assert!(model.graph.data.is_none());
        assert!(model.graph.scope_revision > scope);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(client.requests[0].pending.is_none());
        let next_scope = model.graph.scope_revision;
        model.graph.loaded(graph.clone(), 8.0);
        assert_eq!(model.graph.data, Some(graph));
        assert_eq!(model.graph.scope_revision, next_scope);
        assert!(model.graph.revision > revision);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn response_server(
        chunks: Vec<(Duration, &'static [u8])>,
    ) -> (
        String,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            sync::mpsc,
            time::Instant,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/healthz", listener.local_addr().unwrap());
        let (connected_tx, connected_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel();
        let task = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if Instant::now() >= deadline {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = [0; 1024];
            let _ = socket.read(&mut request);
            for (delay, bytes) in chunks {
                if stop_rx.recv_timeout(delay).is_ok() || socket.write_all(bytes).is_err() {
                    return;
                }
            }
            let _ = connected_tx.send(());
            let _ = stop_rx.recv_timeout(Duration::from_secs(3));
        });
        (url, connected_rx, stop_tx, task)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_http_deadline_includes_waiting_for_response_headers() {
        let (url, _connected, stop, server) = response_server(Vec::new());
        let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(1)));
        let cancelled = Arc::new(AtomicBool::new(false));
        let agent = native_agent(&request, cancelled.clone());
        let started = std::time::Instant::now();
        let result = native_http(request, 1024, &cancelled, &agent);
        let elapsed = started.elapsed();
        let _ = stop.send(());
        server.join().unwrap();
        assert!(result.unwrap_err().to_ascii_lowercase().contains("timeout"));
        assert!(elapsed < Duration::from_secs(2));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cancelling_native_http_interrupts_a_pending_header_read() {
        assert_native_cancellation(Vec::new());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cancelling_native_http_interrupts_a_partial_response_body() {
        use std::io::Read;

        let (url, _connected, stop, server) = response_server(vec![(
            Duration::ZERO,
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhello",
        )]);
        let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(30)));
        let cancelled = Arc::new(AtomicBool::new(false));
        let agent = native_agent(&request, cancelled.clone());
        let control = HttpControl {
            cancelled,
            agent: Some(agent.clone()),
        };
        let (reading_tx, reading_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let mut response = agent
                    .get(request.url)
                    .call()
                    .map_err(|error| error.to_string())?;
                let mut reader = response.body_mut().as_reader();
                let mut prefix = [0; 5];
                reader
                    .read_exact(&mut prefix)
                    .map_err(|error| error.to_string())?;
                let _ = reading_tx.send(prefix);
                reader
                    .read_exact(&mut [0; 5])
                    .map_err(|error| error.to_string())
            })();
            let _ = done_tx.send(result);
        });
        let prefix = reading_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        control.cancel();
        let result = done_rx.recv_timeout(Duration::from_secs(1));
        let _ = stop.send(());
        server.join().unwrap();
        worker.join().unwrap();
        assert_eq!(&prefix, b"hello");
        assert!(result.unwrap().is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn assert_native_cancellation(chunks: Vec<(Duration, &'static [u8])>) {
        let (url, connected, stop, server) = response_server(chunks);
        let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(30)));
        let cancelled = Arc::new(AtomicBool::new(false));
        let agent = native_agent(&request, cancelled.clone());
        let control = HttpControl {
            cancelled: cancelled.clone(),
            agent: Some(agent.clone()),
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = done_tx.send(native_http(request, 1024, &cancelled, &agent));
        });
        connected.recv_timeout(Duration::from_secs(1)).unwrap();
        control.cancel();
        let result = done_rx.recv_timeout(Duration::from_secs(1));
        let _ = stop.send(());
        server.join().unwrap();
        worker.join().unwrap();
        assert!(result.unwrap().is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_http_waits_for_delayed_headers_and_body_without_restarting_the_request() {
        let (url, _connected, stop, server) = response_server(vec![
            (
                Duration::from_millis(150),
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n",
            ),
            (Duration::from_millis(150), b"hello"),
        ]);
        let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(2)));
        let cancelled = Arc::new(AtomicBool::new(false));
        let agent = native_agent(&request, cancelled.clone());
        let result = native_http(request, 5, &cancelled, &agent);
        let _ = stop.send(());
        server.join().unwrap();
        let response = result.unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"hello");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn partial_response_headers_do_not_extend_the_global_deadline() {
        let (url, _connected, stop, server) = response_server(vec![
            (Duration::ZERO, b"HTTP/1.1 200 OK\r\nX-Slow: "),
            (Duration::from_millis(300), b"a"),
            (Duration::from_millis(300), b"b"),
            (Duration::from_millis(300), b"c"),
            (Duration::from_millis(300), b"\r\nContent-Length: 0\r\n\r\n"),
        ]);
        let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(1)));
        let cancelled = Arc::new(AtomicBool::new(false));
        let agent = native_agent(&request, cancelled.clone());
        let started = std::time::Instant::now();
        let result = native_http(request, 1024, &cancelled, &agent);
        let elapsed = started.elapsed();
        let _ = stop.send(());
        server.join().unwrap();
        assert!(result.unwrap_err().contains("timeout: global"));
        assert!(elapsed < Duration::from_secs(2));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_http_still_enforces_the_response_byte_limit() {
        for compressed in [false, true] {
            let (response, limit): (&[u8], usize) = if compressed {
                (b"HTTP/1.1 200 OK\r\nContent-Length: 29\r\nContent-Encoding: gzip\r\n\r\n\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\x03\x73\x74\x1c\x05\xa3\x60\x14\x0c\x77\x00\x00\x01\x2e\xa0\x51\xe8\x03\x00\x00", 64)
            } else {
                (b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello", 4)
            };
            let (url, _connected, stop, server) = response_server(vec![(Duration::ZERO, response)]);
            let request = ehttp::Request::get(url).with_timeout(Some(Duration::from_secs(1)));
            let cancelled = Arc::new(AtomicBool::new(false));
            let agent = native_agent(&request, cancelled.clone());
            let result = native_http(request, limit, &cancelled, &agent);
            let _ = stop.send(());
            server.join().unwrap();
            assert!(result.unwrap_err().contains("memory limit"));
        }
    }
}
