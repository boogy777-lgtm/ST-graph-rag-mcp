use std::{fs, path::Path};

use serde::Deserialize;
use stgraph_app::source::{SourceReadError, read_source_snapshot};
use stgraph_core::source::{SourceSnapshot, Utf16Position};
use tempfile::tempdir;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Corpus {
    format_version: u32,
    baseline_revision: String,
    cases: Vec<SourceCase>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceCase {
    name: String,
    raw_hex: String,
    raw_sha256: String,
    text: String,
    text_sha256: String,
    utf16_units: Vec<u16>,
    positions: Vec<SourcePosition>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourcePosition {
    byte_offset: usize,
    line: u32,
    character: u32,
}

fn corpus() -> Corpus {
    serde_json::from_str(include_str!(
        "../../../test/fixtures/rust-migration/source-snapshots.json"
    ))
    .unwrap()
}

fn decode_hex(value: &str) -> Vec<u8> {
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn assert_snapshot(snapshot: &SourceSnapshot, expected: &SourceCase) {
    assert_eq!(snapshot.text(), expected.text, "{} text", expected.name);
    assert_eq!(
        snapshot.revision().to_string(),
        expected.text_sha256,
        "{} SHA256",
        expected.name
    );
    assert_eq!(
        snapshot.text().encode_utf16().collect::<Vec<_>>(),
        expected.utf16_units,
        "{} UTF16",
        expected.name
    );
    let index = snapshot.positions();
    for boundary in &expected.positions {
        let position = Utf16Position {
            line: boundary.line,
            character: boundary.character,
        };
        assert_eq!(
            index.byte_offset(position),
            Ok(boundary.byte_offset),
            "{} position {position:?}",
            expected.name
        );
        assert_eq!(
            index.position(boundary.byte_offset),
            Ok(position),
            "{} byte {}",
            expected.name,
            boundary.byte_offset
        );
    }
    for offset in 0..=snapshot.text().len() {
        if !expected
            .positions
            .iter()
            .any(|position| position.byte_offset == offset)
        {
            assert!(
                index.position(offset).is_err(),
                "{} accepted a byte inside a scalar or CRLF: {offset}",
                expected.name
            );
        }
    }
    for pair in expected.positions.windows(2) {
        let [before, after] = pair else {
            unreachable!()
        };
        if before.line == after.line && after.character == before.character + 2 {
            assert!(
                index
                    .byte_offset(Utf16Position {
                        line: before.line,
                        character: before.character + 1,
                    })
                    .is_err(),
                "{} accepted a split UTF16 surrogate pair",
                expected.name
            );
        }
    }
}

#[test]
fn immutable_source_and_file_reader_match_actual_bun_decoding_hash_and_positions() {
    let corpus = corpus();
    assert_eq!(corpus.format_version, 1);
    assert_eq!(
        corpus.baseline_revision,
        "85296773d02bd1dd9ac0df482e27b785be55faa1"
    );
    assert_eq!(corpus.cases.len(), 35);
    let directory = tempdir().unwrap();
    for case in &corpus.cases {
        let bytes = decode_hex(&case.raw_hex);
        assert_snapshot(&SourceSnapshot::from_utf8_bytes(bytes.clone()), case);
        let path = directory.path().join(format!("source-{}.st", case.name));
        fs::write(&path, &bytes).unwrap();
        assert_snapshot(&read_source_snapshot(&path, bytes.len()).unwrap(), case);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn revision_identifies_decoded_source_and_never_switches_to_raw_byte_hashing() {
    let corpus = corpus();
    let cases: Vec<_> = corpus
        .cases
        .iter()
        .filter(|case| case.name.starts_with("replacement-"))
        .collect();
    assert_eq!(cases.len(), 3);
    let snapshots: Vec<_> = cases
        .iter()
        .map(|case| SourceSnapshot::from_utf8_bytes(decode_hex(&case.raw_hex)))
        .collect();
    assert_eq!(snapshots[0].revision(), snapshots[1].revision());
    assert_eq!(snapshots[1].revision(), snapshots[2].revision());
    assert_ne!(cases[0].raw_sha256, cases[0].text_sha256);
    assert_ne!(cases[1].raw_sha256, cases[1].text_sha256);
    assert_eq!(cases[2].raw_sha256, cases[2].text_sha256);
}

#[test]
fn a_source_revision_stays_attached_to_the_read_bytes_after_path_changes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("Main.st");
    let before = b"PROGRAM Main\nvalue := 1;\nEND_PROGRAM";
    let after = b"PROGRAM Main\nvalue := 2;\nEND_PROGRAM";
    assert_eq!(before.len(), after.len());
    fs::write(&path, before).unwrap();
    let original = read_source_snapshot(&path, before.len()).unwrap();
    let retained = original.clone();
    fs::write(&path, after).unwrap();
    let changed = read_source_snapshot(&path, after.len()).unwrap();
    assert_eq!(original.text().as_bytes(), before);
    assert_eq!(retained.revision(), original.revision());
    assert_eq!(changed.text().as_bytes(), after);
    assert_ne!(original.revision(), changed.revision());
    fs::remove_file(path).unwrap();
    assert_eq!(original.text().as_bytes(), before);
    assert_eq!(changed.text().as_bytes(), after);
}

#[test]
fn file_reader_limits_raw_bytes_before_decoding_and_rejects_missing_sources() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("invalid.st");
    fs::write(&path, [0xff; 10]).unwrap();
    let snapshot = read_source_snapshot(&path, 10).unwrap();
    assert_eq!(snapshot.text().len(), 30);
    assert!(matches!(
        read_source_snapshot(&path, 9),
        Err(SourceReadError::TooLarge {
            max_raw_bytes: 9,
            ..
        })
    ));
    assert!(matches!(
        read_source_snapshot(&directory.path().join("missing.st"), 1024),
        Err(SourceReadError::Io { .. })
    ));
    assert!(read_source_snapshot(directory.path(), 1024).is_err());
}

#[test]
fn source_decoding_does_not_depend_on_file_read_chunk_boundaries() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("large.st");
    for suffix in ["😀\r\nЖ".as_bytes(), &[0xf0, 0x90, 0x41, 0x80]] {
        let mut bytes = vec![b'x'; 64 * 1024 - 1];
        bytes.extend_from_slice(suffix);
        fs::write(&path, &bytes).unwrap();
        let snapshot = read_source_snapshot(&path, bytes.len()).unwrap();
        let expected = SourceSnapshot::from_utf8_bytes(bytes);
        assert_eq!(snapshot.text(), expected.text());
        assert_eq!(snapshot.revision(), expected.revision());
    }
    assert!(matches!(
        read_source_snapshot(Path::new(""), 0),
        Err(SourceReadError::Io { .. })
    ));
}
