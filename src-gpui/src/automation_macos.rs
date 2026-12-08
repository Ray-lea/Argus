//! AI access on macOS: the questions and answers are shared, the pipe that
//! carries them is not implemented for this platform yet.
//!
//! AI clients start `argus --mcp`; on macOS there is no such bridge and no
//! local endpoint, so the state reports that the listener could not be
//! opened instead of pretending to listen.
use argus_app::automation::AccessStatus;

use crate::native_runtime::Host;

/// What an AI client would start: this program with `--mcp`.
fn command(identifier: &str) -> (std::path::PathBuf, Vec<String>) {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut args = vec!["--mcp".to_owned()];
    if identifier != crate::default_identifier() {
        args.extend(["--identifier".to_owned(), identifier.to_owned()]);
    }
    (exe, args)
}

/// Turning the setting on has no effect on macOS: no endpoint is opened.
pub fn apply(_host: &Host, on: bool) {
    if on {
        log::warn!("AI access: no local endpoint is implemented on macOS");
    }
}

pub fn shutdown() {}

pub fn status(host: &Host) -> AccessStatus {
    let (program, args) = command(&host.config().identifier);
    AccessStatus {
        listening: false,
        // ENOTSUP: the setting is on but this platform has no endpoint.
        failure: host.settings().get().ai_access.then_some(libc_enotsup()),
        program: program.to_string_lossy().into_owned(),
        args,
        last: None,
    }
}

/// `ENOTSUP` on macOS.
fn libc_enotsup() -> u32 {
    45
}

/// The MCP bridge is not available on macOS.
pub fn run_mode(_identifier: &str) -> Option<i32> {
    None
}
