//! What kept a rename refused, for the diagnostic log: the image names of the
//! processes the Restart Manager finds holding either file, never their
//! command lines or window titles, and the target's attributes (a read-only
//! target refuses replacement for good). A holder the Restart Manager cannot
//! see, such as a file system filter of security software, leaves `none`.

use std::path::Path;

use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use crate::util::{Handle, io, log_path};

/// How many holders one line names.
const LIMIT: usize = 8;

/// Logs a rename of `from` to `to` that was still refused (`code`) when its
/// wait ran out.
pub(crate) fn log_refused_rename(from: &Path, to: &Path, code: u32) {
    argus_core::diagnostics::warn(
        "file rename refused",
        format!(
            "{}; from={}; to={}; to_attributes={}; holders={}",
            argus_core::diagnostics::code(code),
            log_path(from),
            log_path(to),
            attributes(to),
            holders(&[from, to])
        ),
    );
}

fn attributes(path: &Path) -> String {
    use std::os::windows::fs::MetadataExt;
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => format!("0x{:x}", metadata.file_attributes()),
        Err(error) => format!("unavailable ({})", argus_core::diagnostics::code(io(error))),
    }
}

fn holders(paths: &[&Path]) -> String {
    let paths: Vec<String> = paths
        .iter()
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    if paths.is_empty() {
        return "none".into();
    }
    let report = match argus_core::filelock::find_lockers(&paths) {
        Ok(report) => report,
        Err(_) => return "unavailable".into(),
    };
    if report.lockers.is_empty() {
        return if report.unchecked > 0 {
            "unchecked"
        } else {
            "none"
        }
        .into();
    }
    let mut names: Vec<String> = report
        .lockers
        .iter()
        .take(LIMIT)
        .map(|locker| {
            let name = image_name(locker.pid).unwrap_or_else(|| "?".into());
            format!("{name}({})", locker.pid)
        })
        .collect();
    if report.lockers.len() > LIMIT {
        names.push(format!("+{}", report.lockers.len() - LIMIT));
    }
    names.join(",")
}

/// The file name of a process's image, escaped for the log.
fn image_name(pid: u32) -> Option<String> {
    let process =
        Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut image = [0u16; 32768];
    let mut size = image.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&image[..size as usize]));
    Some(argus_core::diagnostics::path(Path::new(path.file_name()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_holding_the_file_is_named_by_its_image() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("argus-holders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("held.json");
        std::fs::write(&path, b"{}").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let own = image_name(std::process::id()).unwrap();
        assert!(holders(&[&path]).contains(&format!("{own}({})", std::process::id())));
        drop(held);
        assert_eq!(holders(&[&path]), "none");
        assert_eq!(holders(&[&dir.join("missing")]), "none");
        assert!(attributes(&path).starts_with("0x"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
