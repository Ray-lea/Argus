//! Opt-in, non-elevated handle-close experiment using only owned temporary children.
//! `cargo run --locked -p argus-core --example handle_close_fixture`
//! No PID/path target arguments, UI, service connection or privilege adjustment.

#[cfg(windows)]
#[path = "handle_close_fixture/mod.rs"]
mod fixture;

#[cfg(windows)]
fn main() {
    if let Err(error) = fixture::run() {
        eprintln!("handle-close fixture failed: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This opt-in fixture requires non-elevated Windows.");
    std::process::exit(2);
}
