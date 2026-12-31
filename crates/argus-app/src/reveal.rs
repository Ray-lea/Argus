//! "Open file location": shows a file selected in its folder, in the program
//! that opens folders for this account.
//!
//! Running `explorer.exe /select,` always opens File Explorer, and a
//! replacement such as Directory Opus never sees a process start. The shell's
//! `SHOpenFolderAndSelectItems` opens the folder with the default verb of the
//! `Directory` class, then `Folder`, as a double-click on a folder does, and a
//! replacement that registers its windows with the shell gets the file
//! selected too. While File Explorer opens folders, `explorer /select` stays.
//!
//! The shell call runs in a helper process (`--argus-reveal`):
//! - With a replacement that registers no window with the shell, it can wait
//!   about 20 s and then return `E_ABORT`. Selection is then unconfirmed,
//!   even if a folder window opened.
//! - From an elevated process it starts the replacement elevated, so an
//!   elevated Argus starts the helper with standard rights.
//! - A registered program that no longer exists makes it show a message box
//!   and wait on it. Such a handler is found beforehand, and File Explorer
//!   opens instead; the helper ends itself after `HELPER_LIMIT` regardless.

#[cfg(any(windows, test))]
use std::ffi::OsString;

/// `argus.exe --argus-reveal <path as hex UTF-8>`. Hex keeps the path clear
/// of the quoting and environment expansion of `tasks::launch`: a file name
/// may contain `%`.
#[cfg(any(windows, test))]
const HELPER_ARG: &str = "--argus-reveal";

/// The delegate of File Explorer's own `open` verb on `Folder`.
#[cfg(any(windows, test))]
const EXPLORER_DELEGATE: &str = "{11dbb47c-a525-400b-9e80-a54615a090c0}";

/// `HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION)`: the class leaves the default
/// verb to the next class (`Directory` on a fresh install).
#[cfg(any(windows, test))]
const NO_ASSOCIATION: u32 = 0x8007_0483;

/// Which program opens folders.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handler {
    Explorer,
    /// Another file manager.
    Replaced,
    /// Nothing usable is registered (lookup code): File Explorer stands in.
    Unusable(u32),
}

/// What the association lookup found for the default verb of one class.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lookup {
    /// The program the verb runs, or the lookup's error code.
    program: Result<String, u32>,
    /// The COM object the verb runs instead of its command, if any.
    delegate: Option<String>,
}

/// The handler of the first class that names one. A delegate takes
/// precedence over the command, as it does when the shell runs the verb.
#[cfg(any(windows, test))]
fn classify(lookups: impl IntoIterator<Item = Lookup>, explorer: &str) -> Handler {
    for lookup in lookups {
        if let Some(delegate) = lookup.delegate {
            return if delegate.eq_ignore_ascii_case(EXPLORER_DELEGATE) {
                Handler::Explorer
            } else {
                Handler::Replaced
            };
        }
        return match lookup.program {
            Ok(program) if is_explorer(&program, explorer) => Handler::Explorer,
            Ok(_) => Handler::Replaced,
            Err(NO_ASSOCIATION) => continue,
            Err(code) => Handler::Unusable(code),
        };
    }
    Handler::Unusable(NO_ASSOCIATION)
}

/// `explorer` is the full path of the system's File Explorer.
#[cfg(any(windows, test))]
fn is_explorer(program: &str, explorer: &str) -> bool {
    program.eq_ignore_ascii_case(explorer) || program.eq_ignore_ascii_case("explorer.exe")
}

#[cfg(any(windows, test))]
fn encode(path: &str) -> String {
    use std::fmt::Write;
    path.bytes().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(any(windows, test))]
fn decode(text: &str) -> Option<String> {
    if text.is_empty()
        || !text.len().is_multiple_of(2)
        || !text.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = text
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

/// The path a helper's arguments (after the program name) carry: `None`
/// when they are not a helper's, `Some(None)` when they are malformed.
#[cfg(any(windows, test))]
fn helper_path(mut args: impl Iterator<Item = OsString>) -> Option<Option<String>> {
    if args.next()?.to_str() != Some(HELPER_ARG) {
        return None;
    }
    Some(match (args.next(), args.next()) {
        (Some(encoded), None) => encoded.to_str().and_then(decode),
        _ => None,
    })
}

#[cfg(not(windows))]
pub fn reveal(_path: &str) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
pub fn run_mode() -> Option<i32> {
    None
}

#[cfg(windows)]
mod native {
    use std::path::PathBuf;
    use std::time::Duration;

    use argus_core::os_message::win32_to_hresult;
    use windows::Win32::Foundation::{
        E_ABORT, E_FAIL, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize, IBindCtx,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW,
        WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        ASSOCF_NOTRUNCATE, ASSOCSTR, ASSOCSTR_DELEGATEEXECUTE, ASSOCSTR_EXECUTABLE,
        AssocQueryStringW, ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::{HELPER_ARG, Handler, Lookup, classify, encode, helper_path};
    use crate::tasks::{Handle, quote};

    /// Longer than the shell waits for a replacement's window (about 20 s).
    const HELPER_LIMIT: Duration = Duration::from_secs(60);
    /// `ERROR_TIMEOUT`: the helper gave up waiting on the shell.
    const EXIT_TIMEOUT: i32 = 1460;
    /// `ERROR_INVALID_PARAMETER`.
    const EXIT_ARGUMENTS: i32 = 87;
    // Tag a recovered shell failure as an application exit code, keeping the
    // system HRESULT's facility and code. Never mistake a crash for success.
    const FALLBACK_USED: u32 = 0x6000_0000;
    // CreateProcessW failed: the low word holds its Win32 error.
    const FALLBACK_FAILED: u32 = 0x2001_0000;

    struct Apartment(bool);
    impl Apartment {
        fn enter() -> Self {
            Self(
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                    .is_ok(),
            )
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn query(class: &[u16], what: ASSOCSTR) -> Result<String, u32> {
        let mut buffer = vec![0u16; 32768];
        let mut len = buffer.len() as u32;
        let result = unsafe {
            AssocQueryStringW(
                ASSOCF_NOTRUNCATE,
                what,
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
            )
        };
        if result.is_err() {
            return Err(result.0 as u32);
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Ok(String::from_utf16_lossy(&buffer[..end]))
    }

    fn lookup(class: &str) -> Lookup {
        let class = wide(class);
        Lookup {
            program: query(&class, ASSOCSTR_EXECUTABLE),
            delegate: query(&class, ASSOCSTR_DELEGATEEXECUTE)
                .ok()
                .filter(|delegate| !delegate.is_empty()),
        }
    }

    /// Read on a thread of its own with COM set up, not on the caller's
    /// thread pool.
    fn folder_handler() -> Handler {
        let Ok(explorer) = crate::explorer::system_explorer() else {
            return Handler::Unusable(E_FAIL.0 as u32);
        };
        std::thread::Builder::new()
            .name("argus-reveal".into())
            .spawn(move || {
                let _apartment = Apartment::enter();
                classify(["Directory", "Folder"].into_iter().map(lookup), &explorer)
            })
            .ok()
            .and_then(|thread| thread.join().ok())
            .unwrap_or(Handler::Unusable(E_FAIL.0 as u32))
    }

    /// Starts `command` without waiting for it. Unlike `std::process`, no
    /// inheritable handle of this process goes along (such as the output
    /// pipe of the dev script), as a helper may wait on the shell for a
    /// while. No console either: a development build is a console program.
    /// It runs in the system directory, not in Argus's (often its own
    /// folder, which an update replaces).
    fn start(command: &str) -> std::io::Result<Handle> {
        let mut line = wide(command);
        let mut directory = [0u16; 1024];
        let length = unsafe { GetSystemDirectoryW(Some(&mut directory)) } as usize;
        let directory = if length > 0 && length < directory.len() {
            PCWSTR(directory.as_ptr())
        } else {
            PCWSTR::null()
        };
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                directory,
                &startup,
                &mut process,
            )
        }
        .map_err(|error| {
            let code = error.code().0 as u32;
            // A Win32 error as its own code, for the system's message.
            let code = if code & 0xffff_0000 == 0x8007_0000 {
                code & 0xffff
            } else {
                code
            };
            std::io::Error::from_raw_os_error(code as i32)
        })?;
        drop(Handle(process.hThread));
        Ok(Handle(process.hProcess))
    }

    /// File Explorer with the file selected. Paths cannot contain `"`, and
    /// explorer takes the `/select,"path"` form verbatim.
    fn explorer_select(path: &str) -> std::io::Result<()> {
        let explorer = crate::explorer::system_explorer().unwrap_or_else(|_| "explorer.exe".into());
        start(&format!("{} /select,\"{path}\"", quote(&explorer))).map(drop)
    }

    /// A direct launch retains the exact process handle. The standard-rights
    /// task launcher reports only whether it started the command.
    fn start_helper(program: PathBuf, path: &str) -> std::io::Result<Option<Handle>> {
        let program = program
            .to_str()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        let command = format!("{} {HELPER_ARG} {}", quote(program), encode(path));
        if !argus_core::privilege::is_elevated() {
            return start(&command).map(Some);
        }
        crate::tasks::launch(0, command, false)
            .map(|()| None)
            .map_err(|error| std::io::Error::from_raw_os_error(error.code as i32))
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Stage {
        Opened,
        ApiFailed,
        Aborted,
        Cancelled,
        FallbackUsed,
        FallbackFailed,
        Arguments,
        Timeout,
        WaitFailed,
        ExitCodeFailed,
        UnexpectedExit,
    }

    fn outcome(code: u32) -> (Stage, u32) {
        match code {
            0 => (Stage::Opened, 0),
            c if c == EXIT_TIMEOUT as u32 => (Stage::Timeout, win32_to_hresult(c)),
            c if c == EXIT_ARGUMENTS as u32 => (Stage::Arguments, win32_to_hresult(c)),
            c if c == E_ABORT.0 as u32 => (Stage::Aborted, c),
            c if c == ERROR_CANCELLED.to_hresult().0 as u32 => (Stage::Cancelled, c),
            c if c & 0xffff_0000 == FALLBACK_FAILED => {
                (Stage::FallbackFailed, win32_to_hresult(c & 0xffff))
            }
            c if c & 0xe000_0000 == FALLBACK_USED => {
                (Stage::FallbackUsed, (c & !FALLBACK_USED) | 0x8000_0000)
            }
            c if c & 0xc000_0000 == 0x8000_0000 => (Stage::ApiFailed, c),
            c => (Stage::UnexpectedExit, win32_to_hresult(c)),
        }
    }

    fn report(stage: Stage, hresult: u32) -> std::io::Result<()> {
        match stage {
            Stage::Opened | Stage::FallbackUsed | Stage::Cancelled => {
                log::info!("open file location: stage={stage:?}; hresult=0x{hresult:08X}");
                Ok(())
            }
            // The replacement usually opened the folder; only its window was not
            // found. A late error would be a false alarm, so log it only.
            Stage::Aborted => {
                argus_core::diagnostics::warn(
                    "open file location",
                    format_args!("stage={stage:?}; hresult=0x{hresult:08X}"),
                );
                Ok(())
            }
            _ => {
                argus_core::diagnostics::warn(
                    "open file location",
                    format_args!("stage={stage:?}; hresult=0x{hresult:08X}"),
                );
                Err(std::io::Error::from_raw_os_error(hresult as i32))
            }
        }
    }

    fn wait_helper(process: HANDLE, limit: Duration) -> (Stage, u32) {
        match unsafe { WaitForSingleObject(process, limit.as_millis() as u32) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                match unsafe { GetExitCodeProcess(process, &mut code) } {
                    Ok(()) => outcome(code),
                    Err(e) => (Stage::ExitCodeFailed, e.code().0 as u32),
                }
            }
            WAIT_TIMEOUT => outcome(EXIT_TIMEOUT as u32),
            _ => (
                Stage::WaitFailed,
                windows::core::Error::from_thread().code().0 as u32,
            ),
        }
    }

    pub fn reveal(path: &str) -> std::io::Result<()> {
        show(path, std::env::current_exe)
    }

    fn show(path: &str, helper: impl FnOnce() -> std::io::Result<PathBuf>) -> std::io::Result<()> {
        match folder_handler() {
            Handler::Explorer => explorer_select(path),
            Handler::Replaced => match helper().and_then(|program| start_helper(program, path)) {
                Ok(Some(process)) => {
                    // Let the watchdog report its own timeout first, but bound
                    // the wait even if the helper never reaches its entry point.
                    let (stage, hr) = wait_helper(process.0, HELPER_LIMIT + Duration::from_secs(5));
                    report(stage, hr)
                }
                Ok(None) => {
                    log::info!("open file location: stage=Delegated");
                    Ok(())
                }
                Err(error) => {
                    argus_core::diagnostics::warn(
                        "open file location",
                        format_args!("stage=LaunchFailed; hresult=0x{:08X}", io_hresult(&error)),
                    );
                    explorer_select(path)
                }
            },
            Handler::Unusable(code) => {
                argus_core::diagnostics::warn(
                    "open file location: no usable folder handler; using File Explorer",
                    format_args!("code=0x{code:08X}"),
                );
                explorer_select(path)
            }
        }
    }

    /// The shell's own "show in folder".
    fn select_in_folder(path: &str) -> Result<(), Failure> {
        let _apartment = Apartment::enter();
        let name = wide(path);
        let mut item = std::ptr::null_mut();
        unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None::<&IBindCtx>, &mut item, 0, None) }
            .map_err(|error| Failure::Parse(error.code().0))?;
        let shown = unsafe { SHOpenFolderAndSelectItems(item, None, 0) };
        unsafe { ILFree(Some(item.cast_const())) };
        shown.map_err(|error| Failure::Show(error.code().0))
    }

    enum Failure {
        /// The path names nothing (any more).
        Parse(i32),
        /// The shell could not show it.
        Show(i32),
    }

    fn io_hresult(error: &std::io::Error) -> u32 {
        win32_to_hresult(error.raw_os_error().unwrap_or(E_FAIL.0) as u32)
    }

    fn helper_exit(
        result: Result<(), Failure>,
        fallback: impl FnOnce() -> std::io::Result<()>,
    ) -> i32 {
        match result {
            Ok(()) => 0,
            Err(Failure::Parse(code)) => code,
            // A replacement may already have a window, or the user dismissed
            // a prompt. Preserve the result without opening a second folder.
            Err(Failure::Show(code))
                if code == E_ABORT.0 || code == ERROR_CANCELLED.to_hresult().0 =>
            {
                code
            }
            Err(Failure::Show(code)) => match fallback() {
                Ok(()) => (FALLBACK_USED | (code as u32 & 0x1fff_ffff)) as i32,
                Err(error) => (FALLBACK_FAILED | (io_hresult(&error) & 0xffff)) as i32,
            },
        }
    }

    /// The helper exits before native window, single-instance or settings setup.
    pub fn run_mode() -> Option<i32> {
        let path = helper_path(std::env::args_os().skip(1))?;
        let Some(path) = path else {
            return Some(EXIT_ARGUMENTS);
        };
        // The shell may wait on a window that never registers, or on a
        // message box: do not stay behind for it.
        std::thread::spawn(|| {
            std::thread::sleep(HELPER_LIMIT);
            std::process::exit(EXIT_TIMEOUT);
        });
        Some(helper_exit(select_in_folder(&path), || {
            explorer_select(&path)
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::{
            EXIT_ARGUMENTS, EXIT_TIMEOUT, Failure, Stage, folder_handler, helper_exit, lookup,
            outcome, query, quote, report, show, start, wait_helper, wide,
        };
        use std::time::Duration;
        use windows::Win32::Foundation::{E_ABORT, E_FAIL, ERROR_CANCELLED};
        use windows::Win32::System::Threading::GetCurrentProcess;
        use windows::Win32::UI::Shell::ASSOCSTR_EXECUTABLE;

        const ABORT_FIXTURE: &str = "reveal::native::tests::abort_fixture";

        #[test]
        #[ignore = "owned subprocess fixture, invoked by the exit-code regression test"]
        fn abort_fixture() {
            if std::env::args().any(|arg| arg == ABORT_FIXTURE) {
                std::process::exit(E_ABORT.0);
            }
        }

        #[test]
        fn launcher_reads_the_full_hresult_from_the_helper_process() {
            let program = std::env::current_exe().unwrap();
            let command = format!(
                "{} --exact {ABORT_FIXTURE} --ignored",
                quote(program.to_str().unwrap())
            );
            let process = start(&command).unwrap();
            assert_eq!(
                wait_helper(process.0, Duration::from_secs(60)),
                (Stage::Aborted, E_ABORT.0 as u32)
            );
        }

        #[test]
        fn helper_preserves_selection_errors_without_opening_another_folder() {
            let without_fallback =
                |result| outcome(helper_exit(result, || panic!("unexpected fallback")) as u32);
            assert_eq!(without_fallback(Ok(())), (Stage::Opened, 0));
            let missing = 0x8007_0002u32;
            assert_eq!(
                without_fallback(Err(Failure::Parse(missing as i32))),
                (Stage::ApiFailed, missing)
            );
            let (stage, hr) = without_fallback(Err(Failure::Show(E_ABORT.0)));
            assert_eq!((stage, hr), (Stage::Aborted, E_ABORT.0 as u32));
            report(Stage::Aborted, hr).unwrap();
            let cancelled = ERROR_CANCELLED.to_hresult().0;
            assert_eq!(
                without_fallback(Err(Failure::Show(cancelled))),
                (Stage::Cancelled, cancelled as u32)
            );
        }

        #[test]
        fn helper_distinguishes_fallback_launch_from_failure() {
            let failed = || Err(Failure::Show(E_FAIL.0));
            let (stage, hr) = outcome(helper_exit(failed(), || Ok(())) as u32);
            assert_eq!(stage, Stage::FallbackUsed);
            assert_eq!(hr, E_FAIL.0 as u32);
            report(stage, hr).unwrap();

            let code = helper_exit(failed(), || Err(std::io::Error::from_raw_os_error(5)));
            let (stage, hr) = outcome(code as u32);
            assert_eq!(stage, Stage::FallbackFailed);
            assert_eq!(hr, 0x8007_0005);
            assert!(report(stage, hr).is_err());
        }

        #[test]
        fn helper_timeout_and_abnormal_exits_are_failures() {
            let timeout = wait_helper(unsafe { GetCurrentProcess() }, Duration::ZERO);
            assert_eq!(timeout, outcome(EXIT_TIMEOUT as u32));
            assert_eq!(timeout, (Stage::Timeout, 0x8007_05b4));
            for (stage, hr) in [
                timeout,
                outcome(EXIT_ARGUMENTS as u32),
                outcome(0xc000_0005),
                outcome(0x4000_0015),
                outcome(101),
            ] {
                assert!(report(stage, hr).is_err());
            }
        }

        #[test]
        fn an_unknown_class_names_no_program() {
            let found = lookup("Argus.Reveal.NoSuchClass");
            assert!(found.program.is_err(), "{found:?}");
            assert_eq!(found.delegate, None);
            assert!(query(&wide("Argus.Reveal.NoSuchClass"), ASSOCSTR_EXECUTABLE).is_err());
        }

        /// Opens a folder window: for a lab machine whose folder handler the
        /// run sets up, with `ARGUS_REVEAL_PROGRAM` naming an `argus.exe` to
        /// run as the helper and `ARGUS_REVEAL_PATH` the file to show.
        /// Elevated, `tasks::launch` runs this test program as its own
        /// helper, which refuses the arguments, so File Explorer opens: check
        /// that path with `argus.exe --argus-run-task` instead.
        #[test]
        #[ignore = "opens a folder window on the desktop"]
        fn lab_open_file_location() {
            let program = std::env::var_os("ARGUS_REVEAL_PROGRAM").expect("ARGUS_REVEAL_PROGRAM");
            let path = std::env::var("ARGUS_REVEAL_PATH").expect("ARGUS_REVEAL_PATH");
            println!("handler: {:?}", folder_handler());
            show(&path, || Ok(program.into())).unwrap();
        }
    }
}

#[cfg(windows)]
pub use native::{reveal, run_mode};

#[cfg(test)]
mod tests {
    use super::*;

    const EXPLORER: &str = r"C:\Windows\explorer.exe";

    fn program(path: &str) -> Lookup {
        Lookup {
            program: Ok(path.into()),
            delegate: None,
        }
    }

    fn deferred() -> Lookup {
        Lookup {
            program: Err(NO_ASSOCIATION),
            delegate: None,
        }
    }

    #[test]
    fn a_fresh_install_opens_folders_with_file_explorer() {
        // `Directory` defers to `Folder`, whose `open` verb is File
        // Explorer's command and delegate (read on Windows 11 26H2).
        let folder = Lookup {
            program: Ok(r"C:\WINDOWS\Explorer.exe".into()),
            delegate: Some(EXPLORER_DELEGATE.to_uppercase()),
        };
        assert_eq!(classify([deferred(), folder], EXPLORER), Handler::Explorer);
        assert_eq!(
            classify([deferred(), program("explorer.exe")], EXPLORER),
            Handler::Explorer
        );
    }

    #[test]
    fn a_replacement_on_either_class_is_respected() {
        let opus = program(r"C:\Program Files\GPSoftware\Directory Opus\dopusrt.exe");
        assert_eq!(
            classify([opus.clone(), program(EXPLORER)], EXPLORER),
            Handler::Replaced
        );
        assert_eq!(classify([deferred(), opus], EXPLORER), Handler::Replaced);
        // A verb that runs a COM object instead of a command.
        let delegated = Lookup {
            program: Err(NO_ASSOCIATION),
            delegate: Some("{00000000-0000-0000-0000-00000000a5a5}".into()),
        };
        assert_eq!(
            classify([delegated, program(EXPLORER)], EXPLORER),
            Handler::Replaced
        );
        // The delegate runs, not the command beside it.
        let command_only = Lookup {
            program: Ok(r"C:\Tools\fm.exe".into()),
            delegate: Some(EXPLORER_DELEGATE.into()),
        };
        assert_eq!(classify([command_only], EXPLORER), Handler::Explorer);
    }

    #[test]
    fn the_first_class_that_names_a_handler_decides() {
        let mut asked = 0;
        let lookups = [program(EXPLORER), program(r"C:\Tools\fm.exe")]
            .into_iter()
            .inspect(|_| asked += 1);
        assert_eq!(classify(lookups, EXPLORER), Handler::Explorer);
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_missing_or_unreadable_handler_falls_back_to_file_explorer() {
        const APP_NOT_FOUND: u32 = 0x8004_01F5;
        let missing = Lookup {
            program: Err(APP_NOT_FOUND),
            delegate: None,
        };
        assert_eq!(
            classify([missing, program(EXPLORER)], EXPLORER),
            Handler::Unusable(APP_NOT_FOUND)
        );
        assert_eq!(
            classify([deferred(), deferred()], EXPLORER),
            Handler::Unusable(NO_ASSOCIATION)
        );
    }

    #[test]
    fn a_path_survives_the_helper_command_line() {
        for path in [
            r"C:\Program Files\App\app.exe",
            r"D:\工具\100% 完成\%TEMP%\a b.exe",
            r"\\server\share\x.exe",
        ] {
            let encoded = encode(path);
            assert!(encoded.bytes().all(|b| b.is_ascii_hexdigit()));
            let args = [HELPER_ARG, encoded.as_str()].map(OsString::from);
            assert_eq!(helper_path(args.into_iter()), Some(Some(path.into())));
        }
    }

    #[test]
    fn other_or_malformed_arguments_are_not_a_path() {
        let parse = |args: &[&str]| helper_path(args.iter().map(OsString::from));
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["--argus-run-task", "41"]), None);
        for malformed in [
            &[HELPER_ARG][..],
            &[HELPER_ARG, ""],
            &[HELPER_ARG, "4"],
            &[HELPER_ARG, "+1"],
            &[HELPER_ARG, "zz"],
            // Not UTF-8.
            &[HELPER_ARG, "ff"],
            &[HELPER_ARG, "41", "42"],
        ] {
            assert_eq!(parse(malformed), Some(None), "{malformed:?}");
        }
    }
}
