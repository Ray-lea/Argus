//! Authenticate the executable only on the privileged pipe. The owner's
//! other pipes (including the read-only MCP endpoint) have different peers.

#[cfg(debug_assertions)]
mod development;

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

fn digest(mut file: impl Read) -> Result<[u8; 32]> {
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

enum Build {
    Exact {
        len: u64,
        digest: [u8; 32],
    },
    #[cfg(debug_assertions)]
    Watcher(development::Session),
}

impl Build {
    fn current() -> Result<Self> {
        Self::from_service(image(unsafe { GetCurrentProcess() })?)
    }

    fn from_service(file: File) -> Result<Self> {
        // The installed image is the trust anchor. Never take a key from
        // the connecting client, its environment or the working directory.
        #[cfg(debug_assertions)]
        let file = {
            let mut file = file;
            if let Some(session) = development::Session::installed(&mut file)? {
                return Ok(Self::Watcher(session));
            }
            file
        };
        Ok(Self::Exact {
            len: file.metadata().map_err(io)?.len(),
            digest: digest(file)?,
        })
    }

    fn matches(&self, process: HANDLE) -> Result<bool> {
        self.matches_file(image(process)?)
    }

    fn matches_file(&self, file: File) -> Result<bool> {
        match self {
            Self::Exact {
                len,
                digest: expected,
            } => Ok(file.metadata().map_err(io)?.len() == *len && digest(file)? == *expected),
            #[cfg(debug_assertions)]
            Self::Watcher(session) => session.matches(file),
        }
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
        match &mut build {
            Build::Exact { digest, .. } => digest[31] ^= 1,
            #[cfg(debug_assertions)]
            Build::Watcher(_) => panic!("unexpected signature on the test binary"),
        }
        assert!(!build.matches(process).unwrap());
    }

    #[test]
    fn signed_rebuilds_are_accepted_only_by_their_own_development_service() {
        use std::fs;
        // Public vectors produced by scripts/lib/dev-signing.mjs. The last
        // two have the same body and different watcher keys.
        fn signed(body: &[u8], point_and_signature: &str) -> Vec<u8> {
            let mut bytes = [body, b"Argus.Dev.IPC.v1"].concat();
            let (pairs, rest) = point_and_signature.as_bytes().as_chunks::<2>();
            assert!(rest.is_empty() && pairs.len() == 128);
            bytes.extend(
                pairs.iter().map(|pair| {
                    u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()
                }),
            );
            bytes
        }
        let first = signed(
            b"first debug build",
            concat!(
                "535c0225cc7a7e9bc60a2844f6d81419a9165caa5780f87acb06c4ec51ffbb8c",
                "f2184b63210432b417e234730a929036be66cafa943ba474861b9d34fd661ec5",
                "e5d52041b7e74c45d9c568f9ab33fa7e677f90a5552602444633d695265e24ba",
                "463f0b103eb1589b4d8863bb3cf3386c20edfbf73810cd8330cb902a5d1a29ca",
            ),
        );
        let second = signed(
            b"recompiled debug build",
            concat!(
                "535c0225cc7a7e9bc60a2844f6d81419a9165caa5780f87acb06c4ec51ffbb8c",
                "f2184b63210432b417e234730a929036be66cafa943ba474861b9d34fd661ec5",
                "27a60238894896e449938ddc018f39eb7636b082398b591689983829beb4adaa",
                "c2bfb887712b6ca572685121e7d4314f8389ced954fe0c774d732cade2e431aa",
            ),
        );
        let other = signed(
            b"recompiled debug build",
            concat!(
                "0b6fdc41bd301fb9e9b67d0b4caa2679e479a77b9cd5bd367e9cf9093e426387",
                "30d9001c6495c05bb26a45ccd7a7a4e7f49187afed351c546fba98bd3bdd1c61",
                "15feaa3a0debab46d4d523cd99a809ceb70dee2743203d2f07c75e1a168ea277",
                "77682d08290ccc4c088d137651673d2558bc950f4938fbc5e4f9f4cda38dfac6",
            ),
        );
        let folder =
            std::env::temp_dir().join(format!("argus-session-{}", crate::taskmgr::id().unwrap()));
        fs::create_dir(&folder).unwrap();
        let path = folder.join("fixture.bin");
        let file = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            File::open(&path).unwrap()
        };
        let service = Build::from_service(file(&first)).unwrap();
        assert!(service.matches_file(file(&first)).unwrap());
        assert_eq!(
            service.matches_file(file(&second)).unwrap(),
            cfg!(debug_assertions)
        );
        assert!(!service.matches_file(file(&other)).unwrap());
        assert!(
            !service
                .matches_file(file(b"recompiled debug build"))
                .unwrap()
        );
        assert!(
            !service
                .matches_file(file(&second[..second.len() - 1]))
                .unwrap()
        );
        for index in [0, second.len() - 144, second.len() - 128, second.len() - 1] {
            let mut changed = second.clone();
            changed[index] ^= 1;
            assert!(!service.matches_file(file(&changed)).unwrap());
        }
        let exact = Build::from_service(file(b"unsigned")).unwrap();
        assert!(!exact.matches_file(file(&second)).unwrap());
        assert!(exact.matches_file(file(b"unsigned")).unwrap());
        #[cfg(debug_assertions)]
        {
            let mut broken = first.clone();
            broken[0] ^= 1;
            assert!(Build::from_service(file(&broken)).is_err());
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(folder).unwrap();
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
