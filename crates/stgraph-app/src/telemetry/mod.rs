mod events;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Write},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::{
    buildinfo,
    indexing::{IndexEvent, ProgressSink},
};
pub use events::{BuildInfo, EventDraft, RuntimeInfo};

pub const REPLAY_EVENTS: usize = 1_000;
pub const REPLAY_BYTES: usize = 4 * 1024 * 1024;
pub const PENDING_EVENTS: usize = 256;
pub const PENDING_BYTES: usize = 1024 * 1024;
pub const CLIENT_EVENTS: usize = 256;
pub const CLIENT_BYTES: usize = 1024 * 1024;
pub const EVENT_BYTES: usize = 64 * 1024;
pub const MAX_CLIENTS: usize = 32;
pub const MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum GapReason {
    ReplayOverflow,
    PendingOverflow,
    EventTooLarge,
}

impl GapReason {
    fn index(self) -> usize {
        match self {
            Self::ReplayOverflow => 0,
            Self::PendingOverflow => 1,
            Self::EventTooLarge => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct GapRange {
    first: u64,
    last: u64,
    reason: GapReason,
}

fn record_gap(gaps: &mut [Option<GapRange>; 3], first: u64, last: u64, reason: GapReason) {
    let gap = &mut gaps[reason.index()];
    if let Some(gap) = gap {
        gap.first = gap.first.min(first);
        gap.last = gap.last.max(last);
    } else {
        *gap = Some(GapRange {
            first,
            last,
            reason,
        });
    }
}

#[derive(Clone)]
struct StoredEvent {
    id: u64,
    json: Arc<str>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    ring: VecDeque<StoredEvent>,
    ring_bytes: usize,
    pending: VecDeque<StoredEvent>,
    pending_bytes: usize,
    losses: [Option<GapRange>; 3],
    pending_gaps: [Option<GapRange>; 3],
    clients: BTreeMap<u64, Arc<ClientInner>>,
    next_client: u64,
}

struct Inner {
    stream_id: String,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct Telemetry {
    inner: Arc<Inner>,
}

struct LimitedWriter {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for LimitedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::Error::other("Telemetry event exceeds its byte budget"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Telemetry {
    pub fn new() -> io::Result<Self> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let stream_id = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self {
            inner: Arc::new(Inner {
                stream_id,
                state: Mutex::new(State {
                    next_id: 1,
                    ..State::default()
                }),
            }),
        })
    }

    pub fn stream_id(&self) -> &str {
        &self.inner.stream_id
    }

    pub fn client_count(&self) -> usize {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clients
            .values()
            .filter(|client| !client.closed.is_cancelled())
            .count()
    }

    pub fn publish(&self, draft: EventDraft) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let id = state.next_id;
        state.next_id = state.next_id.saturating_add(1);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(u64::MAX as u128) as u64;
        let mut writer = LimitedWriter {
            bytes: Vec::new(),
            limit: EVENT_BYTES,
        };
        if serde_json::to_writer(
            &mut writer,
            &events::Event {
                id,
                ts,
                draft: &draft,
            },
        )
        .is_err()
        {
            record_gap(&mut state.losses, id, id, GapReason::EventTooLarge);
            record_gap(&mut state.pending_gaps, id, id, GapReason::EventTooLarge);
            return;
        }
        let event = StoredEvent {
            id,
            json: Arc::from(String::from_utf8(writer.bytes).expect("JSON serializer emits UTF-8")),
        };
        while state.ring.len() >= REPLAY_EVENTS
            || state.ring_bytes + event.json.len() > REPLAY_BYTES
        {
            if let Some(dropped) = state.ring.pop_front() {
                state.ring_bytes -= dropped.json.len();
                record_gap(
                    &mut state.losses,
                    dropped.id,
                    dropped.id,
                    GapReason::ReplayOverflow,
                );
            } else {
                break;
            }
        }
        state.ring_bytes += event.json.len();
        state.ring.push_back(event.clone());
        while state.pending.len() >= PENDING_EVENTS
            || state.pending_bytes + event.json.len() > PENDING_BYTES
        {
            if let Some(dropped) = state.pending.pop_front() {
                state.pending_bytes -= dropped.json.len();
                record_gap(
                    &mut state.pending_gaps,
                    dropped.id,
                    dropped.id,
                    GapReason::PendingOverflow,
                );
            } else {
                break;
            }
        }
        state.pending_bytes += event.json.len();
        state.pending.push_back(event);
    }

    pub fn server_started(&self, ui_port: u16) {
        self.publish(EventDraft::ServerStarted {
            schema_version: 2,
            pid: std::process::id(),
            ui_port,
            runtime: RuntimeInfo {
                kind: "rust".to_owned(),
                version: buildinfo::RUSTC.to_owned(),
                build: BuildInfo {
                    application_version: buildinfo::VERSION.to_owned(),
                    revision: buildinfo::REVISION.to_owned(),
                    target: buildinfo::TARGET.to_owned(),
                },
            },
        });
    }

    pub fn server_stopped(&self, reason: String) {
        self.publish(EventDraft::ServerStopped { reason });
    }

    pub fn index_sink(&self, workspace: String) -> ProgressSink {
        let bus = self.clone();
        Arc::new(move |event| match event {
            IndexEvent::Started { total_files } => {
                bus.publish(EventDraft::IndexStarted {
                    workspace: workspace.clone(),
                    total_files,
                });
            }
            IndexEvent::Stage {
                file,
                current,
                total,
                stage,
            } => {
                if stage == "preparing" {
                    bus.publish(EventDraft::IndexFileStarted {
                        file: file.clone(),
                        index: current,
                        total,
                    });
                }
                bus.publish(EventDraft::LspProgress {
                    file,
                    current,
                    total,
                    stage,
                });
            }
            IndexEvent::Diagnostic {
                file,
                line,
                severity,
                message,
            } => bus.publish(EventDraft::LspDiagnostic {
                file,
                line,
                severity: match severity {
                    Some(1) => "error",
                    Some(2) => "warning",
                    Some(4) => "hint",
                    _ => "info",
                }
                .to_owned(),
                message,
            }),
            IndexEvent::FileDone {
                file,
                entities,
                edges,
                index,
                total,
                duration_ms,
            } => bus.publish(EventDraft::IndexFileDone {
                file,
                index,
                total,
                entities,
                edges,
                duration_ms,
            }),
            IndexEvent::FileFailed {
                file,
                error,
                index,
                total,
            } => bus.publish(EventDraft::IndexFileFailed {
                file,
                error,
                index,
                total,
            }),
            IndexEvent::Progress { .. } => {}
            IndexEvent::StorageStats {
                pous,
                variables,
                types,
                relationships,
                files,
                db_bytes,
            } => bus.publish(EventDraft::SqliteStats {
                pous,
                variables,
                types,
                relationships,
                files,
                db_bytes,
            }),
            IndexEvent::Completed { stats } => {
                bus.publish(EventDraft::IndexDone {
                    workspace: workspace.clone(),
                    indexed_files: stats.indexed_files,
                    skipped_files: stats.skipped_files,
                    total_entities: stats.total_entities,
                    total_edges: stats.total_edges,
                    total_time_ms: stats.total_time,
                    errors: stats.errors,
                    aborted: stats.aborted,
                });
            }
        })
    }

    pub(crate) async fn run(self, stop: CancellationToken) {
        let mut interval = tokio::time::interval(Duration::from_millis(100));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {biased; () = stop.cancelled() => {self.flush();self.close_clients();break;}, _ = interval.tick() => self.flush()}
        }
    }

    pub(crate) fn flush(&self) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let pending = std::mem::take(&mut state.pending);
        state.pending_bytes = 0;
        let gaps = std::mem::take(&mut state.pending_gaps);
        if pending.is_empty() && gaps.iter().all(Option::is_none) {
            return;
        }
        for client in state.clients.values() {
            if client.closed.is_cancelled() {
                continue;
            }
            let mut queue = client
                .queue
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            for gap in gaps.iter().flatten() {
                if gap.last > queue.replay_ceiling {
                    let first = gap.first.max(queue.replay_ceiling.saturating_add(1));
                    record_gap(&mut queue.gaps, first, gap.last, gap.reason);
                }
            }
            for event in &pending {
                if event.id <= queue.replay_ceiling {
                    continue;
                }
                if queue.events.len() >= CLIENT_EVENTS
                    || queue.bytes + event.json.len() > CLIENT_BYTES
                {
                    client.closed.cancel();
                    queue.events.clear();
                    queue.bytes = 0;
                    break;
                }
                queue.bytes += event.json.len();
                queue.events.push_back(event.clone());
            }
            client.notify.notify_one();
        }
    }

    fn close_clients(&self) {
        let state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for client in state.clients.values() {
            client.closed.cancel();
        }
    }

    pub(crate) fn subscribe(&self) -> io::Result<Subscription> {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        state
            .clients
            .retain(|_, client| !client.closed.is_cancelled());
        if state.clients.len() >= MAX_CLIENTS {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Telemetry client limit reached",
            ));
        }
        state.next_client += 1;
        let id = state.next_client;
        let client = Arc::new(ClientInner {
            queue: Mutex::new(ClientQueue::default()),
            notify: Notify::new(),
            closed: CancellationToken::new(),
        });
        state.clients.insert(id, client.clone());
        drop(state);
        let subscription = Subscription {
            id,
            bus: self.clone(),
            client,
        };
        subscription.replay(None, 0);
        Ok(subscription)
    }
}

#[derive(Default)]
struct ClientQueue {
    events: VecDeque<StoredEvent>,
    bytes: usize,
    reset: bool,
    gaps: [Option<GapRange>; 3],
    replay: Option<(u64, u64)>,
    replay_ceiling: u64,
}

struct ClientInner {
    queue: Mutex<ClientQueue>,
    notify: Notify,
    closed: CancellationToken,
}

pub(crate) struct Subscription {
    id: u64,
    bus: Telemetry,
    client: Arc<ClientInner>,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ClientMessage {
    Replay {
        stream_id: Option<String>,
        #[serde(default)]
        since_id: u64,
    },
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum Control<'a> {
    TelemetryReset {
        schema_version: u8,
        stream_id: &'a str,
        reason: &'static str,
    },
    TelemetryGap {
        schema_version: u8,
        stream_id: &'a str,
        first_dropped_id: u64,
        last_dropped_id: u64,
        reason: GapReason,
        oldest_available_id: u64,
        newest_available_id: u64,
    },
}

impl Subscription {
    pub(crate) fn closed(&self) -> CancellationToken {
        self.client.closed.clone()
    }

    pub(crate) fn replay(&self, stream_id: Option<&str>, since_id: u64) {
        let state = self
            .bus
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut queue = self
            .client
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let changed = stream_id != Some(self.bus.stream_id());
        let since = if changed { 0 } else { since_id };
        let maximum = state.next_id.saturating_sub(1);
        queue.reset = changed;
        queue.events.clear();
        queue.bytes = 0;
        queue.gaps = [None; 3];
        for gap in state.losses.iter().flatten() {
            if gap.last > since {
                record_gap(
                    &mut queue.gaps,
                    gap.first.max(since.saturating_add(1)),
                    gap.last,
                    gap.reason,
                );
            }
        }
        let after = state
            .ring
            .front()
            .map_or(since, |event| since.max(event.id.saturating_sub(1)));
        queue.replay = Some((after, maximum));
        queue.replay_ceiling = maximum;
        self.client.notify.notify_one();
    }

    pub(crate) async fn next_message(&self) -> Option<String> {
        loop {
            let notified = self.client.notify.notified();
            if self.client.closed.is_cancelled() {
                return None;
            }
            if let Some(message) = self.try_next_message() {
                return Some(message);
            }
            tokio::select! {biased; () = self.client.closed.cancelled() => return None, () = notified => {}}
        }
    }

    fn try_next_message(&self) -> Option<String> {
        let state = self
            .bus
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut queue = self
            .client
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let stream_id = self.bus.stream_id();
        if std::mem::take(&mut queue.reset) {
            return serde_json::to_string(&Control::TelemetryReset {
                schema_version: 2,
                stream_id,
                reason: "stream_changed",
            })
            .ok();
        }
        if let Some((after, maximum)) = queue.replay
            && let Some(oldest) = state.ring.front().map(|event| event.id)
        {
            let until = oldest.saturating_sub(1).min(maximum);
            if until > after {
                record_gap(&mut queue.gaps, after + 1, until, GapReason::ReplayOverflow);
                queue.replay = Some((until, maximum));
            }
        }
        if let Some(index) = queue.gaps.iter().position(Option::is_some) {
            let gap = queue.gaps[index].take().unwrap();
            return serde_json::to_string(&Control::TelemetryGap {
                schema_version: 2,
                stream_id,
                first_dropped_id: gap.first,
                last_dropped_id: gap.last,
                reason: gap.reason,
                oldest_available_id: state.ring.front().map_or(state.next_id, |event| event.id),
                newest_available_id: state.ring.back().map_or(0, |event| event.id),
            })
            .ok();
        }
        let mut selected = Vec::new();
        let mut bytes = 128;
        if let Some((after, maximum)) = queue.replay {
            for event in state
                .ring
                .iter()
                .filter(|event| event.id > after && event.id <= maximum)
            {
                if selected.len() >= CLIENT_EVENTS || bytes + event.json.len() + 1 > MESSAGE_BYTES {
                    break;
                }
                bytes += event.json.len() + 1;
                selected.push(event.clone());
            }
            if let Some(last) = selected.last() {
                queue.replay = Some((last.id, maximum));
            } else {
                queue.replay = None;
            }
        }
        if selected.is_empty() && queue.replay.is_none() {
            while let Some(event) = queue.events.front() {
                if selected.len() >= CLIENT_EVENTS || bytes + event.json.len() + 1 > MESSAGE_BYTES {
                    break;
                }
                let event = queue.events.pop_front().unwrap();
                queue.bytes -= event.json.len();
                bytes += event.json.len() + 1;
                selected.push(event);
            }
        }
        if selected.is_empty() {
            return None;
        }
        let mut message = format!(
            "{{\"type\":\"events\",\"schemaVersion\":2,\"streamId\":\"{stream_id}\",\"events\":["
        );
        for (index, event) in selected.iter().enumerate() {
            if index != 0 {
                message.push(',');
            }
            message.push_str(&event.json);
        }
        message.push_str("]}");
        Some(message)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.bus
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clients
            .remove(&self.id);
    }
}
