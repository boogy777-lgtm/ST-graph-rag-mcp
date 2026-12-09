use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};
use web_time::Instant;

use crate::force_layout::Layout;
use crate::inspect;
use crate::model::{GraphSnapshot, Resource};

const PAGE_SIZE: usize = 25;
const MIN_ZOOM: f32 = 0.03;
const MAX_ZOOM: f32 = 5.0;
const FIT_MAX_ZOOM: f32 = 2.0;
const LAYOUT_SEED: u32 = 42;
const FRAME_LAYOUT_BUDGET: Duration = Duration::from_millis(4);

struct NodeDisplay {
    type_name: String,
    tooltip: Option<Arc<egui::RichText>>,
    radius: f32,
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
    positions: Vec<Pos2>,
    #[serde(skip)]
    layout: Option<Layout>,
    #[serde(skip)]
    layout_to_node: Vec<usize>,
    #[serde(skip)]
    node_to_layout: Vec<u32>,
    #[serde(skip)]
    edge_endpoints: Vec<Option<(usize, usize)>>,
    #[serde(skip)]
    neighbors: Vec<bool>,
    #[serde(skip)]
    paused: bool,
    #[serde(skip)]
    auto_fit: bool,
    #[serde(skip)]
    dragged_node: Option<usize>,
    #[serde(skip)]
    drag_offset: Vec2,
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
    scope_revision: Option<u64>,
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
            positions: Vec::new(),
            layout: None,
            layout_to_node: Vec::new(),
            node_to_layout: Vec::new(),
            edge_endpoints: Vec::new(),
            neighbors: Vec::new(),
            paused: false,
            auto_fit: true,
            dragged_node: None,
            drag_offset: Vec2::ZERO,
            node_indices: HashMap::new(),
            node_display: Vec::new(),
            incoming: Vec::new(),
            outgoing: Vec::new(),
            type_counts: BTreeMap::new(),
            visible_nodes: Vec::new(),
            visible_edges: Vec::new(),
            revision: None,
            scope_revision: None,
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
        self.layout = None;
        self.layout_to_node.clear();
        self.node_to_layout.clear();
        self.edge_endpoints.clear();
        self.neighbors.clear();
        self.dragged_node = None;
        self.paused = false;
        self.auto_fit = true;
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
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
        self.show_all_incoming = false;
        self.show_all_outgoing = false;
    }

    fn synchronize(&mut self, snapshot: &GraphSnapshot, revision: u64) {
        if self.revision != Some(revision) {
            self.release_drag();
            let first_snapshot = self.revision.is_none();
            let indices: HashMap<_, _> = snapshot
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id.clone(), index))
                .collect();
            let (mut layout, layout_to_node, node_to_layout) = make_layout(snapshot, &indices);
            let mut initial = Vec::with_capacity(snapshot.nodes.len() * 2);
            for (engine_index, (x, y)) in layout.positions().enumerate() {
                let node = &snapshot.nodes[layout_to_node[engine_index]];
                let previous = self
                    .node_indices
                    .get(&node.id)
                    .and_then(|&index| self.positions.get(index))
                    .copied();
                let position = previous.unwrap_or_else(|| egui::pos2(x, y));
                initial.extend([position.x, position.y]);
            }
            layout.set_positions(&initial);
            self.node_indices = indices;
            self.layout = Some(layout);
            self.layout_to_node = layout_to_node;
            self.node_to_layout = node_to_layout;
            self.positions.resize(snapshot.nodes.len(), Pos2::ZERO);
            self.copy_positions();
            self.node_display.clear();
            self.node_display.reserve(snapshot.nodes.len());
            self.type_counts.clear();
            self.incoming = vec![Vec::new(); snapshot.nodes.len()];
            self.outgoing = vec![Vec::new(); snapshot.nodes.len()];
            self.neighbors.resize(snapshot.nodes.len(), false);
            self.edge_endpoints.clear();
            self.edge_endpoints.reserve(snapshot.edges.len());
            for (index, edge) in snapshot.edges.iter().enumerate() {
                let endpoints = self
                    .node_indices
                    .get(&edge.source)
                    .zip(self.node_indices.get(&edge.target))
                    .map(|(&s, &t)| (s, t));
                if let Some((source, target)) = endpoints {
                    self.outgoing[source].push(index);
                    self.incoming[target].push(index);
                }
                self.edge_endpoints.push(endpoints);
            }
            for (index, node) in snapshot.nodes.iter().enumerate() {
                self.node_display.push(NodeDisplay {
                    type_name: type_name(&node.node_type),
                    tooltip: None,
                    radius: (5.0
                        + ((self.incoming[index].len() + self.outgoing[index].len()) as f32)
                            .sqrt()
                            * 1.2)
                        .min(13.0),
                });
                *self.type_counts.entry(node.node_type.clone()).or_default() += 1;
            }
            if self
                .selected_id
                .as_ref()
                .is_some_and(|id| !self.node_indices.contains_key(id))
            {
                self.select(None, false);
            }
            self.revision = Some(revision);
            self.filter_key = None;
            self.fit_requested |= first_snapshot;
            self.auto_fit |= first_snapshot;
        }
        let filters_changed = self
            .filter_key
            .as_ref()
            .is_none_or(|(query, node_type)| query != &self.query || node_type != &self.node_type);
        if filters_changed {
            self.release_drag();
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
            for (index, endpoints) in self.edge_endpoints.iter().enumerate() {
                if endpoints.is_some_and(|(source, target)| visible[source] && visible[target]) {
                    self.visible_edges.push(index);
                }
            }
            self.filter_key = Some((self.query.clone(), self.node_type.clone()));
            self.page = 0;
        }
    }

    fn copy_positions(&mut self) {
        if let Some(layout) = &self.layout {
            for (&node, (x, y)) in self.layout_to_node.iter().zip(layout.positions()) {
                self.positions[node] = egui::pos2(x, y);
            }
        }
    }

    fn advance_layout(&mut self) {
        if !self.layout_active() {
            return;
        }
        let start = Instant::now();
        if let Some(layout) = &mut self.layout {
            for _ in 0..8 {
                layout.tick(1);
                if layout.is_cooled() || start.elapsed() >= FRAME_LAYOUT_BUDGET {
                    break;
                }
            }
        }
        self.copy_positions();
    }

    pub fn layout_active(&self) -> bool {
        !self.paused
            && self
                .layout
                .as_ref()
                .is_some_and(|layout| !layout.is_cooled())
    }

    pub(crate) fn release_drag(&mut self) {
        if let Some(index) = self.dragged_node.take()
            && let Some(layout) = &mut self.layout
        {
            layout.release_node(self.node_to_layout[index]);
            if !self.paused {
                layout.reheat(0.3);
            }
        }
    }

    fn pin_drag(&mut self, index: usize, position: Pos2) {
        if !position.is_finite() {
            return;
        }
        self.dragged_node = Some(index);
        self.positions[index] = position;
        self.auto_fit = false;
        if let Some(layout) = &mut self.layout {
            layout.fix_node(
                self.node_to_layout[index],
                f64::from(position.x),
                f64::from(position.y),
            );
            if !self.paused {
                layout.reheat(0.3);
            }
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
            self.auto_fit = false;
        }
    }

    fn clear_filters(&mut self) {
        self.query.clear();
        self.node_type = "all".to_owned();
        self.page = 0;
    }

    fn reset_layout(&mut self, snapshot: &GraphSnapshot) {
        self.release_drag();
        let (layout, layout_to_node, node_to_layout) = make_layout(snapshot, &self.node_indices);
        self.layout = Some(layout);
        self.layout_to_node = layout_to_node;
        self.node_to_layout = node_to_layout;
        self.copy_positions();
        self.paused = false;
        self.auto_fit = true;
        self.fit_requested = true;
    }

    fn fit(&mut self, _snapshot: &GraphSnapshot, size: Vec2) {
        let mut bounds = Rect::NOTHING;
        for &index in &self.visible_nodes {
            bounds = bounds.union(Rect::from_center_size(
                self.positions[index],
                Vec2::splat((self.node_display[index].radius + 18.0) * 2.0),
            ));
        }
        if bounds.is_finite() && size.is_finite() {
            let available = (size - Vec2::splat(72.0)).max(Vec2::splat(1.0));
            self.zoom = (available.x / bounds.width().max(1.0))
                .min(available.y / bounds.height().max(1.0))
                .clamp(MIN_ZOOM, FIT_MAX_ZOOM);
            self.pan = size * 0.5 - bounds.center().to_vec2() * self.zoom;
        }
        self.fit_requested = false;
    }

    fn zoom_at(&mut self, anchor: Vec2, multiplier: f32) {
        if !anchor.is_finite() || !multiplier.is_finite() || multiplier <= 0.0 {
            return;
        }
        self.auto_fit = false;
        let previous = self.zoom;
        self.zoom = (self.zoom * multiplier).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = anchor - (anchor - self.pan) * (self.zoom / previous);
    }

    pub fn visible_node_count(&self) -> usize {
        self.visible_nodes.len()
    }
    pub fn visible_edge_count(&self) -> usize {
        self.visible_edges.len()
    }
    pub fn node_position(&self, id: &str) -> Option<[f32; 2]> {
        self.node_indices
            .get(id)
            .and_then(|&index| self.positions.get(index))
            .map(|position| [position.x, position.y])
    }
    pub fn zoom(&self) -> f32 {
        self.zoom
    }
}

fn make_layout(
    snapshot: &GraphSnapshot,
    indices: &HashMap<String, usize>,
) -> (Layout, Vec<usize>, Vec<u32>) {
    let mut ordered: Vec<_> = (0..snapshot.nodes.len()).collect();
    ordered.sort_unstable_by(|&a, &b| snapshot.nodes[a].id.cmp(&snapshot.nodes[b].id));
    let mut inverse = vec![0u32; ordered.len()];
    for (engine, &node) in ordered.iter().enumerate() {
        inverse[node] = engine as u32;
    }
    let mut pairs: Vec<_> = snapshot
        .edges
        .iter()
        .filter_map(|edge| {
            let (&source, &target) = indices.get(&edge.source).zip(indices.get(&edge.target))?;
            let (source, target) = (inverse[source], inverse[target]);
            (source != target).then_some((source.min(target), source.max(target)))
        })
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    let edges: Vec<_> = pairs
        .into_iter()
        .flat_map(|(source, target)| [source, target])
        .collect();
    let mut layout = Layout::new(ordered.len() as u32, &edges, LAYOUT_SEED);
    layout.set_params(0.06, -180.0, 0.55, 85.0, 0.9, 0.4, 0.035, f64::INFINITY);
    (layout, ordered, inverse)
}

pub fn show(
    ui: &mut Ui,
    state: &mut GraphViewState,
    resource: &Resource<GraphSnapshot>,
    online: bool,
) -> bool {
    let mut refresh = false;
    if state
        .scope_revision
        .is_some_and(|scope| scope != resource.scope_revision)
    {
        state.clear_snapshot();
    }
    state.scope_revision = Some(resource.scope_revision);
    if let Some(snapshot) = resource
        .data
        .as_ref()
        .filter(|graph| !graph.nodes.is_empty())
    {
        state.synchronize(snapshot, resource.revision);
    } else if resource.no_workspace
        || resource.data.is_some()
        || state
            .revision
            .is_some_and(|revision| revision != resource.revision)
    {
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
        GraphDisplay::List => {
            state.release_drag();
            entity_list(ui, state, snapshot);
        }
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
            state.auto_fit = false;
            state.fit_requested = true;
        }
        if inspect::button(ui, "Zoom in").clicked() {
            state.zoom_at(state.viewport_size * 0.5, 1.2);
        }
        if inspect::button(ui, "Zoom out").clicked() {
            state.zoom_at(state.viewport_size * 0.5, 1.0 / 1.2);
        }
        let pause_label = if state.paused {
            "Resume layout"
        } else {
            "Pause layout"
        };
        if inspect::button(ui, pause_label).clicked() {
            state.paused = !state.paused;
            state.auto_fit = false;
            if !state.paused
                && let Some(layout) = &mut state.layout
            {
                layout.reheat(0.3);
            }
        }
        ui.weak(format!("{:.0}%", state.zoom * 100.0));
    });
    ui.weak("Drag nodes to move them · drag background to pan · scroll to zoom");
    let desired = egui::vec2(
        ui.available_width(),
        (ui.available_height() - 64.0).max(280.0),
    );
    let (response, painter) = ui.allocate_painter(desired, Sense::click_and_drag());
    inspect::record(ui.ctx(), "Graph canvas", &response);
    let rect = response.rect;
    if state.viewport_size != rect.size() && state.viewport_size.min_elem() > 0.0 {
        state.pan += (rect.size() - state.viewport_size) * 0.5;
    }
    state.viewport_size = rect.size();
    painter.rect_filled(rect, 6, ui.visuals().extreme_bg_color);
    if !ui.input(|input| input.focused && input.pointer.primary_down()) {
        state.release_drag();
    }
    if let Some(index) = state.dragged_node
        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
    {
        let world = ((pointer - rect.min - state.pan) / state.zoom + state.drag_offset).to_pos2();
        state.pin_drag(index, world);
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
        if (scroll != 0.0 || pinch != 1.0)
            && let Some(pointer) = pointer
        {
            let multiplier = if pinch != 1.0 {
                pinch
            } else {
                (scroll * 0.002).exp()
            };
            state.zoom_at(pointer - rect.min, multiplier);
        }
    }
    if response.dragged() && state.dragged_node.is_none() {
        state.auto_fit = false;
        state.pan += ui.input(|input| input.pointer.delta());
    }
    if response.clicked() {
        state.select(None, false);
    }
    state.advance_layout();
    if state.fit_requested || state.auto_fit {
        state.fit(snapshot, rect.size());
    }
    if !state.layout_active() {
        state.auto_fit = false;
    }
    if let Some(id) = state.focus_requested.take()
        && let Some(&index) = state.node_indices.get(&id)
    {
        state.auto_fit = false;
        state.zoom = state.zoom.max(1.0);
        state.pan = rect.size() * 0.5 - state.positions[index].to_vec2() * state.zoom;
    }
    let pointer = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|point| rect.contains(*point));
    let hovered = pointer.and_then(|pointer| {
        state
            .visible_nodes
            .iter()
            .filter_map(|&index| {
                let center = rect.min + state.pan + state.positions[index].to_vec2() * state.zoom;
                let distance = center.distance_sq(pointer);
                let hit_radius = (state.node_display[index].radius * state.zoom).max(8.0);
                (distance <= hit_radius * hit_radius).then_some((index, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    });
    let highlighted = state.dragged_node.or(hovered).or_else(|| {
        state
            .selected_id
            .as_ref()
            .and_then(|id| state.node_indices.get(id).copied())
    });
    state.neighbors.fill(false);
    if let Some(index) = highlighted {
        state.neighbors[index] = true;
        for &edge in state.incoming[index].iter().chain(&state.outgoing[index]) {
            if let Some((source, target)) = state.edge_endpoints[edge] {
                state.neighbors[source] = true;
                state.neighbors[target] = true;
            }
        }
    }
    let edge_clip = painter.clip_rect();
    let edge_margin = 2.0 + ui.ctx().pixels_per_point().recip();
    for &edge_index in &state.visible_edges {
        let Some((source_index, target_index)) = state.edge_endpoints[edge_index] else {
            continue;
        };
        let source = rect.min + state.pan + state.positions[source_index].to_vec2() * state.zoom;
        let target = rect.min + state.pan + state.positions[target_index].to_vec2() * state.zoom;
        let active =
            highlighted.is_some_and(|index| index == source_index || index == target_index);
        let base_color = ui.visuals().text_color();
        let color = if active {
            ui.visuals().selection.stroke.color
        } else {
            base_color.gamma_multiply(if highlighted.is_some() { 0.07 } else { 0.19 })
        };
        let stroke = Stroke::new(if active { 1.8 } else { 1.0 }, color);
        if source_index == target_index {
            let radius = (state.node_display[source_index].radius * state.zoom).max(3.0);
            let lift = (radius * 3.2).max(18.0);
            let points = [
                source + egui::vec2(radius * 0.6, -radius * 0.7),
                source + egui::vec2(lift, -lift),
                source + egui::vec2(-lift, -lift),
                source + egui::vec2(-radius * 0.6, -radius * 0.7),
            ];
            if edge_intersects_clip(points, edge_clip, edge_margin) {
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    points,
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
                if active {
                    let arrow = (points[3] - points[2]).normalized() * 7.0;
                    painter.arrow(points[3] - arrow, arrow, stroke);
                }
            }
        } else {
            let delta = target - source;
            let length = delta.length();
            if length <= f32::EPSILON || !length.is_finite() {
                continue;
            }
            let direction = delta / length;
            let source_radius = (state.node_display[source_index].radius * state.zoom).max(2.5);
            let target_radius = (state.node_display[target_index].radius * state.zoom).max(2.5);
            if length <= source_radius + target_radius {
                continue;
            }
            let from = source + direction * source_radius;
            let to = target - direction * target_radius;
            if !line_intersects_clip(from, to, edge_clip, edge_margin) {
                continue;
            }
            painter.line_segment([from, to], stroke);
            if active {
                let arrow = direction * (length - source_radius - target_radius).min(9.0);
                painter.arrow(to - arrow, arrow, stroke);
            }
        }
    }
    let mut selected = None;
    for visible_index in 0..state.visible_nodes.len() {
        let index = state.visible_nodes[visible_index];
        let node = &snapshot.nodes[index];
        let mut center = rect.min + state.pan + state.positions[index].to_vec2() * state.zoom;
        let radius = (state.node_display[index].radius * state.zoom).max(2.5);
        let is_selected = state.selected_id.as_deref() == Some(&node.id);
        let is_hovered = hovered == Some(index);
        let draw_label = is_selected || is_hovered || state.zoom >= 0.65;
        let visible_rect =
            Rect::from_center_size(center, Vec2::splat(radius * 2.0)).expand2(if draw_label {
                egui::vec2(180.0, 30.0)
            } else {
                Vec2::splat(2.0)
            });
        if !rect.intersects(visible_rect) && state.dragged_node != Some(index) {
            continue;
        }
        let hit_rect = Rect::from_center_size(center, Vec2::splat(radius.max(8.0) * 2.0));
        let interaction = ui.interact(
            hit_rect.intersect(rect),
            ui.scope_id().with(("graph_node", &node.id)),
            Sense::click_and_drag(),
        );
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
        if interaction.drag_started() {
            let origin = ui
                .input(|input| input.pointer.press_origin())
                .unwrap_or(center);
            state.drag_offset =
                state.positions[index].to_vec2() - (origin - rect.min - state.pan) / state.zoom;
        }
        if interaction.dragged()
            && let Some(pointer) = interaction.interact_pointer_pos()
        {
            let world =
                ((pointer - rect.min - state.pan) / state.zoom + state.drag_offset).to_pos2();
            state.pin_drag(index, world);
            center = rect.min + state.pan + world.to_vec2() * state.zoom;
        }
        let dimmed = highlighted.is_some() && !state.neighbors[index];
        let color = type_color(&node.node_type).gamma_multiply(if dimmed { 0.25 } else { 1.0 });
        painter.circle_filled(center, radius, color);
        if is_selected || is_hovered {
            painter.circle_stroke(
                center,
                radius + 3.0,
                Stroke::new(1.5, ui.visuals().selection.stroke.color),
            );
        }
        if draw_label {
            painter.text(
                center + egui::vec2(0.0, radius + 5.0),
                Align2::CENTER_TOP,
                &node.label,
                FontId::monospace((12.0 * state.zoom.sqrt()).clamp(10.0, 15.0)),
                ui.visuals()
                    .text_color()
                    .gamma_multiply(if dimmed { 0.3 } else { 0.9 }),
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
        state.auto_fit = false;
        ui.ctx().request_repaint();
    }
    if state.dragged_node.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if hovered.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if state.layout_active() {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}

fn line_intersects_clip(source: Pos2, target: Pos2, clip: Rect, margin: f32) -> bool {
    Rect::from_two_pos(source, target)
        .expand(margin)
        .intersects(clip)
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

    fn layout_positions(snapshot: &GraphSnapshot) -> Vec<Pos2> {
        let indices = snapshot
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.clone(), index))
            .collect();
        let (mut layout, ordered, _) = make_layout(snapshot, &indices);
        layout.tick(600);
        assert!(layout.is_cooled());
        let mut positions = vec![Pos2::ZERO; snapshot.nodes.len()];
        for (index, (x, y)) in ordered.into_iter().zip(layout.positions()) {
            positions[index] = egui::pos2(x, y);
        }
        positions
    }

    #[test]
    fn disconnected_nodes_spread_in_both_axes_without_hierarchy() {
        let mut data = snapshot();
        data.edges.clear();
        let positions = layout_positions(&data);
        let bounds = Rect::from_points(&positions);
        assert!(bounds.width() > 40.0 && bounds.height() > 40.0);
        assert!((0.35..=2.85).contains(&(bounds.width() / bounds.height())));
    }

    #[test]
    fn settled_refresh_keeps_positions_camera_and_cooling() {
        let data = snapshot();
        let mut state = GraphViewState::default();
        state.synchronize(&data, 1);
        state.layout.as_mut().unwrap().tick(600);
        state.copy_positions();
        state.auto_fit = false;
        state.pan = egui::vec2(300.0, -20.0);
        state.zoom = 1.7;
        state.select(Some("pump"), false);
        let before = state.positions.clone();
        state.synchronize(&data, 1);
        state.advance_layout();
        assert_eq!(state.positions, before);
        assert_eq!(state.pan, egui::vec2(300.0, -20.0));
        assert_eq!(state.zoom, 1.7);
        assert_eq!(state.selected_id.as_deref(), Some("pump"));
        assert!(!state.layout_active());
    }

    #[test]
    fn dragging_pins_through_physics_and_filtering_releases_it() {
        let data = snapshot();
        let mut state = GraphViewState::default();
        state.synchronize(&data, 1);
        let index = state.node_indices["pump"];
        let target = egui::pos2(200.0, -115.0);
        state.pin_drag(index, target);
        state.layout.as_mut().unwrap().tick(50);
        state.copy_positions();
        assert_eq!(state.positions[index], target);
        assert_eq!(state.pan, Vec2::ZERO);
        assert!(!state.auto_fit);
        state.query = "Standalone".to_owned();
        state.synchronize(&data, 1);
        assert_eq!(state.dragged_node, None);
        state.layout.as_mut().unwrap().tick(600);
        state.copy_positions();
        assert_ne!(state.positions[index], target);
        assert!(state.positions.iter().all(|position| position.is_finite()));
    }

    #[test]
    fn fit_handles_single_node_loop_and_zero_sized_viewport() {
        let mut data = snapshot();
        data.nodes.retain(|node| node.id == "standalone");
        data.edges.retain(|edge| edge.source == "standalone");
        let mut state = GraphViewState::default();
        state.synchronize(&data, 1);
        state.layout.as_mut().unwrap().tick(600);
        state.copy_positions();
        for size in [Vec2::ZERO, egui::vec2(1200.0, 650.0)] {
            state.fit(&data, size);
            assert!(state.pan.is_finite() && state.zoom.is_finite());
            assert!((MIN_ZOOM..=FIT_MAX_ZOOM).contains(&state.zoom));
        }
        state.auto_fit = true;
        state.zoom_at(egui::vec2(25.0, 40.0), 1.2);
        assert!(!state.auto_fit);
        let before = (state.pan, state.zoom);
        state.zoom_at(Vec2::ZERO, f32::NAN);
        assert_eq!(before, (state.pan, state.zoom));
    }

    #[test]
    fn clearing_snapshot_discards_simulation_drag_and_camera() {
        let mut state = GraphViewState::default();
        state.synchronize(&snapshot(), 1);
        state.pin_drag(0, egui::pos2(900.0, -900.0));
        state.pan = egui::vec2(300.0, -20.0);
        state.zoom = 3.0;
        state.select(Some("pump"), false);
        state.clear_snapshot();
        assert!(state.layout.is_none() && state.dragged_node.is_none());
        assert_eq!(state.pan, Vec2::ZERO);
        assert_eq!(state.zoom, 1.0);
        assert!(state.selected_id.is_none());
        assert!(!state.layout_active());
    }

    #[test]
    fn new_workspace_resets_same_ids_even_when_loading_happened_on_another_screen() {
        let context = egui::Context::default();
        let mut state = GraphViewState::default();
        let mut resource = Resource::default();
        resource.loaded(snapshot(), 1.0);
        let render = |state: &mut GraphViewState, resource: &Resource<GraphSnapshot>| {
            context
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1440.0, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        show(ui, state, resource, true);
                    },
                )
                .drop_without_applying_deltas();
        };
        render(&mut state, &resource);
        state.paused = true;
        state.select(Some("pump"), false);
        state.pin_drag(state.node_indices["pump"], egui::pos2(900.0, -900.0));
        state.pan = egui::vec2(300.0, -20.0);
        state.zoom = 3.0;
        resource.scope_revision += 1;
        resource.revision += 1;
        resource.loaded(snapshot(), 2.0);
        render(&mut state, &resource);
        assert!(state.selected_id.is_none());
        assert!(state.dragged_node.is_none());
        assert!(!state.paused);
        assert_ne!(state.node_position("pump"), Some([900.0, -900.0]));
        assert_eq!(state.scope_revision, Some(resource.scope_revision));
        assert!(state.zoom <= FIT_MAX_ZOOM);
    }

    #[test]
    fn straight_edges_crossing_viewport_survive_culling() {
        let clip = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 100.0));
        assert!(line_intersects_clip(
            egui::pos2(-80.0, 50.0),
            egui::pos2(180.0, 50.0),
            clip,
            2.0
        ));
        assert!(line_intersects_clip(
            egui::pos2(50.0, -80.0),
            egui::pos2(50.0, 180.0),
            clip,
            2.0
        ));
        assert!(!line_intersects_clip(
            egui::pos2(-80.0, -20.0),
            egui::pos2(-20.0, -20.0),
            clip,
            2.0
        ));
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
        state.pin_drag(state.node_indices["pump"], egui::pos2(915.0, -48.0));
        state.release_drag();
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
        assert!((MIN_ZOOM..=FIT_MAX_ZOOM).contains(&state.zoom));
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
