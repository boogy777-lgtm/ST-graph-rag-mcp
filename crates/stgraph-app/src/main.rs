use std::{path::PathBuf, process::ExitCode};

use stgraph_app::cli::{self, Action};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[st-graph-rag-mcp] {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "Command arguments must be Unicode".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    match cli::parse(&args)? {
        Action::Print(text) => {
            println!("{text}");
            Ok(())
        }
        Action::Export { workspace, options } => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(cli::export_workspace(workspace, options))
        }
        Action::Serve => {
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
                .init();
            let root = std::env::current_dir()
                .map_err(|error| format!("Resolve current workspace: {error}"))?;
            let port_file = std::env::var_os("PORT_FILE")
                .map(PathBuf::from)
                .map(|path| root.join(path))
                .unwrap_or_else(|| root.join(".code-graph-rag/ui.port"));
            let absolute_paths =
                std::env::var("MCP_ABSOLUTE_PATHS").is_ok_and(|value| value == "1");
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|error| format!("Create server runtime: {error}"))?;
            runtime.block_on(cli::serve(root, port_file, absolute_paths))
        }
    }
}
