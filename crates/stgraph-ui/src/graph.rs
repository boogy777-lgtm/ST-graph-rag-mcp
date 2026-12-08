use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::inspect;
use crate::model::{GraphSnapshot, Resource};

const PAGE_SIZE: usize = 25;
const NODE_SIZE: Vec2 = egui::vec2(220.0, 76.0);

struct NodeDisplay {
    type_name: String,
    tooltip: Option<Arc<egui::RichText>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphDisplay {
    #[default]
    Graph,
    List,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct GraphViewState {
    pub query: String,
    pub node_type: String,
    pub display: GraphDisplay,
    pub selected_id: Option<String>,
    #[serde(skip)]
    page: usize,
    #[serde(skip)]
    positions: HashMap<String, Pos2>,
    #[serde(skip)]
    node_indices: HashMap<String, usize>,
    #[serde(skip)]
    node_display: Vec<NodeDisplay>,
    #[serde(skip)]
    incoming: Vec<Vec<usize>>,
    #[serde(skip)]
    outgoing: Vec<Vec<usize>>,
    #[serde(skip)]
    type_counts: BTreeMap<String, usize>,
    #[serde(skip)]
    visible_nodes: Vec<usize>,
    #[serde(skip)]
    visible_edges: Vec<usize>,
    #[serde(skip)]
    revision: Option<u64>,
    #[serde(skip)]
    filter_key: Option<(String, String)>,
    #[serde(skip)]
    pan: Vec2,
    #[serde(skip)]
    zoom: f32,
    #[serde(skip)]
    viewport_size: Vec2,
    #[serde(skip)]
    fit_requested: bool,
    #[serde(skip)]
    focus_requested: Option<String>,
    #[serde(skip)]
    show_all_incoming: bool,
    #[serde(skip)]
    show_all_outgoing: bool,
}

impl Default for GraphViewState {
    fn default() -> Self {
        Self {
            query: String::new(),
            node_type: "all".to_owned(),
            display: GraphDisplay::Graph,
            selected_id: None,
            page: 0,
            positions: HashMap::new(),
            node_indices: HashMap::new(),
            node_display: Vec::new(),
            incoming: Vec::new(),
            outgoing: Vec::new(),
            type_counts: BTreeMap::new(),
            visible_nodes: Vec::new(),
            visible_edges: Vec::new(),
            revision: None,
            filter_key: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            viewport_size: Vec2::ZERO,
            fit_requested: true,
            focus_requested: None,
            show_all_incoming: false,
            show_all_outgoing: false,
        }
    }
}

impl GraphViewState {
    fn clear_snapshot(&mut self) {
        self.selected_id = None;
        self.positions.clear();
        self.node_indices.clear();
        self.node_display.clear();
        self.incoming.clear();
        self.outgoing.clear();
        self.type_counts.clear();
        self.visible_nodes.clear();
        self.visible_edges.clear();
        self.revision = None;
        self.filter_key = None;
        self.fit_requested = true;
        self.focus_requested = None;
    }

    fn synchronize(&mut self, snapshot: &GraphSnapshot, revision: u64) {
        if self.revision != Some(revision) {
            let first_snapshot = self.revision.is_none();
            self.node_indices.clear();
            self.node_display.clear();
            self.node_display.reserve(snapshot.nodes.len());
            self.type_counts.clear();
            self.incoming = vec![Vec::new(); snapshot.nodes.len()];
            self.outgoing = vec![Vec::new(); snapshot.nodes.len()];
            for (index, node) in snapshot.nodes.iter().enumerate() {
                self.node_indices.insert(node.id.clone(), index);
                self.node_display.push(NodeDisplay {
                    type_name: type_name(&node.node_type),
                    tooltip: None,
                });
                *self.type_counts.entry(node.node_type.clone()).or_default() += 1;
            }
            for (index, edge) in snapshot.edges.iter().enumerate() {
                if let (Some(&source), Some(&target)) = (
                    self.node_indices.get(&edge.source),
                    self.node_indices.get(&edge.target),
                ) {
                    self.outgoing[source].push(index);
                    self.incoming[target].push(index);
                }
            }
            self.positions
                .retain(|id, _| self.node_indices.contains_key(id));
            let layout = layout_positions(snapshot);
            for (node, position) in snapshot.nodes.iter().zip(layout) {
                self.positions.entry(node.id.clone()).or_insert(position);
            }
            if self
                .selected_id
                .as_ref()
                .is_some_and(|id| !self.node_indices.contains_key(id))
            {
                self.selected_id = None;
            }
            self.revision = Some(revision);
            self.filter_key = None;
            self.fit_requested |= first_snapshot;
        }
        let filters_changed = self
            .filter_key
            .as_ref()
            .is_none_or(|(query, node_type)| query != &self.query || node_type != &self.node_type);
        if filters_changed {
            self.visible_nodes.clear();
            let query = self.query.trim().to_lowercase();
            let mut visible = vec![false; snapshot.nodes.len()];
            for (index, node) in snapshot.nodes.iter().enumerate() {
                if (self.node_type == "all" || node.node_type == self.node_type)
                    && (query.is_empty()
                        || node.label.to_lowercase().contains(&query)
                        || node.id.to_lowercase().contains(&query))
                {
                    self.visible_nodes.push(index);
                    visible[index] = true;
                }
            }
            self.visible_nodes.sort_unstable_by(|&a, &b| {
                snapshot.nodes[a]
                    .label
                    .cmp(&snapshot.nodes[b].label)
                    .then_with(|| snapshot.nodes[a].id.cmp(&snapshot.nodes[b].id))
            });
            self.visible_edges.clear();
            for (index, edge) in snapshot.edges.iter().enumerate() {
                if self
                    .node_indices
                    .get(&edge.source)
                    .zip(self.node_indices.get(&edge.target))
                    .is_some_and(|(&source, &target)| visible[source] && visible[target])
                {
                    self.visible_edges.push(index);
                }
            }
            self.filter_key = Some((self.query.clone(), self.node_type.clone()));
            self.page = 0;
        }
    }

    fn select(&mut self, id: Option<&str>, reveal: bool) {
        if self.selected_id.as_deref() != id {
            self.show_all_incoming = false;
            self.show_all_outgoing = false;
        }
        self.selected_id = id.map(str::to_owned);
        if reveal && let Some(id) = id {
            if self
                .node_indices
                .get(id)
                .is_some_and(|index| !self.visible_nodes.contains(index))
            {
                self.clear_filters();
            }
            self.focus_requested = Some(id.to_owned());
        }
    }

    fn clear_filters(&mut self) {
        self.query.clear();
        self.node_type = "all".to_owned();
        self.page = 0;
    }

    fn reset_layout(&mut self, snapshot: &GraphSnapshot) {
        for (node, position) in snapshot.nodes.iter().zip(layout_positions(snapshot)) {
            self.positions.insert(node.id.clone(), position);
        }
        self.fit_requested = true;
    }

    fn fit(&mut self, snapshot: &GraphSnapshot, size: Vec2) {
        let mut bounds = Rect::NOTHING;
        for &index in &self.visible_nodes {
            if let Some(position) = self.positions.get(&snapshot.nodes[index].id) {
                bounds = bounds.union(Rect::from_min_size(*position, NODE_SIZE));
            }
        }
        for &index in &self.visible_edges {
            let edge = &snapshot.edges[index];
            if edge.source == edge.target
                && let Some(position) = self.positions.get(&edge.source)
            {
                bounds = bounds.union(Rect::from_min_size(
                    *position - egui::vec2(80.0, 110.0),
                    NODE_SIZE + egui::vec2(160.0, 110.0),
                ));
            }
        }
        if bounds.is_finite() {
            let available = (size - Vec2::splat(64.0)).max(Vec2::splat(1.0));
            self.zoom = (available.x / bounds.width())
                .min(available.y / bounds.height())
                .clamp(0.05, 1.2);
            self.pan = size * 0.5 - bounds.center().to_vec2() * self.zoom;
        }
        self.fit_requested = false;
    }

    fn zoom_at(&mut self, anchor: Vec2, multiplier: f32) {
        let previous = self.zoom;
        self.zoom = (self.zoom * multiplier).clamp(0.05, 2.0);
        self.pan = anchor - (anchor - self.pan) * (self.zoom / previous);
    }

    pub fn visible_node_count(&self) -> usize {
        self.visible_nodes.len()
    }

    pub fn visible_edge_count(&self) -> usize {
        self.visible_edges.len()
    }

    pub fn node_position(&self, id: &str) -> Option<[f32; 2]> {
        self.positions
            .get(id)
            .map(|position| [position.x, position.y])
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }
}

pub fn show(
    ui: &mut Ui,
    state: &mut GraphViewState,
    resource: &Resource<GraphSnapshot>,
    online: bool,
) -> bool {
    let mut refresh = false;
    if let Some(snapshot) = resource
        .data
        .as_ref()
        .filter(|graph| !graph.nodes.is_empty())
    {
        state.synchronize(snapshot, resource.revision);
    } else if resource.no_workspace || resource.data.is_some() {
        state.clear_snapshot();
    }
    ui.horizontal_wrapped(|ui| {
        ui.heading("Graph explorer");
        refresh |= enabled_button(ui, !resource.loading, "Refresh graph").clicked();
        if resource.loading {
            ui.spinner();
        }
    });
    ui.label("Find an entity, follow its relationships, and inspect its connections.");
    ui.add_space(8.0);
    ui.label("Find an entity");
    inspect::text_edit(ui, &mut state.query, "Find an entity");
    ui.horizontal_wrapped(|ui| {
        let response = egui::ComboBox::from_id_salt("graph_entity_type")
            .selected_text(type_name(&state.node_type))
            .show_ui(ui, |ui| {
                if inspect::selectable(ui, state.node_type == "all", "All types").clicked() {
                    state.node_type = "all".to_owned();
                }
                for (node_type, count) in &state.type_counts {
                    let label = format!("{} ({count})", type_name(node_type));
                    if inspect::selectable(ui, state.node_type == *node_type, &label).clicked() {
                        state.node_type = node_type.clone();
                    }
                }
            });
        inspect::record(ui.ctx(), "Entity type", &response.response);
        if inspect::selectable(ui, state.display == GraphDisplay::Graph, "Graph").clicked() {
            state.display = GraphDisplay::Graph;
        }
        if inspect::selectable(ui, state.display == GraphDisplay::List, "List").clicked() {
            state.display = GraphDisplay::List;
        }
        if (!state.query.is_empty() || state.node_type != "all")
            && inspect::button(ui, "Clear filters").clicked()
        {
            state.clear_filters();
        }
    });
    if resource.stale || (!online && resource.data.is_some()) {
        notice(
            ui,
            if online {
                "This graph snapshot may be out of date. Refresh to fetch the latest data."
            } else {
                "Live updates are paused. Showing the last saved graph snapshot."
            },
        );
    }
    if let Some(error) = &resource.error {
        let prefix = if resource.data.is_some() {
            "Showing the last successful snapshot. "
        } else {
            ""
        };
        ui.colored_label(ui.visuals().error_fg_color, format!("{prefix}{error}"));
    }
    let Some(snapshot) = resource
        .data
        .as_ref()
        .filter(|graph| !graph.nodes.is_empty())
    else {
        if resource.no_workspace {
            empty_state(
                ui,
                "Connect a workspace to begin",
                "Open a workspace in your MCP client and run the index tool.",
            );
        } else if resource.error.is_some() {
            empty_state(
                ui,
                "The graph is unavailable",
                "Keep the MCP server running and a workspace open, then try again.",
            );
        } else if !online && !resource.loading && resource.data.is_none() {
            empty_state(
                ui,
                "Waiting for the server connection",
                "Open Connection to reconnect and check whether the MCP server is responding.",
            );
        } else if resource.loading || resource.data.is_none() {
            empty_state(
                ui,
                "Loading the graph…",
                "Reading the current workspace snapshot.",
            );
        } else {
            empty_state(
                ui,
                "No indexed entities yet",
                "Index your Structured Text sources to build the first graph.",
            );
        }
        return refresh;
    };
    state.synchronize(snapshot, resource.revision);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} of {} entities · {} visible relationships",
            state.visible_nodes.len(),
            snapshot.nodes.len(),
            state.visible_edges.len()
        ));
        if let Some(updated) = resource.updated_at {
            ui.weak(format!(
                "Updated {} · every 10 seconds",
                super::views::format_timestamp(updated)
            ));
        }
    });
    ui.add_space(6.0);
    if ui.available_width() >= 880.0 {
        let height = ui.available_height().max(340.0);
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        let canvas_rect = Rect::from_min_max(rect.min, egui::pos2(rect.max.x - 304.0, rect.max.y));
        let inspector_rect =
            Rect::from_min_max(egui::pos2(rect.max.x - 288.0, rect.min.y), rect.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(canvas_rect), |ui| {
            graph_content(ui, state, snapshot);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(inspector_rect), |ui| {
            inspector(ui, state, snapshot);
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("graph_narrow_view")
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_size(
                        ui.cursor().min,
                        egui::vec2(ui.available_width(), 420.0),
                    )),
                    |ui| graph_content(ui, state, snapshot),
                );
                ui.add_space(16.0);
                inspector(ui, state, snapshot);
            });
    }
    refresh
}

fn graph_content(ui: &mut Ui, state: &mut GraphViewState, snapshot: &GraphSnapshot) {
    if state.visible_nodes.is_empty() {
        empty_state(
            ui,
            "No matching entities",
            "Try a shorter name or choose another entity type.",
        );
        if inspect::button(ui, "Clear filters").clicked() {
            state.clear_filters();
        }
        return;
    }
    match state.display {
        GraphDisplay::Graph => canvas(ui, state, snapshot),
        GraphDisplay::List => entity_list(ui, state, snapshot),
    }
    ui.horizontal_wrapped(|ui| {
        for (node_type, count) in &state.type_counts {
            ui.colored_label(
                type_color(node_type),
                format!("{} {count}", type_name(node_type)),
            );
        }
    });
    if snapshot.omitted_edges > 0 {
        ui.weak(format!(
            "{} relationships point outside this POU-only view.",
            snapshot.omitted_edges
        ));
    }
}

fn canvas(ui: &mut Ui, state: &mut GraphViewState, snapshot: &GraphSnapshot) {
    ui.horizontal_wrapped(|ui| {
        if inspect::button(ui, "Reset layout").clicked() {
            state.reset_layout(snapshot);
        }
        if inspect::button(ui, "Fit graph").clicked() {
            state.fit_requested = true;
        }
        if inspect::button(ui, "Zoom in").clicked() {
            state.zoom_at(state.viewport_size * 0.5, 1.2);
        }
        if inspect::button(ui, "Zoom out").clicked() {
            state.zoom_at(state.viewport_size * 0.5, 1.0 / 1.2);
        }
        ui.weak(format!("{:.0}%", state.zoom * 100.0));
    });
    ui.weak("Drag a node to arrange · drag the background to pan · scroll to zoom");
    let desired = egui::vec2(
        ui.available_width(),
        (ui.available_height() - 64.0).max(280.0),
    );
    let (response, painter) = ui.allocate_painter(desired, Sense::click_and_drag());
    inspect::record(ui.ctx(), "Graph canvas", &response);
    let rect = response.rect;
    state.viewport_size = rect.size();
    painter.rect_filled(rect, 6, ui.visuals().extreme_bg_color);
    if state.fit_requested {
        state.fit(snapshot, rect.size());
    }
    if let Some(id) = state.focus_requested.take()
        && let Some(position) = state.positions.get(&id)
    {
        state.zoom = state.zoom.max(0.8);
        state.pan = rect.size() * 0.5 - (position.to_vec2() + NODE_SIZE * 0.5) * state.zoom;
    }
    if response.contains_pointer() {
        let (scroll, pinch, pointer) = ui.input_mut(|input| {
            let values = (
                input.smooth_scroll_delta.y,
                input.zoom_delta(),
                input.pointer.hover_pos(),
            );
            input.smooth_scroll_delta = Vec2::ZERO;
            values
        });
        if let Some(pointer) = pointer {
            let multiplier = if pinch != 1.0 {
                pinch
            } else {
                (scroll * 0.002).exp()
            };
            state.zoom_at(pointer - rect.min, multiplier);
        }
    }
    if response.dragged() {
        state.pan += ui.input(|input| input.pointer.delta());
    }
    if response.clicked() {
        state.select(None, false);
    }
    let spacing = 32.0 * state.zoom;
    if spacing >= 10.0 {
        let origin = rect.min
            + egui::vec2(
                state.pan.x.rem_euclid(spacing),
                state.pan.y.rem_euclid(spacing),
            );
        let columns = (rect.width() / spacing).ceil() as usize + 1;
        let rows = (rect.height() / spacing).ceil() as usize + 1;
        for column in 0..columns {
            for row in 0..rows {
                painter.circle_filled(
                    origin + egui::vec2(column as f32 * spacing, row as f32 * spacing),
                    0.8,
                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                );
            }
        }
    }
    let edge_clip = painter.clip_rect();
    let edge_margin = 2.0 + ui.ctx().pixels_per_point().recip();
    for &edge_index in &state.visible_edges {
        let edge = &snapshot.edges[edge_index];
        let (Some(source), Some(target)) = (
            state.positions.get(&edge.source),
            state.positions.get(&edge.target),
        ) else {
            continue;
        };
        let source = rect.min
            + state.pan
            + (source.to_vec2() + egui::vec2(NODE_SIZE.x, NODE_SIZE.y * 0.5)) * state.zoom;
        let target = rect.min
            + state.pan
            + (target.to_vec2() + egui::vec2(0.0, NODE_SIZE.y * 0.5)) * state.zoom;
        let highlighted = state
            .selected_id
            .as_deref()
            .is_some_and(|id| id == edge.source || id == edge.target);
        let color = if highlighted {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        let control = (target.x - source.x).abs().max(60.0 * state.zoom) * 0.5;
        let (source_control, target_control) = if edge.source == edge.target {
            (
                source + egui::vec2(80.0, -110.0) * state.zoom,
                target + egui::vec2(-80.0, -110.0) * state.zoom,
            )
        } else {
            (
                source + egui::vec2(control, 0.0),
                target - egui::vec2(control, 0.0),
            )
        };
        let points = [source, source_control, target_control, target];
        if !(highlighted && state.zoom >= 0.45)
            && !edge_intersects_clip(points, edge_clip, edge_margin)
        {
            continue;
        }
        let curve = egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            Stroke::new(if highlighted { 2.0 } else { 1.0 }, color),
        );
        painter.add(curve);
        let arrow = (target - target_control).normalized() * 10.0;
        painter.arrow(target - arrow, arrow, Stroke::new(1.5, color));
        if highlighted && state.zoom >= 0.45 {
            painter.text(
                source.lerp(target, 0.5)
                    + if edge.source == edge.target {
                        egui::vec2(0.0, -82.5) * state.zoom
                    } else {
                        Vec2::ZERO
                    },
                Align2::CENTER_BOTTOM,
                &edge.relation,
                FontId::proportional(11.0),
                ui.visuals().text_color(),
            );
        }
    }
    let mut selected = None;
    for &index in &state.visible_nodes {
        let node = &snapshot.nodes[index];
        let position = state
            .positions
            .get_mut(&node.id)
            .expect("graph positions are synchronized");
        let node_rect = Rect::from_min_size(
            rect.min + state.pan + position.to_vec2() * state.zoom,
            NODE_SIZE * state.zoom,
        );
        if !rect.intersects(node_rect) {
            continue;
        }
        let interaction = ui.interact(
            node_rect.intersect(rect),
            ui.scope_id().with(("graph_node", &node.id)),
            Sense::click_and_drag(),
        );
        let is_selected = state.selected_id.as_deref() == Some(&node.id);
        interaction.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                ui.is_enabled(),
                is_selected,
                &node.label,
            )
        });
        inspect::record(ui.ctx(), &node.label, &interaction);
        if interaction.clicked() || interaction.drag_started() {
            selected = Some(node.id.clone());
        }
        if interaction.dragged() {
            *position += ui.input(|input| input.pointer.delta()) / state.zoom;
        }
        let stroke = if is_selected {
            ui.visuals().selection.stroke
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        painter.rect_filled(node_rect, 6, ui.visuals().panel_fill);
        painter.rect_stroke(node_rect, 6, stroke, StrokeKind::Inside);
        painter.line_segment(
            [
                node_rect.left_top() + egui::vec2(3.0, 5.0),
                node_rect.left_bottom() + egui::vec2(3.0, -5.0),
            ],
            Stroke::new(3.0, type_color(&node.node_type)),
        );
        if state.zoom >= 0.25 {
            let text_painter = painter.with_clip_rect(node_rect.shrink(5.0));
            text_painter.text(
                node_rect.min + egui::vec2(12.0, 12.0) * state.zoom,
                Align2::LEFT_TOP,
                &state.node_display[index].type_name,
                FontId::proportional((12.0 * state.zoom).max(8.0)),
                ui.visuals().weak_text_color(),
            );
            text_painter.text(
                node_rect.min + egui::vec2(12.0, 34.0) * state.zoom,
                Align2::LEFT_TOP,
                &node.label,
                FontId::monospace((14.0 * state.zoom).max(8.0)),
                ui.visuals().text_color(),
            );
        }
        let display = &mut state.node_display[index];
        let tooltip = display.tooltip.get_or_insert_with(|| {
            Arc::new(egui::RichText::new(format!(
                "{}\n{}\n{}",
                node.label, display.type_name, node.id
            )))
        });
        interaction.on_hover_text(tooltip.clone());
    }
    if let Some(selected) = selected {
        state.select(Some(&selected), false);
    }
}

fn edge_intersects_clip(points: [Pos2; 4], clip: Rect, margin: f32) -> bool {
    let bounds = Rect::from_points(&points)
        .union(Rect::from_center_size(points[3], Vec2::splat(20.0)))
        .expand(margin);
    bounds.intersects(clip)
}

fn entity_list(ui: &mut Ui, state: &mut GraphViewState, snapshot: &GraphSnapshot) {
    let page_count = state.visible_nodes.len().div_ceil(PAGE_SIZE).max(1);
    state.page = state.page.min(page_count - 1);
    let mut selection = None;
    egui::ScrollArea::vertical()
        .id_salt("graph_entity_list")
        .max_height((ui.available_height() - 80.0).max(240.0))
        .show(ui, |ui| {
            for &index in state
                .visible_nodes
                .iter()
                .skip(state.page * PAGE_SIZE)
                .take(PAGE_SIZE)
            {
                let node = &snapshot.nodes[index];
                ui.push_id(&node.id, |ui| {
                    if inspect::selectable(
                        ui,
                        state.selected_id.as_deref() == Some(&node.id),
                        &node.label,
                    )
                    .clicked()
                    {
                        selection = Some(node.id.clone());
                    }
                    ui.weak(format!(
                        "{} · {} in / {} out",
                        type_name(&node.node_type),
                        state.incoming[index].len(),
                        state.outgoing[index].len()
                    ));
                    ui.separator();
                });
            }
        });
    if let Some(id) = selection {
        state.select(Some(&id), false);
    }
    ui.horizontal_wrapped(|ui| {
        if enabled_button(ui, state.page > 0, "Previous entities").clicked() {
            state.page -= 1;
        }
        ui.label(format!("Page {} of {page_count}", state.page + 1));
        if enabled_button(ui, state.page + 1 < page_count, "Next entities").clicked() {
            state.page += 1;
        }
    });
}

fn inspector(ui: &mut Ui, state: &mut GraphViewState, snapshot: &GraphSnapshot) {
    let selected = state
        .selected_id
        .as_ref()
        .and_then(|id| state.node_indices.get(id))
        .copied();
    egui::ScrollArea::vertical().id_salt("graph_inspector").show(ui, |ui| {
        ui.heading("Entity details");
        let Some(index) = selected else {
            empty_state(ui, "Select an entity", "Choose a graph node or use the list to inspect its identifier and connections.");
            if inspect::button(ui, "Open entity list").clicked() {
                state.display = GraphDisplay::List;
            }
            return;
        };
        let node = &snapshot.nodes[index];
        ui.colored_label(type_color(&node.node_type), type_name(&node.node_type));
        ui.label(egui::RichText::new(&node.label).monospace().strong());
        ui.label("Entity ID");
        ui.add(egui::Label::new(egui::RichText::new(&node.id).monospace()).wrap());
        ui.horizontal_wrapped(|ui| {
            if inspect::button(ui, "Copy entity ID").clicked() {
                ui.ctx().copy_text(node.id.clone());
            }
            if inspect::button(ui, "Clear selected entity").clicked() {
                state.select(None, false);
            }
        });
        ui.add_space(8.0);
        ui.label(format!("Inbound {} · Outbound {}", state.incoming[index].len(), state.outgoing[index].len()));
        if inspect::button(ui, "Show on graph").clicked() {
            state.display = GraphDisplay::Graph;
            state.select(Some(&node.id), true);
        }
        ui.separator();
        let incoming = &state.incoming[index];
        let outgoing = &state.outgoing[index];
        if incoming.is_empty() && outgoing.is_empty() {
            ui.label("No connections to other indexed POUs. This may be an entry point or a standalone entity.");
        }
        let mut select = relationship_list(ui, snapshot, &state.node_indices, incoming, true, &mut state.show_all_incoming);
        select = relationship_list(ui, snapshot, &state.node_indices, outgoing, false, &mut state.show_all_outgoing).or(select);
        if let Some(id) = select {
            state.select(Some(&id), true);
        }
    });
}

fn relationship_list(
    ui: &mut Ui,
    snapshot: &GraphSnapshot,
    node_indices: &HashMap<String, usize>,
    edges: &[usize],
    incoming: bool,
    expanded: &mut bool,
) -> Option<String> {
    if edges.is_empty() {
        return None;
    }
    let title = if incoming {
        "Incoming relationships"
    } else {
        "Outgoing relationships"
    };
    ui.strong(format!("{title} ({})", edges.len()));
    let mut selection = None;
    ui.push_id(title, |ui| {
        for &edge_index in edges.iter().take(if *expanded { edges.len() } else { 10 }) {
            let edge = &snapshot.edges[edge_index];
            let id = if incoming { &edge.source } else { &edge.target };
            let label = node_indices
                .get(id)
                .map(|&index| snapshot.nodes[index].label.as_str())
                .unwrap_or(id);
            ui.push_id(&edge.id, |ui| {
                if inspect::button(ui, label).clicked() {
                    selection = Some(id.clone());
                }
                ui.weak(&edge.relation);
            });
        }
        if edges.len() > 10 {
            let label = if *expanded {
                "Show fewer relationships".to_owned()
            } else {
                format!("Show all {} relationships", edges.len())
            };
            if inspect::button(ui, &label).clicked() {
                *expanded = !*expanded;
            }
        }
    });
    selection
}

fn layout_positions(snapshot: &GraphSnapshot) -> Vec<Pos2> {
    let mut ordered: Vec<usize> = (0..snapshot.nodes.len()).collect();
    ordered.sort_unstable_by(|&a, &b| {
        snapshot.nodes[a]
            .label
            .cmp(&snapshot.nodes[b].label)
            .then_with(|| snapshot.nodes[a].id.cmp(&snapshot.nodes[b].id))
    });
    let indices: HashMap<&str, usize> = snapshot
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.as_str(), index))
        .collect();
    let mut children = vec![Vec::new(); snapshot.nodes.len()];
    let mut incoming = vec![false; snapshot.nodes.len()];
    for edge in &snapshot.edges {
        if let (Some(&source), Some(&target)) = (
            indices.get(edge.source.as_str()),
            indices.get(edge.target.as_str()),
        ) {
            children[source].push(target);
            incoming[target] = true;
        }
    }
    for children in &mut children {
        children.sort_unstable_by(|&a, &b| snapshot.nodes[a].id.cmp(&snapshot.nodes[b].id));
    }
    let roots = ordered
        .iter()
        .copied()
        .filter(|&index| !incoming[index])
        .chain(ordered.iter().copied());
    let mut depths = vec![None; snapshot.nodes.len()];
    let mut queue = VecDeque::new();
    for root in roots {
        if depths[root].is_some() {
            continue;
        }
        depths[root] = Some(0usize);
        queue.push_back(root);
        while let Some(index) = queue.pop_front() {
            let depth = depths[index].unwrap_or(0);
            for &child in &children[index] {
                if depths[child].is_none() {
                    depths[child] = Some(depth + 1);
                    queue.push_back(child);
                }
            }
        }
    }
    let mut rows = vec![0usize; snapshot.nodes.len().max(1)];
    let mut positions = vec![Pos2::ZERO; snapshot.nodes.len()];
    for index in ordered {
        let column = depths[index].unwrap_or(0);
        positions[index] = egui::pos2(column as f32 * 310.0, rows[column] as f32 * 120.0);
        rows[column] += 1;
    }
    positions
}

fn enabled_button(ui: &mut Ui, enabled: bool, label: &str) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    inspect::record(ui.ctx(), label, &response);
    response
}

fn empty_state(ui: &mut Ui, title: &str, description: &str) {
    ui.add_space(24.0);
    ui.strong(title);
    ui.add_space(6.0);
    ui.label(description);
    ui.add_space(16.0);
}

fn notice(ui: &mut Ui, message: &str) {
    ui.colored_label(ui.visuals().warn_fg_color, message);
}

fn type_name(value: &str) -> String {
    if value == "all" {
        return "All types".to_owned();
    }
    let mut characters = value.chars();
    let mut name = String::new();
    if let Some(first) = characters.next() {
        name.extend(first.to_uppercase());
    }
    for character in characters {
        if character == '_' {
            name.push(' ');
        } else {
            name.extend(character.to_lowercase());
        }
    }
    name
}

fn type_color(node_type: &str) -> Color32 {
    match node_type {
        "PROGRAM" => Color32::from_rgb(73, 142, 225),
        "FUNCTION_BLOCK" => Color32::from_rgb(58, 160, 115),
        "FUNCTION" => Color32::from_rgb(164, 112, 220),
        "INTERFACE" => Color32::from_rgb(203, 140, 62),
        _ => Color32::from_rgb(112, 136, 158),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphEdge, GraphNode};

    fn snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: [
                ("root", "Main", "PROGRAM"),
                ("pump", "Насос", "FUNCTION_BLOCK"),
                ("valve", "Valve", "FUNCTION_BLOCK"),
                ("standalone", "Standalone", "FUNCTION"),
            ]
            .into_iter()
            .map(|(id, label, node_type)| GraphNode {
                id: id.to_owned(),
                label: label.to_owned(),
                node_type: node_type.to_owned(),
            })
            .collect(),
            edges: [
                ("root_pump", "root", "pump"),
                ("root_valve", "root", "valve"),
                ("pump_valve", "pump", "valve"),
                ("valve_pump", "valve", "pump"),
                ("self", "standalone", "standalone"),
            ]
            .into_iter()
            .map(|(id, source, target)| GraphEdge {
                id: id.to_owned(),
                source: source.to_owned(),
                target: target.to_owned(),
                relation: "CALLS".to_owned(),
            })
            .collect(),
            omitted_edges: 2,
        }
    }

    #[test]
    fn cyclic_disconnected_layout_is_deterministic_under_input_permutation() {
        let original = snapshot();
        let expected: BTreeMap<_, _> = original
            .nodes
            .iter()
            .zip(layout_positions(&original))
            .map(|(node, position)| (node.id.clone(), position))
            .collect();
        let mut permuted = original.clone();
        permuted.nodes.reverse();
        permuted.edges.reverse();
        let actual: BTreeMap<_, _> = permuted
            .nodes
            .iter()
            .zip(layout_positions(&permuted))
            .map(|(node, position)| (node.id.clone(), position))
            .collect();
        assert_eq!(expected, actual);
        assert!(actual.values().all(|position| position.is_finite()));
        let unique: HashMap<_, _> = actual
            .values()
            .map(|position| ((position.x.to_bits(), position.y.to_bits()), ()))
            .collect();
        assert_eq!(unique.len(), original.nodes.len());
    }

    #[test]
    fn refresh_preserves_dragged_positions_and_clears_removed_selection() {
        let mut data = snapshot();
        let mut state = GraphViewState::default();
        state.synchronize(&data, 1);
        state.select(Some("pump"), false);
        state
            .positions
            .insert("pump".to_owned(), egui::pos2(915.0, -48.0));
        data.nodes.push(GraphNode {
            id: "added".to_owned(),
            label: "Added".to_owned(),
            node_type: "PROGRAM".to_owned(),
        });
        state.synchronize(&data, 2);
        assert_eq!(state.selected_id.as_deref(), Some("pump"));
        assert_eq!(state.node_position("pump"), Some([915.0, -48.0]));
        assert_eq!(state.visible_node_count(), 5);
        data.nodes.retain(|node| node.id != "pump");
        data.edges
            .retain(|edge| edge.source != "pump" && edge.target != "pump");
        state.synchronize(&data, 3);
        assert_eq!(state.selected_id, None);
        assert_eq!(state.node_position("pump"), None);
        assert_eq!(state.visible_node_count(), 4);
    }

    #[test]
    fn filters_hide_incident_edges_and_relationship_navigation_reveals_target() {
        let data = snapshot();
        let mut state = GraphViewState {
            query: "НАСОС".to_owned(),
            ..Default::default()
        };
        state.synchronize(&data, 1);
        assert_eq!(state.visible_node_count(), 1);
        assert_eq!(state.visible_edge_count(), 0);
        state.select(Some("valve"), true);
        assert_eq!(state.query, "");
        assert_eq!(state.node_type, "all");
        state.synchronize(&data, 1);
        assert_eq!(state.visible_node_count(), 4);
        assert_eq!(state.visible_edge_count(), 5);
        assert_eq!(state.focus_requested.as_deref(), Some("valve"));
        state.node_type = "FUNCTION_BLOCK".to_owned();
        state.synchronize(&data, 1);
        assert_eq!(state.visible_node_count(), 2);
        assert_eq!(state.visible_edge_count(), 2);
    }

    #[test]
    fn zoom_keeps_pointer_world_position_and_fit_remains_bounded() {
        let data = snapshot();
        let mut state = GraphViewState::default();
        state.synchronize(&data, 1);
        state.pan = egui::vec2(125.0, -33.0);
        state.zoom = 0.75;
        let anchor = egui::vec2(210.0, 150.0);
        let world_before = (anchor - state.pan) / state.zoom;
        state.zoom_at(anchor, 1.8);
        let world_after = (anchor - state.pan) / state.zoom;
        assert!((world_before - world_after).length() < 0.001);
        state.fit(&data, egui::vec2(800.0, 500.0));
        assert!(state.pan.is_finite());
        assert!((0.05..=1.2).contains(&state.zoom));
        state.clear_snapshot();
        assert_eq!(state.visible_node_count(), 0);
        assert_eq!(state.selected_id, None);
    }

    #[test]
    fn edge_clip_keeps_bowing_curves_self_loops_and_arrow_only_intersections() {
        let clip = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 100.0));
        for points in [
            [
                egui::pos2(-30.0, 20.0),
                egui::pos2(180.0, 20.0),
                egui::pos2(180.0, 80.0),
                egui::pos2(-30.0, 80.0),
            ],
            [
                egui::pos2(100.0, 140.0),
                egui::pos2(180.0, -30.0),
                egui::pos2(-80.0, -30.0),
                egui::pos2(0.0, 140.0),
            ],
            [
                egui::pos2(120.0, 50.0),
                egui::pos2(118.0, 50.0),
                egui::pos2(104.0, 50.0),
                egui::pos2(105.0, 50.0),
            ],
            [
                egui::pos2(-1.0, 20.0),
                egui::pos2(-1.0, 30.0),
                egui::pos2(-1.0, 40.0),
                egui::pos2(-1.0, 50.0),
            ],
        ] {
            assert!(edge_intersects_clip(points, clip, 3.0));
        }
        assert!(!edge_intersects_clip(
            [
                egui::pos2(-150.0, -50.0),
                egui::pos2(-120.0, -40.0),
                egui::pos2(-80.0, -20.0),
                egui::pos2(-60.0, -20.0),
            ],
            clip,
            3.0,
        ));
    }

    fn mesh_data(primitives: Vec<egui::ClippedPrimitive>) -> Vec<(Rect, egui::Mesh)> {
        primitives
            .into_iter()
            .map(|primitive| match primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => (primitive.clip_rect, mesh),
                egui::epaint::Primitive::Callback(_) => panic!("unexpected paint callback"),
            })
            .collect()
    }

    fn edge_shapes(points: [Pos2; 4]) -> Vec<egui::Shape> {
        let target = points[3];
        let arrow = (target - points[2]).normalized() * 10.0;
        let origin = target - arrow;
        let tip = origin + arrow;
        let rotation = egui::emath::Rot2::from_angle(std::f32::consts::TAU / 10.0);
        let tip_length = arrow.length() * 0.25;
        let direction = arrow.normalized();
        let stroke = Stroke::new(1.5, Color32::WHITE);
        vec![
            egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                Stroke::new(2.0, Color32::WHITE),
            )
            .into(),
            egui::Shape::line_segment([origin, tip], stroke),
            egui::Shape::line_segment([tip, tip - tip_length * (rotation * direction)], stroke),
            egui::Shape::line_segment(
                [tip, tip - tip_length * (rotation.inverse() * direction)],
                stroke,
            ),
        ]
    }

    #[test]
    fn conservative_edge_culling_preserves_unculled_tessellated_meshes() {
        let clip = Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(310.0, 220.0));
        let mut corpus = Vec::new();
        for zoom in [0.05, 0.2, 0.45, 1.0, 2.0] {
            for x in [-700.0, -120.0, -25.0, 0.0, 90.0, 305.0, 325.0, 700.0] {
                for y in [-700.0, -110.0, 10.0, 100.0, 225.0, 700.0] {
                    let origin = egui::pos2(x, y);
                    corpus.push([
                        origin,
                        origin + egui::vec2(210.0, -90.0) * zoom,
                        origin + egui::vec2(-110.0, 90.0) * zoom,
                        origin + egui::vec2(150.0, 120.0) * zoom,
                    ]);
                    corpus.push([
                        origin + egui::vec2(220.0, 38.0) * zoom,
                        origin + egui::vec2(300.0, -72.0) * zoom,
                        origin + egui::vec2(-80.0, -72.0) * zoom,
                        origin + egui::vec2(0.0, 38.0) * zoom,
                    ]);
                }
            }
        }
        for pixels_per_point in [0.75_f32, 1.0, 1.5, 2.0, 3.0] {
            let mut original = Vec::new();
            let mut culled = Vec::new();
            let background = egui::epaint::ClippedShape::new(
                clip,
                egui::Shape::rect_filled(clip, 0, Color32::BLACK),
            );
            original.push(background.clone());
            culled.push(background);
            let mut omitted = 0;
            for &points in &corpus {
                let keep = edge_intersects_clip(points, clip, 2.0 + pixels_per_point.recip());
                for shape in edge_shapes(points) {
                    let shape = egui::epaint::ClippedShape::new(clip, shape);
                    original.push(shape.clone());
                    if keep {
                        culled.push(shape);
                    }
                }
                omitted += usize::from(!keep);
            }
            assert!(omitted > corpus.len() / 2);
            let tessellate = |shapes| {
                mesh_data(
                    egui::epaint::Tessellator::new(
                        pixels_per_point,
                        Default::default(),
                        [1, 1],
                        Vec::new(),
                    )
                    .tessellate_shapes(shapes),
                )
            };
            assert_eq!(tessellate(original), tessellate(culled));
        }
    }

    #[test]
    fn cached_tooltip_preserves_text_mesh_and_updates_on_snapshot_revision() {
        let mut snapshot = snapshot();
        let mut state = GraphViewState::default();
        state.synchronize(&snapshot, 1);
        let index = state.node_indices["pump"];
        let text = format!(
            "{}\n{}\n{}",
            snapshot.nodes[index].label,
            type_name(&snapshot.nodes[index].node_type),
            snapshot.nodes[index].id
        );
        let tooltip = Arc::new(egui::RichText::new(text.clone()));
        state.node_display[index].tooltip = Some(tooltip.clone());
        state.synchronize(&snapshot, 1);
        assert!(Arc::ptr_eq(
            state.node_display[index].tooltip.as_ref().unwrap(),
            &tooltip
        ));
        let render = |text: egui::WidgetText| {
            let context = egui::Context::default();
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 300.0))),
                    ..Default::default()
                },
                |ui| {
                    ui.set_max_width(ui.spacing().tooltip_width);
                    ui.add(egui::Label::new(text.clone()));
                },
            );
            let shapes = std::mem::take(&mut output.shapes);
            let result = mesh_data(context.tessellate(shapes, output.pixels_per_point));
            output.drop_without_applying_deltas();
            result
        };
        assert_eq!(render(text.clone().into()), render(tooltip.clone().into()));
        assert_eq!(tooltip.text(), text);
        snapshot.nodes[index].label = "Насос обновлён 🚀".to_owned();
        snapshot.nodes[index].node_type = "PROGRAM".to_owned();
        state.synchronize(&snapshot, 2);
        assert!(state.node_display[index].tooltip.is_none());
        assert_eq!(state.node_display[index].type_name, "Program");
    }
}
