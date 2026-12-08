use include_dir::{Dir, include_dir};

static UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../src/ui/dist");

pub fn lookup(path: &str) -> Option<(&'static [u8], &'static str)> {
    if path.is_empty() || path.contains("..") {
        return None;
    }
    let path = path.trim_start_matches('/');
    let file = UI.get_file(path)?;
    let mime = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "application/javascript",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    Some((file.contents(), mime))
}

pub fn is_spa_path(path: &str) -> bool {
    !path.starts_with("/api/")
        && !path.starts_with("/assets/")
        && path != "/ws"
        && path != "/healthz"
}
