//! Authenticate the executable only on the privileged pipe. The owner's
//! other pipes (including the read-only MCP endpoint) have different peers.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::os::windows::io::FromRawHandle;
use std::sync::{Arc, Mutex, OnceLock};

use sha2::{Digest, Sha256};
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessImageFileMapping};
use windows::Win32::Foundation::{
    CompareObjectHandles, HANDLE, OBJ_DONT_REPARSE, UNICODE_STRING, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    FILE_EXECUTE, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ,
    SYNCHRONIZE,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_NAME_NATIVE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::PWSTR;

use crate::util::{Handle, Result, io, win};

/// Use the native image name, never a path supplied in the request. Avoid
/// DOS-device translation, network access, streams and directory traversal.
fn local_image(name: &str) -> bool {
    let Some((volume, path)) = name
        .strip_prefix(r"\Device\HarddiskVolume")
        .and_then(|name| name.split_once('\\'))
    else {
        return false;
    };
    !volume.is_empty()
        && volume.bytes().all(|c| c.is_ascii_digit())
        && !path.contains([':', '/', '\0'])
        && path
            .split('\\')
            .all(|part| !matches!(part, "" | "." | ".."))
        && path
            .as_bytes()
            .last_chunk::<4>()
            .is_some_and(|s| s.eq_ignore_ascii_case(b".exe"))
}

/// ProcessImageFileMapping (44) compares an *input* file handle with the
/// executable backing the process. A renamed or replaced image must never
/// authenticate on the strength of the replacement's bytes.
fn mapped(process: HANDLE, mut file: HANDLE) -> bool {
    unsafe {
        NtQueryInformationProcess(
            process,
            ProcessImageFileMapping,
            (&raw mut file).cast(),
            size_of::<HANDLE>() as u32,
            std::ptr::null_mut(),
        )
        .0 == 0
    }
}

fn image(process: HANDLE) -> Result<File> {
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_NATIVE,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .map_err(win)?;
    let bytes = u16::try_from(len * 2).map_err(|_| 5u32)?;
    if !local_image(&String::from_utf16(&buffer[..len as usize]).map_err(|_| 5u32)?) {
        return Err(5);
    }
    let mut name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: PWSTR(buffer.as_mut_ptr()),
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        ObjectName: &mut name,
        Attributes: OBJ_DONT_REPARSE,
        ..Default::default()
    };
    let mut handle = HANDLE::default();
    let mut iosb = IO_STATUS_BLOCK::default();
    // No write sharing. The same handle is checked and read, and released
    // immediately after hashing so upgrades need not wait for client exit.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            FILE_READ_DATA | FILE_READ_ATTRIBUTES | FILE_EXECUTE | SYNCHRONIZE,
            &attrs,
            &mut iosb,
            None,
            Default::default(),
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT,
            None,
            0,
        )
    };
    if status.0 != 0 {
        return Err(5);
    }
    let file = unsafe { File::from_raw_handle(handle.0) };
    if !mapped(process, handle) {
        return Err(5);
    }
    Ok(file)
}

fn digest(mut file: File) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(io)?;
        if read == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..read]);
    }
}

struct Build {
    len: u64,
    digest: [u8; 32],
}

impl Build {
    fn current() -> Result<Self> {
        let file = image(unsafe { GetCurrentProcess() })?;
        Ok(Self {
            len: file.metadata().map_err(io)?.len(),
            digest: digest(file)?,
        })
    }

    fn matches(&self, process: HANDLE) -> Result<bool> {
        let file = image(process)?;
        Ok(file.metadata().map_err(io)?.len() == self.len && digest(file)? == self.digest)
    }
}

struct Entry {
    pid: u32,
    process: Handle,
    verified: OnceLock<Result<bool>>,
}

fn alive(process: HANDLE) -> bool {
    unsafe { WaitForSingleObject(process, 0) == WAIT_TIMEOUT }
}

/// Shared by all workers for one service lifetime. Only the image check is
/// cached. Each connection still authenticates both tokens independently.
pub(super) struct Clients {
    build: Build,
    entries: Mutex<VecDeque<Arc<Entry>>>,
    #[cfg(test)]
    checks: std::sync::atomic::AtomicUsize,
}

impl Clients {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            build: Build::current()?,
            entries: Mutex::default(),
            #[cfg(test)]
            checks: Default::default(),
        })
    }

    fn entry(&self, pid: u32, process: Handle) -> Arc<Entry> {
        const LIMIT: usize = 32;
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|e| alive(e.process.0));
        if let Some(index) = entries.iter().position(|e| {
            e.pid == pid && unsafe { CompareObjectHandles(e.process.0, process.0).as_bool() }
        }) {
            let entry = entries.remove(index).unwrap();
            entries.push_back(entry.clone());
            return entry;
        }
        if entries.len() == LIMIT {
            entries.pop_front();
        }
        let entry = Arc::new(Entry {
            pid,
            process,
            verified: OnceLock::new(),
        });
        entries.push_back(entry.clone());
        entry
    }

    pub(super) fn accepts(&self, pid: u32, process: Handle) -> Result<bool> {
        let entry = self.entry(pid, process);
        // Concurrent first samples share one read. No I/O under the cache lock.
        let verified = entry.verified.get_or_init(|| {
            #[cfg(test)]
            self.checks
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.build.matches(entry.process.0)
        });
        if verified.is_err() {
            // Retry transient file failures on the next request.
            self.entries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|e| !Arc::ptr_eq(e, &entry));
        }
        // Only an actual mismatch is a sticky compatibility failure in
        // the host. An unreadable image or an exited process fails closed.
        if !alive(entry.process.0) {
            return Err(5);
        }
        *verified
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    fn open(pid: u32) -> Handle {
        Handle(unsafe {
            OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).unwrap()
        })
    }

    #[test]
    fn local_paths_and_actual_image_are_required() {
        assert!(local_image(
            r"\Device\HarddiskVolume42\My folder\Argus x64.EXE"
        ));
        for name in [
            r"\Device\Mup\server\share\argus.exe",
            r"\Device\HarddiskVolumeX\argus.exe",
            r"\Device\HarddiskVolume1\..\argus.exe",
            r"\Device\HarddiskVolume1\argus.exe:stream.exe",
            r"\Device\HarddiskVolume1\\argus.exe",
            r"C:\argus.exe",
        ] {
            assert!(!local_image(name));
        }
        let process = unsafe { GetCurrentProcess() };
        let file = image(process).unwrap();
        assert!(mapped(process, HANDLE(file.as_raw_handle())));
        let other = super::super::tests::Child::spawn();
        assert!(!mapped(other.handle(), HANDLE(file.as_raw_handle())));
    }

    #[test]
    fn equal_length_requires_the_same_whole_file_digest() {
        let mut build = Build::current().unwrap();
        let process = unsafe { GetCurrentProcess() };
        assert!(build.matches(process).unwrap());
        build.digest[31] ^= 1;
        assert!(!build.matches(process).unwrap());
    }

    #[test]
    fn simultaneous_connections_share_one_image_check_and_never_reuse_a_pid_alone() {
        let clients = Clients::new().unwrap();
        let pid = std::process::id();
        let barrier = std::sync::Barrier::new(8);
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let handle = open(pid);
                    barrier.wait();
                    assert!(clients.accepts(pid, handle).unwrap());
                });
            }
        });
        let first = start.elapsed();
        let start = Instant::now();
        for _ in 0..1000 {
            assert!(clients.accepts(pid, open(pid)).unwrap());
        }
        println!(
            "first wave={first:?}, 1000 warm process checks={:?}",
            start.elapsed()
        );
        assert_eq!(clients.checks.load(Ordering::Relaxed), 1);
        let mut other = super::super::tests::Child::spawn();
        let foreign = open(other.0.id());
        assert!(!clients.accepts(pid, foreign).unwrap());
        assert_eq!(clients.checks.load(Ordering::Relaxed), 2);
        other.0.kill().unwrap();
        other.0.wait().unwrap();
        assert!(clients.accepts(pid, open(pid)).unwrap());
        assert_eq!(clients.entries.lock().unwrap().len(), 1);
        assert_eq!(clients.checks.load(Ordering::Relaxed), 2);
    }
}
