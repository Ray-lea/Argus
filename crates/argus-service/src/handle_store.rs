//! Single-owner publication for the two local handle-action stores.
//! The lock survives replacement of the data file. Never replay a staging file.
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::HSTRING;

mod retirement;
pub(crate) use retirement::ended;

pub(crate) struct Store {
    path: PathBuf,
    _lock: File,
    current: Option<File>,
    limit: usize,
    #[cfg(test)]
    pub(crate) fail_reopen: bool,
}

/// Once the rename succeeds the old value is no longer authoritative,
/// even if another reader wins the race to open the replacement.
pub(crate) enum Published {
    Locked,
    LostLock(io::Error),
}

impl Published {
    pub(crate) fn require_lock(self) -> io::Result<()> {
        match self {
            Self::Locked => Ok(()),
            Self::LostLock(error) => Err(error),
        }
    }
}

fn exclusive(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(path)
}

impl Store {
    /// Only retired fences go here. These files are evidence, never input
    /// to recovery. A failed archive must leave the active store intact.
    pub(crate) fn archive(&self, retired: &[u8]) -> io::Result<()> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = self.path.with_extension(format!("retired-{stamp}.json"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(path)?;
        file.write_all(retired)?;
        file.sync_all()
    }

    pub(crate) fn open(path: PathBuf, limit: usize, initial: &[u8]) -> io::Result<(Self, Vec<u8>)> {
        let lock_path = path.with_extension("lock");
        let (lock, first) = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&lock_path)
        {
            Ok(file) => (file, true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (exclusive(&lock_path)?, false),
            Err(e) => return Err(e),
        };
        if path.with_extension("pending").try_exists()? {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let current = match exclusive(&path) {
            Ok(file) => Some(file),
            Err(e) if first && e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut store = Self {
            path,
            _lock: lock,
            current,
            limit,
            #[cfg(test)]
            fail_reopen: false,
        };
        let mut bytes = Vec::new();
        if let Some(file) = &mut store.current {
            if file.metadata()?.len() > limit as u64 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            file.read_to_end(&mut bytes)?;
        }
        // Older versions left untouched stores empty. Only migrate that once;
        // after initialization neither truncation nor disappearance is normal.
        if bytes.is_empty() {
            if !first {
                return Err(io::ErrorKind::InvalidData.into());
            }
            store.publish(initial)?.require_lock()?;
            bytes.extend_from_slice(initial);
        }
        Ok((store, bytes))
    }

    pub(crate) fn publish(&mut self, bytes: &[u8]) -> io::Result<Published> {
        if bytes.is_empty() || bytes.len() > self.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let pending = self.path.with_extension("pending");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&pending)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        let source = HSTRING::from(pending.as_os_str());
        let destination = HSTRING::from(self.path.as_os_str());
        drop(self.current.take());
        unsafe {
            MoveFileExW(
                &source,
                &destination,
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }?;
        #[cfg(test)]
        let _reader = self.fail_reopen.then(|| File::open(&self.path).unwrap());
        Ok(match exclusive(&self.path) {
            Ok(file) => {
                self.current = Some(file);
                Published::Locked
            }
            Err(error) => Published::LostLock(error),
        })
    }
}
