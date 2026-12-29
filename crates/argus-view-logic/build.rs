// The tests link like the application: `argus-app` puts an empty msvcrt.lib
// in the search path of everything that depends on it, so the runtime has to
// be named here as well.
#[path = "../../build-support/packed-text.rs"]
mod packed_text;
#[path = "../../build-support/windows-runtime.rs"]
mod windows_runtime;

fn main() {
    windows_runtime::configure();
    // The keys of a file start with its name: `settings.update.check`.
    let files = [
        "actions",
        "common",
        "components",
        "connections",
        "details",
        "fileLock",
        "format",
        "history",
        "onboarding",
        "performance",
        "processes",
        "services",
        "settings",
        "shell",
        "startup",
        "tasks",
        "updates",
    ];
    packed_text::catalogs("desktop", &files.map(|file| (file, file)));
}
