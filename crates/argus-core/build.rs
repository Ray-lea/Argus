use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_embedded_wsl_daemon)");
    println!("cargo:rerun-if-env-changed=ARGUS_WSL_DAEMON_BIN");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or(&manifest_dir);
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let musl_triple = match arch.as_str() {
        "aarch64" => "aarch64-unknown-linux-musl",
        _ => "x86_64-unknown-linux-musl",
    };

    let mut candidates = Vec::new();
    if let Some(explicit) = std::env::var_os("ARGUS_WSL_DAEMON_BIN") {
        candidates.push(PathBuf::from(explicit));
    }
    candidates.push(
        workspace_root
            .join("target")
            .join("wsl-daemon")
            .join(musl_triple)
            .join("release")
            .join("argus-wsl-daemon"),
    );
    candidates.push(
        workspace_root
            .join("target")
            .join("wsl-daemon")
            .join("release")
            .join("argus-wsl-daemon"),
    );

    // Watching a path that does not exist makes Cargo rerun this script and
    // rebuild argus-core on every build, so only the binary actually found is
    // watched. Without one, a daemon built later is picked up when
    // scripts/build.mjs passes ARGUS_WSL_DAEMON_BIN, or after editing this file.
    println!("cargo:rerun-if-changed=build.rs");
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        println!("cargo:rerun-if-changed={}", found.display());
        println!("cargo:rustc-cfg=has_embedded_wsl_daemon");
        println!("cargo:rustc-env=ARGUS_WSL_DAEMON_BIN={}", found.display());
    }
}
