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
            Ok(file) => return Ok((staging, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(taken.unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists)))
}

#[cfg(test)]
mod tests {
    use super::create;
    use std::io::Write;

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
