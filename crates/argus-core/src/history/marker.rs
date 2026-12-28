//! The marker file that tells a folder of Argus's own from any other folder. Recording into
//! the folder or deleting from it pins the marker first (`owned_directory`), and is refused
//! while a moved copy (`PUBLISH`) still waits there to be put in place (`migration::recover`).
use super::*;

pub(super) const MARKER: &str = ".argus-history";
pub(super) const PUBLISH: &str = ".argus-history-publish";

/// Keep the marker pinned against removal while opening destructive writers.
pub(crate) fn owned_directory(dir: &Path) -> io::Result<fs::File> {
    let marker = pin_marker(dir, false)?;
    if dir.join(PUBLISH).try_exists()? {
        return Err(invalid());
    }
    Ok(marker)
}
#[cfg(windows)]
pub(super) fn pin_marker(dir: &Path, exclusive: bool) -> io::Result<fs::File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let marker = OpenOptions::new()
        .read(true)
        .share_mode(if exclusive { 0 } else { 1 })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(dir.join(MARKER))?;
    let meta = marker.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(invalid());
    }
    Ok(marker)
}

#[cfg(not(windows))]
pub(super) fn pin_marker(dir: &Path, _exclusive: bool) -> io::Result<fs::File> {
    let path = dir.join(MARKER);
    let symlink_meta = fs::symlink_metadata(&path)?;
    if !symlink_meta.file_type().is_file() {
        return Err(invalid());
    }
    let marker = OpenOptions::new().read(true).open(&path)?;
    let meta = marker.metadata()?;
    if !meta.is_file() {
        return Err(invalid());
    }
    Ok(marker)
}

pub(super) fn mark(dir: &Path) -> io::Result<()> {
    match fs::File::create_new(dir.join(MARKER)) {
        Ok(file) => file.sync_all(),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => pin_marker(dir, false).map(drop),
        Err(e) => Err(e),
    }
}

pub(super) fn marked(dir: &Path) -> io::Result<bool> {
    match pin_marker(dir, false) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
