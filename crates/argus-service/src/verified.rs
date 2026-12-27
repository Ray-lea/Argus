//! Caches the verified privileged-service process identity and its
//! `PROCESS_SYNCHRONIZE` handle so periodic pollers avoid repeating SCM,
//! binary, and ownership checks or reopening the process handle every cycle.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

use crate::protocol::{Operation, Reply, RpcOperation};
use crate::util::{CLIENT_MISMATCH, Handle, INCOMPATIBLE, Result, win};

/// How long a verified service stays pinned before it is verified again.
pub(crate) const TTL: Duration = Duration::from_secs(5);

fn alive(process: &Handle) -> bool {
    unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT }
}

#[derive(Clone)]
pub(crate) struct PinnedService {
    pub pid: u32,
    pub process: Arc<Handle>,
    verified_at: Instant,
}

impl PinnedService {
    fn is_alive(&self) -> bool {
        alive(&self.process)
    }
}

pub(crate) struct VerifiedService {
    cached: Mutex<Option<PinnedService>>,
    /// The service process that refused a request before dispatch, and why.
    /// It is sent nothing but Ping from then on. The handle keeps the refusal
    /// from passing to another process that reuses the PID.
    refused: Mutex<Option<(u32, Arc<Handle>, u32)>>,
    ttl: Duration,
    resolve_pid: fn() -> Result<Option<u32>>,
}

impl VerifiedService {
    /// A cache that finds the running service with `resolve_pid`: the caller
    /// gives the check that tells whose service it is.
    pub(crate) const fn new(ttl: Duration, resolve_pid: fn() -> Result<Option<u32>>) -> Self {
        Self {
            cached: Mutex::new(None),
            refused: Mutex::new(None),
            ttl,
            resolve_pid,
        }
    }

    /// Forgets the pinned process and whether it refused a request: after an
    /// install or an update another build serves.
    pub(crate) fn invalidate(&self) {
        *self.cached.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.refused.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Whether the running service rejected the protocol or client image.
    pub(crate) fn outdated(&self, pid: u32) -> bool {
        self.refusal(pid).is_some()
    }

    fn refusal(&self, pid: u32) -> Option<u32> {
        let guard = self.refused.lock().unwrap_or_else(|p| p.into_inner());
        guard
            .as_ref()
            .filter(|(known, process, _)| *known == pid && alive(process))
            .map(|(_, _, code)| *code)
    }

    pub(crate) fn mark_outdated(&self, pid: u32, process: &Arc<Handle>, code: u32) {
        *self.refused.lock().unwrap_or_else(|p| p.into_inner()) =
            Some((pid, process.clone(), code));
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

    /// Sends `operation` to the pinned service: its reply and its PID, or
    /// None without a service. After an explicit refusal before dispatch,
    /// only Ping still reaches that service process.
    fn exchange(
        &self,
        pipe_name: &str,
        operation: Operation,
        timeout: Duration,
    ) -> Result<Option<(u32, Reply)>> {
        let Some((pid, process)) = self.pinned()? else {
            return Ok(None);
        };
        let ping = matches!(operation, Operation::Ping);
        if !ping && let Some(code) = self.refusal(pid) {
            return Err(code);
        }
        let code = match crate::pipe::request_with_timeout_pinned(
            pipe_name, &process, pid, operation, timeout,
        ) {
            Ok(reply) => return Ok(Some((pid, reply))),
            Err(code) => code,
        };
        if matches!(code, INCOMPATIBLE | CLIENT_MISMATCH) {
            self.mark_outdated(pid, &process, code);
        } else if should_invalidate(code) {
            self.invalidate_pid(pid);
        }
        Err(code)
    }

    pub(crate) fn request(
        &self,
        pipe_name: &str,
        operation: Operation,
        timeout: Duration,
    ) -> Result<Option<Reply>> {
        Ok(self
            .exchange(pipe_name, operation, timeout)?
            .map(|(_, reply)| reply))
    }

    pub(crate) fn call<O: RpcOperation>(
        &self,
        pipe_name: &str,
        operation: O,
        timeout: Duration,
    ) -> Result<Option<O::Output>> {
        Ok(self
            .call_with_pid(pipe_name, operation, timeout)?
            .map(|(_, output)| output))
    }

    /// Calls `operation` and also returns the verified server PID used.
    pub(crate) fn call_with_pid<O: RpcOperation>(
        &self,
        pipe_name: &str,
        operation: O,
        timeout: Duration,
    ) -> Result<Option<(u32, O::Output)>> {
        let Some((pid, reply)) = self.exchange(pipe_name, operation.into_operation(), timeout)?
        else {
            return Ok(None);
        };
        Ok(Some((pid, O::parse_reply(reply)?)))
    }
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

    const READ_TIMEOUT: Duration = Duration::from_secs(2);
    static OLD_SERVICE_RESOLVES: AtomicUsize = AtomicUsize::new(0);
    static FAILED_READ_RESOLVES: AtomicUsize = AtomicUsize::new(0);

    // This process serves the test pipes, so it is the service to pin.
    fn resolve_for_old_service() -> Result<Option<u32>> {
        OLD_SERVICE_RESOLVES.fetch_add(1, Ordering::SeqCst);
        Ok(Some(std::process::id()))
    }

    fn resolve_for_failed_read() -> Result<Option<u32>> {
        FAILED_READ_RESOLVES.fetch_add(1, Ordering::SeqCst);
        Ok(Some(std::process::id()))
    }

    #[test]
    fn an_old_service_refuses_once_and_is_then_sent_nothing_but_ping() {
        use crate::protocol::{DiskSnapshotOp, NetworkSnapshotOp, PingOp};
        let verified = VerifiedService::new(Duration::from_secs(60), resolve_for_old_service);
        let service = std::process::id();
        let pipe = crate::pipe_server::tests::name();
        // Serves the refused read and the Ping at the end: a request sent in
        // between would find no listener.
        let server = crate::pipe_server::tests::idle_server(&pipe, crate::PROTOCOL - 1, 2);

        assert!(matches!(
            verified.call(&pipe, DiskSnapshotOp, READ_TIMEOUT),
            Err(INCOMPATIBLE)
        ));
        assert!(verified.outdated(service));
        assert!(matches!(
            verified.call(
                &pipe,
                crate::protocol::ProcessUsersOp(vec![(4, 0)]),
                READ_TIMEOUT
            ),
            Err(INCOMPATIBLE)
        ));
        for _ in 0..3 {
            assert!(matches!(
                verified.call(&pipe, NetworkSnapshotOp, READ_TIMEOUT),
                Err(INCOMPATIBLE)
            ));
            assert!(matches!(
                verified.call_with_pid(&pipe, DiskSnapshotOp, READ_TIMEOUT),
                Err(INCOMPATIBLE)
            ));
            let terminate = Operation::Terminate {
                pid: 5,
                create_time: argus_core::identity::ProcessBirthMs::from_raw(1),
            };
            assert!(matches!(
                verified.request(&pipe, terminate, READ_TIMEOUT),
                Err(INCOMPATIBLE)
            ));
        }
        // The service stays pinned: nothing verified it a second time.
        assert_eq!(OLD_SERVICE_RESOLVES.load(Ordering::SeqCst), 1);
        // Ping still reaches it, as the settings page reads its version.
        assert!(matches!(
            verified.call(&pipe, PingOp, READ_TIMEOUT),
            Err(INCOMPATIBLE)
        ));
        assert_eq!(server.join().unwrap(), ["DiskSnapshot", "Ping"]);

        // After an install or update the next read goes to the pipe again.
        verified.invalidate();
        assert!(!verified.outdated(service));
        assert!(matches!(
            verified.call(&pipe, NetworkSnapshotOp, READ_TIMEOUT),
            Err(code) if code != INCOMPATIBLE
        ));
        assert_eq!(OLD_SERVICE_RESOLVES.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn cached_image_refusal_keeps_its_reason_until_the_service_changes() {
        let verified =
            VerifiedService::new(Duration::from_secs(60), || Ok(Some(std::process::id())));
        let (pid, process) = verified.pinned().unwrap().unwrap();
        verified.mark_outdated(pid, &process, CLIENT_MISMATCH);
        assert!(matches!(
            verified.call(
                &crate::pipe_server::tests::name(),
                crate::protocol::DiskSnapshotOp,
                READ_TIMEOUT
            ),
            Err(CLIENT_MISMATCH)
        ));
        verified.invalidate();
        assert!(verified.refusal(pid).is_none());
    }

    #[test]
    fn a_current_service_that_drops_a_read_is_verified_again() {
        use crate::protocol::{DiskSnapshotOp, NetworkSnapshotOp};
        let verified = VerifiedService::new(Duration::from_secs(60), resolve_for_failed_read);
        let pipe = crate::pipe_server::tests::name();
        let server = crate::pipe_server::tests::idle_server(&pipe, crate::PROTOCOL, 2);

        assert!(matches!(
            verified.call(&pipe, NetworkSnapshotOp, READ_TIMEOUT),
            Err(109 | 232 | 233)
        ));
        assert!(!verified.outdated(std::process::id()));
        assert!(matches!(
            verified.call(&pipe, DiskSnapshotOp, READ_TIMEOUT),
            Err(109 | 232 | 233)
        ));
        // Each failed read unpins it, so the next one verifies it again.
        assert_eq!(server.join().unwrap(), ["NetworkSnapshot", "DiskSnapshot"]);
        assert_eq!(FAILED_READ_RESOLVES.load(Ordering::SeqCst), 2);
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
