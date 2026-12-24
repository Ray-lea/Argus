#[path = "../build-support/app-resource.rs"]
mod app_resource;
#[path = "../build-support/build-version.rs"]
mod build_version;
#[path = "../build-support/windows-runtime.rs"]
mod windows_runtime;

fn main() {
    windows_runtime::configure();
    let version = build_version::detect();
    println!("cargo:rustc-env=ARGUS_VERSION={}", version.full);
    println!("cargo:rustc-env=ARGUS_BUILD_NUMBER={}", version.build);
    app_resource::configure(&app_resource::Program {
        bin: "argus",
        description: None,
        icon: true,
        version: &version.full,
        build: version.build,
    });
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=ARGUS_BUILD_ASSETS");
    let explicit = std::env::var_os("ARGUS_BUILD_ASSETS");
    let assets = explicit.clone().map(std::path::PathBuf::from).or_else(|| {
        (std::env::var("PROFILE").as_deref() == Ok("release")).then(|| {
            // The helpers are next to Cargo's `build` directory. How deep
            // OUT_DIR lies below it depends on the Cargo version
            // (`build/<package>-<hash>/out`, `build/<package>/<hash>/out`
            // since 1.100).
            out.ancestors()
                .find(|path| path.file_name().is_some_and(|name| name == "build"))
                .and_then(std::path::Path::parent)
                .expect("Cargo profile directory")
                .to_owned()
        })
    });
    let code = if let Some(path) = assets {
        let launcher = path.join("argus-taskmgr-launcher.exe");
        let recover = path.join("argus-taskmgr-recover.exe");
        // Also watched while missing, so building the helpers afterwards
        // re-runs this script and the next build embeds them.
        println!("cargo:rerun-if-changed={}", launcher.display());
        println!("cargo:rerun-if-changed={}", recover.display());
        if launcher.is_file() && recover.is_file() {
            format!(
                "const ASSETS: Option<(&[u8], &[u8])> = Some((include_bytes!({:?}), include_bytes!({:?})));",
                launcher, recover
            )
        } else if explicit.is_some() {
            // An explicit assets directory (the signing build) must not
            // silently lose its helpers.
            panic!(
                "task manager helpers not found in {}: build argus-service bins there first",
                path.display()
            );
        } else {
            // A plain `cargo build --release` builds only this package, so
            // the helpers are absent on a first build. Embed none (Task
            // Manager replacement stays unavailable, as in debug builds)
            // rather than failing the build outright.
            println!(
                "cargo:warning=task manager helpers not built yet ({}): this argus.exe will not embed them; build them first with `cargo build --release -p argus-service --bins` (or `node scripts/build.mjs`) and rebuild",
                path.display()
            );
            "const ASSETS: Option<(&[u8], &[u8])> = None;".into()
        }
    } else {
        "const ASSETS: Option<(&[u8], &[u8])> = None;".into()
    };
    std::fs::write(out.join("taskmgr-assets.rs"), code).unwrap();
}
