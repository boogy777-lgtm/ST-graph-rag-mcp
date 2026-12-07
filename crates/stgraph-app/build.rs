use std::{env, path::PathBuf, process::Command};

fn main() {
    println!(
        "cargo:rustc-env=STGRAPH_TARGET={}",
        std::env::var("TARGET").expect("Cargo target")
    );
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let ui = root.join("src/ui/dist");
    assert!(
        ui.join("index.html").is_file(),
        "Dashboard assets are required. Run `bun install --frozen-lockfile` and `bun run build` in src/ui before Cargo."
    );
    println!("cargo:rerun-if-changed={}", ui.display());
    println!(
        "cargo:rerun-if-changed={}",
        root.join(".git/HEAD").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join(".git/refs").display()
    );
    let revision = Command::new("git")
        .args(["-C", root.to_str().unwrap(), "rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=STGRAPH_REVISION={revision}");
    let rustc = Command::new(env::var_os("RUSTC").unwrap())
        .arg("--version")
        .output()
        .expect("rustc version");
    println!(
        "cargo:rustc-env=STGRAPH_RUSTC={}",
        String::from_utf8_lossy(&rustc.stdout).trim()
    );
}
