#[path = "../../build-support/app-resource.rs"]
mod app_resource;
#[path = "../../build-support/windows-runtime.rs"]
mod windows_runtime;

fn main() {
    windows_runtime::configure();
    // The package version alone: naming the commit as argus.exe does would
    // rebuild this crate and all that use it with every commit.
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    for (bin, description) in [
        // Also the administrator startup's argus-launcher.exe.
        ("argus-taskmgr-launcher", "Argus Launcher"),
        ("argus-taskmgr-recover", "Argus Task Manager Recovery"),
    ] {
        app_resource::configure(&app_resource::Program {
            bin,
            description: Some(description),
            icon: false,
            version: &version,
            build: 0,
        });
    }
}
