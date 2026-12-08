use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use egui::{Color32, RichText, Ui};
use serde::{Deserialize, Serialize};

use crate::inspect;
use crate::model::{
    Action, ConnectionState, DashboardModel, IndexMode, NoticeTone, Resource, RunStatus,
    TelemetryEvent,
};

#[derive(Debug)]
pub enum ViewAction {
    Reconnect,
    ProbeServer,
    RefreshConnectivity,
    RefreshHotspots,
    Run(Action),
    ExportEvents(String),
    OpenWorkspace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityMode {
    #[default]
    Tools,
    Raw,
}

struct PausedEvents {
    events: VecDeque<TelemetryEvent>,
    keys: HashSet<(u64, u64)>,
}

struct EventPayload {
    raw: String,
    pretty: String,
}

const MAX_PAYLOAD_CACHE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityViewState {
    pub mode: ActivityMode,
    pub query: String,
    pub kinds: BTreeSet<String>,
    #[serde(skip)]
    paused: Option<PausedEvents>,
    #[serde(skip)]
    raw_page: usize,
    #[serde(skip)]
    tools_page: usize,
    #[serde(skip)]
    previous_filter: Option<(String, BTreeSet<String>)>,
    #[serde(skip)]
    scroll_epoch: u64,
    #[serde(skip)]
    payloads: HashMap<(u64, u64), EventPayload>,
    #[serde(skip)]
    payload_bytes: usize,
}

impl ActivityViewState {
    fn pause(&mut self, events: &VecDeque<TelemetryEvent>) {
        self.paused = Some(PausedEvents {
            events: events.clone(),
            keys: events.iter().map(event_key).collect(),
        });
    }

    fn resume(&mut self) {
        self.paused = None;
        self.raw_page = 0;
        self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
    }

    fn clear_filters(&mut self) {
        self.query.clear();
        self.kinds.clear();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    pub fn raw_page(&self) -> usize {
        self.raw_page
    }

    pub fn pending_count(&self, events: &VecDeque<TelemetryEvent>) -> usize {
        self.paused.as_ref().map_or(0, |snapshot| {
            events
                .iter()
                .filter(|event| !snapshot.keys.contains(&event_key(event)))
                .count()
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceViewState {
    #[serde(skip)]
    confirm_wipe: bool,
    #[serde(skip)]
    focus_cancel: bool,
    #[serde(skip)]
    return_focus: Option<egui::Id>,
}

impl WorkspaceViewState {
    pub fn confirmation_open(&self) -> bool {
        self.confirm_wipe
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionViewState {
    #[serde(skip)]
    copy_status: String,
}

pub fn show_activity(
    ui: &mut Ui,
    state: &mut ActivityViewState,
    model: &DashboardModel,
) -> Vec<ViewAction> {
    let mut actions = Vec::new();
    let events = &model.telemetry.events;
    let online = model.telemetry.connection.is_open();
    ui.horizontal_wrapped(|ui| {
        if inspect::selectable(ui, state.mode == ActivityMode::Tools, "Tool calls").clicked() {
            state.mode = ActivityMode::Tools;
        }
        if inspect::selectable(ui, state.mode == ActivityMode::Raw, "Raw events").clicked() {
            state.mode = ActivityMode::Raw;
        }
        if state.mode == ActivityMode::Raw {
            let pending = state.pending_count(events);
            let pause_label = if state.paused.is_some() {
                if pending > 0 {
                    format!("Resume live · {pending} new")
                } else {
                    "Resume live".to_owned()
                }
            } else {
                "Pause updates".to_owned()
            };
            if inspect::button(ui, &pause_label).clicked() {
                if state.paused.is_some() {
                    state.resume();
                } else {
                    state.pause(events);
                }
            }
            let source = state
                .paused
                .as_ref()
                .map_or(events, |snapshot| &snapshot.events);
            let matching = matching_events(source, &state.query, &state.kinds);
            if enabled_button(ui, !matching.is_empty(), "Export JSON").clicked() {
                actions.push(ViewAction::ExportEvents(export_events(&matching)));
            }
        }
    });
    ui.add_space(8.0);
    let search_label = if state.mode == ActivityMode::Tools {
        "Search tool calls"
    } else {
        "Search raw events"
    };
    ui.label(search_label);
    inspect::text_edit(ui, &mut state.query, search_label);
    if !state.query.is_empty() && inspect::button(ui, "Clear activity search").clicked() {
        state.query.clear();
    }
    if state.mode == ActivityMode::Raw {
        let source = state
            .paused
            .as_ref()
            .map_or(events, |snapshot| &snapshot.events);
        let mut counts = BTreeMap::<&str, usize>::new();
        for event in source {
            *counts.entry(event.kind.as_str()).or_default() += 1;
        }
        let header = egui::CollapsingHeader::new("Event types")
            .id_salt("activity_event_kinds")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if inspect::button(ui, "Include all event types").clicked() {
                        state.kinds.clear();
                    }
                    for (kind, count) in counts {
                        let label = format!("{} ({count})", kind.replace('_', " "));
                        if inspect::selectable(ui, state.kinds.contains(kind), &label).clicked()
                            && !state.kinds.remove(kind)
                        {
                            state.kinds.insert(kind.to_owned());
                        }
                    }
                });
            });
        inspect::record(ui.ctx(), "Event types", &header.header_response);
        if state.paused.is_some() {
            warning(ui, "Snapshot paused. Resume to return to the live buffer.");
        }
    }
    if !online {
        warning(
            ui,
            "Live telemetry is disconnected. Retained values may be out of date.",
        );
    }
    if let Some(gap) = &model.telemetry.last_gap {
        warning(
            ui,
            &format!(
                "Telemetry is incomplete: events {}–{} were unavailable ({}). Available range: {}–{}.",
                gap.first_dropped_id,
                gap.last_dropped_id,
                gap.reason.replace('_', " "),
                gap.oldest_available_id,
                gap.newest_available_id
            ),
        );
    }
    let filters_changed = state
        .previous_filter
        .as_ref()
        .is_none_or(|(query, kinds)| query != &state.query || kinds != &state.kinds);
    if filters_changed {
        state.raw_page = 0;
        state.tools_page = 0;
        state.scroll_epoch = state.scroll_epoch.wrapping_add(1);
        state.previous_filter = Some((state.query.clone(), state.kinds.clone()));
    }
    ui.add_space(8.0);
    match state.mode {
        ActivityMode::Tools => tool_calls(ui, state, model),
        ActivityMode::Raw => raw_events(ui, state, model),
    }
    actions
}

fn tool_calls(ui: &mut Ui, state: &mut ActivityViewState, model: &DashboardModel) {
    let online = model.telemetry.connection.is_open();
    let query = state.query.trim().to_lowercase();
    let calls = &model.telemetry.tools;
    let rows: Vec<_> = calls
        .iter()
        .filter(|row| {
            query.is_empty()
                || [
                    row.tool.as_str(),
                    row.call_id.as_str(),
                    row.args_preview.as_str(),
                    row.error.as_deref().unwrap_or(""),
                    row.status.as_str(),
                    if row.status == RunStatus::Running && !online {
                        "awaiting confirmation unconfirmed"
                    } else {
                        ""
                    },
                ]
                .iter()
                .any(|value| value.to_lowercase().contains(&query))
        })
        .collect();
    if rows.is_empty() {
        if calls.is_empty() {
            empty_state(
                ui,
                "Ready for the next tool call",
                if online {
                    "Ask your MCP client to search, index or analyse ST code. Calls appear with their outcome and duration."
                } else {
                    "Tool activity appears when the MCP server reconnects and your client invokes a tool."
                },
            );
        } else {
            empty_state(
                ui,
                "No matching tool calls",
                "Search by tool name, arguments, status or error message.",
            );
            if inspect::button(ui, "Clear search").clicked() {
                state.query.clear();
            }
        }
        return;
    }
    let count = |status| rows.iter().filter(|row| row.status == status).count();
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} of {} calls · newest first",
            rows.len(),
            calls.len()
        ));
        ui.label(format!(
            "{} {}",
            count(RunStatus::Running),
            if online { "running" } else { "unconfirmed" }
        ));
        ui.label(format!("{} completed", count(RunStatus::Completed)));
        ui.label(format!("{} failed", count(RunStatus::Failed)));
    });
    let page_count = rows.len().div_ceil(50).max(1);
    state.tools_page = state.tools_page.min(page_count - 1);
    egui::ScrollArea::vertical()
        .id_salt(("tool_calls", state.scroll_epoch, state.tools_page))
        .max_height((ui.available_height() - 72.0).max(160.0))
        .show(ui, |ui| {
            for row in rows.iter().skip(state.tools_page * 50).take(50) {
                let status = match row.status {
                    RunStatus::Running if online => "Running",
                    RunStatus::Running => "Awaiting confirmation",
                    RunStatus::Completed => "Completed",
                    RunStatus::Failed => "Failed",
                };
                let duration = if row.status == RunStatus::Running {
                    "Duration pending".to_owned()
                } else {
                    row.duration_ms.map(format_duration).unwrap_or_else(|| "Duration not reported".to_owned())
                };
                let label = format!("{} · {status} · {duration}", row.tool);
                let header = egui::CollapsingHeader::new(RichText::new(&label).color(status_color(ui, row.status)))
                    .id_salt(("tool", &row.call_id, row.started_at.to_bits()))
                    .show(ui, |ui| {
                        ui.label(format_timestamp(row.started_at));
                        detail(ui, "Call ID", &row.call_id);
                        detail(ui, "Arguments preview", if row.args_preview.is_empty() { "Not available in retained telemetry." } else { &row.args_preview });
                        if let Some(error) = &row.error {
                            ui.strong("Error");
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        if row.status == RunStatus::Running && !online {
                            warning(ui, "The connection was interrupted before a completion event was received. The current call status is unknown.");
                        }
                    });
                inspect::record(ui.ctx(), &row.tool, &header.header_response);
                ui.weak(truncate(row.error.as_deref().filter(|value| !value.is_empty()).unwrap_or(&row.args_preview), 180));
                ui.separator();
            }
        });
    ui.horizontal_wrapped(|ui| {
        if enabled_button(ui, state.tools_page > 0, "Newer tool calls").clicked() {
            state.tools_page -= 1;
        }
        ui.label(format!("Page {} of {page_count}", state.tools_page + 1));
        if enabled_button(ui, state.tools_page + 1 < page_count, "Older tool calls").clicked() {
            state.tools_page += 1;
        }
    });
    ui.weak("Calls are correlated from retained start and completion events. This view does not show full tool results.");
}

fn raw_events(ui: &mut Ui, state: &mut ActivityViewState, model: &DashboardModel) {
    let live_events = &model.telemetry.events;
    let source = state
        .paused
        .as_ref()
        .map_or(live_events, |snapshot| &snapshot.events);
    let matching = matching_events(source, &state.query, &state.kinds);
    if matching.is_empty() {
        if source.is_empty() {
            empty_state(
                ui,
                "No telemetry yet",
                if model.telemetry.connection.is_open() {
                    "Run an MCP tool or start indexing. Events appear as the server reports them."
                } else {
                    "Connect to the running MCP server to receive indexing, diagnostic and tool events."
                },
            );
        } else {
            empty_state(
                ui,
                "No matching events",
                "Try a different search or include more event types.",
            );
            if inspect::button(ui, "Clear filters").clicked() {
                state.clear_filters();
            }
        }
        return;
    }
    ui.label(format!(
        "{} matching events · newest first · expand for full payload",
        matching.len()
    ));
    let page_count = matching.len().div_ceil(100).max(1);
    state.raw_page = state.raw_page.min(page_count - 1);
    egui::ScrollArea::vertical()
        .id_salt(("raw_events", state.scroll_epoch, state.raw_page))
        .max_height((ui.available_height() - 72.0).max(160.0))
        .show(ui, |ui| {
            for event in matching.iter().skip(state.raw_page * 100).take(100) {
                let kind = event.kind.as_str();
                let color = if kind.contains("failed") || kind == "server_stopped" {
                    ui.visuals().error_fg_color
                } else if kind.contains("diagnostic") || kind == "bus_overflow" {
                    ui.visuals().warn_fg_color
                } else {
                    ui.visuals().text_color()
                };
                let label = format!("{kind} · {} · #{}", format_timestamp(event.ts), event.id);
                let header = egui::CollapsingHeader::new(RichText::new(&label).color(color))
                    .id_salt(("event", event.id, event.ts.to_bits()))
                    .show(ui, |ui| {
                        let mut text =
                            cached_payload(&mut state.payloads, &mut state.payload_bytes, event);
                        let response = ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .font(egui::TextStyle::Monospace)
                                .desired_rows(10)
                                .desired_width(f32::INFINITY),
                        );
                        inspect::record(
                            ui.ctx(),
                            &format!("Full payload for {kind} event {}", event.id),
                            &response,
                        );
                    });
                inspect::record(
                    ui.ctx(),
                    &format!("{kind} event {}", event.id),
                    &header.header_response,
                );
                ui.weak(truncate(&event.raw, 200));
                ui.separator();
            }
        });
    let mut page = None;
    ui.horizontal_wrapped(|ui| {
        if enabled_button(ui, state.raw_page > 0, "Newer events").clicked() {
            page = Some(state.raw_page - 1);
        }
        ui.label(format!(
            "Page {} of {page_count} · 100 events per page",
            state.raw_page + 1
        ));
        if enabled_button(ui, state.raw_page + 1 < page_count, "Older events").clicked() {
            page = Some(state.raw_page + 1);
        }
    });
    if let Some(page) = page {
        if state.paused.is_none() {
            state.pause(live_events);
        }
        state.raw_page = page;
        state.scroll_epoch = state.scroll_epoch.wrapping_add(1);
    }
    ui.weak("Recent events retained in this session. Opening older pages pauses the view for inspection.");
}

pub fn show_workspace(
    ui: &mut Ui,
    state: &mut WorkspaceViewState,
    model: &DashboardModel,
) -> Vec<ViewAction> {
    let mut actions = Vec::new();
    let online = model.telemetry.connection.is_open();
    let enabled = model.actions_enabled();
    egui::ScrollArea::vertical().id_salt("workspace_overview").show(ui, |ui| {
        if !online {
            warning(ui, "Live updates are paused. Saved values may be out of date; workspace actions become available after reconnection.");
        }
        let stats = model.telemetry.sqlite.as_ref();
        let cards = [
            ("Indexed entities", stats.map(|stats| stats.pous), "Program units and data types"),
            ("Relationships", stats.map(|stats| stats.relationships), "Calls, types and inheritance"),
            ("Indexed files", stats.map(|stats| stats.files), "Source files in the saved graph"),
        ];
        if ui.available_width() >= 680.0 {
            ui.columns(3, |columns| {
                for (column, (label, value, hint)) in columns.iter_mut().zip(cards) {
                    statistic(column, label, value, hint);
                }
            });
        } else {
            for (label, value, hint) in cards {
                statistic(ui, label, value, hint);
            }
        }
        ui.weak(if model.telemetry.sqlite.is_some() { "Latest snapshot of the saved graph." } else { "Statistics appear when the server reports an indexed workspace." });
        ui.add_space(16.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.heading("Workspace actions");
            ui.label("Update the saved graph or export linked notes to the workspace’s Obsidian vault.");
            ui.horizontal_wrapped(|ui| {
                if enabled_button(ui, enabled, "Sync changed files").clicked() {
                    actions.push(ViewAction::Run(Action::Index(IndexMode::Incremental)));
                }
                if enabled_button(ui, enabled, "Re-index all files").clicked() {
                    actions.push(ViewAction::Run(Action::Index(IndexMode::Full)));
                }
                let response = enabled_button(ui, enabled, "Clear & rebuild");
                if response.clicked() {
                    state.confirm_wipe = true;
                    state.focus_cancel = true;
                    state.return_focus = Some(response.id);
                }
                if enabled_button(ui, enabled, "Export to Obsidian").clicked() {
                    actions.push(ViewAction::Run(Action::ExportObsidian));
                }
            });
            if model.action.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for the server response…");
                });
            }
            if let Some(notice) = &model.action.notice {
                let color = match notice.tone {
                    NoticeTone::Error => ui.visuals().error_fg_color,
                    NoticeTone::Success => success_color(ui),
                    NoticeTone::Info => ui.visuals().text_color(),
                };
                ui.colored_label(color, &notice.message);
                if let Some(retry) = notice.retry
                    && enabled_button(ui, enabled, "Try again").clicked()
                {
                    if retry == Action::Index(IndexMode::Wipe) {
                        state.confirm_wipe = true;
                        state.focus_cancel = true;
                    } else {
                        actions.push(ViewAction::Run(retry));
                    }
                }
            }
            if model.action.awaiting_progress {
                ui.label("Index request accepted. Waiting for progress from the server…");
                if model.action.progress_delayed {
                    warning(ui, "Progress has not arrived yet. Keep the server running and reconnect telemetry to check the accepted request.");
                }
            }
        });
        ui.add_space(16.0);
        if let Some(run) = &model.telemetry.index_run {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                let title = match run.status {
                    RunStatus::Running => "Indexing",
                    RunStatus::Completed => "Indexing complete",
                    RunStatus::Failed if run.aborted => "Indexing stopped",
                    RunStatus::Failed if run.failed_files > 0 => "Finished with file errors",
                    RunStatus::Failed => "Indexing failed",
                };
                ui.heading(title);
                ui.label(&run.workspace);
                if run.total_files > 0 {
                    let response = ui.add(egui::ProgressBar::new(run.progress()).show_percentage());
                    inspect::record(ui.ctx(), "Indexing progress", &response);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} indexed", run.indexed_files));
                    ui.label(format!("{} unchanged", run.skipped_files));
                    ui.label(format!("{} failed", run.failed_files));
                    ui.label(format!("{} total files", run.total_files));
                    ui.label(format_duration(run.total_time_ms));
                });
                if let Some(file) = &run.current_file {
                    detail(ui, "Current file", file);
                }
                if let Some(stage) = &run.stage {
                    detail(ui, "Analyzer stage", stage);
                }
                if let Some(error) = &run.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if run.status == RunStatus::Running && !online {
                    warning(ui, "The last reported run was active. Its current status is unconfirmed until telemetry reconnects.");
                }
            });
            ui.add_space(16.0);
        }
        connectivity(ui, model, &mut actions);
        ui.add_space(16.0);
        hotspots(ui, model, &mut actions);
    });
    if state.confirm_wipe {
        let mut close = false;
        let context = ui.ctx().clone();
        let dialog = egui::Modal::new(egui::Id::unique("confirm_clear_rebuild")).show(&context, |ui| {
            ui.set_max_width(440.0_f32.min(ui.ctx().content_rect().width() - 40.0));
            ui.heading("Clear and rebuild the graph?");
            ui.label("This removes the active workspace’s saved graph and indexes every source file again. Your source files are not deleted.");
            if let Some(workspace) = &model.telemetry.workspace {
                detail(ui, "Last reported workspace", workspace);
            }
            if !enabled {
                warning(ui, "The workspace is busy or disconnected. Wait for it to become available before rebuilding.");
            }
            ui.horizontal_wrapped(|ui| {
                let cancel = inspect::button(ui, "Keep current graph");
                if state.focus_cancel {
                    cancel.request_focus();
                    state.focus_cancel = false;
                }
                close |= cancel.clicked();
                if enabled_button(ui, enabled, "Clear & rebuild graph").clicked() {
                    actions.push(ViewAction::Run(Action::Index(IndexMode::Wipe)));
                    close = true;
                }
            });
        });
        if dialog.should_close() || close {
            state.confirm_wipe = false;
            if let Some(id) = state.return_focus.take() {
                context.memory_mut(|memory| memory.request_focus(id));
            }
        }
    }
    actions
}

fn connectivity(ui: &mut Ui, model: &DashboardModel, actions: &mut Vec<ViewAction>) {
    let online = model.telemetry.connection.is_open();
    let resource = &model.connectivity;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Graph connectivity");
            if enabled_button(ui, online && !resource.loading, "Refresh graph connectivity").clicked() {
                actions.push(ViewAction::RefreshConnectivity);
            }
        });
        ui.label("POUs with at least one recorded relationship.");
        resource_status(ui, resource, online, "graph connectivity");
        if let Some(data) = &resource.data {
            if data.total_nodes == 0 {
                empty_state(ui, "No POUs indexed", "Index the workspace to see how its program units are connected.");
            } else {
                let connected = data.total_nodes.saturating_sub(data.isolated_nodes);
                let ratio = connected as f32 / data.total_nodes as f32;
                ui.label(RichText::new(format!("{:.0}% connected", ratio * 100.0)).size(26.0).strong());
                ui.add(egui::ProgressBar::new(ratio));
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{connected} connected POUs"));
                    ui.label(format!("{} without relationships", data.isolated_nodes));
                    ui.label(format!("{} function blocks", data.fb_count));
                    ui.label(format!("{} programs", data.prg_count));
                });
                ui.weak("A POU without recorded relationships can be intentional. Connectivity alone does not establish code quality.");
            }
        }
    });
}

fn hotspots(ui: &mut Ui, model: &DashboardModel, actions: &mut Vec<ViewAction>) {
    let online = model.telemetry.connection.is_open();
    let resource = &model.hotspots;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Most referenced entities");
            if enabled_button(ui, online && !resource.loading, "Refresh most referenced entities").clicked() {
                actions.push(ViewAction::RefreshHotspots);
            }
        });
        ui.label("Up to 10 entities, ranked by incoming relationships.");
        resource_status(ui, resource, online, "references");
        if let Some(data) = &resource.data {
            if data.is_empty() {
                empty_state(ui, "No relationships recorded", "References appear after related ST entities have been indexed.");
            } else {
                let maximum = data.iter().take(10).map(|item| item.dependents_count).max().unwrap_or(1).max(1);
                for (index, item) in data.iter().take(10).enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!("{}.", index + 1));
                        ui.monospace(&item.name);
                        ui.label(format!("{} incoming relationships", item.dependents_count));
                    });
                    ui.add(egui::ProgressBar::new(item.dependents_count as f32 / maximum as f32).desired_height(4.0));
                    ui.add_space(6.0);
                }
                ui.weak("Counts include all relationship types. Multiple links may come from the same entity.");
            }
        }
    });
}

pub fn show_connection(
    ui: &mut Ui,
    state: &mut ConnectionViewState,
    model: &DashboardModel,
    endpoint: &str,
) -> Vec<ViewAction> {
    let mut actions = Vec::new();
    let ws_endpoint = websocket_endpoint(endpoint);
    egui::ScrollArea::vertical().id_salt("connection_overview").show(ui, |ui| {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.heading("Live connection");
            if let Some(runtime) = &model.telemetry.runtime {
                detail(ui, "Backend runtime", &format!("{} · {}", runtime.kind, runtime.version));
                if let Some(build) = &runtime.build {
                    detail(ui, "Application version", &build.application_version);
                    detail(ui, "Build revision", &build.revision);
                    detail(ui, "Build target", &build.target);
                }
            }
            match &model.telemetry.connection {
                ConnectionState::Connecting => detail(ui, "Telemetry", "Connecting…"),
                ConnectionState::Open { since } => {
                    detail(ui, "Telemetry", "Connected");
                    detail(ui, "Connected since", &format_timestamp(*since));
                }
                ConnectionState::Closed { reason } => {
                    detail(ui, "Telemetry", "Disconnected");
                    detail(ui, "Last disconnect", reason);
                }
                ConnectionState::Error { message } => {
                    detail(ui, "Telemetry", "Connection error");
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            }
            ui.weak("Dashboard address");
            let link = ui.hyperlink_to(endpoint, endpoint);
            inspect::record(ui.ctx(), "Dashboard address", &link);
            detail(ui, "WebSocket endpoint", &ws_endpoint);
            detail(ui, "Buffered events", &format!("{} of 1,000 maximum", model.telemetry.events.len()));
            ui.horizontal_wrapped(|ui| {
                if inspect::button(ui, "Reconnect telemetry").clicked() {
                    actions.push(ViewAction::Reconnect);
                }
                if inspect::button(ui, "Copy endpoint").clicked() {
                    ui.ctx().copy_text(ws_endpoint.clone());
                    state.copy_status = "Copy requested. The endpoint remains selectable above.".to_owned();
                }
            });
            if !state.copy_status.is_empty() {
                ui.weak(&state.copy_status);
            }
        });
        ui.add_space(16.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.heading("Server check");
            ui.label("The dashboard and telemetry are served by the local MCP process. Keep that process running while using this client.");
            if enabled_button(ui, !model.probe.loading, "Check server").clicked() {
                actions.push(ViewAction::ProbeServer);
            }
            if model.probe.loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking the server…");
                });
            } else if let Some(error) = &model.probe.error {
                ui.colored_label(ui.visuals().error_fg_color, format!("{error} Check your MCP client and try again."));
            } else if model.probe.data.as_ref().is_some_and(|health| health.ok) {
                ui.colored_label(success_color(ui), "The HTTP server is responding. Telemetry status is shown separately above.");
            } else {
                ui.label("Check whether the HTTP server is responding.");
            }
        });
        ui.add_space(16.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.heading("Workspace context");
            if let Some(workspace) = &model.telemetry.workspace {
                detail(ui, "Last workspace reported in the received telemetry", workspace);
            } else {
                ui.label("No workspace has been reported in this session.");
            }
            ui.label("Open your Structured Text project in the MCP client and run the index tool. Once a workspace is active, use Workspace to sync the index and Code graph to explore its POUs.");
            if inspect::button(ui, "Open workspace overview").clicked() {
                actions.push(ViewAction::OpenWorkspace);
            }
        });
    });
    actions
}

fn matching_events<'a>(
    events: &'a VecDeque<TelemetryEvent>,
    query: &str,
    kinds: &BTreeSet<String>,
) -> Vec<&'a TelemetryEvent> {
    let query = query.trim().to_lowercase();
    let mut matching: Vec<_> = events
        .iter()
        .filter(|event| {
            (kinds.is_empty() || kinds.contains(event.kind.as_str()))
                && (query.is_empty() || event.raw.to_lowercase().contains(&query))
        })
        .collect();
    matching.sort_by(|a, b| b.ts.total_cmp(&a.ts).then_with(|| b.id.cmp(&a.id)));
    matching
}

fn export_events(events: &[&TelemetryEvent]) -> String {
    let capacity = events
        .iter()
        .map(|event| event.raw.len() + 2)
        .sum::<usize>()
        + 3;
    let mut result = String::with_capacity(capacity);
    result.push_str("[\n");
    for (index, event) in events.iter().enumerate() {
        if index > 0 {
            result.push_str(",\n");
        }
        result.push_str(&event.raw);
    }
    result.push_str("\n]");
    result
}

fn event_key(event: &TelemetryEvent) -> (u64, u64) {
    (event.id, event.ts.to_bits())
}

fn cached_payload<'a>(
    cache: &'a mut HashMap<(u64, u64), EventPayload>,
    bytes: &mut usize,
    event: &TelemetryEvent,
) -> &'a str {
    let key = event_key(event);
    if cache.get(&key).is_some_and(|entry| entry.raw == event.raw) {
        return &cache.get(&key).expect("cached event exists").pretty;
    }
    if let Some(previous) = cache.remove(&key) {
        *bytes -= previous.raw.len() + previous.pretty.len();
    }
    let pretty = if event.raw.len() <= 256 * 1024 {
        serde_json::from_str::<serde_json::Value>(&event.raw)
            .ok()
            .and_then(|value| serde_json::to_string_pretty(&value).ok())
            .filter(|value| value.len() <= MAX_PAYLOAD_CACHE_BYTES / 2)
            .unwrap_or_else(|| event.raw.clone())
    } else {
        event.raw.clone()
    };
    let cost = event.raw.len() + pretty.len();
    if cache.len() >= 2000 || cost > MAX_PAYLOAD_CACHE_BYTES.saturating_sub(*bytes) {
        cache.clear();
        *bytes = 0;
    }
    *bytes += cost;
    &cache
        .entry(key)
        .or_insert(EventPayload {
            raw: event.raw.clone(),
            pretty,
        })
        .pretty
}

fn resource_status<T>(ui: &mut Ui, resource: &Resource<T>, online: bool, label: &str) {
    if let Some(error) = &resource.error {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!(
                "{}{}",
                if resource.data.is_some() {
                    "Showing the last snapshot. "
                } else {
                    ""
                },
                error
            ),
        );
    }
    if resource.loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Loading {label}…"));
        });
    } else if resource.data.is_none() && resource.error.is_none() {
        ui.label(if online {
            format!("No {label} snapshot available.")
        } else {
            format!("Connect to the server to load {label}.")
        });
    }
    if resource.stale || (!online && resource.data.is_some()) {
        warning(
            ui,
            if online {
                "This snapshot may be out of date. Refresh to fetch the latest data."
            } else {
                "Offline · showing the last snapshot."
            },
        );
    }
    if let Some(updated) = resource.updated_at {
        ui.weak(format!("Updated {}", format_timestamp(updated)));
    }
}

fn statistic(ui: &mut Ui, label: &str, value: Option<u64>, hint: &str) {
    let response = egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical(|ui| {
            ui.label(label);
            ui.label(
                RichText::new(value.map_or_else(|| "—".to_owned(), |value| value.to_string()))
                    .size(28.0)
                    .strong(),
            );
            ui.weak(hint);
        });
    });
    inspect::record(ui.ctx(), label, &response.response);
}

fn enabled_button(ui: &mut Ui, enabled: bool, label: &str) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    inspect::record(ui.ctx(), label, &response);
    response
}

fn empty_state(ui: &mut Ui, title: &str, description: &str) {
    ui.add_space(20.0);
    ui.strong(title);
    ui.add_space(6.0);
    ui.label(description);
    ui.add_space(20.0);
}

fn detail(ui: &mut Ui, label: &str, value: &str) {
    ui.weak(label);
    ui.add(egui::Label::new(RichText::new(value).monospace()).wrap());
    ui.add_space(4.0);
}

fn warning(ui: &mut Ui, text: &str) {
    ui.colored_label(ui.visuals().warn_fg_color, text);
}

fn success_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(103, 207, 151)
    } else {
        Color32::from_rgb(24, 112, 62)
    }
}

fn status_color(ui: &Ui, status: RunStatus) -> Color32 {
    match status {
        RunStatus::Running => ui.visuals().warn_fg_color,
        RunStatus::Completed => success_color(ui),
        RunStatus::Failed => ui.visuals().error_fg_color,
    }
}

fn format_duration(milliseconds: f64) -> String {
    if milliseconds < 1000.0 {
        format!("{milliseconds:.0} ms")
    } else {
        format!("{:.2} s", milliseconds / 1000.0)
    }
}

pub fn format_timestamp(milliseconds: f64) -> String {
    if !milliseconds.is_finite() || milliseconds.abs() > 8.64e15 {
        return "Time unavailable".to_owned();
    }
    let seconds = (milliseconds / 1000.0).floor() as i64;
    let days = seconds.div_euclid(86_400);
    let day_seconds = seconds.rem_euclid(86_400);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        day_seconds / 3_600,
        day_seconds / 60 % 60,
        day_seconds % 60
    )
}

fn websocket_endpoint(endpoint: &str) -> String {
    let endpoint = endpoint.trim_end_matches('/');
    if let Some(address) = endpoint.strip_prefix("https://") {
        format!("wss://{address}/ws")
    } else if let Some(address) = endpoint.strip_prefix("http://") {
        format!("ws://{address}/ws")
    } else {
        format!("{endpoint}/ws")
    }
}

fn truncate(value: &str, maximum: usize) -> &str {
    value
        .char_indices()
        .nth(maximum)
        .map_or(value, |(index, _)| &value[..index])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model_with_events(count: usize) -> DashboardModel {
        let mut model = DashboardModel::default();
        model.telemetry.connection = ConnectionState::Open { since: 0.0 };
        let events: Vec<_> = (1..=count)
            .map(|index| {
                serde_json::json!({
                    "id": index,
                    "ts": 1_760_000_000_000_u64 + index as u64,
                    "kind": "lsp_progress",
                    "message": format!("Progress update {index}")
                })
            })
            .collect();
        assert!(
            model
                .telemetry
                .ingest(&serde_json::json!({"type":"events","events":events}).to_string())
        );
        model
    }

    fn frame(
        context: &egui::Context,
        input: Vec<egui::Event>,
        mut render: impl FnMut(&mut Ui) -> Vec<ViewAction>,
    ) -> Vec<ViewAction> {
        let mut actions = Vec::new();
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 960.0),
                    )),
                    events: input,
                    ..Default::default()
                },
                |ui| {
                    inspect::begin(context);
                    actions.extend(render(ui));
                },
            )
            .drop_without_applying_deltas();
        actions
    }

    fn click(
        context: &egui::Context,
        label: &str,
        mut render: impl FnMut(&mut Ui) -> Vec<ViewAction>,
    ) -> Vec<ViewAction> {
        let control = inspect::controls(context)
            .into_iter()
            .find(|control| control.label == label)
            .unwrap_or_else(|| panic!("missing control {label}"));
        let position = egui::pos2(
            control.rect[0] + control.rect[2] * 0.5,
            control.rect[1] + control.rect[3] * 0.5,
        );
        let mut actions = Vec::new();
        for pressed in [true, false] {
            actions.extend(frame(
                context,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut render,
            ));
        }
        actions
    }

    #[test]
    fn older_raw_page_freezes_the_display_and_exports_that_snapshot() {
        let context = egui::Context::default();
        inspect::enable(&context);
        let mut model = model_with_events(250);
        let mut state = ActivityViewState {
            mode: ActivityMode::Raw,
            ..Default::default()
        };
        for _ in 0..2 {
            frame(&context, Vec::new(), |ui| {
                show_activity(ui, &mut state, &model)
            });
        }
        assert!(
            click(&context, "Older events", |ui| show_activity(
                ui, &mut state, &model
            ))
            .is_empty()
        );
        assert!(state.is_paused());
        assert_eq!(state.raw_page(), 1);
        assert!(model.telemetry.ingest(&serde_json::json!({
            "type":"events", "events":[{"id":251,"ts":1_760_000_000_251_u64,"kind":"lsp_progress","message":"new"}]
        }).to_string()));
        frame(&context, Vec::new(), |ui| {
            show_activity(ui, &mut state, &model)
        });
        assert_eq!(state.pending_count(&model.telemetry.events), 1);
        assert!(
            inspect::controls(&context)
                .iter()
                .any(|control| control.label == "lsp_progress event 150")
        );
        assert!(
            !inspect::controls(&context)
                .iter()
                .any(|control| control.label == "lsp_progress event 251")
        );
        let actions = click(&context, "Export JSON", |ui| {
            show_activity(ui, &mut state, &model)
        });
        let [ViewAction::ExportEvents(payload)] = actions.as_slice() else {
            panic!("expected one exported snapshot")
        };
        let exported: Vec<serde_json::Value> = serde_json::from_str(payload).unwrap();
        assert_eq!(exported.len(), 250);
        assert_eq!(exported[0]["id"], 250);
        click(&context, "Resume live · 1 new", |ui| {
            show_activity(ui, &mut state, &model)
        });
        assert!(!state.is_paused());
        assert_eq!(state.raw_page(), 0);
    }

    #[test]
    fn destructive_confirmation_focuses_cancel_escape_cancels_and_offline_cannot_confirm() {
        let context = egui::Context::default();
        inspect::enable(&context);
        let mut model = model_with_events(0);
        let mut state = WorkspaceViewState::default();
        for _ in 0..2 {
            frame(&context, Vec::new(), |ui| {
                show_workspace(ui, &mut state, &model)
            });
        }
        assert!(
            click(&context, "Clear & rebuild", |ui| show_workspace(
                ui, &mut state, &model
            ))
            .is_empty()
        );
        frame(&context, Vec::new(), |ui| {
            show_workspace(ui, &mut state, &model)
        });
        assert!(state.confirmation_open());
        assert!(
            inspect::controls(&context)
                .iter()
                .any(|control| control.label == "Keep current graph" && control.focused)
        );
        let actions = frame(
            &context,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            |ui| show_workspace(ui, &mut state, &model),
        );
        assert!(actions.is_empty());
        assert!(!state.confirmation_open());
        frame(&context, Vec::new(), |ui| {
            show_workspace(ui, &mut state, &model)
        });
        click(&context, "Clear & rebuild", |ui| {
            show_workspace(ui, &mut state, &model)
        });
        model.telemetry.connection = ConnectionState::Closed {
            reason: "server stopped".to_owned(),
        };
        frame(&context, Vec::new(), |ui| {
            show_workspace(ui, &mut state, &model)
        });
        assert!(
            inspect::controls(&context)
                .iter()
                .any(|control| control.label == "Clear & rebuild graph" && !control.enabled)
        );
        assert!(
            click(&context, "Clear & rebuild graph", |ui| show_workspace(
                ui, &mut state, &model
            ))
            .is_empty()
        );
        assert!(state.confirmation_open());
        click(&context, "Keep current graph", |ui| {
            show_workspace(ui, &mut state, &model)
        });
        assert!(!state.confirmation_open());
        model.telemetry.connection = ConnectionState::Open { since: 0.0 };
        frame(&context, Vec::new(), |ui| {
            show_workspace(ui, &mut state, &model)
        });
        click(&context, "Clear & rebuild", |ui| {
            show_workspace(ui, &mut state, &model)
        });
        frame(&context, Vec::new(), |ui| {
            show_workspace(ui, &mut state, &model)
        });
        let actions = click(&context, "Clear & rebuild graph", |ui| {
            show_workspace(ui, &mut state, &model)
        });
        assert!(matches!(
            actions.as_slice(),
            [ViewAction::Run(Action::Index(IndexMode::Wipe))]
        ));
        assert!(!state.confirmation_open());
    }

    #[test]
    fn json_export_honors_kind_and_unicode_search_and_orders_newest_first() {
        let mut model = DashboardModel::default();
        assert!(
            model.telemetry.ingest(
                &serde_json::json!({
                    "type":"events", "events":[
                        {"id":1,"ts":20,"kind":"tool_failed","error":"Насос выключен"},
                        {"id":2,"ts":30,"kind":"lsp_progress","message":"НАСОС"},
                        {"id":3,"ts":20,"kind":"tool_failed","error":"насос 🚀"}
                    ]
                })
                .to_string()
            )
        );
        let kinds = BTreeSet::from(["tool_failed".to_owned()]);
        let matching = matching_events(&model.telemetry.events, "НАСОС", &kinds);
        let exported: Vec<serde_json::Value> =
            serde_json::from_str(&export_events(&matching)).unwrap();
        assert_eq!(exported.len(), 2);
        assert_eq!(exported[0]["id"], 3);
        assert_eq!(exported[1]["id"], 1);
        assert_eq!(exported[0]["error"], "насос 🚀");
    }

    #[test]
    fn persisted_filters_do_not_restore_transient_pause_or_destructive_confirmation() {
        let model = model_with_events(3);
        let mut state = ActivityViewState {
            mode: ActivityMode::Raw,
            query: "pump".to_owned(),
            kinds: BTreeSet::from(["lsp_progress".to_owned()]),
            ..Default::default()
        };
        state.pause(&model.telemetry.events);
        let restored: ActivityViewState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(restored.mode, ActivityMode::Raw);
        assert_eq!(restored.query, "pump");
        assert_eq!(restored.kinds, state.kinds);
        assert!(!restored.is_paused());
        let workspace = WorkspaceViewState {
            confirm_wipe: true,
            ..Default::default()
        };
        let restored: WorkspaceViewState =
            serde_json::from_str(&serde_json::to_string(&workspace).unwrap()).unwrap();
        assert!(!restored.confirmation_open());
    }

    #[test]
    fn timestamps_are_explicit_utc_and_support_epoch_and_leap_day() {
        assert_eq!(format_timestamp(0.0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_timestamp(-1000.0), "1969-12-31 23:59:59 UTC");
        assert_eq!(
            format_timestamp(951_782_400_000.0),
            "2000-02-29 00:00:00 UTC"
        );
        assert_eq!(format_timestamp(f64::NAN), "Time unavailable");
        assert_eq!(
            websocket_endpoint("https://localhost:61131/"),
            "wss://localhost:61131/ws"
        );
    }

    #[test]
    fn expanded_payload_replaces_same_event_and_cache_stays_bounded() {
        let mut model = model_with_events(1);
        let mut cache = HashMap::new();
        let mut bytes = 0;
        let event = model.telemetry.events.front().unwrap();
        assert!(cached_payload(&mut cache, &mut bytes, event).contains("Progress update 1"));
        let timestamp = event.ts;
        assert!(model.telemetry.ingest(&serde_json::json!({
            "type":"events", "events":[{"id":1,"ts":timestamp,"kind":"lsp_progress","message":"replacement payload"}]
        }).to_string()));
        let event = model.telemetry.events.front().unwrap();
        let updated = cached_payload(&mut cache, &mut bytes, event);
        assert!(updated.contains("replacement payload"));
        assert!(!updated.contains("Progress update 1"));
        let mut event = event.clone();
        event.raw = serde_json::json!({"message":"x".repeat(16_384)}).to_string();
        for id in 2..600 {
            event.id = id;
            cached_payload(&mut cache, &mut bytes, &event);
            assert!(bytes <= MAX_PAYLOAD_CACHE_BYTES);
        }
        assert_eq!(
            bytes,
            cache
                .values()
                .map(|value| value.raw.len() + value.pretty.len())
                .sum::<usize>()
        );
    }
}
