//! Temporary files that replace a file whole.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Creates a new, empty file beside `path` that no other writer has open: its
/// name carries the process id and a counter, and it is created only if it
/// does not exist yet.
///
/// Two writers sharing one temporary name, in one process or in two, would
/// each truncate it and write from the start; the shorter content would then
/// keep the end of the longer one after it and replace `path` that way.
pub(crate) fn create(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("file name missing"))?
        .to_string_lossy()
        .into_owned();
    let mut taken = None;
    // A name can only be taken by a file a process with the same id left.
    for _ in 0..8 {
        let staging = path.with_file_name(format!(
            "{name}.{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)
        {
            Ok(file) => {
                sweep(path, &name);
                return Ok((staging, file));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(taken.unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists)))
}

/// How long a temporary file of `create` may stay before a later write takes
/// it for one a crash or a power loss left: a write lasts milliseconds.
const STALE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Removes the temporary files of `create` for `path` that writes cut short
/// left beside it, as each name is used once and none is written again.
fn sweep(path: &Path, name: &str) {
    let Some(dir) = path.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name();
        if !is_staging(name, &file.to_string_lossy()) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Whether `file` is a name `create` gives for a file named `name`:
/// `<name>.<process id>-<counter>.tmp`.
fn is_staging(name: &str, file: &str) -> bool {
    file.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(pid, counter)| {
            [pid, counter]
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
}

#[cfg(test)]
mod tests {
    use super::{create, is_staging};
    use std::io::Write;

    #[test]
    fn only_temporary_names_of_the_same_file_are_swept() {
        assert!(is_staging("settings.json", "settings.json.4120-7.tmp"));
        assert!(!is_staging("settings.json", "settings.json"));
        assert!(!is_staging("settings.json", "settings.json.bad"));
        assert!(!is_staging("settings.json", "settings.json.4120.tmp"));
        assert!(!is_staging("settings.json", "settings.json.a-7.tmp"));
        assert!(!is_staging("settings.json", "preferences.json.4120-7.tmp"));
        assert!(!is_staging(
            "preferences.json",
            "preferences.json.4120-.tmp"
        ));
    }

    #[test]
    fn a_write_removes_what_writes_cut_short_left() {
        let directory = std::env::temp_dir().join(format!(
            "argus-sweep-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let target = directory.join("settings.json");
        let stale = directory.join("settings.json.1-1.tmp");
        let recent = directory.join("settings.json.2-1.tmp");
        let other = directory.join("settings.json.bad");
        for file in [&stale, &recent, &other] {
            std::fs::write(file, b"{").unwrap();
        }
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        let (own, file) = create(&target).unwrap();
        drop(file);
        assert!(!stale.exists());
        // One that may still be written, the file itself and others stay.
        assert!(recent.exists() && other.exists() && own.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn each_writer_gets_a_file_of_its_own() {
        let directory = std::env::temp_dir().join(format!(
            "argus-staging-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let target = directory.join("preferences.json");
        let (first, mut longer) = create(&target).unwrap();
        let (second, mut shorter) = create(&target).unwrap();
        assert_ne!(first, second);
        // Overlapping writes no longer share one file.
        longer.write_all(b"{\"values\":{\"a\":1,\"b\":2}}").unwrap();
        shorter.write_all(b"{\"values\":{}}").unwrap();
        drop((longer, shorter));
        assert_eq!(std::fs::read(&second).unwrap(), b"{\"values\":{}}".to_vec());
        assert_eq!(
            std::fs::read(&first).unwrap(),
            b"{\"values\":{\"a\":1,\"b\":2}}".to_vec()
        );
        assert!(!target.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
