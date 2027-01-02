//! Temporary files that replace a file whole.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Stages a write in Argus's own data directory and reclaims abandoned files.
pub(crate) fn create(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("file name missing"))?
        .to_string_lossy();
    let created = create_beside(path, &name)?;
    sweep(path, &name);
    Ok(created)
}

/// Export folders belong to the user. Never scan them for old files. A short
/// prefix also leaves room for a destination name at the filesystem limit.
pub(crate) fn create_export(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    create_beside(path, ".argus-export")
}

/// Creates a new, empty file beside `path` that no other writer has open: its
/// name carries the process id and a counter, and it is created only if it
/// does not exist yet.
///
/// Two writers sharing one temporary name, in one process or in two, would
/// each truncate it and write from the start; the shorter content would then
/// keep the end of the longer one after it and replace `path` that way.
fn create_beside(path: &Path, name: &str) -> io::Result<(PathBuf, fs::File)> {
    let mut taken = None;
    for _ in 0..8 {
        let staging = path.with_file_name(format!(
            "{name}.{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if staging == path {
            continue;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)
        {
            Ok(file) => return Ok((staging, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(taken.unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists)))
}

/// How long `replace` tries again while another program holds the old file, or
/// the new one: a virus scanner, a backup or a sync client mostly lets go
/// within milliseconds, and someone may wait for the save.
const HELD_PATIENCE: Duration = Duration::from_millis(500);
/// The pause between two attempts.
const HELD_RETRY: Duration = Duration::from_millis(20);

/// Puts the finished file of `create` in the place of `path`. On an error the
/// file of `create` is still there, and so is the old one.
pub(crate) fn replace(staging: &Path, path: &Path) -> io::Result<()> {
    let started = Instant::now();
    replace_waiting(staging, path, |pause| {
        std::thread::sleep(pause);
        started.elapsed()
    })
}

/// `wait` pauses between two attempts and returns the time passed since the
/// first.
fn replace_waiting(
    staging: &Path,
    path: &Path,
    mut wait: impl FnMut(Duration) -> Duration,
) -> io::Result<()> {
    let mut passed = Duration::ZERO;
    loop {
        match fs::rename(staging, path) {
            Err(error) if passed < HELD_PATIENCE && may_be_held(&error, path) => {
                passed = wait(HELD_RETRY);
            }
            done => return done,
        }
    }
}

/// Windows reports a file another program has open as either of two errors.
/// One that is read-only, or a folder of that name, does not go away.
#[cfg(windows)]
fn may_be_held(error: &io::Error, path: &Path) -> bool {
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, WIN32_ERROR};
    let code = |known: WIN32_ERROR| error.raw_os_error() == i32::try_from(known.0).ok();
    code(ERROR_SHARING_VIOLATION)
        || code(ERROR_ACCESS_DENIED)
            && fs::metadata(path).map_or(true, |old| old.is_file() && !old.permissions().readonly())
}

/// Elsewhere an open file can be replaced.
#[cfg(not(windows))]
fn may_be_held(_: &io::Error, _: &Path) -> bool {
    false
}

/// How long a temporary file of `create` may stay before a later write takes
/// it for one a crash or a power loss left: a write lasts milliseconds.
const STALE: Duration = Duration::from_secs(10 * 60);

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
    #[cfg(windows)]
    use super::HELD_PATIENCE;
    use super::{create, is_staging, replace_waiting};
    use std::io::Write;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    #[cfg(windows)]
    use std::time::Duration;

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_for_a_moment_is_still_replaced() {
        let directory = crate::test_dir::TestDir::new("staging-held");
        let target = directory.path().join("settings.json");
        let read_only_sharing = || {
            std::fs::File::options()
                .read(true)
                .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
                .open(&target)
                .unwrap()
        };
        std::fs::write(&target, b"old").unwrap();
        let (staging, mut file) = create(&target).unwrap();
        file.write_all(b"new").unwrap();
        drop(file);

        // Held throughout: an error in the end, and both files as they were.
        let held = read_only_sharing();
        let mut passed = Duration::ZERO;
        let refused = replace_waiting(&staging, &target, |pause| {
            passed += pause;
            passed
        });
        assert!(refused.is_err());
        assert!(passed >= HELD_PATIENCE);
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert_eq!(std::fs::read(&staging).unwrap(), b"new");
        drop(held);

        // Let go during the first pause.
        let mut held = Some(read_only_sharing());
        let mut pauses = 0;
        replace_waiting(&staging, &target, |pause| {
            pauses += 1;
            held = None;
            pause
        })
        .unwrap();
        assert_eq!(pauses, 1);
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!staging.exists());
    }

    #[test]
    fn a_folder_or_a_read_only_file_in_the_way_is_reported_at_once() {
        let directory = crate::test_dir::TestDir::new("staging-refused");
        let target = directory.path().join("settings.json");
        let (staging, file) = create(&target).unwrap();
        drop(file);
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("inside"), b"").unwrap();
        let mut pauses = 0;
        let refused = replace_waiting(&staging, &target, |pause| {
            pauses += 1;
            pause
        });
        assert!(refused.is_err());
        assert_eq!(pauses, 0);
    }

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
