//! How a day's files appear and go away: the lock that keeps queries from seeing half of a
//! change (`PUBLICATION`), the lease that lets one process at a time change a folder
//! (`directory_lease`), and the renames and deletions done under them or by the day's writer.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum RenameMode {
    Exclusive,
    Replace,
}

/// Serializes publication/removal with queries that open a primary and its
/// sidecars separately. The recording thread never takes this lock.
pub(super) static PUBLICATION: std::sync::RwLock<()> = std::sync::RwLock::new(());

// DELETE_ON_CLOSE releases the cross-instance lease on normal exit or a killed
// worker. Exclusive sharing prevents another build from removing its scratch
// primary between flush and publication.
pub(super) fn directory_lease(dir: &Path) -> io::Result<(fs::File, fs::File)> {
    Ok((owned_directory(dir)?, lock_directory(dir)?))
}
#[cfg(windows)]
fn lock_directory(dir: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let path = dir.join(".argus-history-maintenance.lock");
    if let Ok(existing) = fs::symlink_metadata(&path)
        && (!existing.file_type().is_file() || existing.len() != 0)
    {
        return Err(invalid());
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(path)
}
#[cfg(not(windows))]
fn lock_directory(_dir: &Path) -> io::Result<fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "history directory lease is only supported on Windows",
    ))
}

pub(super) fn remove_if_exists(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    if let Some(res) = test_files::remove(path) {
        return res;
    }
    #[cfg(all(test, windows))]
    if take_test_delete_without_posix_semantics(path) {
        return delete_without_posix_semantics(path);
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(all(test, windows))]
static TEST_LEGACY_DELETES: LazyLock<Mutex<Vec<PathBuf>>> = LazyLock::new(Default::default);

/// Makes the next `remove_if_exists(path)` delete without POSIX semantics, as on FAT, exFAT
/// or SMB: while another handle to the file is open, its name stays taken (and cannot be
/// opened) until that handle closes.
#[cfg(all(test, windows))]
pub(super) fn delete_without_posix_semantics_for_test(path: PathBuf) {
    TEST_LEGACY_DELETES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(path);
}

#[cfg(all(test, windows))]
fn take_test_delete_without_posix_semantics(path: &Path) -> bool {
    let mut paths = TEST_LEGACY_DELETES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let found = paths.iter().position(|p| p == path);
    found.map(|i| paths.swap_remove(i)).is_some()
}

#[cfg(all(test, windows))]
fn delete_without_posix_semantics(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_DISPOSITION_INFO, FILE_READ_ATTRIBUTES, FileDispositionInfo,
        SetFileInformationByHandle,
    };
    let file = fs::OpenOptions::new()
        .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
        .share_mode(7)
        .open(path)?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))
}
/// Removes the sidecars a merged or restarted day no longer needs. Quarantined tails
/// (`.tail.bad`) stay until retention removes the day: they are kept for inspection.
pub(super) fn remove_sidecars(path: &Path) -> io::Result<()> {
    for ext in ["proc", "idx", "roll", "tail", "tail1"] {
        remove_if_exists(&path.with_extension(ext))?;
    }
    Ok(())
}

/// Moves `source` aside to `bad` without losing what an earlier quarantine put there: the
/// first file is renamed, later ones are appended to it (each starts with its own header).
/// Past `MAX_FILE_BYTES` the newest replaces the rest.
pub(super) fn quarantine_file(source: &Path, bad: &Path) -> io::Result<()> {
    let existing = match metadata(bad) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return rename_file(source, bad, RenameMode::Exclusive);
        }
        Err(e) => return Err(e),
    };
    if existing.saturating_add(metadata(source)?.len()) > MAX_FILE_BYTES as u64 {
        return rename_file(source, bad, RenameMode::Replace);
    }
    {
        let mut src = File::open(source)?;
        let mut dst = open_writable(bad)?;
        dst.seek(SeekFrom::End(0))?;
        io::copy(&mut src, &mut dst)?;
        dst.flush()?;
        dst.sync_data()?;
    }
    remove_if_exists(source)
}

pub(super) fn rename_file(source: &Path, destination: &Path, mode: RenameMode) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{
            MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        use windows::core::PCWSTR;
        let flags = match mode {
            RenameMode::Exclusive => MOVE_FILE_FLAGS(0),
            RenameMode::Replace => MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        };
        let wide = |p: &Path| {
            p.as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        let a = wide(source);
        let b = wide(destination);
        unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), flags) }
            .map_err(io::Error::other)
    }
    #[cfg(not(windows))]
    {
        match mode {
            RenameMode::Exclusive => {
                fs::hard_link(source, destination)?;
                fs::remove_file(source)
            }
            RenameMode::Replace => fs::rename(source, destination),
        }
    }
}
