use std::{collections::BTreeSet, sync::mpsc::Receiver, time::Duration};

use egui::{Color32, Context, RichText, Ui};
use serde::{Deserialize, Serialize};

use crate::{
    graph::{self, GraphDisplay, GraphViewState},
    inspect,
    model::{ConnectionState, DashboardModel},
    platform,
    transport::Client,
    views::{
        self, ActivityMode, ActivityViewState, ConnectionViewState, ViewAction, WorkspaceViewState,
    },
};

const STORAGE_KEY: &str = "stgraph-dashboard-v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    #[default]
    Activity,
    Graph,
    Workspace,
    Connection,
}

impl Section {
    pub fn hash(self) -> &'static str {
        match self {
            Self::Activity => "radar",
            Self::Graph => "graph",
            Self::Workspace => "analytics",
            Self::Connection => "settings",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Activity => "Activity",
            Self::Graph => "Code graph",
            Self::Workspace => "Workspace",
            Self::Connection => "Connection",
        }
    }

    fn from_hash(hash: &str) -> Self {
        match hash {
            "graph" => Self::Graph,
            "analytics" => Self::Workspace,
            "settings" => Self::Connection,
            _ => Self::Activity,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    pub section: Section,
    pub dark: bool,
    pub screen_reader: bool,
    pub graph: GraphViewState,
    pub activity: ActivityViewState,
    pub workspace: WorkspaceViewState,
    pub connection: ConnectionViewState,
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            section: Section::default(),
            dark: true,
            screen_reader: false,
            graph: GraphViewState::default(),
            activity: ActivityViewState::default(),
            workspace: WorkspaceViewState::default(),
            connection: ConnectionViewState::default(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct RouteState {
    section: Section,
    graph_query: String,
    graph_type: String,
    graph_view: String,
    activity_query: String,
    activity_view: String,
    kinds: BTreeSet<String>,
}

impl RouteState {
    fn from_state(state: &SavedState) -> Self {
        Self {
            section: state.section,
            graph_query: state.graph.query.clone(),
            graph_type: state.graph.node_type.clone(),
            graph_view: if state.graph.display == GraphDisplay::List {
                "list"
            } else {
                "graph"
            }
            .to_owned(),
            activity_query: state.activity.query.clone(),
            activity_view: if state.activity.mode == ActivityMode::Raw {
                "raw"
            } else {
                "tools"
            }
            .to_owned(),
            kinds: state.activity.kinds.clone(),
        }
    }

    fn apply_url(url: &url::Url, state: &mut SavedState) {
        state.section = Section::from_hash(url.fragment().unwrap_or("radar"));
        let parameters: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        let value = |key| {
            parameters
                .get(key)
                .map(|value| value.as_ref())
                .unwrap_or("")
        };
        state.graph.query = value("graphQuery").chars().take(4096).collect();
        state.graph.node_type = match value("graphType") {
            "" => "all".to_owned(),
            value => value.chars().take(128).collect(),
        };
        if parameters.contains_key("graphView") {
            state.graph.display = if value("graphView") == "list" {
                GraphDisplay::List
            } else {
                GraphDisplay::Graph
            };
        }
        state.activity.mode = if value("activityView") == "raw" {
            ActivityMode::Raw
        } else {
            ActivityMode::Tools
        };
        state.activity.query = value("eventQuery").chars().take(4096).collect();
        state.activity.kinds = value("eventKinds")
            .split(',')
            .filter(|kind| !kind.is_empty())
            .take(64)
            .map(str::to_owned)
            .collect();
    }

    fn write_url(&self, url: &mut url::Url) {
        const OWNED: &[&str] = &[
            "graphQuery",
            "graphType",
            "graphView",
            "eventQuery",
            "activityView",
            "eventKinds",
        ];
        let retained: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(key, _)| !OWNED.contains(&key.as_ref()))
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        url.set_query(None);
        {
            let mut query = url.query_pairs_mut();
            query.extend_pairs(retained);
            for (key, value) in [
                ("graphQuery", self.graph_query.as_str()),
                (
                    "graphType",
                    if self.graph_type == "all" {
                        ""
                    } else {
                        &self.graph_type
                    },
                ),
                ("graphView", self.graph_view.as_str()),
                ("eventQuery", self.activity_query.as_str()),
                ("activityView", self.activity_view.as_str()),
            ] {
                if !value.is_empty() {
                    query.append_pair(key, value);
                }
            }
            if !self.kinds.is_empty() {
                query.append_pair(
                    "eventKinds",
                    &self
                        .kinds
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
        }
        url.set_fragment(Some(self.section.hash()));
    }
}

pub struct DashboardApp {
    pub model: DashboardModel,
    pub state: SavedState,
    pub notice: Option<String>,
    client: Option<Client>,
    endpoint: String,
    ctx: Context,
    route: RouteState,
    export: Option<Receiver<Result<String, String>>>,
    first_frame: bool,
    frame_count: u64,
    explicit_graph_view: bool,
}

impl DashboardApp {
    pub fn new(cc: &eframe::CreationContext<'_>, endpoint: String) -> Self {
        let mut saved = platform::load_preferences()
            .and_then(|value| serde_json::from_str(&value).ok())
            .or_else(|| {
                cc.storage
                    .and_then(|storage| eframe::get_value::<SavedState>(storage, STORAGE_KEY))
            })
            .unwrap_or_default();
        if let Some(dark) = platform::saved_dark_theme() {
            saved.dark = dark;
        }
        let mut app = Self::headless(cc.egui_ctx.clone(), saved, endpoint);
        app.location_changed();
        app.apply_theme();
        match Client::new(&app.endpoint, cc.egui_ctx.clone()) {
            Ok(client) => app.client = Some(client),
            Err(error) => app.notice = Some(error),
        }
        app
    }

    pub fn headless(ctx: Context, state: SavedState, endpoint: String) -> Self {
        let route = RouteState::from_state(&state);
        let app = Self {
            model: DashboardModel::default(),
            state,
            notice: None,
            client: None,
            endpoint,
            ctx,
            route,
            export: None,
            first_frame: true,
            frame_count: 0,
            explicit_graph_view: false,
        };
        app.apply_theme();
        app
    }

    fn apply_theme(&self) {
        let mut visuals = if self.state.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = if self.state.dark {
            Color32::from_rgb(17, 27, 41)
        } else {
            Color32::from_rgb(243, 246, 250)
        };
        visuals.window_fill = if self.state.dark {
            Color32::from_rgb(26, 40, 58)
        } else {
            Color32::WHITE
        };
        visuals.selection.bg_fill = if self.state.dark {
            Color32::from_rgb(30, 83, 117)
        } else {
            Color32::from_rgb(185, 225, 247)
        };
        self.ctx.set_visuals(visuals);
        self.ctx.global_style_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            style.spacing.interact_size.y = 32.0;
            style.animation_time = 0.0;
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
            style
                .text_styles
                .insert(egui::TextStyle::Heading, egui::FontId::proportional(25.0));
        });
        self.ctx
            .options_mut(|options| options.screen_reader = self.state.screen_reader);
        platform::apply_browser_theme(self.state.dark);
    }

    pub fn location_changed(&mut self) {
        if let Some(url) = platform::location() {
            self.explicit_graph_view = url.query_pairs().any(|(key, _)| key == "graphView");
            RouteState::apply_url(&url, &mut self.state);
            if url
                .query_pairs()
                .any(|(key, value)| key == "inspect" && value == "1")
            {
                inspect::enable(&self.ctx);
            }
            self.route = RouteState::from_state(&self.state);
            self.ctx.request_repaint();
        }
    }

    fn synchronize_route(&mut self) {
        let route = RouteState::from_state(&self.state);
        if route != self.route {
            if let Some(mut url) = platform::location() {
                let push = route.section != self.route.section
                    || (route.activity_query.is_empty() && !self.route.activity_query.is_empty())
                    || route.activity_view != self.route.activity_view;
                route.write_url(&mut url);
                platform::navigate(&url, push);
            }
            self.route = route;
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.frame_count += 1;
        if self.state.section != Section::Graph {
            self.state.graph.release_drag();
        }
        inspect::begin(ui.ctx());
        if self.first_frame {
            if ui.available_width() < 880.0 && !self.explicit_graph_view {
                self.state.graph.display = GraphDisplay::List;
            }
            self.first_frame = false;
        }
        egui::Panel::top("dashboard_navigation")
            .frame(
                egui::Frame::NONE
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("ST GRAPH").strong().size(19.0));
                    ui.separator();
                    for section in [
                        Section::Activity,
                        Section::Graph,
                        Section::Workspace,
                        Section::Connection,
                    ] {
                        if inspect::selectable(ui, self.state.section == section, section.label())
                            .clicked()
                        {
                            self.state.section = section;
                        }
                    }
                    let theme_label = if self.state.dark {
                        "Switch to light theme"
                    } else {
                        "Switch to dark theme"
                    };
                    if inspect::button(ui, theme_label).clicked() {
                        self.state.dark = !self.state.dark;
                        self.apply_theme();
                    }
                });
            });
        egui::Panel::bottom("dashboard_status")
            .frame(
                egui::Frame::NONE
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(8),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (status, color) = match &self.model.telemetry.connection {
                        ConnectionState::Open { .. } => {
                            ("Connected", Color32::from_rgb(60, 170, 125))
                        }
                        ConnectionState::Connecting => ("Connecting", ui.visuals().warn_fg_color),
                        _ => ("Disconnected", ui.visuals().error_fg_color),
                    };
                    ui.colored_label(color, status);
                    ui.weak(format!("{} buffered", self.model.telemetry.events.len()));
                    if let Some(workspace) = &self.model.telemetry.workspace {
                        ui.add(egui::Label::new(workspace).truncate())
                            .on_hover_text(workspace);
                    }
                });
            });
        let mut actions = Vec::new();
        let mut dismiss_notice = false;
        egui::CentralPanel::default().frame(egui::Frame::central_panel(ui.style()).inner_margin(16)).show(ui, |ui| {
            ui.heading(match self.state.section {
                Section::Activity => "Workspace activity",
                Section::Graph => "Code graph",
                Section::Workspace => "Workspace overview",
                Section::Connection => "Connection",
            });
            ui.add_space(8.0);
            if let Some(notice) = &self.notice {
                ui.horizontal_wrapped(|ui| {
                    ui.label(notice);
                    if inspect::button(ui, "Dismiss notification").clicked() {
                        dismiss_notice = true;
                    }
                });
            }
            if self.model.telemetry.last_gap.is_some() {
                ui.colored_label(ui.visuals().warn_fg_color, "Some telemetry events were not retained. The workspace snapshot has been requested again.");
            }
            match self.state.section {
                Section::Activity => actions.extend(views::show_activity(ui, &mut self.state.activity, &self.model)),
                Section::Graph => {
                    if graph::show(ui, &mut self.state.graph, &self.model.graph, self.model.telemetry.connection.is_open())
                        && let Some(client) = &mut self.client
                    {
                        client.refresh_graph(&mut self.model, platform::now_ms());
                    }
                }
                Section::Workspace => actions.extend(views::show_workspace(ui, &mut self.state.workspace, &self.model)),
                Section::Connection => {
                    let response = ui.checkbox(&mut self.state.screen_reader, "Screen reader announcements");
                    inspect::record(ui.ctx(), "Screen reader announcements", &response);
                    if response.changed() {
                        self.ctx.options_mut(|options| options.screen_reader = self.state.screen_reader);
                    }
                    actions.extend(views::show_connection(ui, &mut self.state.connection, &self.model, &self.endpoint));
                }
            }
        });
        if dismiss_notice {
            self.notice = None;
        }
        for action in actions {
            self.handle_action(action);
        }
        self.synchronize_route();
        inspect::finish(ui.ctx());
    }

    fn handle_action(&mut self, action: ViewAction) {
        let now = platform::now_ms();
        match action {
            ViewAction::OpenWorkspace => self.state.section = Section::Workspace,
            ViewAction::ExportEvents(contents) => {
                if self.export.is_none() {
                    self.export = Some(platform::export_json(contents, self.ctx.clone()));
                }
            }
            action => {
                if let Some(client) = &mut self.client {
                    match action {
                        ViewAction::Reconnect => client.reconnect(&mut self.model, now),
                        ViewAction::ProbeServer => client.probe(&mut self.model, now),
                        ViewAction::RefreshConnectivity | ViewAction::RefreshHotspots => {
                            client.refresh_analytics(&mut self.model, now)
                        }
                        ViewAction::Run(action) => {
                            if let Err(error) = client.run_action(&mut self.model, action, now) {
                                self.notice = Some(error);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn inspection(&self) -> serde_json::Value {
        inspect::enable(&self.ctx);
        serde_json::json!({
            "page": self.state.section.hash(), "theme": if self.state.dark { "dark" } else { "light" },
            "controls": inspect::controls(&self.ctx), "texts": inspect::texts(&self.ctx),
            "graph": self.state.graph, "activity": self.state.activity,
            "visibleNodes": self.state.graph.visible_node_count(), "visibleEdges": self.state.graph.visible_edge_count(),
            "layoutActive": self.state.graph.layout_active(), "graphZoom": self.state.graph.zoom(),
            "paused": self.state.activity.is_paused(), "rawPage": self.state.activity.raw_page(),
            "pendingEvents": self.state.activity.pending_count(&self.model.telemetry.events),
            "confirmationOpen": self.state.workspace.confirmation_open(),
            "model": self.model, "notice": self.notice, "frames": self.frame_count,
            "pixelsPerPoint": self.ctx.pixels_per_point(),
        })
    }

    pub fn save_browser_preferences(&self) {
        if let Ok(value) = serde_json::to_string(&self.state) {
            platform::save_preferences(&value);
        }
    }
}

impl eframe::App for DashboardApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if let Some(client) = &mut self.client {
            client.poll(&mut self.model, platform::now_ms());
        }
        if let Some(receiver) = &self.export
            && let Ok(result) = receiver.try_recv()
        {
            self.notice = Some(result.unwrap_or_else(|error| error));
            self.export = None;
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, &self.state);
        self.save_browser_preferences();
    }

    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_routes_roundtrip_filters_and_preserve_unowned_parameters() {
        let mut url =
            url::Url::parse("http://localhost:61131/?inspect=1&graphQuery=Legacy#graph").unwrap();
        let mut state = SavedState::default();
        RouteState::apply_url(&url, &mut state);
        assert_eq!(state.section, Section::Graph);
        assert_eq!(state.graph.query, "Legacy");
        state.activity.query = "Двигатель & клапан".to_owned();
        state.activity.kinds.insert("tool_failed".to_owned());
        state.graph.display = GraphDisplay::List;
        state.section = Section::Activity;
        RouteState::from_state(&state).write_url(&mut url);
        assert!(
            url.query_pairs()
                .any(|(key, value)| key == "inspect" && value == "1")
        );
        let mut restored = SavedState::default();
        RouteState::apply_url(&url, &mut restored);
        assert_eq!(restored.activity.query, state.activity.query);
        assert_eq!(restored.activity.kinds, state.activity.kinds);
        assert_eq!(restored.graph.display, GraphDisplay::List);
        assert_eq!(restored.section, Section::Activity);
    }
}
