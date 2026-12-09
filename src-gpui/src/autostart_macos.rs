//! The sign-in entry on macOS: a LaunchAgent in the user's
//! `Library/LaunchAgents`, which starts the running program hidden at login.
//!
//! Windows' `Run` registry value has no per-user equivalent with the same
//! semantics; the agent file is the platform's own mechanism. Administrator
//! copies and interface copies do not exist on macOS, so only the entry for
//! the running program can be written.
use std::path::{Path, PathBuf};

use argus_core::tr;

/// The entry starts Argus hidden, as the Windows sign-in entry does.
const ARGS: &str = "--hidden";

fn folder() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library").join("LaunchAgents"))
}

fn label(product: &str) -> String {
    let name: String = product
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("argus.{name}")
}

fn entry(product: &str) -> Option<PathBuf> {
    folder().map(|folder| folder.join(format!("{}.plist", label(product))))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn contents(product: &str, exe: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>Label</key><string>{label}</string>\n\
           <key>ProgramArguments</key><array><string>{exe}</string><string>{ARGS}</string></array>\n\
           <key>RunAtLoad</key><true/>\n\
         </dict>\n\
         </plist>\n",
        label = escape(&label(product)),
        exe = escape(&exe.to_string_lossy()),
    )
}

fn write(product: &str, exe: &Path) -> Result<(), String> {
    let path = entry(product).ok_or_else(|| tr!("host.noHomeFolder"))?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| argus_core::os_message::io_error(&e))?;
    }
    std::fs::write(&path, contents(product, exe)).map_err(|e| argus_core::os_message::io_error(&e))
}

/// No installation exists on macOS, so there is no installed image to name.
pub(crate) fn installed(_product: &str) -> Option<PathBuf> {
    None
}

pub fn is_interface_copy(_path: &Path) -> bool {
    false
}

pub fn running_as_copy() -> bool {
    false
}

pub fn enabled(product: &str) -> bool {
    entry(product).is_some_and(|path| path.is_file())
}

pub fn enable_current(product: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| argus_core::os_message::io_error(&e))?;
    write(product, &exe)
}

pub fn enable_installed(_product: &str) -> Result<(), String> {
    Err(tr!("host.autostartNotInstalled"))
}

pub fn enable_admin(_app: &crate::native_runtime::Host, _path: &Path) -> Result<(), String> {
    Err(tr!("host.autostartNotInstalled"))
}

pub fn follow_admin(_app: &crate::native_runtime::Host, _previous_source: Option<&Path>) {}

pub fn disable(product: &str) -> Result<(), String> {
    let Some(path) = entry(product) else {
        return Ok(());
    };
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(argus_core::os_message::io_error(&e)),
    }
}
