//! Logon sessions and the users signed in to them.
//!
//! The local session manager answers the enumeration for every session
//! without elevation, unlike the tokens of other users' processes. A process
//! belongs to the user of its session (`ProcessRow::session_id`); session 0
//! and sessions at the sign-in screen have no user and are not listed.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogonSession {
    pub id: u32,
    /// The account name of the signed-in user.
    pub user: Arc<str>,
    /// The account's domain; the computer's name for a local account.
    pub domain: Arc<str>,
    /// The session this process runs in.
    pub current: bool,
    /// Signed in with no display or remote client attached.
    pub disconnected: bool,
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::sync::mpsc::SyncSender;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use super::LogonSession;
    use crate::actions::ActionError;

    /// `WTS_SESSION_INFO_1W`.
    #[repr(C)]
    struct SessionInfo {
        exec_env_id: u32,
        state: i32,
        session_id: u32,
        session_name: *const u16,
        host_name: *const u16,
        user_name: *const u16,
        domain_name: *const u16,
        farm_name: *const u16,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<SessionInfo>() == 56);

    /// `WTSDisconnected` of `WTS_CONNECTSTATE_CLASS`.
    const STATE_DISCONNECTED: i32 = 4;
    /// `WTSTypeSessionInfoLevel1` of `WTS_TYPE_CLASS`.
    const TYPE_SESSION_INFO_LEVEL_1: u32 = 2;

    #[link(name = "wtsapi32")]
    unsafe extern "system" {
        fn WTSEnumerateSessionsExW(
            server: *mut c_void,
            level: *mut u32,
            filter: u32,
            sessions: *mut *mut SessionInfo,
            count: *mut u32,
        ) -> i32;
        fn WTSFreeMemoryExW(class: u32, memory: *mut c_void, count: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
    }

    /// # Safety
    /// `text` is null or points to a NUL-terminated UTF-16 string.
    unsafe fn wide(text: *const u16) -> String {
        if text.is_null() {
            return String::new();
        }
        let mut length = 0;
        while unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
    }

    /// The session this process runs in.
    pub(super) fn current_session() -> Option<u32> {
        let mut session = 0;
        (unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } != 0)
            .then_some(session)
    }

    /// The sessions a user is signed in to, in session order. The Win32 error
    /// code when the session manager does not answer: the previous list then
    /// stays in use.
    fn enumerate() -> Result<Vec<(u32, String, String, bool)>, u32> {
        let mut level = 1;
        let mut list = std::ptr::null_mut();
        let mut count = 0;
        // The current server is a null handle.
        if unsafe {
            WTSEnumerateSessionsExW(std::ptr::null_mut(), &mut level, 0, &mut list, &mut count)
        } == 0
        {
            return Err(unsafe { GetLastError() });
        }
        if list.is_null() {
            return Ok(Vec::new());
        }
        let mut sessions: Vec<_> = unsafe { std::slice::from_raw_parts(list, count as usize) }
            .iter()
            .filter_map(|session| {
                let user = unsafe { wide(session.user_name) };
                (!user.is_empty()).then(|| {
                    (
                        session.session_id,
                        user,
                        unsafe { wide(session.domain_name) },
                        session.state == STATE_DISCONNECTED,
                    )
                })
            })
            .collect();
        unsafe { WTSFreeMemoryExW(TYPE_SESSION_INFO_LEVEL_1, list.cast(), count) };
        sessions.sort_by_key(|session| session.0);
        Ok(sessions)
    }

    /// Replaces `sessions` with `found` unless they list the same sessions, so
    /// names stay shared and nothing is allocated while nobody signs in or out.
    fn update(sessions: &mut Vec<LogonSession>, found: Vec<(u32, String, String, bool)>) {
        let unchanged = found.len() == sessions.len()
            && found.iter().zip(sessions.iter()).all(|(new, old)| {
                new.0 == old.id
                    && *new.1 == *old.user
                    && *new.2 == *old.domain
                    && new.3 == old.disconnected
            });
        if !unchanged {
            let current = current_session();
            *sessions = found
                .into_iter()
                .map(|(id, user, domain, disconnected)| LogonSession {
                    id,
                    user: user.into(),
                    domain: domain.into(),
                    current: current == Some(id),
                    disconnected,
                })
                .collect();
        }
    }

    /// Users sign in and out rarely, and the session manager takes about 0.3 ms
    /// (at times a few) to answer a call made after a pause: every other sample
    /// at the default interval is often enough.
    const REFRESH: Duration = Duration::from_millis(1900);

    /// The signed-in sessions for sampling. The session manager's call has no
    /// timeout, so after the first list a reader thread makes it: sampling asks
    /// for a newer list once `REFRESH` has passed and takes the latest one
    /// without waiting. A session manager that stops answering leaves the last
    /// list in place instead of stalling every other reading.
    pub(crate) struct SessionTracker {
        latest: Arc<Mutex<Vec<LogonSession>>>,
        /// Wakes the reader; `None` when its thread could not start.
        ask: Option<SyncSender<()>>,
        asked: Instant,
    }

    impl SessionTracker {
        pub fn new() -> Self {
            // The first list is read here, so the first sample groups processes
            // by user right away.
            let mut first = Vec::new();
            if let Ok(found) = enumerate() {
                update(&mut first, found);
            }
            let latest = Arc::new(Mutex::new(first));
            let (ask, asks) = std::sync::mpsc::sync_channel::<()>(1);
            let shared = latest.clone();
            let ask = std::thread::Builder::new()
                .name("argus-sessions".into())
                // Ends once the tracker, and with it the sender, is gone.
                .spawn(move || {
                    for () in asks {
                        if let Ok(found) = enumerate() {
                            update(
                                &mut shared.lock().unwrap_or_else(PoisonError::into_inner),
                                found,
                            );
                        }
                    }
                })
                .ok()
                .map(|_| ask);
            Self {
                latest,
                ask,
                asked: Instant::now(),
            }
        }

        /// The latest signed-in sessions; asks the reader for a newer list once
        /// `REFRESH` has passed.
        pub fn sample(&mut self) -> Vec<LogonSession> {
            let now = Instant::now();
            if now.saturating_duration_since(self.asked) >= REFRESH
                && let Some(ask) = &self.ask
            {
                // Full while the reader still waits on the previous call: that
                // answer will do.
                let _ = ask.try_send(());
                self.asked = now;
            }
            self.latest
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    /// The signed-in sessions, read once (not part of sampling).
    pub fn list() -> Vec<LogonSession> {
        let mut sessions = Vec::new();
        if let Ok(found) = enumerate() {
            update(&mut sessions, found);
        }
        sessions
    }

    #[link(name = "wtsapi32")]
    unsafe extern "system" {
        fn WTSLogoffSession(server: *mut c_void, session: u32, wait: i32) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
    }

    /// `EWX_LOGOFF`.
    const EXIT_LOGOFF: u32 = 0;
    /// `SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED`.
    const REASON_PLANNED: u32 = 0x8000_0000;
    const ERROR_ACCESS_DENIED: u32 = 5;

    /// The sessions of `asked` that `user` of `domain` is still signed in to,
    /// the interface's own one last: signing out of it ends this process.
    /// Session numbers are reused, so one that another user has signed in to
    /// since the list was shown is left alone. Account names compare without case.
    pub(super) fn sessions_to_end(
        signed_in: &[(u32, String, String, bool)],
        own: Option<u32>,
        user: &str,
        domain: &str,
        asked: &[u32],
    ) -> Vec<u32> {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let mut found: Vec<u32> = signed_in
            .iter()
            .filter(|session| {
                asked.contains(&session.0) && same(&session.1, user) && same(&session.2, domain)
            })
            .map(|session| session.0)
            .collect();
        found.sort_by_key(|id| (Some(*id) == own, *id));
        found.dedup();
        found
    }

    /// Signs `user` of `domain` out of `sessions`, as Task Manager's "Sign off"
    /// does: programs there are closed, and unsaved work is lost. The own
    /// session ends the way the Start menu ends it, so that programs may still
    /// ask about unsaved work; another session needs administrator rights (or
    /// to be the same user's), and is reported as denied otherwise. `NotFound`
    /// when the user is in none of the sessions any more.
    pub fn sign_out(user: &str, domain: &str, sessions: &[u32]) -> Result<(), ActionError> {
        // Reported as the code alone, as the other failures here are: the
        // interface shows it inside its own translated message.
        let signed_in = enumerate().map_err(|code| ActionError::Os(format!("0x{code:08X}")))?;
        let own = current_session();
        let targets = sessions_to_end(&signed_in, own, user, domain, sessions);
        if targets.is_empty() {
            return Err(ActionError::NotFound);
        }
        for session in targets {
            let done = if Some(session) == own {
                unsafe { ExitWindowsEx(EXIT_LOGOFF, REASON_PLANNED) }
            } else {
                // Without waiting: the session ends in its own time.
                unsafe { WTSLogoffSession(std::ptr::null_mut(), session, 0) }
            };
            if done == 0 {
                let code = unsafe { GetLastError() };
                return Err(if code == ERROR_ACCESS_DENIED {
                    ActionError::AccessDenied
                } else {
                    ActionError::Os(format!("0x{code:08X}"))
                });
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use native::SessionTracker;
#[cfg(all(test, windows))]
use native::{current_session, sessions_to_end};
#[cfg(windows)]
pub use native::{list, sign_out};

#[cfg(all(test, windows))]
mod tests {
    use super::{SessionTracker, current_session, sessions_to_end};

    #[test]
    fn sign_out_keeps_to_the_sessions_the_user_still_has() {
        let signed_in = vec![
            (1, "Ada".to_owned(), "DESK".to_owned(), false),
            (2, "Grace".to_owned(), "DESK".to_owned(), true),
            (3, "ada".to_owned(), "desk".to_owned(), true),
            (4, "Ada".to_owned(), "CORP".to_owned(), false),
        ];
        // Both of the user's sessions, the own one last; the same name in
        // another domain is another user.
        assert_eq!(
            sessions_to_end(&signed_in, Some(1), "Ada", "DESK", &[1, 3, 4]),
            [3, 1]
        );
        assert_eq!(
            sessions_to_end(&signed_in, Some(2), "Ada", "DESK", &[1, 3]),
            [1, 3]
        );
        // A session another user has signed in to since is left alone, as
        // is one that was not asked for or no longer exists.
        assert_eq!(
            sessions_to_end(&signed_in, Some(1), "Ada", "DESK", &[2, 9]),
            [0u32; 0]
        );
        assert_eq!(
            sessions_to_end(&signed_in, Some(1), "Ada", "DESK", &[3]),
            [3]
        );
        assert_eq!(
            sessions_to_end(&signed_in, None, "Grace", "DESK", &[2, 2]),
            [2]
        );
    }

    #[test]
    fn the_own_session_is_listed_once_and_marked_current() {
        let mut tracker = SessionTracker::new();
        let sessions = tracker.sample();
        // A test run by a service account has no signed-in session of its own.
        let Some(own) = current_session().filter(|id| *id != 0) else {
            return;
        };
        let current: Vec<_> = sessions.iter().filter(|session| session.current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].id, own);
        assert!(!current[0].user.is_empty());
        assert!(sessions.windows(2).all(|pair| pair[0].id < pair[1].id));
        // An unchanged list shares its names with the previous sample.
        let again = tracker.sample();
        assert_eq!(again, sessions);
        assert!(std::sync::Arc::ptr_eq(&again[0].user, &sessions[0].user));
    }
}
