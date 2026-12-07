use std::{fs, io::Write, path::PathBuf};

use askama::Template;
use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Request, StatusCode},
    routing::post,
};
use clap::{Parser, Subcommand};
use regex::{Regex, RegexBuilder};
use tempfile::NamedTempFile;
use tower::ServiceExt;
use tower_http::limit::RequestBodyLimitLayer;
use url::Url;
use walkdir::WalkDir;

#[test]
fn typed_markdown_template_keeps_literal_source_characters() {
    #[derive(Template)]
    #[template(
        source = "# {{ title }}\n\n```st\n{{ source }}\n```\n",
        ext = "md",
        escape = "none"
    )]
    struct MarkdownPage<'a> {
        title: &'a str,
        source: &'a str,
    }

    let page = MarkdownPage {
        title: "Насос & двигатель",
        source: "ready := speed < maxSpeed AND pressure > 0; (* <>& *)",
    };
    assert_eq!(
        page.render().unwrap(),
        "# Насос & двигатель\n\n```st\nready := speed < maxSpeed AND pressure > 0; (* <>& *)\n```\n"
    );
}

#[test]
fn regex_case_unicode_syntax_and_compilation_budgets_are_explicit() {
    let sensitive = RegexBuilder::new("^насос_[0-9]+$")
        .case_insensitive(false)
        .build()
        .unwrap();
    let insensitive = RegexBuilder::new("^насос_[0-9]+$")
        .case_insensitive(true)
        .build()
        .unwrap();
    assert!(sensitive.is_match("насос_42"));
    assert!(!sensitive.is_match("НАСОС_42"));
    assert!(insensitive.is_match("НАСОС_42"));
    assert!(!insensitive.is_match("xНАСОС_42"));
    for unsupported in [r"(?<=FB_)Motor", r"(Motor)\1", "["] {
        assert!(matches!(
            Regex::new(unsupported),
            Err(regex::Error::Syntax(_))
        ));
    }
    assert!(matches!(
        RegexBuilder::new("([a-zA-Z0-9]+){100}")
            .size_limit(1024)
            .build(),
        Err(regex::Error::CompiledTooBig(_))
    ));
}

fn staged_file(parent: &std::path::Path, bytes: &[u8]) -> NamedTempFile {
    let mut temporary = NamedTempFile::new_in(parent).unwrap();
    temporary.write_all(bytes).unwrap();
    temporary.flush().unwrap();
    temporary.as_file().sync_all().unwrap();
    temporary
}

#[test]
fn no_clobber_preserves_existing_bytes_and_returns_staged_file() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("page.md");
    fs::write(&target, b"existing owned or foreign page").unwrap();
    let staged = staged_file(directory.path(), b"new page");
    let error = staged.persist_noclobber(&target).unwrap_err();
    assert_eq!(error.error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read(&target).unwrap(),
        b"existing owned or foreign page"
    );
    assert_eq!(fs::read(error.file.path()).unwrap(), b"new page");

    let absent = directory.path().join("new.md");
    let published = error.file.persist_noclobber(&absent).unwrap();
    drop(published);
    assert_eq!(fs::read(absent).unwrap(), b"new page");
    assert_eq!(fs::read(target).unwrap(), b"existing owned or foreign page");
}

#[test]
fn same_directory_replacement_preserves_siblings_and_failed_targets() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("page.md");
    let sibling = directory.path().join("user-notes.md");
    fs::write(&target, b"previous page").unwrap();
    fs::write(&sibling, b"user notes").unwrap();
    drop(
        staged_file(directory.path(), b"new page")
            .persist(&target)
            .unwrap(),
    );
    assert_eq!(fs::read(&target).unwrap(), b"new page");

    let blocked = directory.path().join("directory.md");
    fs::create_dir(&blocked).unwrap();
    let sentinel = blocked.join("old.txt");
    fs::write(&sentinel, b"old content remains").unwrap();
    let error = staged_file(directory.path(), b"replacement rejected")
        .persist(&blocked)
        .unwrap_err();
    assert!(blocked.is_dir());
    assert_eq!(fs::read(sentinel).unwrap(), b"old content remains");
    assert_eq!(
        fs::read(error.file.path()).unwrap(),
        b"replacement rejected"
    );
    assert_eq!(fs::read(sibling).unwrap(), b"user notes");
    assert_eq!(fs::read(target).unwrap(), b"new page");
}

#[test]
fn file_urls_round_trip_unicode_spaces_and_fragment_characters() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Подшипник #1.st");
    let uri = Url::from_file_path(&path).unwrap();
    assert!(uri.as_str().contains("%20"));
    assert!(uri.as_str().contains("%23"));
    assert!(uri.fragment().is_none());
    assert_eq!(uri.to_file_path().unwrap(), path);
    let reparsed = Url::parse(uri.as_str()).unwrap();
    assert_eq!(reparsed.to_file_path().unwrap(), path);
}

#[test]
fn file_walk_returns_real_files_and_does_not_follow_symlink_targets() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("nested")).unwrap();
    fs::write(
        directory.path().join("root.st"),
        b"PROGRAM Main END_PROGRAM",
    )
    .unwrap();
    fs::write(
        directory.path().join("nested/Мотор.st"),
        b"FUNCTION_BLOCK Motor END_FUNCTION_BLOCK",
    )
    .unwrap();

    #[cfg(unix)]
    let outside = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        fs::write(outside.path().join("foreign.st"), b"foreign").unwrap();
        std::os::unix::fs::symlink(outside.path(), directory.path().join("external")).unwrap();
        std::os::unix::fs::symlink(directory.path(), directory.path().join("loop")).unwrap();
    }

    let entries = WalkDir::new(directory.path())
        .follow_links(false)
        .max_open(2)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut files: Vec<_> = entries
        .iter()
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            entry
                .path()
                .strip_prefix(directory.path())
                .unwrap()
                .to_path_buf()
        })
        .collect();
    files.sort();
    let mut expected = vec![PathBuf::from("root.st"), PathBuf::from("nested/Мотор.st")];
    expected.sort();
    assert_eq!(files, expected);
    #[cfg(unix)]
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.file_type().is_symlink())
            .count(),
        2
    );
}

#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct ProbeCli {
    #[command(subcommand)]
    command: Option<ProbeCommand>,
}

#[derive(Debug, Subcommand)]
enum ProbeCommand {
    Serve,
    ExportObsidian {
        workspace: PathBuf,
        vault: PathBuf,
        #[arg(long)]
        full: bool,
        #[arg(long = "no-mermaid")]
        no_mermaid: bool,
    },
}

#[test]
fn selected_clap_features_parse_optional_serve_and_typed_export_options() {
    assert!(
        ProbeCli::try_parse_from(["probe"])
            .unwrap()
            .command
            .is_none()
    );
    assert!(matches!(
        ProbeCli::try_parse_from(["probe", "serve"])
            .unwrap()
            .command,
        Some(ProbeCommand::Serve)
    ));
    let parsed = ProbeCli::try_parse_from([
        "probe",
        "export-obsidian",
        "workspace",
        "vault",
        "--full",
        "--no-mermaid",
    ])
    .unwrap();
    match parsed.command.unwrap() {
        ProbeCommand::ExportObsidian {
            workspace,
            vault,
            full,
            no_mermaid,
        } => {
            assert_eq!(workspace, PathBuf::from("workspace"));
            assert_eq!(vault, PathBuf::from("vault"));
            assert!(full);
            assert!(no_mermaid);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    assert!(ProbeCli::try_parse_from(["probe", "serve", "--unknown"]).is_err());
    assert!(ProbeCli::try_parse_from(["probe", "export-obsidian", "workspace"]).is_err());
}

#[tokio::test]
async fn tower_body_limit_rejects_oversized_content_with_or_without_length_header() {
    let app = Router::new()
        .route("/", post(|body: Bytes| async move { body }))
        .layer(RequestBodyLimitLayer::new(4));
    for declared_length in [true, false] {
        let mut request = Request::builder().method("POST").uri("/");
        if declared_length {
            request = request.header("content-length", "5");
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::from("12345")).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/")
                .body(Body::from("1234"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(to_bytes(response.into_body(), 4).await.unwrap(), "1234");
}
