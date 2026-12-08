use std::{
    fmt::{Debug, Write},
    hint::black_box,
    time::Instant,
};

use bytes::BytesMut;
use clap::Parser;
use lsp_server::{Message, Notification};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use stgraph_app::{
    lsp::LspCodec,
    store::{
        DbOwner, FilePublication, FileRow, PouRow, RelationshipRow, SearchRequest, VariableRow,
    },
};
use stgraph_core::{
    extraction::{
        extract_call_candidates, extract_variables_with_directions, mask_non_code, transform_source,
    },
    source::Utf16LineIndex,
};
use tokio_util::{
    codec::{Decoder, Encoder},
    sync::CancellationToken,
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
    #[arg(long, default_value_t = 10)]
    samples: usize,
    #[arg(long, default_value_t = 4)]
    iterations: usize,
    #[arg(long, default_value_t = 3)]
    warmup: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    elapsed_ns: Option<u128>,
    rust_allocation_calls: Option<u64>,
    rust_allocated_bytes: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    output_sha256: String,
    samples: Vec<Sample>,
}

fn digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(&mut output, "{byte:02x}").unwrap();
    }
    output
}

fn measure<R: Debug>(args: &Arguments, mut operation: impl FnMut() -> R) -> Observation {
    let expected = digest(format!("{:?}", operation()).as_bytes());
    for _ in 0..args.warmup {
        drop(black_box(operation()));
    }
    let mut samples = Vec::with_capacity(args.samples);
    for _ in 0..args.samples {
        #[cfg(feature = "allocation-metrics")]
        let profiler = dhat::Profiler::builder()
            .testing()
            .trim_backtraces(Some(4))
            .build();
        #[cfg(feature = "allocation-metrics")]
        let before = dhat::HeapStats::get();
        let started = Instant::now();
        for _ in 0..args.iterations {
            drop(black_box(operation()));
        }
        let elapsed = started.elapsed().as_nanos();
        #[cfg(feature = "allocation-metrics")]
        let sample = {
            let after = dhat::HeapStats::get();
            let _ = elapsed;
            let sample = Sample {
                elapsed_ns: None,
                rust_allocation_calls: Some(after.total_blocks - before.total_blocks),
                rust_allocated_bytes: Some(after.total_bytes - before.total_bytes),
            };
            drop(profiler);
            sample
        };
        #[cfg(not(feature = "allocation-metrics"))]
        let sample = Sample {
            elapsed_ns: Some(elapsed),
            rust_allocation_calls: None,
            rust_allocated_bytes: None,
        };
        samples.push(sample);
    }
    assert_eq!(
        expected,
        digest(format!("{:?}", operation()).as_bytes()),
        "Unstable output"
    );
    Observation {
        output_sha256: expected,
        samples,
    }
}

fn source(size: usize, unicode: bool, dense: bool) -> String {
    let mut text = String::new();
    let mut unit = 0;
    while text.len() < size {
        text.push_str(&format!(
            "FUNCTION_BLOCK Probe{unit:05}\r\nVAR_INPUT\r\n    Value : DINT;\r\nEND_VAR\r\n"
        ));
        if unicode {
            text.push_str("(* Насос 😀 (* вложенный блок *) готов *)\r\n'А😀'; ns.Pump(Value); // сигнал 𐐷\r\n");
        } else {
            text.push_str(
                "(* pump (* nested comment *) ready *)\r\nns.Pump(Value); // process value\r\n",
            );
        }
        if dense {
            for _ in 0..24 {
                text.push_str("Rotate(Value); Move(Value); ABS(Value); ");
            }
            text.push('\n');
        }
        text.push_str("{attribute 'qualified_only'}\r\nValve(Value := Value); 'escaped $'quote';\r\nEND_FUNCTION_BLOCK\r\n");
        unit += 1;
    }
    text
}

fn publication(size: usize, case: &str) -> FilePublication {
    let path = "/perf/Fixture.st".to_owned();
    let variables = if case == "search_advanced" { 16 } else { 0 };
    let mut publication = FilePublication {
        file: FileRow {
            path: path.clone(),
            hash: "synthetic-performance-fixture-v1".to_owned(),
            last_indexed: 1000,
            pou_count: size as i64,
            var_count: (size * variables) as i64,
            index_version: 1,
        },
        ..FilePublication::default()
    };
    for index in 0..size {
        let id = format!("st:perf:Probe{index:05}");
        publication.pous.push(PouRow {
            id: id.clone(),
            name: format!("Probe{index:05}"),
            pou_type: "FUNCTION_BLOCK".to_owned(),
            file_path: path.clone(),
            start_line: 1 + index as i64 * 8,
            end_line: Some(8 + index as i64 * 8),
            created_at: 1000,
            updated_at: 1000,
            ..PouRow::default()
        });
        for variable in 0..variables {
            publication.variables.push(VariableRow {
                id: format!("st:var:{id}:Value{variable:02}"),
                pou_id: id.clone(),
                name: format!("Value{variable:02}"),
                direction: "VAR_INPUT".to_owned(),
                var_type: "DINT".to_owned(),
                start_line: Some(2 + index as i64 * 8),
                ..VariableRow::default()
            });
        }
        if case.starts_with("health_") {
            let targets = if case == "health_cycle" {
                vec![(index + 1) % size, (index + 7) % size]
            } else {
                [index * 2 + 1, index * 2 + 2]
                    .into_iter()
                    .filter(|target| *target < size)
                    .collect()
            };
            for target in targets {
                publication.relationships.push(RelationshipRow {
                    id: format!("st:rel:{index}:{target}"),
                    from_id: id.clone(),
                    to_id: format!("st:perf:Probe{target:05}"),
                    relationship_type: "CALLS".to_owned(),
                    file_path: path.clone(),
                    line: Some(5 + index as i64 * 8),
                    metadata: None,
                });
            }
        }
    }
    publication
}

fn run_store(args: &Arguments) -> (Observation, String, usize) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let owner = runtime
        .block_on(DbOwner::open(directory.path().join("graph.db"), 4))
        .unwrap();
    let database = owner.handle();
    let fixture = publication(args.size, &args.case);
    let input = format!("{fixture:?}");
    runtime
        .block_on(database.publish_file(fixture, CancellationToken::new()))
        .unwrap();
    let observation = if args.case.starts_with("health_") {
        measure(args, || {
            runtime
                .block_on(database.health_report(1000, CancellationToken::new()))
                .unwrap()
        })
    } else {
        let mut request = SearchRequest {
            case_sensitive: true,
            limit: 100,
            ..SearchRequest::default()
        };
        request.query = match args.case.as_str() {
            "search_literal_miss" => "MissingValve".to_owned(),
            "search_literal_sparse" => format!("Probe{:05}", args.size - 1),
            "search_wildcard" => "%9_9%".to_owned(),
            "search_regex_miss" => {
                request.use_regex = true;
                "^Missing_[A-Z]+$".to_owned()
            }
            "search_advanced" => {
                request.direction = Some("VAR_INPUT".to_owned());
                request.limit = 10;
                "Probe".to_owned()
            }
            _ => panic!("Unknown store case: {}", args.case),
        };
        measure(args, || {
            runtime
                .block_on(database.search(request.clone(), CancellationToken::new()))
                .unwrap()
        })
    };
    runtime.block_on(owner.shutdown()).unwrap();
    (observation, digest(input.as_bytes()), input.len())
}

fn run_text(args: &Arguments) -> (Observation, String, usize) {
    let text = source(
        args.size,
        args.case.contains("unicode"),
        args.case == "calls_dense",
    );
    let observation = match args.case.as_str() {
        "mask_ascii" | "mask_unicode" => measure(args, || mask_non_code(black_box(&text))),
        "transform_ascii" | "transform_unicode" => {
            measure(args, || transform_source(black_box(&text), false, true))
        }
        "calls_ascii" | "calls_unicode" | "calls_dense" => {
            measure(args, || extract_call_candidates(black_box(&text)))
        }
        "variables_ascii" => measure(args, || extract_variables_with_directions(black_box(&text))),
        "line_index_ascii" | "line_index_unicode" => {
            measure(args, || Utf16LineIndex::new(black_box(&text)))
        }
        _ => panic!("Unknown text case: {}", args.case),
    };
    (observation, digest(text.as_bytes()), text.len())
}

fn run_lsp(args: &Arguments) -> (Observation, String, usize) {
    if args.case == "lsp_fragmented_header" {
        assert!(
            args.size <= 8000,
            "Header padding must fit the default header limit"
        );
        let body = b"{\"jsonrpc\":\"2.0\",\"method\":\"x\",\"params\":null}";
        let header = format!(
            "X-Padding: {}\r\nContent-Length: {}\r\n\r\n",
            "x".repeat(args.size),
            body.len()
        );
        let mut frame = header.into_bytes();
        frame.extend_from_slice(body);
        let mut bytes = BytesMut::new();
        let observation = measure(args, || {
            let mut codec = LspCodec::default();
            bytes.clear();
            let mut decoded = None;
            for chunk in frame.chunks(7) {
                bytes.extend_from_slice(chunk);
                let result = codec.decode(&mut bytes).unwrap();
                if result.is_some() {
                    assert!(decoded.is_none());
                    decoded = result;
                }
            }
            assert!(bytes.is_empty());
            decoded.unwrap()
        });
        return (observation, digest(&frame), frame.len());
    }
    assert_eq!(args.case, "lsp_encode");
    let text = source(args.size, true, false);
    let message = Message::Notification(Notification::new(
        "textDocument/didChange".to_owned(),
        json!({
            "textDocument": {"uri":"file:///perf/Fixture.st", "version": 2},
            "contentChanges": [{"text": text}]
        }),
    ));
    let mut codec = LspCodec::default();
    let mut bytes = BytesMut::new();
    let mut observation = measure(args, || {
        bytes.clear();
        codec
            .encode(black_box(message.clone()), &mut bytes)
            .unwrap();
        bytes.len()
    });
    observation.output_sha256 = digest(&bytes);
    let decoded = LspCodec::default().decode(&mut bytes).unwrap().unwrap();
    assert_eq!(format!("{message:?}"), format!("{decoded:?}"));
    (observation, digest(text.as_bytes()), text.len())
}

fn main() {
    let args = Arguments::parse();
    assert!(args.size >= 8 && args.samples > 0 && args.iterations > 0);
    let setup = Instant::now();
    let (observation, input_sha256, input_bytes) =
        if args.case.starts_with("search_") || args.case.starts_with("health_") {
            run_store(&args)
        } else if args.case.starts_with("lsp_") {
            run_lsp(&args)
        } else {
            run_text(&args)
        };
    println!(
        "{}",
        json!({
            "formatVersion": 1,
            "mode": if cfg!(feature = "allocation-metrics") { "allocations" } else { "timing" },
            "case": args.case,
            "size": args.size,
            "inputBytes": input_bytes,
            "inputSha256": input_sha256,
            "outputSha256": observation.output_sha256,
            "iterations": args.iterations,
            "warmup": args.warmup,
            "samples": observation.samples,
            "wholeProcessWorkMs": setup.elapsed().as_millis(),
            "passed": true
        })
    );
}
