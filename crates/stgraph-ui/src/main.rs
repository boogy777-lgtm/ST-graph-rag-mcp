#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;

    #[derive(Parser)]
    #[command(
        name = "stgraph-dashboard",
        disable_version_flag = true,
        about = "ST Graph desktop dashboard. Connects to a running MCP server."
    )]
    struct Arguments {
        #[arg(short = 'V', long, help = "Print version")]
        version: bool,
        #[arg(long, help = "HTTP origin of the running ST Graph server")]
        server: Option<String>,
        #[arg(
            long,
            help = "Discovery file; defaults to .code-graph-rag/ui.port in the current directory",
            conflicts_with = "server"
        )]
        port_file: Option<std::path::PathBuf>,
    }

    let args = Arguments::parse();
    if args.version {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let endpoint = match args.server {
        Some(server) => server,
        None => {
            let explicit = args.port_file.is_some();
            let path = args
                .port_file
                .unwrap_or_else(|| ".code-graph-rag/ui.port".into());
            let port = match std::fs::read(&path) {
                Ok(bytes) => {
                    #[derive(serde::Deserialize)]
                    struct Discovery {
                        port: std::num::NonZeroU16,
                    }
                    serde_json::from_slice::<Discovery>(&bytes)
                        .map_err(|error| {
                            format!("Invalid discovery file {}: {error}", path.display())
                        })?
                        .port
                        .get()
                }
                Err(error) if !explicit && error.kind() == std::io::ErrorKind::NotFound => 61131,
                Err(error) => {
                    return Err(
                        format!("Cannot read discovery file {}: {error}", path.display()).into(),
                    );
                }
            };
            format!("http://127.0.0.1:{port}")
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([320.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "ST Graph",
        options,
        Box::new(move |cc| Ok(Box::new(stgraph_ui::app::DashboardApp::new(cc, endpoint)))),
    )?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
