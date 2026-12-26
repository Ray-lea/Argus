//! Ending one ordinary process of the user's that an AI client proposed and
//! the user accepted: which process may be ended at all, and the end itself.
//!
//! Stricter than `actions::terminate`, which the user's own choice in the
//! process list calls: Windows' own programs, elevated processes, Argus and
//! the client that asks are refused, and what cannot be read refuses too. It
//! acts with the calling process's rights alone. The privileged service has
//! no part in it, and nothing falls back to it.
//!
//! An `EndTarget` holds the process from the first check to the end: while
//! its handle is open Windows gives the PID to no other process, so what was
//! checked and confirmed is what ends.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::actions::ActionError;
use crate::identity::{BirthTime, ProcessBirthMs};
use crate::process::category::{Roots, classify};

#[cfg(windows)]
pub use native::{EndTarget, not_elevated, requester};

/// Why a process is not ended for an AI client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndDenied {
    /// It has ended already.
    Exited,
    /// It is not the process that was proposed: another start time or path.
    Changed,
    /// Its path, start time or token cannot be read.
    Unreadable,
    /// Ending it would stop Windows.
    Critical,
    CriticalityUnknown,
    Elevated,
    /// It belongs to another user or another session.
    OtherUser,
    /// Part of Windows: under its folder, or the desktop shell.
    WindowsProcess,
    Argus,
    /// The client that asks, a process that started it, or one it started.
    Client,
    /// The client that asks cannot be told, so neither can it be spared.
    ClientUnknown,
}

/// What came of an accepted end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndOutcome {
    Ended,
    /// Told to end, and still exiting.
    Ending,
    /// A check failed after the user accepted: nothing was ended.
    Denied(EndDenied),
    /// Windows refused: nothing was ended.
    Failed(ActionError),
}

/// The process a proposal names, as read from its own handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub birth: ProcessBirthMs,
    pub path: String,
}

/// What is never ended, whatever the user accepts.
#[derive(Debug, Clone)]
pub struct Spared {
    /// The Argus processes known by their IDs.
    pub argus: Vec<u32>,
    /// Whether a path is one of Argus's own programs.
    pub argus_image: fn(&str) -> bool,
    /// The desktop shell, wherever its program lies.
    pub shell: Option<u32>,
    pub client: Option<Requester>,
}

/// The client that started a bridge (`argus --mcp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    pub pid: u32,
    pub birth: ProcessBirthMs,
    /// The bridge, every process above it up to the desktop shell, and all
    /// that the client started.
    spared: HashSet<u32>,
}

/// What a process's handle tells. None is what could not be read.
#[derive(Debug, Clone)]
struct Facts {
    pid: u32,
    running: bool,
    birth: Option<ProcessBirthMs>,
    path: Option<String>,
    critical: Option<bool>,
    same_user: Option<bool>,
    same_session: Option<bool>,
    elevated: Option<bool>,
}

/// Whether the process may be ended; without `expected`, whether it may be
/// proposed. Everything unknown refuses.
fn judge(
    facts: &Facts,
    expected: Option<&Expected>,
    spared: &Spared,
    roots: &Roots,
) -> Result<Expected, EndDenied> {
    if facts.pid == 0 || facts.pid == 4 {
        return Err(EndDenied::WindowsProcess);
    }
    if !facts.running {
        return Err(EndDenied::Exited);
    }
    let birth = facts
        .birth
        .filter(|birth| matches!(birth.birth(), BirthTime::Verified(_)))
        .ok_or(EndDenied::Unreadable)?;
    let path = facts
        .path
        .as_deref()
        .filter(|path| !path.is_empty())
        .ok_or(EndDenied::Unreadable)?;
    if expected.is_some_and(|expected| expected.birth != birth || expected.path != path) {
        return Err(EndDenied::Changed);
    }
    if spared.argus.contains(&facts.pid) || (spared.argus_image)(path) {
        return Err(EndDenied::Argus);
    }
    let client = spared.client.as_ref().ok_or(EndDenied::ClientUnknown)?;
    if client.pid == facts.pid || client.spared.contains(&facts.pid) {
        return Err(EndDenied::Client);
    }
    if spared.shell == Some(facts.pid)
        || classify(path, roots).windows_core
        || roots.in_windows(path).ok_or(EndDenied::Unreadable)?
    {
        return Err(EndDenied::WindowsProcess);
    }
    if facts.critical.ok_or(EndDenied::CriticalityUnknown)? {
        return Err(EndDenied::Critical);
    }
    if !facts.same_user.ok_or(EndDenied::Unreadable)?
        || !facts.same_session.ok_or(EndDenied::Unreadable)?
    {
        return Err(EndDenied::OtherUser);
    }
    if facts.elevated.ok_or(EndDenied::Unreadable)? {
        return Err(EndDenied::Elevated);
    }
    Ok(Expected {
        birth,
        path: path.to_owned(),
    })
}

/// The client that started the bridge `bridge`, itself started at `born`,
/// from a list of (PID, parent, start). The walk goes up while the parent is
/// alive and no younger than its child, and stops below the desktop shell:
/// what the user started from there is not the client's.
///
/// The client is the first program that is none of the `launchers`, or the
/// topmost launcher right below the shell, as for a bridge started in a
/// console. None where no parent lives, or launchers alone do below one that
/// has exited: the client may have been that one.
///
/// A program may start the bridge from a helper of its own (an editor's
/// extension host): what is spared below the client begins at the topmost of
/// its parents in a row that run the same program.
///
/// `image` gives a program's path or, where that cannot be read, as of a
/// service's process, its bare file name; one of that name then counts as the
/// same program, so that more is spared rather than less. With neither for a
/// process that matters here, the client is not told.
fn requester_in(
    bridge: u32,
    born: ProcessBirthMs,
    shell: Option<u32>,
    lineage: &[(u32, u32, ProcessBirthMs)],
    image: &dyn Fn(u32) -> Option<String>,
    launchers: &[&str],
) -> Option<Requester> {
    let find = |pid: u32| lineage.iter().find(|entry| entry.0 == pid).copied();
    let name = |image: &str| image.rsplit('\\').next().unwrap_or_default().to_owned();
    let launcher = |image: &str| {
        let name = name(image);
        launchers.iter().any(|l| l.eq_ignore_ascii_case(&name))
    };
    let same = |a: &str, b: &str| {
        if a.contains('\\') && b.contains('\\') {
            a.eq_ignore_ascii_case(b)
        } else {
            name(a).eq_ignore_ascii_case(&name(b))
        }
    };
    let mut child = find(bridge).filter(|entry| entry.2 == born)?;
    let mut spared = HashSet::from([bridge]);
    // The client, and the topmost process of its program.
    let mut client = None;
    let mut top = None;
    let mut program: Option<String> = None;
    let mut settled = false;
    while let Some(parent) =
        find(child.1).filter(|parent| Some(parent.0) != shell && parent.2 <= child.2)
    {
        if !spared.insert(parent.0) {
            break;
        }
        if !settled {
            let image = image(parent.0)?;
            (client, top) = (Some(parent), Some(parent));
            settled = !launcher(&image);
            program = Some(image);
        } else if let Some(own) = &program {
            if same(&image(parent.0)?, own) {
                top = Some(parent);
            } else {
                program = None;
            }
        }
        child = parent;
    }
    if !settled && shell != Some(child.1) {
        return None;
    }
    let ((pid, _, birth), (first, _, started)) = client.zip(top)?;
    let mut open = vec![(first, started)];
    let mut seen = HashSet::from([first]);
    while let Some((parent, started)) = open.pop() {
        for &(pid, ppid, birth) in lineage {
            if ppid == parent && birth >= started && seen.insert(pid) {
                open.push((pid, birth));
            }
        }
    }
    spared.extend(seen);
    Some(Requester { pid, birth, spared })
}

#[cfg(windows)]
mod native {
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, IsProcessCritical, OpenProcess,
        OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
        WaitForSingleObject,
    };
    use windows::core::{BOOL, PWSTR};

    use super::{EndDenied, EndOutcome, Expected, Facts, Requester, Spared, judge, requester_in};
    use crate::actions::ActionError;
    use crate::identity::{NtBirthTicks, ProcessBirthMs};
    use crate::nt::with_system_processes;
    use crate::process::category::Roots;
    use crate::util::{OwnedHandle, filetime_ticks};

    /// How long an ended process may take to be gone before it is told as
    /// still ending.
    const EXIT_WAIT_MS: u32 = 2000;

    /// Whether this process is surely not elevated: a token that cannot be
    /// read counts as elevated.
    pub fn not_elevated() -> bool {
        crate::details::elevated(unsafe { GetCurrentProcess() }) == Some(false)
    }

    /// The client that started the bridge `bridge`, itself started at
    /// `born` (`requester_in`), as the processes stand now.
    pub fn requester(
        bridge: u32,
        born: ProcessBirthMs,
        shell: Option<u32>,
        launchers: &[&str],
    ) -> Option<Requester> {
        let (lineage, names): (Vec<_>, Vec<_>) = with_system_processes(|iter| {
            iter.map(|e| {
                (
                    (
                        e.info.unique_process_id.0 as usize as u32,
                        e.info.inherited_from_unique_process_id.0 as usize as u32,
                        NtBirthTicks(e.info.create_time).to_birth_ms(),
                    ),
                    unsafe { e.info.image_name.to_string_lossy() },
                )
            })
            .filter(|((pid, ..), _)| *pid != 0)
            .unzip()
        })
        .ok()?;
        let image = |pid| {
            let at = lineage.iter().position(|entry| entry.0 == pid)?;
            EndTarget::open(pid, false)
                .ok()
                .filter(|process| process.birth() == Some(lineage[at].2))
                .and_then(|process| process.path())
                .or_else(|| Some(names[at].clone()).filter(|name| !name.is_empty()))
        };
        requester_in(bridge, born, shell, &lineage, &image, launchers)
    }

    /// One process, held from the first check to its end.
    pub struct EndTarget {
        handle: OwnedHandle,
        pid: u32,
    }

    impl EndTarget {
        /// Opens the process, with the right to end it where `to_end`.
        pub fn open(pid: u32, to_end: bool) -> Result<Self, ActionError> {
            let mut access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            if to_end {
                access |= PROCESS_TERMINATE;
            }
            let handle = OwnedHandle(unsafe { OpenProcess(access, false, pid) }?);
            Ok(Self { handle, pid })
        }

        /// Whether it may be ended, being the `expected` process where that
        /// is known; what it is.
        pub fn check(
            &self,
            expected: Option<&Expected>,
            spared: &Spared,
        ) -> Result<Expected, EndDenied> {
            judge(&self.facts(), expected, spared, Roots::current())
        }

        /// Checks all of it again, then ends it; never from an elevated
        /// process.
        pub fn end(self, expected: &Expected, spared: &Spared) -> EndOutcome {
            if !not_elevated() {
                return EndOutcome::Denied(EndDenied::Elevated);
            }
            self.end_if(|facts| judge(facts, Some(expected), spared, Roots::current()).map(drop))
        }

        pub(super) fn end_if(
            self,
            allowed: impl FnOnce(&Facts) -> Result<(), EndDenied>,
        ) -> EndOutcome {
            if let Err(denied) = allowed(&self.facts()) {
                return EndOutcome::Denied(denied);
            }
            if let Err(error) = unsafe { TerminateProcess(self.handle.0, 1) } {
                return EndOutcome::Failed(error.into());
            }
            if unsafe { WaitForSingleObject(self.handle.0, EXIT_WAIT_MS) } == WAIT_OBJECT_0 {
                EndOutcome::Ended
            } else {
                EndOutcome::Ending
            }
        }

        fn facts(&self) -> Facts {
            let process = self.handle.0;
            let mut critical = BOOL::default();
            Facts {
                pid: self.pid,
                running: unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT,
                birth: self.birth(),
                path: self.path(),
                critical: unsafe { IsProcessCritical(process, &mut critical) }
                    .is_ok()
                    .then(|| critical.as_bool()),
                same_user: same_user(process),
                same_session: session(self.pid)
                    .zip(session(unsafe { GetCurrentProcessId() }))
                    .map(|(its, own)| its == own),
                elevated: crate::details::elevated(process),
            }
        }

        pub fn birth(&self) -> Option<ProcessBirthMs> {
            let (mut created, mut exited, mut kernel, mut user) = Default::default();
            unsafe {
                GetProcessTimes(
                    self.handle.0,
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            }
            .ok()?;
            Some(NtBirthTicks(filetime_ticks(created)).to_birth_ms())
        }

        /// The path of its program, as Windows spells it.
        pub fn path(&self) -> Option<String> {
            let mut buffer = vec![0u16; 32 * 1024];
            let mut length = buffer.len() as u32;
            unsafe {
                QueryFullProcessImageNameW(
                    self.handle.0,
                    PROCESS_NAME_WIN32,
                    PWSTR(buffer.as_mut_ptr()),
                    &mut length,
                )
            }
            .ok()?;
            String::from_utf16(buffer.get(..length as usize)?).ok()
        }
    }

    fn session(pid: u32) -> Option<u32> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
        }
        let mut session = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut session) } != 0).then_some(session)
    }

    /// The `TOKEN_USER` of a process, aligned for it.
    fn user(process: HANDLE) -> Option<Vec<u64>> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
        let token = OwnedHandle(token);
        let mut length = 0u32;
        let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut length) };
        if (length as usize) < size_of::<TOKEN_USER>() {
            return None;
        }
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                length,
                &mut length,
            )
        }
        .ok()?;
        Some(buffer)
    }

    fn same_user(process: HANDLE) -> Option<bool> {
        let its = user(process)?;
        let own = user(unsafe { GetCurrentProcess() })?;
        // Each buffer holds a TOKEN_USER, and the SID it points to after it.
        let sid = |buffer: &[u64]| unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        Some(unsafe { EqualSid(sid(&its), sid(&own)) }.is_ok())
    }

    #[cfg(test)]
    mod tests {
        use super::{EndTarget, not_elevated, requester};
        use crate::ending::{EndDenied, EndOutcome, Expected, Spared, judge};
        use crate::identity::ProcessBirthMs;
        use crate::process::category::Roots;
        use std::process::{Child, Command, Stdio};
        use std::time::Duration;

        const SLEEPER: &str = "ARGUS_ENDING_TEST_SLEEPER";

        /// The child process the tests end: this test program, waiting.
        #[test]
        fn sleeper() {
            if std::env::var_os(SLEEPER).is_some() {
                std::thread::sleep(Duration::from_secs(60));
            }
        }

        struct Sleeper(Child);

        impl Drop for Sleeper {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        fn sleep() -> Sleeper {
            Sleeper(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "ending::native::tests::sleeper"])
                    .env(SLEEPER, "1")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap(),
            )
        }

        /// A client that is none of the processes here.
        fn spared() -> Spared {
            Spared {
                argus: vec![std::process::id()],
                argus_image: |_| false,
                shell: None,
                client: Some(crate::ending::Requester {
                    pid: 0,
                    birth: ProcessBirthMs(1),
                    spared: Default::default(),
                }),
            }
        }

        fn seen(target: &EndTarget) -> Expected {
            Expected {
                birth: target.birth().unwrap(),
                path: target.path().unwrap(),
            }
        }

        /// Ends `target` by the real rules but one: a test run elevated, as
        /// on the build machines, has elevated children.
        fn end(target: EndTarget, expected: &Expected) -> EndOutcome {
            target.end_if(|facts| {
                let mut facts = facts.clone();
                facts.elevated = facts.elevated.map(|_| false);
                judge(&facts, Some(expected), &spared(), Roots::current()).map(drop)
            })
        }

        #[test]
        fn a_process_of_the_user_s_is_ended_once() {
            let mut child = sleep();
            let target = EndTarget::open(child.0.id(), true).unwrap();
            let again = EndTarget::open(child.0.id(), true).unwrap();
            let expected = seen(&target);
            assert_eq!(end(target, &expected), EndOutcome::Ended);
            assert_eq!(child.0.wait().unwrap().code(), Some(1));
            // Held through another handle, it is still that process.
            assert_eq!(end(again, &expected), EndOutcome::Denied(EndDenied::Exited));
        }

        /// By all of the real rules: a child has this process's rights.
        #[test]
        fn an_elevated_process_is_neither_proposed_nor_ended() {
            let mut child = sleep();
            let target = EndTarget::open(child.0.id(), true).unwrap();
            let expected = seen(&target);
            let checked = target.check(None, &spared());
            let outcome = target.end(&expected, &spared());
            if not_elevated() {
                assert_eq!(checked, Ok(expected));
                assert_eq!(outcome, EndOutcome::Ended);
            } else {
                assert_eq!(checked, Err(EndDenied::Elevated));
                assert_eq!(outcome, EndOutcome::Denied(EndDenied::Elevated));
                assert!(child.0.try_wait().unwrap().is_none());
            }
        }

        #[test]
        fn another_start_time_or_path_ends_nothing() {
            let mut child = sleep();
            let expected = seen(&EndTarget::open(child.0.id(), true).unwrap());
            for wrong in [
                Expected {
                    birth: ProcessBirthMs(expected.birth.0 + 1),
                    ..expected.clone()
                },
                Expected {
                    path: r"C:\Contoso\other.exe".into(),
                    ..expected.clone()
                },
            ] {
                let target = EndTarget::open(child.0.id(), true).unwrap();
                assert_eq!(end(target, &wrong), EndOutcome::Denied(EndDenied::Changed));
            }
            assert!(child.0.try_wait().unwrap().is_none());
        }

        #[test]
        fn windows_own_programs_and_this_process_are_refused() {
            let own = EndTarget::open(std::process::id(), false).unwrap();
            assert_eq!(own.check(None, &spared()), Err(EndDenied::Argus));
            // Waits for its input, which stays open.
            let mut shell = Sleeper(
                Command::new("cmd.exe")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            let target = EndTarget::open(shell.0.id(), true).unwrap();
            let expected = seen(&target);
            assert_eq!(
                end(target, &expected),
                EndOutcome::Denied(EndDenied::WindowsProcess)
            );
            assert!(shell.0.try_wait().unwrap().is_none());
        }

        #[test]
        fn a_child_s_client_is_this_process() {
            let child = sleep();
            let born = EndTarget::open(child.0.id(), false)
                .unwrap()
                .birth()
                .unwrap();
            let client = requester(child.0.id(), born, None, &[]).unwrap();
            assert_eq!(client.pid, std::process::id());
            // Another process of that PID is not the bridge.
            assert_eq!(
                requester(child.0.id(), ProcessBirthMs(born.0 + 1), None, &[]),
                None
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EndDenied, Expected, Facts, Requester, Spared, judge, requester_in};
    use crate::identity::ProcessBirthMs;
    use crate::process::category::Roots;

    const PATH: &str = r"D:\Contoso\app.exe";

    fn facts() -> Facts {
        Facts {
            pid: 100,
            running: true,
            birth: Some(ProcessBirthMs(5)),
            path: Some(PATH.into()),
            critical: Some(false),
            same_user: Some(true),
            same_session: Some(true),
            elevated: Some(false),
        }
    }

    fn spared() -> Spared {
        Spared {
            argus: vec![50],
            argus_image: |path| path.ends_with(r"\argus.exe"),
            shell: Some(60),
            client: Some(Requester {
                pid: 70,
                birth: ProcessBirthMs(1),
                spared: [71, 72].into(),
            }),
        }
    }

    fn roots() -> Roots {
        Roots::new(r"C:\Windows", r"C:\Program Files")
    }

    fn told(edit: impl FnOnce(&mut Facts)) -> Result<Expected, EndDenied> {
        let mut facts = facts();
        edit(&mut facts);
        judge(&facts, None, &spared(), &roots())
    }

    #[test]
    fn an_ordinary_process_is_told_as_it_is() {
        let expected = told(|_| ()).unwrap();
        assert_eq!(expected.birth, ProcessBirthMs(5));
        assert_eq!(expected.path, PATH);
        assert!(judge(&facts(), Some(&expected), &spared(), &roots()).is_ok());
    }

    #[test]
    fn each_protected_process_is_refused_for_its_own_reason() {
        type Edit = fn(&mut Facts);
        let cases: [(Edit, EndDenied); 16] = [
            (|f| f.pid = 0, EndDenied::WindowsProcess),
            (|f| f.pid = 4, EndDenied::WindowsProcess),
            (|f| f.running = false, EndDenied::Exited),
            (|f| f.pid = 50, EndDenied::Argus),
            (
                |f| f.path = Some(r"E:\Portable\argus.exe".into()),
                EndDenied::Argus,
            ),
            (|f| f.pid = 60, EndDenied::WindowsProcess),
            (|f| f.pid = 70, EndDenied::Client),
            (|f| f.pid = 72, EndDenied::Client),
            (
                |f| f.path = Some(r"C:\Windows\explorer.exe".into()),
                EndDenied::WindowsProcess,
            ),
            // On no list, but Windows' own.
            (
                |f| f.path = Some(r"c:/WINDOWS/SystemApps/Shell/Host.exe".into()),
                EndDenied::WindowsProcess,
            ),
            (
                |f| f.path = Some(r"\\?\C:\Windows\System32\cmd.exe".into()),
                EndDenied::WindowsProcess,
            ),
            (
                |f| f.path = Some(r"C:\Program Files\Windows Defender\MsMpEng.exe".into()),
                EndDenied::WindowsProcess,
            ),
            (|f| f.critical = Some(true), EndDenied::Critical),
            (|f| f.same_user = Some(false), EndDenied::OtherUser),
            (|f| f.same_session = Some(false), EndDenied::OtherUser),
            (|f| f.elevated = Some(true), EndDenied::Elevated),
        ];
        for (index, (edit, denied)) in cases.into_iter().enumerate() {
            assert_eq!(told(edit), Err(denied), "case {index}");
        }
        // A folder that only begins alike is not Windows'.
        assert!(told(|f| f.path = Some(r"C:\Windows.old\app.exe".into())).is_ok());
    }

    #[test]
    fn what_cannot_be_read_refuses() {
        for edit in [
            (|f| f.birth = None) as fn(&mut Facts),
            |f| f.birth = Some(ProcessBirthMs::PENDING),
            |f| f.birth = Some(ProcessBirthMs::KERNEL_BOOT),
            |f| f.path = None,
            |f| f.path = Some(String::new()),
            |f| f.same_user = None,
            |f| f.same_session = None,
            |f| f.elevated = None,
        ] {
            assert_eq!(told(edit), Err(EndDenied::Unreadable));
        }
        assert_eq!(
            told(|f| f.critical = None),
            Err(EndDenied::CriticalityUnknown)
        );
        let unknown = Spared {
            client: None,
            ..spared()
        };
        assert_eq!(
            judge(&facts(), None, &unknown, &roots()),
            Err(EndDenied::ClientUnknown)
        );
        assert_eq!(
            judge(&facts(), None, &spared(), &Roots::new("", "")),
            Err(EndDenied::Unreadable)
        );
    }

    #[test]
    fn another_process_than_the_one_proposed_is_refused() {
        for expected in [
            Expected {
                birth: ProcessBirthMs(6),
                path: PATH.into(),
            },
            Expected {
                birth: ProcessBirthMs(5),
                path: r"D:\Contoso\other.exe".into(),
            },
        ] {
            assert_eq!(
                judge(&facts(), Some(&expected), &spared(), &roots()),
                Err(EndDenied::Changed)
            );
        }
    }

    /// Entries of (PID, parent), each started at its PID.
    fn lineage(entries: &[(u32, u32)]) -> Vec<(u32, u32, ProcessBirthMs)> {
        entries
            .iter()
            .map(|&(pid, ppid)| (pid, ppid, ProcessBirthMs(i64::from(pid))))
            .collect()
    }

    /// The client of `bridge` below the shell (10), and what is spared.
    /// `images` names the programs of some processes, after a `?` those whose
    /// path cannot be read; the others run each their own.
    fn client(
        entries: &[(u32, u32)],
        bridge: u32,
        images: &[(u32, &str)],
    ) -> Option<(u32, Vec<u32>)> {
        let image = |pid: u32| {
            Some(match images.iter().find(|named| named.0 == pid) {
                Some((_, name)) => match name.strip_prefix('?') {
                    Some(name) => name.to_owned(),
                    None => format!(r"D:\Contoso\{name}"),
                },
                None => format!(r"D:\Contoso\{pid}.exe"),
            })
        };
        requester_in(
            bridge,
            ProcessBirthMs(i64::from(bridge)),
            Some(10),
            &lineage(entries),
            &image,
            LAUNCHERS,
        )
        .map(|client| {
            let mut spared: Vec<u32> = client.spared.into_iter().collect();
            spared.sort_unstable();
            (client.pid, spared)
        })
    }

    const LAUNCHERS: &[&str] = &["cmd.exe", "pwsh.exe"];

    #[test]
    fn the_client_is_spared_with_what_it_started_and_what_started_it() {
        // The shell (10) runs a terminal (20), a console (21) in it, the
        // client (30) in that with a helper (31) and a launcher (32) for the
        // bridge (33). Another program (40) of the user's beside them and
        // another tab (41) of the terminal stay ordinary.
        let entries = [
            (10, 9),
            (20, 10),
            (21, 20),
            (30, 21),
            (31, 30),
            (32, 30),
            (33, 32),
            (40, 10),
            (41, 20),
        ];
        assert_eq!(
            client(&entries, 33, &[(21, "pwsh.exe"), (32, "cmd.exe")]),
            Some((30, vec![20, 21, 30, 31, 32, 33]))
        );
    }

    #[test]
    fn a_client_s_helper_that_starts_the_bridge_spares_the_whole_client() {
        // An editor (20) with its window (22) and GPU (23) processes starts
        // the bridge (33) from its extension host (21), a helper's helper
        // (24) between them. A program (40) the user started stays ordinary.
        let entries = [
            (10, 9),
            (20, 10),
            (22, 20),
            (23, 20),
            (24, 20),
            (25, 24),
            (33, 25),
            (40, 10),
        ];
        let editor = [
            (20, "Editor.exe"),
            (22, "Editor.exe"),
            (24, "editor.exe"),
            (25, "Editor.exe"),
        ];
        assert_eq!(
            client(&entries, 33, &editor),
            Some((25, vec![20, 22, 23, 24, 25, 33]))
        );
        // The same program further up, with another between them, is not the
        // client: a client (25) started from the editor's own terminal.
        let terminal = [(20, "Editor.exe"), (24, "pwsh.exe"), (25, "Editor.exe")];
        assert_eq!(
            client(&entries, 33, &terminal),
            Some((25, vec![20, 24, 25, 33]))
        );
    }

    #[test]
    fn an_unreadable_path_never_spares_less() {
        // The editor above again, its main process unreadable but for its
        // name: its window (22) is spared all the same.
        let entries = [(10, 9), (20, 10), (22, 20), (25, 20), (33, 25)];
        assert_eq!(
            client(&entries, 33, &[(20, "?editor.exe"), (25, "Editor.exe")]),
            Some((25, vec![20, 22, 25, 33]))
        );
        assert_eq!(
            client(&entries, 33, &[(20, "Editor.exe"), (25, "?Editor.exe")]),
            Some((25, vec![20, 22, 25, 33]))
        );
        // A service (20) that started the client, as Windows starts packaged
        // apps: another name is another program, and its others are not the
        // client's.
        assert_eq!(
            client(&entries, 33, &[(20, "?svchost.exe"), (25, "Editor.exe")]),
            Some((25, vec![20, 25, 33]))
        );
        // Not even a name, of the client or of what may be its program.
        for unknown in [20, 25] {
            let image = |pid: u32| (pid != unknown).then(|| r"D:\Contoso\Editor.exe".to_owned());
            assert_eq!(
                requester_in(
                    33,
                    ProcessBirthMs(33),
                    Some(10),
                    &lineage(&entries),
                    &image,
                    LAUNCHERS
                ),
                None
            );
        }
    }

    #[test]
    fn a_bridge_started_in_a_console_has_the_console_for_its_client() {
        // Below the shell there are launchers alone: the topmost, not the
        // shell, whose other children (40) stay ordinary.
        let entries = [(10, 9), (20, 10), (21, 20), (33, 21), (40, 10)];
        let consoles = [(20, "cmd.exe"), (21, "pwsh.exe")];
        assert_eq!(
            client(&entries, 33, &consoles),
            Some((20, vec![20, 21, 33]))
        );
        // One whose own parent has exited may have been started by a client.
        assert_eq!(client(&entries[2..4], 33, &consoles), None);
    }

    #[test]
    fn a_client_is_told_only_from_a_living_parent() {
        // The client's own parent (25) is gone: the walk ends there.
        assert_eq!(
            client(&[(30, 25), (33, 30)], 33, &[]),
            Some((30, vec![30, 33]))
        );
        // The bridge's is gone, a later process took its PID, or it is the
        // shell itself.
        assert_eq!(client(&[(33, 30)], 33, &[]), None);
        assert_eq!(client(&[(33, 35), (35, 10)], 33, &[]), None);
        assert_eq!(client(&[(10, 9), (33, 10)], 33, &[]), None);
        // The bridge is not listed, or its PID is another process's by now.
        assert_eq!(client(&[(30, 10)], 33, &[]), None);
        assert_eq!(
            requester_in(
                33,
                ProcessBirthMs(1),
                None,
                &lineage(&[(30, 10), (33, 30)]),
                &|_| None,
                LAUNCHERS,
            ),
            None
        );
        // Parents in a circle end the walk.
        let circle = [(30, 33, ProcessBirthMs(5)), (33, 30, ProcessBirthMs(5))];
        let image = |pid: u32| Some(format!(r"D:\Contoso\{pid}.exe"));
        assert_eq!(
            requester_in(33, ProcessBirthMs(5), None, &circle, &image, LAUNCHERS).map(|c| c.pid),
            Some(30)
        );
    }
}
