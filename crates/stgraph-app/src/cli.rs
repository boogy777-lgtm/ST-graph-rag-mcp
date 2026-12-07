use std::{io, path::PathBuf};

use rmcp::{
    ServiceExt,
    service::{QuitReason, ServerInitializeError},
};
use tokio_util::sync::CancellationToken;

use crate::{application::Application, buildinfo, http::HttpServer, mcp::McpServer};

#[path = "stdio.rs"]
mod stdio;

struct CommandSpec {
    name: &'static str,
    usage: &'static str,
    summary: &'static str,
}

const COMMANDS: [CommandSpec; 4] = [
    CommandSpec {
        name: "serve",
        usage: "serve",
        summary: "Run the MCP server over stdio (default when no command is given).",
    },
    CommandSpec {
        name: "export-obsidian",
        usage: "export-obsidian <workspace> <vault> [--full] [--no-mermaid]",
        summary: "Export an indexed workspace to an Obsidian vault.",
    },
    CommandSpec {
        name: "help",
        usage: "help [command]",
        summary: "Show command usage.",
    },
    CommandSpec {
        name: "version",
        usage: "version",
        summary: "Print the application version.",
    },
];

fn command(name: &str) -> Result<&'static CommandSpec, String> {
    COMMANDS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| format!("Unknown command: {name}"))
}

pub fn help(name: Option<&str>) -> Result<String, String> {
    if let Some(name) = name {
        let spec = command(name)?;
        return Ok(format!(
            "Usage: st-graph-rag-mcp {}\n\n{}",
            spec.usage, spec.summary
        ));
    }
    let mut lines = vec![
        "Usage: st-graph-rag-mcp [command]".to_owned(),
        String::new(),
    ];
    for spec in COMMANDS {
        lines.push(format!("  {}", spec.usage));
        lines.push(format!("    {}", spec.summary));
    }
    lines.extend([String::new(), "Options: --help, -h; --version, -v".into()]);
    Ok(lines.join("\n"))
}

fn no_arguments(args: &[String], name: &str) -> Result<(), String> {
    match args.first() {
        Some(argument) => Err(format!("Unexpected argument for {name}: {argument}")),
        None => Ok(()),
    }
}

pub enum Action {
    Print(String),
    Serve,
}

fn service_result(reason: QuitReason) -> Result<(), String> {
    match reason {
        QuitReason::Closed | QuitReason::Cancelled => Ok(()),
        QuitReason::JoinError(error) => Err(format!("MCP service worker failed: {error}")),
        other => Err(format!(
            "MCP service ended with an unexpected reason: {other:?}"
        )),
    }
}

pub fn parse(args: &[String]) -> Result<Action, String> {
    let (requested, rest) = args
        .split_first()
        .map_or(("serve", &[][..]), |(first, rest)| (first.as_str(), rest));
    let name = match requested {
        "--help" | "-h" => "help",
        "--version" | "-v" => "version",
        other => other,
    };
    command(name)?;
    if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
        return help(Some(name)).map(Action::Print);
    }
    match name {
        "help" => {
            if rest.len() > 1 { return Err("help accepts at most one command.".into()); }
            help(rest.first().map(String::as_str)).map(Action::Print)
        }
        "version" => { no_arguments(rest, name)?; Ok(Action::Print(buildinfo::VERSION.into())) },
        "serve" => { no_arguments(rest, name)?; Ok(Action::Serve) },
        "export-obsidian" => Err("export-obsidian is not implemented in the Rust R1 development slice; production export remains in the Bun release.".into()),
        _ => unreachable!("command validated by registry"),
    }
}

pub async fn serve(root: PathBuf, port_file: PathBuf, absolute_paths: bool) -> Result<(), String> {
    let shutdown_signal = shutdown_signal().map_err(|error| error.to_string())?;
    let app = Application::new(root);
    let http = HttpServer::start(port_file)
        .await
        .map_err(|error| error.to_string())?;
    eprintln!(
        "Rust R1 development slice: 4 implemented tools; dashboard http://127.0.0.1:{}",
        http.port
    );
    let stopped = CancellationToken::new();
    let signals = stopped.clone();
    let signal_task = tokio::spawn(async move {
        tokio::select! {
            () = signals.cancelled() => {},
            () = shutdown_signal => {
                signals.cancel();
            }
        }
    });
    let service = McpServer::new(app.clone(), absolute_paths).service();
    let mut stdio_owner = None;
    let result = match stdio::open(stopped.clone()).await {
        Ok((read, write, owner)) => {
            stdio_owner = Some(owner);
            let transport = crate::mcp::wire::LegacyTransport::new(read, write);
            match service.serve_with_ct(transport, stopped.clone()).await {
                Ok(service) => service
                    .waiting()
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(service_result),
                Err(
                    ServerInitializeError::ConnectionClosed(_)
                    | ServerInitializeError::Cancelled
                    | ServerInitializeError::ExpectedInitializeRequest(None),
                ) => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
        Err(error) => Err(error.to_string()),
    };
    stopped.cancel();
    let app_result = app.shutdown().await.map_err(|error| error.to_string());
    let http_result = http.shutdown().await.map_err(|error| error.to_string());
    let signal_result = signal_task.await.map_err(|error| error.to_string());
    let stdio_result = match stdio_owner {
        Some(owner) => owner.shutdown().await.map_err(|error| error.to_string()),
        None => Ok(()),
    };
    result
        .and(app_result)
        .and(http_result)
        .and(signal_result)
        .and(stdio_result)
}

#[cfg(unix)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()> + Send> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
    })
}

#[cfg(windows)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()> + Send> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    let mut terminate = tokio::signal::windows::ctrl_break()?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
    })
}

#[cfg(not(any(unix, windows)))]
fn shutdown_signal() -> io::Result<impl Future<Output = ()> + Send> {
    Ok(async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "Signal handler unavailable");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn worker_failure_is_not_reported_as_normal_service_shutdown() {
        assert!(service_result(QuitReason::Closed).is_ok());
        assert!(service_result(QuitReason::Cancelled).is_ok());
        let failed = tokio::spawn(async { panic!("response worker failed") })
            .await
            .unwrap_err();
        let error = service_result(QuitReason::JoinError(failed)).unwrap_err();
        assert!(error.contains("MCP service worker failed"));
        assert!(error.contains("response worker failed"));
    }
}
