use std::{collections::BTreeMap, fmt::Write, hint::black_box, time::Instant};

use clap::Parser;
use egui::{Context, RawInput, Rect, TextureId, epaint::Primitive};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use stgraph_ui::{
    app::{DashboardApp, SavedState, Section},
    inspect,
    model::{ConnectionState, GraphEdge, GraphNode, GraphSnapshot, MAX_EVENTS},
    views::ActivityMode,
};

#[cfg(feature = "allocation-metrics")]
#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;

#[derive(Parser)]
struct Arguments {
    #[arg(long)]
    case: String,
    #[arg(long)]
    size: usize,
    #[arg(long, default_value_t = 40)]
    samples: usize,
    #[arg(long, default_value_t = 32)]
    warmup: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameOutput {
    meshes: usize,
    vertices: usize,
    indices: usize,
    visible_nodes: usize,
    visible_edges: usize,
    visible_triangles: usize,
    visible_output_sha256: String,
    output_sha256: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    phase: usize,
    query: &'static str,
    layout_ns: Option<u128>,
    tessellation_ns: Option<u128>,
    frame_ns: Option<u128>,
    rust_allocation_calls: Option<u64>,
    rust_allocated_bytes: Option<u64>,
    output: FrameOutput,
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut output, "{byte:02x}").unwrap();
    }
    output
}

fn digest(value: &impl Serialize) -> String {
    hex(&Sha256::digest(serde_json::to_vec(value).unwrap()))
}

fn is_graph(case: &str) -> bool {
    case.starts_with("graph_")
}

fn phase(case: &str, sample: usize) -> usize {
    if case.ends_with("filters") {
        sample % 4
    } else {
        0
    }
}

fn query(case: &str, phase: usize) -> &'static str {
    if is_graph(case) {
        ["", "Valve", "NoSuchNode", "POU000"][phase]
    } else {
        ["", "Valve", "NoSuchEvent", "tool_completed"][phase]
    }
}

fn graph_selected(index: usize, phase: usize) -> bool {
    match phase {
        0 => true,
        1 => index.is_multiple_of(7),
        2 => false,
        3 => index < 1_000,
        _ => unreachable!(),
    }
}

fn graph_counts(size: usize, phase: usize) -> (usize, usize) {
    let nodes = (0..size)
        .filter(|&index| graph_selected(index, phase))
        .count();
    let edges = (0..size)
        .flat_map(|source| [1, 17].map(move |distance| (source, source + distance)))
        .filter(|&(source, target)| {
            target < size && graph_selected(source, phase) && graph_selected(target, phase)
        })
        .count();
    (nodes, edges)
}

fn fixture(args: &Arguments, ctx: &Context) -> DashboardApp {
    let mut state = SavedState {
        section: if is_graph(&args.case) {
            Section::Graph
        } else {
            Section::Activity
        },
        ..Default::default()
    };
    state.activity.mode = ActivityMode::Raw;
    let mut app = DashboardApp::headless(ctx.clone(), state, "http://127.0.0.1:61131".to_owned());
    app.model.telemetry.connection = ConnectionState::Open { since: 0.0 };
    app.model.telemetry.workspace = Some("/benchmark/PLC".to_owned());
    if is_graph(&args.case) {
        let nodes: Vec<_> = (0..args.size)
            .map(|index| GraphNode {
                id: format!("node-{index:06}"),
                label: format!(
                    "{} POU{index:06}",
                    if index.is_multiple_of(7) {
                        "Valve"
                    } else {
                        "Pump"
                    }
                ),
                node_type: if index.is_multiple_of(5) {
                    "PROGRAM"
                } else {
                    "FUNCTION_BLOCK"
                }
                .to_owned(),
            })
            .collect();
        let edges = (0..args.size)
            .flat_map(|source| [1, 17].map(move |distance| (source, source + distance)))
            .filter(|&(_, target)| target < args.size)
            .map(|(source, target)| GraphEdge {
                id: format!("edge-{source}-{target}"),
                source: nodes[source].id.clone(),
                target: nodes[target].id.clone(),
                relation: "CALLS".to_owned(),
            })
            .collect();
        app.model.graph.data = Some(GraphSnapshot {
            nodes,
            edges,
            omitted_edges: 0,
        });
        app.model.graph.revision = 1;
        app.model.graph.updated_at = Some(0.0);
    } else {
        let events: Vec<_> = (0..args.size)
            .map(|index| json!({
                "id": index + 1,
                "ts": 1_700_000_000_000_u64 + index as u64 * 1000,
                "kind": if index.is_multiple_of(3) { "tool_completed" } else { "index_file_done" },
                "callId": format!("call-{index:06}"),
                "tool": "search",
                "durationMs": 5,
                "entities": 3,
                "edges": 2,
                "file": format!("PLC/{index:06}.st"),
                "message": format!("{} {} Насос 😀", if index.is_multiple_of(7) { "Valve" } else { "Pump" }, "payload ".repeat(12)),
            }))
            .collect();
        assert!(app.model.telemetry.ingest(&json!({"type":"events", "schemaVersion":2, "streamId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "events":events}).to_string()));
        assert_eq!(app.model.telemetry.events.len(), args.size);
    }
    app
}

fn paint(
    ctx: &Context,
    app: &mut DashboardApp,
    args: &Arguments,
    sample: usize,
) -> (Vec<egui::ClippedPrimitive>, u128, u128, u128) {
    let started = Instant::now();
    let query = query(&args.case, phase(&args.case, sample));
    let filter = if is_graph(&args.case) {
        &mut app.state.graph.query
    } else {
        &mut app.state.activity.query
    };
    if filter != query {
        filter.clear();
        filter.push_str(query);
    }
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            time: Some(ctx.cumulative_frame_nr() as f64 / 60.0),
            ..Default::default()
        },
        |ui| app.show(ui),
    );
    let layout_ns = started.elapsed().as_nanos();
    let tessellation_started = Instant::now();
    let shapes = std::mem::take(&mut output.shapes);
    let primitives = ctx.tessellate(shapes, output.pixels_per_point);
    let tessellation_ns = tessellation_started.elapsed().as_nanos();
    let frame_ns = started.elapsed().as_nanos();
    output.drop_without_applying_deltas();
    (primitives, layout_ns, tessellation_ns, frame_ns)
}

fn settle_graph(ctx: &Context, app: &mut DashboardApp, args: &Arguments) -> usize {
    if !is_graph(&args.case) {
        return 0;
    }
    for frame in 1..=600 {
        drop(black_box(paint(ctx, app, args, 0)));
        if !app.state.graph.layout_active() {
            return frame;
        }
    }
    panic!("Graph layout did not settle within the 600-frame setup budget");
}

fn measurement_renderer(
    ctx: Context,
    app: DashboardApp,
    args: &Arguments,
) -> (Context, DashboardApp) {
    if !is_graph(&args.case) {
        return (ctx, app);
    }
    let ctx = Context::default();
    let mut measured =
        DashboardApp::headless(ctx.clone(), app.state, "http://127.0.0.1:61131".to_owned());
    measured.model = app.model;
    (ctx, measured)
}

fn frame_output(primitives: &[egui::ClippedPrimitive], app: &DashboardApp) -> FrameOutput {
    let mut hasher = Sha256::new();
    let mut visible_hasher = Sha256::new();
    let mut visible_triangles = 0;
    let mut meshes = 0;
    let mut vertices = 0;
    let mut indices = 0;
    for primitive in primitives {
        for value in [
            primitive.clip_rect.min.x,
            primitive.clip_rect.min.y,
            primitive.clip_rect.max.x,
            primitive.clip_rect.max.y,
        ] {
            hasher.update(value.to_le_bytes());
        }
        let Primitive::Mesh(mesh) = &primitive.primitive else {
            panic!("The CPU dashboard benchmark must not contain unmeasured GPU callbacks");
        };
        meshes += 1;
        vertices += mesh.vertices.len();
        indices += mesh.indices.len();
        let (kind, identifier) = match mesh.texture_id {
            TextureId::Managed(value) => (0_u8, value),
            TextureId::User(value) => (1_u8, value),
        };
        hasher.update([kind]);
        hasher.update(identifier.to_le_bytes());
        hasher.update(mesh.vertices.len().to_le_bytes());
        for vertex in &mesh.vertices {
            for value in [vertex.pos.x, vertex.pos.y, vertex.uv.x, vertex.uv.y] {
                hasher.update(value.to_le_bytes());
            }
            hasher.update(vertex.color.to_array());
        }
        hasher.update(mesh.indices.len().to_le_bytes());
        for index in &mesh.indices {
            hasher.update(index.to_le_bytes());
        }
        assert!(mesh.indices.len().is_multiple_of(3));
        for indices in mesh.indices.as_chunks::<3>().0 {
            let vertices = [0, 1, 2].map(|index| mesh.vertices[indices[index] as usize]);
            let minimum = egui::pos2(
                vertices
                    .iter()
                    .map(|vertex| vertex.pos.x)
                    .fold(f32::INFINITY, f32::min),
                vertices
                    .iter()
                    .map(|vertex| vertex.pos.y)
                    .fold(f32::INFINITY, f32::min),
            );
            let maximum = egui::pos2(
                vertices
                    .iter()
                    .map(|vertex| vertex.pos.x)
                    .fold(f32::NEG_INFINITY, f32::max),
                vertices
                    .iter()
                    .map(|vertex| vertex.pos.y)
                    .fold(f32::NEG_INFINITY, f32::max),
            );
            if !Rect::from_min_max(minimum, maximum).intersects(primitive.clip_rect) {
                continue;
            }
            visible_triangles += 1;
            for value in [
                primitive.clip_rect.min.x,
                primitive.clip_rect.min.y,
                primitive.clip_rect.max.x,
                primitive.clip_rect.max.y,
            ] {
                visible_hasher.update(value.to_le_bytes());
            }
            visible_hasher.update([kind]);
            visible_hasher.update(identifier.to_le_bytes());
            for vertex in vertices {
                for value in [vertex.pos.x, vertex.pos.y, vertex.uv.x, vertex.uv.y] {
                    visible_hasher.update(value.to_le_bytes());
                }
                visible_hasher.update(vertex.color.to_array());
            }
        }
    }
    assert!(
        meshes > 0 && vertices > 0 && indices > 0,
        "The benchmark must paint the real dashboard"
    );
    FrameOutput {
        meshes,
        vertices,
        indices,
        visible_nodes: app.state.graph.visible_node_count(),
        visible_edges: app.state.graph.visible_edge_count(),
        visible_triangles,
        visible_output_sha256: hex(&visible_hasher.finalize()),
        output_sha256: hex(&hasher.finalize()),
    }
}

fn check_semantics(
    ctx: &Context,
    app: &mut DashboardApp,
    args: &Arguments,
    sample: usize,
) -> serde_json::Value {
    let phase = phase(&args.case, sample);
    if is_graph(&args.case) {
        let (nodes, edges) = graph_counts(args.size, phase);
        assert_eq!(
            app.state.graph.visible_node_count(),
            nodes,
            "Graph filter lost or added nodes"
        );
        assert_eq!(
            app.state.graph.visible_edge_count(),
            edges,
            "Graph filter lost or added edges"
        );
        json!({"phase":phase,"visibleNodes":nodes,"visibleEdges":edges})
    } else {
        let matching = (0..args.size)
            .filter(|index| match phase {
                0 => true,
                1 => index.is_multiple_of(7),
                2 => false,
                3 => index.is_multiple_of(3),
                _ => unreachable!(),
            })
            .count();
        let expected = if matching == 0 {
            "No matching events".to_owned()
        } else {
            format!("{matching} matching events · newest first · expand for full payload")
        };
        assert!(
            inspect::texts(ctx).iter().any(|text| text == &expected),
            "Activity view did not paint the expected matching-event count"
        );
        json!({"phase":phase,"matchingEvents":matching,"retainedEvents":app.model.telemetry.events.len()})
    }
}

fn main() {
    let args = Arguments::parse();
    assert!(
        [
            "graph_steady",
            "graph_filters",
            "activity_steady",
            "activity_filters"
        ]
        .contains(&args.case.as_str()),
        "Unknown dashboard workload"
    );
    assert!(
        args.size > 0
            && args.size <= 100_000
            && args.samples > 0
            && args.samples <= 10_000
            && args.warmup >= 8
            && args.warmup.is_multiple_of(4),
        "Invalid dashboard benchmark size/sample/warmup budget"
    );
    assert!(
        is_graph(&args.case) || args.size <= MAX_EVENTS,
        "Activity fixture must respect the retained-event limit"
    );
    let ctx = Context::default();
    let mut app = fixture(&args, &ctx);
    let input_sha256 = digest(&app.model);
    let settle_frames = settle_graph(&ctx, &mut app, &args);
    let (ctx, mut app) = measurement_renderer(ctx, app, &args);
    for sample in 0..args.warmup {
        drop(black_box(paint(&ctx, &mut app, &args, sample)));
    }
    let mut samples = Vec::with_capacity(args.samples);
    let mut expected = BTreeMap::<usize, FrameOutput>::new();
    #[cfg(feature = "allocation-metrics")]
    let profiler = dhat::Profiler::builder()
        .testing()
        .trim_backtraces(Some(4))
        .build();
    for sample in args.warmup..args.warmup + args.samples {
        #[cfg(feature = "allocation-metrics")]
        let before = dhat::HeapStats::get();
        let (primitives, layout_ns, tessellation_ns, frame_ns) =
            paint(&ctx, &mut app, &args, sample);
        #[cfg(feature = "allocation-metrics")]
        let after = dhat::HeapStats::get();
        let output = frame_output(&primitives, &app);
        let phase = phase(&args.case, sample);
        if is_graph(&args.case) {
            assert!(
                !app.state.graph.layout_active(),
                "Steady rendering unexpectedly restarted graph physics"
            );
            assert_eq!(
                (output.visible_nodes, output.visible_edges),
                graph_counts(args.size, phase)
            );
        }
        if let Some(previous) = expected.get(&phase) {
            assert_eq!(
                &output, previous,
                "Warm dashboard geometry changed for an identical workload phase"
            );
        } else {
            expected.insert(phase, output.clone());
        }
        #[cfg(feature = "allocation-metrics")]
        let measurement = {
            let _ = (layout_ns, tessellation_ns, frame_ns);
            Sample {
                phase,
                query: query(&args.case, phase),
                layout_ns: None,
                tessellation_ns: None,
                frame_ns: None,
                rust_allocation_calls: Some(after.total_blocks - before.total_blocks),
                rust_allocated_bytes: Some(after.total_bytes - before.total_bytes),
                output,
            }
        };
        #[cfg(not(feature = "allocation-metrics"))]
        let measurement = Sample {
            phase,
            query: query(&args.case, phase),
            layout_ns: Some(layout_ns),
            tessellation_ns: Some(tessellation_ns),
            frame_ns: Some(frame_ns),
            rust_allocation_calls: None,
            rust_allocated_bytes: None,
            output,
        };
        samples.push(measurement);
        drop(black_box(primitives));
    }
    #[cfg(feature = "allocation-metrics")]
    drop(profiler);
    inspect::enable(&ctx);
    let phase_count = if args.case.ends_with("filters") { 4 } else { 1 };
    let mut semantic_checks = Vec::new();
    for offset in 0..phase_count {
        let sample = (args.warmup + args.samples).next_multiple_of(4) + offset;
        drop(black_box(paint(&ctx, &mut app, &args, sample)));
        semantic_checks.push(check_semantics(&ctx, &mut app, &args, sample));
    }
    let final_model_sha256 = digest(&app.model);
    assert_eq!(
        input_sha256, final_model_sha256,
        "Rendering mutated the source model"
    );
    println!(
        "{}",
        json!({
            "formatVersion":1,"passed":true,"case":args.case,"size":args.size,
            "mode":if cfg!(feature="allocation-metrics") {"allocations"} else {"timing"},
            "settleFrames":settle_frames,"warmupFrames":args.warmup,"inputSha256":input_sha256,"finalModelSha256":final_model_sha256,
            "screen":{"width":1440,"height":900,"pixelsPerPoint":ctx.pixels_per_point()},
            "scope":"Shared DashboardApp::show plus CPU tessellation after graph physics has settled. Graph state/model move to a fresh egui context before warmup; intermediate settling font-atlas history is excluded. Query updates included; initial physics settling, setup, network, GPU, output hashing, output destruction and semantic inspection excluded. Frames are forced, not idle redraws or end-to-end browser FPS.",
            "fixture":{"nodes":app.model.graph.data.as_ref().map_or(0, |graph|graph.nodes.len()),"edges":app.model.graph.data.as_ref().map_or(0, |graph|graph.edges.len()),"events":app.model.telemetry.events.len()},
            "semanticChecks":semantic_checks,"phaseOutputs":expected,"samples":samples,
        })
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_measurement_renderer_keeps_settled_model_and_node_positions() {
        let args = Arguments {
            case: "graph_filters".to_owned(),
            size: 40,
            samples: 4,
            warmup: 8,
        };
        let ctx = Context::default();
        let mut app = fixture(&args, &ctx);
        settle_graph(&ctx, &mut app, &args);
        let before = digest(&app.model);
        let positions: Vec<_> = (0..args.size)
            .map(|index| app.state.graph.node_position(&format!("node-{index:06}")))
            .collect();
        let (ctx, mut app) = measurement_renderer(ctx, app, &args);
        assert_eq!(ctx.cumulative_frame_nr(), 0);
        for phase in 0..4 {
            drop(paint(&ctx, &mut app, &args, phase));
            assert!(!app.state.graph.layout_active());
            for (index, position) in positions.iter().enumerate() {
                assert_eq!(
                    app.state.graph.node_position(&format!("node-{index:06}")),
                    *position
                );
            }
        }
        assert_eq!(digest(&app.model), before);
    }

    fn geometry(triangles: &[[egui::Pos2; 3]]) -> egui::ClippedPrimitive {
        let mut mesh = egui::epaint::Mesh::default();
        for triangle in triangles {
            for position in triangle {
                mesh.indices.push(mesh.vertices.len() as u32);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: *position,
                    uv: egui::Pos2::ZERO,
                    color: egui::Color32::WHITE,
                });
            }
        }
        egui::ClippedPrimitive {
            clip_rect: Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(20.0, 20.0)),
            primitive: Primitive::Mesh(mesh),
        }
    }

    #[test]
    fn canonical_digest_ignores_offscreen_triangles_and_keeps_crossing_triangles() {
        let args = Arguments {
            case: "graph_steady".to_owned(),
            size: 1,
            samples: 1,
            warmup: 8,
        };
        let app = fixture(&args, &Context::default());
        let inside = [
            egui::pos2(2.0, 2.0),
            egui::pos2(4.0, 2.0),
            egui::pos2(2.0, 4.0),
        ];
        let outside = [
            egui::pos2(100.0, 100.0),
            egui::pos2(110.0, 100.0),
            egui::pos2(100.0, 110.0),
        ];
        let crossing = [
            egui::pos2(-2.0, 10.0),
            egui::pos2(25.0, 10.0),
            egui::pos2(12.0, -4.0),
        ];
        let original = frame_output(&[geometry(&[outside, inside, crossing])], &app);
        let culled = frame_output(&[geometry(&[inside, crossing])], &app);
        assert_eq!(original.visible_triangles, 2);
        assert_ne!(original.output_sha256, culled.output_sha256);
        assert_eq!(original.visible_output_sha256, culled.visible_output_sha256);
        let lost_crossing = frame_output(&[geometry(&[inside])], &app);
        assert_ne!(
            culled.visible_output_sha256,
            lost_crossing.visible_output_sha256
        );
    }
}
