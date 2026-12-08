use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use stgraph_core::source::SourceSnapshot;
use tokio_util::sync::CancellationToken;

use crate::store::{
    DbOwner, FilePublication, FileRow, GraphSnapshot, PouRow, RelationshipRow, TypeRow, VariableRow,
};

use super::filesystem::{Checkpoint, PreparedPage, VaultSession, write_stage};
use super::model::{
    CACHE_FILE, ExpectedBefore, INDEX_KEY, JOURNAL_FILE, MANIFEST_FILE, Manifest, ManifestPage,
    PageKind, PagePlan, PublishIntent, SERVICE_DIR,
};
use super::names::PageMapping;
use super::render::RenderSnapshot;
use super::{ExportError, ExportMode, ExportOptions, ExportStats, export, hash_bytes};

fn token() -> CancellationToken {
    CancellationToken::new()
}

fn options(vault: &Path, mode: ExportMode) -> ExportOptions {
    ExportOptions {
        vault_path: vault.to_path_buf(),
        mode,
        include_mermaid: true,
    }
}

fn graph(workspace: &Path) -> GraphSnapshot {
    let path = workspace.join("source.st");
    let source = "PROGRAM Main\nVAR_INPUT\nworker : Worker;\nmode : Mode;\nEND_VAR\nworker();\nEND_PROGRAM\nFUNCTION_BLOCK Worker\nEND_FUNCTION_BLOCK\nTYPE Mode : (Idle, Run);\nEND_TYPE\n";
    fs::write(&path, source).unwrap();
    let path = path.to_string_lossy().into_owned();
    GraphSnapshot {
        revision: 1,
        files: vec![FileRow {
            path: path.clone(),
            hash: SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec())
                .revision()
                .to_string(),
            index_version: 1,
            pou_count: 2,
            var_count: 2,
            ..FileRow::default()
        }],
        pous: vec![
            PouRow {
                id: "main".to_owned(),
                name: "Main".to_owned(),
                pou_type: "PROGRAM".to_owned(),
                file_path: path.clone(),
                start_line: 1,
                end_line: Some(7),
                ..PouRow::default()
            },
            PouRow {
                id: "worker".to_owned(),
                name: "Worker".to_owned(),
                pou_type: "FUNCTION_BLOCK".to_owned(),
                file_path: path.clone(),
                start_line: 8,
                end_line: Some(9),
                ..PouRow::default()
            },
        ],
        variables: vec![
            VariableRow {
                id: "v1".to_owned(),
                pou_id: "main".to_owned(),
                name: "worker".to_owned(),
                direction: "VAR_INPUT".to_owned(),
                var_type: "Worker".to_owned(),
                start_line: Some(3),
                ..VariableRow::default()
            },
            VariableRow {
                id: "v2".to_owned(),
                pou_id: "main".to_owned(),
                name: "mode".to_owned(),
                direction: "VAR_INPUT".to_owned(),
                var_type: "Mode".to_owned(),
                start_line: Some(4),
                ..VariableRow::default()
            },
        ],
        types: vec![TypeRow {
            id: "mode".to_owned(),
            name: "Mode".to_owned(),
            type_kind: "ENUM".to_owned(),
            file_path: path.clone(),
            start_line: 10,
            end_line: Some(11),
            definition: Some("{\"values\":[\"Idle\",\"Run\"]}".to_owned()),
            ..TypeRow::default()
        }],
        relationships: vec![
            RelationshipRow {
                id: "call".to_owned(),
                from_id: "main".to_owned(),
                to_id: "worker".to_owned(),
                relationship_type: "CALLS".to_owned(),
                file_path: path.clone(),
                line: Some(6),
                ..RelationshipRow::default()
            },
            RelationshipRow {
                id: "uses".to_owned(),
                from_id: "main".to_owned(),
                to_id: "mode".to_owned(),
                relationship_type: "USES_TYPE".to_owned(),
                file_path: path,
                line: Some(4),
                ..RelationshipRow::default()
            },
        ],
        ..GraphSnapshot::default()
    }
}

fn render_export(
    graph: GraphSnapshot,
    workspace: &Path,
    options: &ExportOptions,
) -> Result<ExportStats, ExportError> {
    let mut session = VaultSession::open(options.vault_path.clone())?;
    session.recover(&token())?;
    let rendering = RenderSnapshot::capture(graph, workspace, &token())?;
    let mapping = PageMapping::build(&rendering.graph, &session.manifest)?;
    let plans = rendering.prepare(&mapping, options, &session, &token())?;
    session.publish(plans, &rendering, &mapping, options, &token())
}

fn prepared(
    session: &VaultSession,
    id: &str,
    name: &str,
    bytes: &[u8],
    kind: PageKind,
) -> PreparedPage {
    let relative_path = format!(
        "{}/{}.md",
        if kind == PageKind::Pou {
            "pous"
        } else {
            "types"
        },
        name
    );
    PreparedPage {
        plan: PagePlan {
            key: kind.key(id),
            page: ManifestPage {
                stable_id: id.to_owned(),
                name: name.to_owned(),
                kind,
                relative_path: relative_path.clone(),
                published_hash: hash_bytes(bytes),
                timestamp: 123,
                active: true,
            },
            expected_before: session
                .current_hash(&relative_path)
                .unwrap()
                .map_or(ExpectedBefore::Absent, ExpectedBefore::Hash),
            write: true,
            rendered: None,
        },
        bytes: Some(bytes.to_vec()),
    }
}

fn publish_main(vault: &Path, bytes: &[u8]) {
    let mut session = VaultSession::open(vault.to_path_buf()).unwrap();
    session.recover(&token()).unwrap();
    let page = prepared(&session, "main", "Main", bytes, PageKind::Pou);
    session
        .publish_batch(
            vec![page],
            ExportMode::Full,
            &token(),
            &mut ExportStats::default(),
        )
        .unwrap();
}

fn read_manifest(vault: &Path) -> Manifest {
    serde_json::from_slice(&fs::read(vault.join(MANIFEST_FILE)).unwrap()).unwrap()
}

fn read_intent(vault: &Path) -> PublishIntent {
    serde_json::from_slice(&fs::read(vault.join(SERVICE_DIR).join(JOURNAL_FILE)).unwrap()).unwrap()
}

#[test]
fn full_incremental_missing_pages_and_manual_edits_keep_ownership_and_statistics() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let vault = root.path().join("vault");
    let first = render_export(
        graph.clone(),
        root.path(),
        &options(&vault, ExportMode::Incremental),
    )
    .unwrap();
    assert_eq!(
        (
            first.pous_exported,
            first.types_exported,
            first.files_written,
            first.files_skipped
        ),
        (2, 1, 4, 0)
    );
    assert!(first.index_written);
    let cache = fs::read(vault.join(CACHE_FILE)).unwrap();
    let second = render_export(
        graph.clone(),
        root.path(),
        &options(&vault, ExportMode::Incremental),
    )
    .unwrap();
    assert_eq!(
        (
            second.pous_exported,
            second.types_exported,
            second.files_written,
            second.files_skipped
        ),
        (0, 0, 1, 3)
    );
    assert_eq!(fs::read(vault.join(CACHE_FILE)).unwrap(), cache);
    fs::remove_file(vault.join("pous/Main.md")).unwrap();
    let repaired = render_export(
        graph.clone(),
        root.path(),
        &options(&vault, ExportMode::Incremental),
    )
    .unwrap();
    assert_eq!(
        (
            repaired.pous_exported,
            repaired.files_written,
            repaired.files_skipped
        ),
        (1, 2, 2)
    );
    fs::write(vault.join("pous/Main.md"), "manual notes").unwrap();
    let before_index = fs::read(vault.join("_index.md")).unwrap();
    assert!(matches!(
        render_export(
            graph.clone(),
            root.path(),
            &options(&vault, ExportMode::Incremental)
        ),
        Err(ExportError::Conflict { .. })
    ));
    assert_eq!(
        fs::read(vault.join("pous/Main.md")).unwrap(),
        b"manual notes"
    );
    assert_eq!(fs::read(vault.join("_index.md")).unwrap(), before_index);
    let full = render_export(
        graph.clone(),
        root.path(),
        &options(&vault, ExportMode::Full),
    )
    .unwrap();
    assert_eq!(
        (full.pous_exported, full.types_exported, full.files_written),
        (2, 1, 4)
    );
    let full_unchanged =
        render_export(graph, root.path(), &options(&vault, ExportMode::Full)).unwrap();
    assert_eq!(full_unchanged.files_written, 4);
}

#[test]
fn preflight_render_reuse_is_bounded_and_preserves_bytes_and_manual_edit_detection() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let rendering = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    let expected: BTreeMap<_, _> = mapping
        .pages
        .iter()
        .map(|(key, page)| {
            (
                page.relative_path.clone(),
                rendering.render(key, &mapping, true).unwrap().into_bytes(),
            )
        })
        .collect();
    let page_count = expected.len();
    for (name, budget) in [
        ("cached", 16 * 1024 * 1024),
        ("uncached", 0),
        ("mixed", 1500),
    ] {
        let vault = root.path().join(name);
        let mut session = VaultSession::open(vault.clone()).unwrap();
        let options = options(&vault, ExportMode::Full);
        rendering.render_count.set(0);
        let plans = rendering
            .prepare_with_render_budget(&mapping, &options, &session, &token(), budget)
            .unwrap();
        let cache_bytes: usize = plans
            .iter()
            .filter_map(|plan| plan.rendered.as_ref())
            .map(Vec::capacity)
            .sum();
        assert!(cache_bytes <= budget);
        let cached = plans.iter().filter(|plan| plan.rendered.is_some()).count();
        if name == "cached" {
            assert_eq!(cached, page_count);
        } else if name == "uncached" {
            assert_eq!(cached, 0);
        } else {
            assert!(cached > 0 && cached < page_count);
        }
        let stats = session
            .publish(plans, &rendering, &mapping, &options, &token())
            .unwrap();
        assert_eq!(stats.files_written, page_count);
        assert_eq!(rendering.render_count.get(), page_count * 2 - cached);
        for (path, bytes) in &expected {
            assert_eq!(fs::read(vault.join(path)).unwrap(), *bytes);
        }
    }
    let vault = root.path().join("cached");
    let mut session = VaultSession::open(vault.clone()).unwrap();
    let options = options(&vault, ExportMode::Full);
    let plans = rendering
        .prepare(&mapping, &options, &session, &token())
        .unwrap();
    fs::write(vault.join("pous/Main.md"), b"edit after preflight").unwrap();
    assert!(matches!(
        session.publish(plans, &rendering, &mapping, &options, &token()),
        Err(ExportError::Conflict { .. })
    ));
    assert_eq!(
        fs::read(vault.join("pous/Main.md")).unwrap(),
        b"edit after preflight"
    );
}

#[test]
fn manifest_byte_cutoff_accepts_equivalent_json_and_rejects_changed_or_invalid_state() {
    for alteration in ["identical", "formatting", "changed", "invalid", "missing"] {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        publish_main(&vault, b"before");
        let mut session = VaultSession::open(vault.clone()).unwrap();
        let page = prepared(&session, "main", "Main", b"after", PageKind::Pou);
        match alteration {
            "identical" => {}
            "formatting" => fs::write(
                vault.join(MANIFEST_FILE),
                serde_json::to_vec(&session.manifest).unwrap(),
            )
            .unwrap(),
            "changed" => {
                let mut changed = session.manifest.clone();
                changed
                    .pages
                    .get_mut(&PageKind::Pou.key("main"))
                    .unwrap()
                    .name = "External change".to_owned();
                fs::write(
                    vault.join(MANIFEST_FILE),
                    serde_json::to_vec(&changed).unwrap(),
                )
                .unwrap();
            }
            "invalid" => fs::write(vault.join(MANIFEST_FILE), b"{").unwrap(),
            "missing" => fs::remove_file(vault.join(MANIFEST_FILE)).unwrap(),
            _ => unreachable!(),
        }
        let result = session.publish_batch(
            vec![page],
            ExportMode::Full,
            &token(),
            &mut ExportStats::default(),
        );
        if matches!(alteration, "identical" | "formatting") {
            result.unwrap();
            assert_eq!(session.manifest.revision, 2);
            assert_eq!(read_manifest(&vault), session.manifest);
            let next = prepared(&session, "main", "Main", b"next", PageKind::Pou);
            session
                .publish_batch(
                    vec![next],
                    ExportMode::Full,
                    &token(),
                    &mut ExportStats::default(),
                )
                .unwrap();
            assert_eq!(read_manifest(&vault).revision, 3);
        } else {
            assert!(
                matches!(result, Err(ExportError::Conflict { .. })),
                "{alteration}"
            );
            assert_eq!(session.manifest.revision, 1);
            assert!(vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
        }
    }
}

#[test]
fn all_rendered_fields_sections_type_usages_and_mapping_links_are_present() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let vault = root.path().join("vault");
    render_export(graph, root.path(), &options(&vault, ExportMode::Full)).unwrap();
    let main = fs::read_to_string(vault.join("pous/Main.md")).unwrap();
    for field in [
        "name: \"Main\"",
        "type: \"PROGRAM\"",
        "start_line: 1",
        "end_line: 7",
        "variable_count: 2",
        "dependencies_count: 1",
        "dependents_count: 0",
        "tags: [\"program\", \"pou\"]",
        "schema_version: 2",
    ] {
        assert!(main.contains(field), "{field}");
    }
    assert!(main.contains("| VAR_INPUT | `mode` | `Mode` |  | 4 |"));
    assert!(main.find("| `mode`").unwrap() < main.find("| `worker`").unwrap());
    assert!(main.contains("Outgoing CALLS (1) from [[Main]]:\n\n[[Worker]]"));
    assert!(main.contains("```st\nPROGRAM Main\n"));
    assert!(main.ends_with("END_PROGRAM\n```\n"));
    let worker = fs::read_to_string(vault.join("pous/Worker.md")).unwrap();
    assert!(worker.contains("Incoming CALLS (1):\n\n[[Main]]"));
    let mode = fs::read_to_string(vault.join("types/Mode.md")).unwrap();
    assert!(mode.contains("**Enum values (2):**\n\n- `Idle`\n- `Run`"));
    assert!(mode.contains("## Used by\n\n- [[Main]]"));
    assert!(mode.contains("dependents_count: 1"));
    let index = fs::read_to_string(vault.join("_index.md")).unwrap();
    assert!(index.contains("  Main --> Worker"));
}

#[test]
fn ordinary_pages_match_bun_templates_with_only_the_declared_v2_corrections() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let path = &graph.files[0].path;
    let captured = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    let normalize = |value: String| {
        value
            .replace(
                &serde_json::to_string(path).unwrap(),
                "\"/project/source.st\"",
            )
            .replace(path, "/project/source.st")
    };
    assert_eq!(
        normalize(
            captured
                .render(&PageKind::Pou.key("main"), &mapping, true)
                .unwrap()
        ),
        include_str!("fixtures/main-v2.md")
    );
    assert_eq!(
        normalize(
            captured
                .render(&PageKind::Type.key("mode"), &mapping, true)
                .unwrap()
        ),
        include_str!("fixtures/mode-v2.md")
    );
    assert_eq!(
        normalize(captured.render(INDEX_KEY, &mapping, true).unwrap()),
        include_str!("fixtures/index-v2.md")
    );
}

#[test]
fn definition_shapes_empty_sections_source_fences_and_mermaid_limit_are_preserved() {
    let root = tempfile::tempdir().unwrap();
    let mut graph = graph(root.path());
    graph.types[0].type_kind = "TYPE".to_owned();
    graph.types[0].definition =
        Some("{\"fields\":[{\"name\":\"field\",\"type\":\"INT\"}]}".to_owned());
    for index in 0..205 {
        graph.relationships.push(RelationshipRow {
            id: format!("edge{index}"),
            from_id: "worker".to_owned(),
            to_id: "main".to_owned(),
            relationship_type: "CALLS".to_owned(),
            file_path: graph.files[0].path.clone(),
            ..RelationshipRow::default()
        });
    }
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    let captured = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let page = captured
        .render(&PageKind::Type.key("mode"), &mapping, true)
        .unwrap();
    assert!(
        page.contains("**Fields (1):**\n\n| Field | Type |\n| --- | --- |\n| `field` | `INT` |")
    );
    let index = captured.render(INDEX_KEY, &mapping, true).unwrap();
    assert_eq!(index.matches(" --> ").count(), 200);
    assert_eq!(captured.graph.relationships.len(), 207);
    for definition in [None, Some("invalid {".to_owned()), Some("null".to_owned())] {
        graph.types[0].definition = definition.clone();
        let captured = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
        let page = captured
            .render(&PageKind::Type.key("mode"), &mapping, false)
            .unwrap();
        if let Some(raw) = definition {
            assert!(page.contains(&format!("```\n{raw}\n```")));
        } else {
            assert!(page.contains("_No definition recorded._"));
        }
    }
    let source = "PROGRAM Main\n(* ``` untrusted fence *)\nEND_PROGRAM";
    fs::write(&graph.files[0].path, source).unwrap();
    graph.files[0].hash = SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec())
        .revision()
        .to_string();
    let captured = RenderSnapshot::capture(graph, root.path(), &token()).unwrap();
    let page = captured
        .render(&PageKind::Pou.key("main"), &mapping, false)
        .unwrap();
    assert!(page.contains("````st\nPROGRAM Main"));
    assert!(page.ends_with("END_PROGRAM\n````\n"));
}

#[test]
fn source_mismatch_missing_oversized_and_post_capture_edits_are_explicit() {
    let root = tempfile::tempdir().unwrap();
    let mut graph = graph(root.path());
    let captured = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    fs::write(&graph.files[0].path, "new current source").unwrap();
    let page = captured
        .render(&PageKind::Pou.key("main"), &mapping, true)
        .unwrap();
    assert!(page.contains("PROGRAM Main"));
    assert!(!page.contains("new current source"));
    assert!(matches!(
        RenderSnapshot::capture(graph.clone(), root.path(), &token()),
        Err(ExportError::SourceConflict { .. })
    ));
    fs::remove_file(&graph.files[0].path).unwrap();
    assert!(matches!(
        RenderSnapshot::capture(graph.clone(), root.path(), &token()),
        Err(ExportError::SourceConflict { .. })
    ));
    let oversized = vec![b'x'; 4 * 1024 * 1024 + 1];
    fs::write(&graph.files[0].path, &oversized).unwrap();
    graph.files[0].hash = SourceSnapshot::from_utf8_bytes(oversized)
        .revision()
        .to_string();
    assert!(matches!(
        RenderSnapshot::capture(graph, root.path(), &token()),
        Err(ExportError::ResourceLimit(reason)) if reason.contains("exceeds the 4194304-byte input limit")
    ));
}

#[test]
fn unowned_targets_and_legacy_cache_never_acquire_ownership_by_name_or_hash() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let vault = root.path().join("vault");
    fs::create_dir_all(vault.join("pous")).unwrap();
    fs::write(vault.join("pous/Worker.md"), "user-owned page").unwrap();
    for mode in [ExportMode::Incremental, ExportMode::Full] {
        assert!(matches!(
            render_export(graph.clone(), root.path(), &options(&vault, mode)),
            Err(ExportError::Conflict { .. })
        ));
        assert!(!vault.join("pous/Main.md").exists());
        assert!(!vault.join(MANIFEST_FILE).exists());
        assert_eq!(
            fs::read(vault.join("pous/Worker.md")).unwrap(),
            b"user-owned page"
        );
    }
    fs::write(vault.join(CACHE_FILE), "{}").unwrap();
    assert!(
        matches!(VaultSession::open(vault), Err(ExportError::Conflict { paths, .. }) if paths.contains(&"pous/Worker.md".to_owned()) && paths.contains(&CACHE_FILE.to_owned()))
    );
}

#[test]
fn deleted_entities_keep_their_pages_but_leave_the_compatible_cache() {
    let root = tempfile::tempdir().unwrap();
    let mut graph = graph(root.path());
    let vault = root.path().join("vault");
    render_export(
        graph.clone(),
        root.path(),
        &options(&vault, ExportMode::Full),
    )
    .unwrap();
    graph.types.clear();
    graph.relationships.retain(|edge| edge.to_id != "mode");
    render_export(
        graph,
        root.path(),
        &options(&vault, ExportMode::Incremental),
    )
    .unwrap();
    assert!(vault.join("types/Mode.md").exists());
    assert!(!read_manifest(&vault).pages[&PageKind::Type.key("mode")].active);
    let cache: BTreeMap<String, super::model::CacheEntry> =
        serde_json::from_slice(&fs::read(vault.join(CACHE_FILE)).unwrap()).unwrap();
    assert!(!cache.contains_key("mode"));
}

#[test]
fn naming_is_collision_safe_order_independent_and_pinned_after_publication() {
    let mut graph = GraphSnapshot::default();
    let names = [
        "Main",
        "main",
        "CON",
        "con.txt",
        "NUL",
        "LPT9",
        ".",
        "..",
        "",
        "ending.",
        "../escape",
        "a/b",
        "a\\b",
        "Мотор😀",
        "x%y",
        "a|b]",
        "quote\"\nname",
        "a-b",
        "A_B",
    ];
    for (index, name) in names.iter().enumerate() {
        graph.pous.push(PouRow {
            id: format!("p{index}"),
            name: (*name).to_owned(),
            ..PouRow::default()
        });
    }
    graph.pous.push(PouRow {
        id: "long".to_owned(),
        name: "😀".repeat(60),
        ..PouRow::default()
    });
    graph.types.push(TypeRow {
        id: "t".to_owned(),
        name: "A_B".to_owned(),
        ..TypeRow::default()
    });
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    let paths: BTreeSet<_> = mapping
        .pages
        .values()
        .map(|page| page.relative_path.to_ascii_lowercase())
        .collect();
    assert_eq!(paths.len(), mapping.pages.len());
    assert!(
        mapping.pages[&PageKind::Pou.key("p0")]
            .relative_path
            .contains('~')
    );
    assert!(
        mapping.pages[&PageKind::Pou.key("p2")]
            .relative_path
            .starts_with("pous/entity_CON~")
    );
    assert!(
        mapping.pages[&PageKind::Pou.key("p13")]
            .relative_path
            .contains("%D0%9C")
    );
    assert!(
        mapping.pages[&PageKind::Pou.key("p15")]
            .link
            .starts_with("[a\\|b\\]](pous/")
    );
    assert!(
        mapping.pages[&PageKind::Pou.key("p15")]
            .link
            .contains("%257C")
    );
    assert!(
        mapping.pages[&PageKind::Pou.key("long")]
            .relative_path
            .len()
            < 200
    );
    let prefix = mapping.pages[&PageKind::Pou.key("long")]
        .relative_path
        .split('~')
        .next()
        .unwrap();
    assert!(!prefix.ends_with('%'));
    let before: BTreeMap<_, _> = mapping
        .pages
        .iter()
        .map(|(key, page)| (key.clone(), page.relative_path.clone()))
        .collect();
    graph.pous.reverse();
    let reversed = PageMapping::build(&graph, &Manifest::default()).unwrap();
    assert_eq!(
        before,
        reversed
            .pages
            .iter()
            .map(|(key, page)| (key.clone(), page.relative_path.clone()))
            .collect()
    );
    let mut prior = Manifest::default();
    prior.pages.insert(
        PageKind::Pou.key("first"),
        ManifestPage {
            stable_id: "first".to_owned(),
            name: "Pump".to_owned(),
            kind: PageKind::Pou,
            relative_path: "pous/Pump.md".to_owned(),
            published_hash: hash_bytes(b"old"),
            timestamp: 1,
            active: true,
        },
    );
    let additions = GraphSnapshot {
        pous: vec![
            PouRow {
                id: "first".to_owned(),
                name: "Pump".to_owned(),
                ..PouRow::default()
            },
            PouRow {
                id: "new".to_owned(),
                name: "pump".to_owned(),
                ..PouRow::default()
            },
        ],
        ..GraphSnapshot::default()
    };
    let pinned = PageMapping::build(&additions, &prior).unwrap();
    assert_eq!(
        pinned.pages[&PageKind::Pou.key("first")].relative_path,
        "pous/Pump.md"
    );
    assert!(
        pinned.pages[&PageKind::Pou.key("new")]
            .relative_path
            .contains('~')
    );
    assert_eq!(
        pinned.pages[&PageKind::Pou.key("first")].link,
        "[[pous/Pump.md|Pump]]"
    );
}

#[test]
fn yaml_values_are_json_quoted_and_index_order_is_deterministic_utf16() {
    let root = tempfile::tempdir().unwrap();
    let mut graph = graph(root.path());
    let original = graph.pous[0].clone();
    graph.pous = ["ä", "Z", "a", "A", "😀", "я", "x:\n  tags: [bad]"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let mut pou = original.clone();
            pou.id = format!("p{index}");
            pou.name = name.to_owned();
            pou
        })
        .collect();
    graph.relationships.clear();
    graph.variables.clear();
    graph.types.clear();
    let rendering = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let mapping = PageMapping::build(&graph, &Manifest::default()).unwrap();
    let page = rendering
        .render(&PageKind::Pou.key("p6"), &mapping, false)
        .unwrap();
    assert!(page.contains("name: \"x:\\n  tags: [bad]\"\n"));
    assert!(!page.contains("\n  tags: [bad]\n"));
    let index = rendering.render(INDEX_KEY, &mapping, false).unwrap();
    assert!(!index.contains("```mermaid"));
    let links: Vec<_> = index
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    let mut expected = links.clone();
    expected.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    assert_eq!(links, expected);
    assert!(index.contains("pou_count: 7"));
}

#[test]
fn recovery_resumes_staged_bytes_at_every_publication_checkpoint() {
    for point in [
        Checkpoint::AfterIntent,
        Checkpoint::AfterPage(0),
        Checkpoint::AfterManifest,
        Checkpoint::AfterCache,
        Checkpoint::DuringCleanup,
    ] {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        publish_main(&vault, b"before");
        let mut session = VaultSession::open(vault.clone()).unwrap();
        session.fail_at = Some(point);
        let pages = vec![
            prepared(
                &session,
                "main",
                "Main",
                b"captured revision",
                PageKind::Pou,
            ),
            prepared(&session, "type", "Type", b"captured type", PageKind::Type),
        ];
        assert!(
            session
                .publish_batch(
                    pages,
                    ExportMode::Full,
                    &token(),
                    &mut ExportStats::default()
                )
                .is_err()
        );
        drop(session);
        let mut retry = VaultSession::open(vault.clone()).unwrap();
        retry.recover(&token()).unwrap();
        assert_eq!(
            fs::read(vault.join("pous/Main.md")).unwrap(),
            b"captured revision",
            "{point:?}"
        );
        assert_eq!(
            fs::read(vault.join("types/Type.md")).unwrap(),
            b"captured type",
            "{point:?}"
        );
        assert_eq!(retry.manifest.revision, 2);
        assert!(!vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
        assert!(vault.join(CACHE_FILE).exists());
    }
}

#[test]
fn fresh_staging_refuses_existing_targets_and_preserves_private_permissions() {
    let root = tempfile::tempdir().unwrap();
    let stage = root.path().join("0.stage");
    write_stage(&stage, b"complete staged bytes").unwrap();
    assert_eq!(fs::read(&stage).unwrap(), b"complete staged bytes");
    assert!(matches!(
        write_stage(&stage, b"replacement"),
        Err(ExportError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::AlreadyExists
    ));
    assert_eq!(fs::read(&stage).unwrap(), b"complete staged bytes");
    let directory = root.path().join("directory.stage");
    fs::create_dir(&directory).unwrap();
    assert!(write_stage(&directory, b"replacement").is_err());
    assert!(directory.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        assert_eq!(
            fs::metadata(&stage).unwrap().permissions().mode() & 0o077,
            0
        );
        let alias = root.path().join("alias.stage");
        symlink(&stage, &alias).unwrap();
        assert!(write_stage(&alias, b"replacement").is_err());
        assert!(
            fs::symlink_metadata(&alias)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&stage).unwrap(), b"complete staged bytes");
    }
}

#[test]
fn interruption_before_intent_publishes_no_target_and_cannot_claim_ownership() {
    let root = tempfile::tempdir().unwrap();
    let vault = root.path().join("vault");
    let mut session = VaultSession::open(vault.clone()).unwrap();
    session.fail_at = Some(Checkpoint::BeforeIntent);
    let page = prepared(&session, "main", "Main", b"desired", PageKind::Pou);
    assert!(
        session
            .publish_batch(
                vec![page],
                ExportMode::Full,
                &token(),
                &mut ExportStats::default()
            )
            .is_err()
    );
    drop(session);
    assert!(!vault.join("pous/Main.md").exists());
    assert!(!vault.join(MANIFEST_FILE).exists());
    assert!(!vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
    let abandoned_run = fs::read_dir(vault.join(SERVICE_DIR).join("staging"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(abandoned_run.join("0.stage"), b"partial unpublished bytes").unwrap();
    let mut retry = VaultSession::open(vault.clone()).unwrap();
    retry.recover(&token()).unwrap();
    assert_eq!(retry.manifest.revision, 0);
    assert!(!vault.join("pous/Main.md").exists());
    let page = prepared(
        &retry,
        "main",
        "Main",
        b"fresh complete bytes",
        PageKind::Pou,
    );
    retry
        .publish_batch(
            vec![page],
            ExportMode::Full,
            &token(),
            &mut ExportStats::default(),
        )
        .unwrap();
    assert_eq!(
        fs::read(vault.join("pous/Main.md")).unwrap(),
        b"fresh complete bytes"
    );
    assert_eq!(retry.manifest.revision, 1);
}

#[test]
fn forged_metadata_only_claims_and_unexpected_manifest_revisions_are_rejected() {
    for forged in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        publish_main(&vault, b"before");
        let mut session = VaultSession::open(vault.clone()).unwrap();
        session.fail_at = Some(Checkpoint::AfterIntent);
        let page = prepared(&session, "main", "Main", b"desired", PageKind::Pou);
        assert!(
            session
                .publish_batch(
                    vec![page],
                    ExportMode::Full,
                    &token(),
                    &mut ExportStats::default()
                )
                .is_err()
        );
        drop(session);
        if forged {
            let mut intent = read_intent(&vault);
            let mut foreign = intent.updates.values().next().unwrap().clone();
            foreign.stable_id = "foreign".to_owned();
            foreign.relative_path = "pous/Foreign.md".to_owned();
            intent.updates.insert(PageKind::Pou.key("foreign"), foreign);
            fs::write(vault.join("pous/Foreign.md"), b"user file").unwrap();
            fs::write(
                vault.join(SERVICE_DIR).join(JOURNAL_FILE),
                serde_json::to_vec_pretty(&intent).unwrap(),
            )
            .unwrap();
        } else {
            let mut manifest = read_manifest(&vault);
            manifest.revision += 10;
            fs::write(
                vault.join(MANIFEST_FILE),
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .unwrap();
        }
        let mut retry = VaultSession::open(vault.clone()).unwrap();
        assert!(matches!(
            retry.recover(&token()),
            Err(ExportError::Conflict { .. })
        ));
        assert_eq!(fs::read(vault.join("pous/Main.md")).unwrap(), b"before");
        if forged {
            assert_eq!(
                fs::read(vault.join("pous/Foreign.md")).unwrap(),
                b"user file"
            );
        }
    }
}

#[test]
fn lost_or_changed_staging_and_unexpected_target_state_preserve_recovery_materials() {
    for alteration in [
        "missing-stage",
        "changed-stage",
        "missing-target",
        "edited-target",
    ] {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        publish_main(&vault, b"before");
        let mut session = VaultSession::open(vault.clone()).unwrap();
        session.fail_at = Some(Checkpoint::AfterIntent);
        let page = prepared(&session, "main", "Main", b"desired", PageKind::Pou);
        assert!(
            session
                .publish_batch(
                    vec![page],
                    ExportMode::Full,
                    &token(),
                    &mut ExportStats::default()
                )
                .is_err()
        );
        drop(session);
        let intent = read_intent(&vault);
        match alteration {
            "missing-stage" => {
                fs::remove_file(vault.join(&intent.entries[0].staging_path)).unwrap()
            }
            "changed-stage" => {
                fs::write(vault.join(&intent.entries[0].staging_path), b"corrupt").unwrap()
            }
            "missing-target" => fs::remove_file(vault.join("pous/Main.md")).unwrap(),
            "edited-target" => {
                fs::write(vault.join("pous/Main.md"), b"second manual edit").unwrap()
            }
            _ => unreachable!(),
        }
        let mut retry = VaultSession::open(vault.clone()).unwrap();
        assert!(retry.recover(&token()).is_err(), "{alteration}");
        assert_eq!(retry.manifest.revision, 1);
        assert!(vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
        if alteration == "edited-target" {
            assert_eq!(
                fs::read(vault.join("pous/Main.md")).unwrap(),
                b"second manual edit"
            );
        }
    }
}

#[test]
fn full_intent_records_manual_prior_and_recovery_does_not_repeat_completed_writes() {
    let root = tempfile::tempdir().unwrap();
    let vault = root.path().join("vault");
    publish_main(&vault, b"before");
    fs::write(vault.join("pous/Main.md"), b"accepted manual edit").unwrap();
    let mut session = VaultSession::open(vault.clone()).unwrap();
    session.fail_at = Some(Checkpoint::AfterPage(0));
    let page = prepared(&session, "main", "Main", b"desired", PageKind::Pou);
    assert!(
        session
            .publish_batch(
                vec![page],
                ExportMode::Full,
                &token(),
                &mut ExportStats::default()
            )
            .is_err()
    );
    drop(session);
    let intent = read_intent(&vault);
    assert_eq!(
        intent.entries[0].expected_before,
        ExpectedBefore::Hash(hash_bytes(b"accepted manual edit"))
    );
    fs::remove_file(vault.join(&intent.entries[0].staging_path)).unwrap();
    let mut retry = VaultSession::open(vault.clone()).unwrap();
    retry.fail_at = Some(Checkpoint::AfterPage(0));
    retry.recover(&token()).unwrap();
    assert_eq!(fs::read(vault.join("pous/Main.md")).unwrap(), b"desired");
}

#[test]
fn committed_manifest_repairs_cache_without_staging_and_keeps_user_pages() {
    let root = tempfile::tempdir().unwrap();
    let vault = root.path().join("vault");
    let mut session = VaultSession::open(vault.clone()).unwrap();
    session.fail_at = Some(Checkpoint::AfterManifest);
    let page = prepared(&session, "main", "Main", b"published", PageKind::Pou);
    assert!(
        session
            .publish_batch(
                vec![page],
                ExportMode::Full,
                &token(),
                &mut ExportStats::default()
            )
            .is_err()
    );
    drop(session);
    let intent = read_intent(&vault);
    fs::remove_file(vault.join(&intent.entries[0].staging_path)).unwrap();
    fs::write(vault.join(CACHE_FILE), b"corrupt cache").unwrap();
    fs::write(vault.join("pous/Main.md"), b"edit after commit").unwrap();
    let mut retry = VaultSession::open(vault.clone()).unwrap();
    retry.recover(&token()).unwrap();
    assert_eq!(
        fs::read(vault.join("pous/Main.md")).unwrap(),
        b"edit after commit"
    );
    let cache: BTreeMap<String, super::model::CacheEntry> =
        serde_json::from_slice(&fs::read(vault.join(CACHE_FILE)).unwrap()).unwrap();
    assert_eq!(cache["main"].hash, hash_bytes(b"published"));
}

#[test]
fn vault_lock_excludes_another_exporter_and_cancelled_work_has_no_publication() {
    let root = tempfile::tempdir().unwrap();
    let vault = root.path().join("vault");
    let mut first = VaultSession::open(vault.clone()).unwrap();
    assert!(matches!(
        VaultSession::open(vault.clone()),
        Err(ExportError::Busy(_))
    ));
    let cancelled = token();
    cancelled.cancel();
    let page = prepared(&first, "main", "Main", b"desired", PageKind::Pou);
    assert!(matches!(
        first.publish_batch(
            vec![page],
            ExportMode::Full,
            &cancelled,
            &mut ExportStats::default()
        ),
        Err(ExportError::Cancelled)
    ));
    assert!(!vault.join("pous/Main.md").exists());
    assert!(!vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
    drop(first);
    assert!(VaultSession::open(vault).is_ok());
}

#[tokio::test]
async fn public_export_uses_one_owned_store_snapshot_and_the_same_rendering() {
    let root = tempfile::tempdir().unwrap();
    let graph = graph(root.path());
    let owner = DbOwner::open(root.path().join("graph.db"), 4)
        .await
        .unwrap();
    let handle = owner.handle();
    handle
        .publish_file(
            FilePublication {
                file: graph.files[0].clone(),
                pous: graph.pous.clone(),
                variables: graph.variables.clone(),
                types: graph.types.clone(),
                relationships: graph.relationships.clone(),
                ..FilePublication::default()
            },
            token(),
        )
        .await
        .unwrap();
    let vault = root.path().join("vault");
    let result = export(
        &handle,
        root.path(),
        options(&vault, ExportMode::Incremental),
        token(),
    )
    .await
    .unwrap();
    assert_eq!(result.files_written, 4);
    assert_eq!(handle.snapshot(token()).await.unwrap().revision, 1);
    let repeated = export(
        &handle,
        root.path(),
        options(&vault, ExportMode::Incremental),
        token(),
    )
    .await
    .unwrap();
    assert_eq!(repeated.files_skipped, 3);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn recovery_precedes_new_snapshot_render_and_source_validation() {
    let root = tempfile::tempdir().unwrap();
    let mut graph = graph(root.path());
    let owner = DbOwner::open(root.path().join("graph.db"), 4)
        .await
        .unwrap();
    let handle = owner.handle();
    handle
        .publish_file(
            FilePublication {
                file: graph.files[0].clone(),
                pous: graph.pous.clone(),
                variables: graph.variables.clone(),
                types: graph.types.clone(),
                relationships: graph.relationships.clone(),
                ..FilePublication::default()
            },
            token(),
        )
        .await
        .unwrap();
    let vault = root.path().join("vault");
    export(
        &handle,
        root.path(),
        options(&vault, ExportMode::Full),
        token(),
    )
    .await
    .unwrap();
    graph.pous[0].extends = Some("PendingBase".to_owned());
    let captured = RenderSnapshot::capture(graph.clone(), root.path(), &token()).unwrap();
    let mut session = VaultSession::open(vault.clone()).unwrap();
    let mapping = PageMapping::build(&graph, &session.manifest).unwrap();
    let desired = captured
        .render(&PageKind::Pou.key("main"), &mapping, true)
        .unwrap();
    session.fail_at = Some(Checkpoint::AfterIntent);
    let page = prepared(&session, "main", "Main", desired.as_bytes(), PageKind::Pou);
    assert!(
        session
            .publish_batch(
                vec![page],
                ExportMode::Full,
                &token(),
                &mut ExportStats::default()
            )
            .is_err()
    );
    drop(session);
    fs::write(&graph.files[0].path, "PROGRAM CurrentEdit\nEND_PROGRAM").unwrap();
    assert!(matches!(
        export(
            &handle,
            root.path(),
            options(&vault, ExportMode::Incremental),
            token()
        )
        .await,
        Err(ExportError::SourceConflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(vault.join("pous/Main.md")).unwrap(),
        desired
    );
    assert!(!vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists());
    owner.shutdown().await.unwrap();
}

#[test]
fn process_crashes_release_the_lock_and_resume_each_durable_checkpoint() {
    for point in ["intent", "page", "manifest", "cache", "cleanup"] {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        publish_main(&vault, b"before");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "export::tests::crash_child", "--nocapture"])
            .env("STGRAPH_EXPORT_TEST_VAULT", &vault)
            .env("STGRAPH_EXPORT_TEST_POINT", point)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(86),
            "{point}: {}",
            String::from_utf8_lossy(&result.stdout)
        );
        let mut retry = VaultSession::open(vault.clone()).unwrap();
        retry.recover(&token()).unwrap();
        assert_eq!(
            fs::read(vault.join("pous/Main.md")).unwrap(),
            b"durable desired"
        );
        assert_eq!(
            fs::read(vault.join("types/Mode.md")).unwrap(),
            b"durable type"
        );
        assert_eq!(retry.manifest.revision, 2);
    }
}

#[test]
fn crash_child() {
    let Some(vault) = std::env::var_os("STGRAPH_EXPORT_TEST_VAULT") else {
        return;
    };
    let mut session = VaultSession::open(vault.into()).unwrap();
    session.fail_at = Some(
        match std::env::var("STGRAPH_EXPORT_TEST_POINT").unwrap().as_str() {
            "intent" => Checkpoint::AfterIntent,
            "page" => Checkpoint::AfterPage(0),
            "manifest" => Checkpoint::AfterManifest,
            "cache" => Checkpoint::AfterCache,
            "cleanup" => Checkpoint::DuringCleanup,
            _ => panic!("unknown checkpoint"),
        },
    );
    session.exit_on_fault = true;
    let pages = vec![
        prepared(&session, "main", "Main", b"durable desired", PageKind::Pou),
        prepared(&session, "mode", "Mode", b"durable type", PageKind::Type),
    ];
    session
        .publish_batch(
            pages,
            ExportMode::Full,
            &token(),
            &mut ExportStats::default(),
        )
        .unwrap();
    panic!("crash checkpoint did not run");
}
