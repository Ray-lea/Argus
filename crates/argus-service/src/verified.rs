//! Caches the verified privileged-service process identity and its
//! `PROCESS_SYNCHRONIZE` handle so periodic pollers avoid repeating SCM,
//! binary, and ownership checks or reopening the process handle every cycle.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

use crate::protocol::{Operation, Reply, RpcOperation};
use crate::util::{Handle, Result, win};

const TTL: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(crate) struct PinnedService {
    pub pid: u32,
    pub process: Arc<Handle>,
    verified_at: Instant,
}

impl PinnedService {
    fn is_alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_TIMEOUT }
    }
}

pub(crate) struct VerifiedService {
    cached: Mutex<Option<PinnedService>>,
    ttl: Duration,
    resolve_pid: fn() -> Result<Option<u32>>,
}

impl VerifiedService {
    const fn new(ttl: Duration, resolve_pid: fn() -> Result<Option<u32>>) -> Self {
        Self {
            cached: Mutex::new(None),
            ttl,
            resolve_pid,
        }
    }

    pub(crate) fn global() -> &'static Self {
        static GLOBAL: OnceLock<VerifiedService> = OnceLock::new();
        GLOBAL.get_or_init(|| Self::new(TTL, crate::install::running_pid))
    }

    pub(crate) fn invalidate(&self) {
        *self.cached.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub(crate) fn invalidate_pid(&self, pid: u32) {
        let mut guard = self.cached.lock().unwrap_or_else(|p| p.into_inner());
        if guard.as_ref().is_some_and(|entry| entry.pid == pid) {
            *guard = None;
        }
    }

    pub(crate) fn pinned(&self) -> Result<Option<(u32, Arc<Handle>)>> {
        {
            let mut guard = self.cached.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(entry) = guard.as_ref() {
                if entry.verified_at.elapsed() < self.ttl && entry.is_alive() {
                    return Ok(Some((entry.pid, entry.process.clone())));
                }
                *guard = None;
            }
        }
        let Some(pid) = (self.resolve_pid)()? else {
            return Ok(None);
        };
        let process = Arc::new(Handle(
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.map_err(win)?,
        ));
        let entry = PinnedService {
            pid,
            process: process.clone(),
            verified_at: Instant::now(),
        };
        *self.cached.lock().unwrap_or_else(|p| p.into_inner()) = Some(entry);
        Ok(Some((pid, process)))
    }

    pub(crate) fn request(
        &self,
        pipe_name: &str,
        operation: Operation,
        timeout: Duration,
    ) -> Result<Option<Reply>> {
        let Some((pid, process)) = self.pinned()? else {
            return Ok(None);
        };
        let result =
            crate::pipe::request_with_timeout_pinned(pipe_name, &process, pid, operation, timeout);
        if let Err(code) = result
            && should_invalidate(code)
        {
            self.invalidate_pid(pid);
        }
        result.map(Some)
    }

    pub(crate) fn call<O: RpcOperation>(
        &self,
        pipe_name: &str,
        operation: O,
        timeout: Duration,
    ) -> Result<Option<O::Output>> {
        let Some((pid, process)) = self.pinned()? else {
            return Ok(None);
        };
        let result = crate::pipe::call_pinned(pipe_name, &process, pid, operation, timeout);
        if let Err(code) = result
            && should_invalidate(code)
        {
            self.invalidate_pid(pid);
        }
        result.map(Some)
    }

    /// Calls `operation` and also returns the verified server PID used.
    pub(crate) fn call_with_pid<O: RpcOperation>(
        &self,
        pipe_name: &str,
        operation: O,
        timeout: Duration,
    ) -> Result<Option<(u32, O::Output)>> {
        let Some((pid, process)) = self.pinned()? else {
            return Ok(None);
        };
        let result = crate::pipe::call_pinned(pipe_name, &process, pid, operation, timeout);
        if let Err(code) = result
            && should_invalidate(code)
        {
            self.invalidate_pid(pid);
        }
        result.map(|out| Some((pid, out)))
    }
}

pub(crate) fn global() -> &'static VerifiedService {
    VerifiedService::global()
}

pub(crate) fn should_invalidate(code: u32) -> bool {
    matches!(code, 2 | 5 | 109 | 232 | 233)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    static RESOLVE_CALLS: AtomicUsize = AtomicUsize::new(0);
    static TARGET_PID: AtomicU32 = AtomicU32::new(0);

    fn mock_resolve() -> Result<Option<u32>> {
        RESOLVE_CALLS.fetch_add(1, Ordering::SeqCst);
        let pid = TARGET_PID.load(Ordering::SeqCst);
        Ok((pid != 0).then_some(pid))
    }

    #[test]
    fn fast_path_reuses_pinned_handle_and_invalidates_on_exit_and_explicit_clear() {
        let _guard = Mutex::new(());
        RESOLVE_CALLS.store(0, Ordering::SeqCst);
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let pid = child.id();
        TARGET_PID.store(pid, Ordering::SeqCst);

        let verified = VerifiedService::new(Duration::from_secs(5), mock_resolve);
        let (p1, h1) = verified.pinned().unwrap().unwrap();
        let (p2, h2) = verified.pinned().unwrap().unwrap();
        assert_eq!(p1, pid);
        assert_eq!(p2, pid);
        assert!(Arc::ptr_eq(&h1, &h2));
        assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 1);

        verified.invalidate();
        let (p3, _) = verified.pinned().unwrap().unwrap();
        assert_eq!(p3, pid);
        assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 2);

        let _ = child.kill();
        let _ = child.wait();
        // Keep TARGET_PID = 0 so re-resolve observes absence after exit.
        TARGET_PID.store(0, Ordering::SeqCst);
        assert!(verified.pinned().unwrap().is_none());
        assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn error_invalidation_covers_pipe_and_auth_failures_only() {
        for code in [2, 5, 109, 232, 233] {
            assert!(should_invalidate(code));
        }
        assert!(!should_invalidate(1460));
        assert!(!should_invalidate(crate::util::INCOMPATIBLE));
    }
}
