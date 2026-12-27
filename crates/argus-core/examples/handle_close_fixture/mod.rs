//! Test-only prototype. Nothing here is exposed by the application or service.

mod model;
mod native;
mod owned;
mod scenarios;
mod target;

use std::error::Error;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub fn ensure(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

pub fn run() -> Result<()> {
    let identity =
        native::identity(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })?;
    ensure(!identity.elevated, "refusing an elevated fixture process")?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => scenarios::run(identity),
        [role] if role == "--fixture-target" => target::run(),
        [role] if role == "--fixture-actor" => model::actor(),
        _ => Err("only the no-argument owned-fixture run is supported".into()),
    }
}
