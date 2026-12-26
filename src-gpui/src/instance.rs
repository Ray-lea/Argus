//! Single-instance ownership is a held mutex, never the existence of its name.
//! Keep the old window/message names so older installed builds can be activated.
use std::marker::PhantomData;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::native_runtime::Host;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_INVALID_WINDOW_HANDLE,
    ERROR_TIMEOUT, GetLastError, HANDLE, HWND, LPARAM, LRESULT, SetLastError, WAIT_ABANDONED,
    WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR, WPARAM,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexExW, GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, FindWindowW, GWLP_USERDATA, GetWindowLongPtrW, GetWindowThreadProcessId,
    MSGFLT_ALLOW, RegisterClassW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SMTO_NORMAL,
    SendMessageTimeoutW, SetWindowLongPtrW, WM_CLOSE, WM_COPYDATA, WM_NCDESTROY, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Error, PCWSTR, Result};

const MESSAGE: usize = 1542;
const MAX_MESSAGE: usize = 64 * 1024;
const RETIRING: LRESULT = LRESULT(2);
/// How long the running instance has to answer a forwarded launch.
const REPLY_WAIT: Duration = Duration::from_millis(250);

// A retiring owner refused the packet before calling the handler, or its
// HWND disappeared between discovery and send. Neither case delivered it.
fn retry_delivery(sent: bool, reply: usize, error: WIN32_ERROR) -> bool {
    if sent {
        reply == RETIRING.0 as usize
    } else {
        error == ERROR_INVALID_WINDOW_HANDLE
    }
}

#[cfg(test)]
mod integrity_tests;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Ownership stays on the main thread until the event loop has exited.
pub(crate) struct Owner {
    handle: Handle,
    _thread: PhantomData<Rc<()>>,
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle.0);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Failure {
    operation: &'static str,
    error: Error,
    sender_integrity: Option<u32>,
    receiver_integrity: Option<u32>,
    waited_ms: u64,
}

impl Failure {
    pub fn code(&self) -> windows::core::HRESULT {
        self.error.code()
    }
    pub fn report(&self) {
        argus_service::taskmgr::ready::handover_failed(
            self.operation,
            self.error.code().0,
            self.sender_integrity,
            self.receiver_integrity,
            self.waited_ms,
        );
    }
}

fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let token = Handle(token);
    let mut data = [0u64; 16];
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(data.as_mut_ptr().cast()),
            size_of_val(&data) as u32,
            &mut size,
        )
    }
    .ok()?;
    let sid = unsafe { (*data.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid };
    let count = unsafe { *GetSidSubAuthorityCount(sid) };
    (count != 0).then(|| unsafe { *GetSidSubAuthority(sid, u32::from(count) - 1) })
}

fn failure(id: &str, operation: &'static str, error: Error, started: Instant) -> Failure {
    let receiver_integrity = (|| {
        let class = wide(&format!("{id}-sic"));
        let title = wide(&format!("{id}-siw"));
        let window = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr())) }.ok()?;
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut pid));
        }
        let process =
            Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
        integrity(process.0)
    })();
    Failure {
        operation,
        error,
        receiver_integrity,
        sender_integrity: integrity(unsafe { GetCurrentProcess() }),
        waited_ms: started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
    }
}

pub(crate) fn acquire(id: &str, args: &[String]) -> std::result::Result<Option<Owner>, Failure> {
    acquire_with_timeout(id, args, Duration::from_secs(12), REPLY_WAIT)
}

fn acquire_with_timeout(
    id: &str,
    args: &[String],
    timeout: Duration,
    reply_wait: Duration,
) -> std::result::Result<Option<Owner>, Failure> {
    let started = Instant::now();
    let failed = |operation, error| failure(id, operation, error, started);
    let name = wide(&format!("{id}-sim"));
    // Waiting and releasing ownership need only SYNCHRONIZE. ALL_ACCESS
    // would deny a standard process opening an elevated instance's mutex.
    let handle = Handle(
        unsafe {
            CreateMutexExW(
                None,
                PCWSTR(name.as_ptr()),
                Default::default(),
                SYNCHRONIZATION_SYNCHRONIZE.0,
            )
        }
        .map_err(|error| failed("CreateMutexExW", error))?,
    );
    let class = wide(&format!("{id}-sic"));
    let title = wide(&format!("{id}-siw"));
    let cwd = std::env::current_dir().unwrap_or_default();
    let original_payload = format!("{}|{}\0", cwd.to_string_lossy(), args.join("|"));
    let payload = &original_payload;
    if payload.len() > MAX_MESSAGE {
        return Err(failed(
            "activation payload size",
            Error::from_hresult(ERROR_INVALID_PARAMETER.to_hresult()),
        ));
    }
    loop {
        match unsafe { WaitForSingleObject(handle.0, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                return Ok(Some(Owner {
                    handle,
                    _thread: PhantomData,
                }));
            }
            WAIT_TIMEOUT => {}
            _ => return Err(failed("WaitForSingleObject", Error::from_thread())),
        }
        if let Ok(window) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr())) } {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, Some(&mut pid));
            }
            if pid != 0 {
                unsafe {
                    let _ = AllowSetForegroundWindow(pid);
                }
            }
            let switching = argus_core::privilege::is_elevated()
                && std::env::current_exe().is_ok_and(|p| argus_service::admin::is_copy(&p, id))
                && unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                    .map(Handle)
                    .is_ok_and(|p| integrity(p.0).is_some_and(|level| level < 0x3000));
            let switch_payload;
            let payload = if switching {
                switch_payload = format!(
                    "{}|{}\0",
                    cwd.to_string_lossy(),
                    argus_service::admin::handoff_args().join("|")
                );
                &switch_payload
            } else {
                payload
            };
            let packet = COPYDATASTRUCT {
                dwData: MESSAGE,
                cbData: payload.len() as u32,
                lpData: payload.as_ptr().cast_mut().cast(),
            };
            let mut reply = 0usize;
            let sent = unsafe {
                SetLastError(WIN32_ERROR(0));
                SendMessageTimeoutW(
                    window,
                    WM_COPYDATA,
                    WPARAM(0),
                    LPARAM((&packet as *const COPYDATASTRUCT) as isize),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    reply_wait.as_millis() as u32,
                    Some(&mut reply),
                )
            };
            if sent.0 != 0 && reply == 1 {
                if switching {
                    // The old host accepted a verified bootstrap. It must fully
                    // exit before this process takes over its history and settings.
                    let deadline = Instant::now() + timeout;
                    while Instant::now() < deadline {
                        match unsafe { WaitForSingleObject(handle.0, 50) } {
                            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                                return Ok(Some(Owner {
                                    handle,
                                    _thread: PhantomData,
                                }));
                            }
                            _ => {}
                        }
                    }
                    return Err(failed(
                        "administrator handoff exit",
                        Error::from_hresult(ERROR_TIMEOUT.to_hresult()),
                    ));
                }
                return Ok(None);
            }
            let error = if sent.0 != 0 {
                ERROR_INVALID_DATA
            } else {
                let code = unsafe { GetLastError() };
                if code.0 == 0 { ERROR_TIMEOUT } else { code }
            };
            if retry_delivery(sent.0 != 0, reply, error) && started.elapsed() < timeout {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            // A timed-out send can still be delivered later. Never replay it;
            // only retry ownership if the receiving process has exited.
            match unsafe { WaitForSingleObject(handle.0, 0) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => {
                    return Ok(Some(Owner {
                        handle,
                        _thread: PhantomData,
                    }));
                }
                _ => {
                    return Err(failed(
                        "SendMessageTimeoutW",
                        Error::from_hresult(error.to_hresult()),
                    ));
                }
            }
        }
        if started.elapsed() >= timeout {
            return Err(failed(
                "receiving window discovery",
                Error::from_hresult(ERROR_TIMEOUT.to_hresult()),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn decode(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.is_empty() || bytes.len() > MAX_MESSAGE || bytes.last() != Some(&0) {
        return None;
    }
    let text = std::str::from_utf8(&bytes[..bytes.len() - 1]).ok()?;
    if text.contains('\0') {
        return None;
    }
    let (_, args) = text.split_once('|')?;
    let args: Vec<_> = args.split('|').take(129).map(str::to_owned).collect();
    (args.len() <= 128).then_some(args)
}

type Callback = Box<dyn Fn(Vec<String>)>;

unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let data = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *mut Callback;
    if message == WM_COPYDATA && !data.is_null() && lparam.0 != 0 {
        let packet = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if packet.dwData != MESSAGE
            || packet.lpData.is_null()
            || packet.cbData as usize > MAX_MESSAGE
        {
            return LRESULT(0);
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(packet.lpData.cast(), packet.cbData as usize) };
        if let Some(args) = decode(bytes) {
            if crate::task_manager_start::exiting() {
                return RETIRING;
            }
            unsafe {
                (*data)(args);
            }
            return LRESULT(1);
        }
        return LRESULT(0);
    }
    if message == WM_CLOSE {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return LRESULT(0);
    }
    if message == WM_NCDESTROY && !data.is_null() {
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            drop(Box::from_raw(data));
        }
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Whether an instance with this identifier runs in this session: its
/// receiving window exists.
pub fn running(id: &str) -> bool {
    let class = wide(&format!("{id}-sic"));
    let title = wide(&format!("{id}-siw"));
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr())) }.is_ok()
}

fn receiver(id: &str, callback: Callback) -> Result<isize> {
    let class = wide(&format!("{id}-sic"));
    let title = wide(&format!("{id}-siw"));
    let module = unsafe { GetModuleHandleW(None) }?;
    let definition = WNDCLASSW {
        lpfnWndProc: Some(receive),
        hInstance: module.into(),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&definition);
    }
    let window = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
    }?;
    unsafe {
        SetWindowLongPtrW(
            window,
            GWLP_USERDATA,
            Box::into_raw(Box::new(callback)) as isize,
        );
    }
    // Only this bounded activation protocol crosses UIPI, not other messages
    // or the main window. Task-manager requests still authenticate the launcher.
    if let Err(error) =
        unsafe { ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None) }
    {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }
    Ok(window.0 as isize)
}

pub(crate) fn install(
    app: &Host,
    callback: impl Fn(&Host, Vec<String>) + Send + Sync + 'static,
) -> windows::core::Result<()> {
    let handle = app.clone();
    let window = receiver(
        &app.config().identifier,
        Box::new(move |args| callback(&handle, args)),
    )?;
    app.set_instance_hwnd(window);
    Ok(())
}
pub(crate) fn shutdown(app: &Host) {
    if let Some(hwnd) = app.take_instance_hwnd() {
        let creator = unsafe { GetWindowThreadProcessId(hwnd, None) };
        if creator == unsafe { GetCurrentThreadId() } {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        } else {
            unsafe {
                let _ = SendMessageTimeoutW(
                    hwnd,
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG | SMTO_NORMAL,
                    1000,
                    None,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::CreateMutexW;
    fn name() -> String {
        format!(
            "argus-instance-test-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        )
    }
    #[test]
    fn abandoned_owner_is_recovered_even_while_an_old_handle_keeps_the_name_alive() {
        let id = name();
        let named = wide(&format!("{id}-sim"));
        let retained =
            Handle(unsafe { CreateMutexW(None, false, PCWSTR(named.as_ptr())) }.unwrap());
        let worker_id = id.clone();
        std::thread::spawn(move || {
            let named = wide(&format!("{worker_id}-sim"));
            let handle =
                Handle(unsafe { CreateMutexW(None, false, PCWSTR(named.as_ptr())) }.unwrap());
            assert_eq!(unsafe { WaitForSingleObject(handle.0, 0) }, WAIT_OBJECT_0);
            // Closing this handle does not release ownership; thread exit abandons it.
        })
        .join()
        .unwrap();
        let owner = acquire_with_timeout(&id, &[], Duration::from_millis(100), REPLY_WAIT)
            .unwrap()
            .unwrap();
        let worker_id = id.clone();
        assert!(
            std::thread::spawn(move || acquire_with_timeout(
                &worker_id,
                &[],
                Duration::from_millis(50),
                REPLY_WAIT
            )
            .is_err())
            .join()
            .unwrap()
        );
        drop(owner);
        drop(retained);
        assert!(
            acquire_with_timeout(&id, &[], Duration::from_millis(50), REPLY_WAIT)
                .unwrap()
                .is_some()
        );
    }
    #[test]
    fn retry_only_a_refused_or_undeliverable_activation() {
        assert!(retry_delivery(
            true,
            RETIRING.0 as usize,
            ERROR_INVALID_DATA
        ));
        assert!(retry_delivery(false, 0, ERROR_INVALID_WINDOW_HANDLE));
        assert!(!retry_delivery(true, 1, ERROR_INVALID_DATA));
        assert!(!retry_delivery(true, 0, ERROR_INVALID_DATA));
        assert!(!retry_delivery(false, 0, ERROR_TIMEOUT));
        assert!(!retry_delivery(false, RETIRING.0 as usize, ERROR_TIMEOUT));
    }

    #[test]
    fn activation_payload_is_bounded_and_compatible_with_older_windows_clients() {
        assert_eq!(
            decode(b"C:\\work|argus.exe|--hidden\0").unwrap(),
            vec!["argus.exe", "--hidden"]
        );
        for payload in [
            b"missing terminator".as_slice(),
            b"cwd|a\0b\0",
            b"no separator\0",
        ] {
            assert!(decode(payload).is_none());
        }
        assert!(decode(&vec![0; MAX_MESSAGE + 1]).is_none());
    }
    #[test]
    fn concurrent_launches_wait_for_the_receiving_window_and_forward_once() {
        use std::sync::mpsc::RecvTimeoutError;
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
        };
        // Only ends a hung test. A window can be found before its creation has
        // returned, so on a busy machine the launches wait for the rest of the
        // creation too, and for each other's turn: longer than `REPLY_WAIT`.
        const HUNG: Duration = Duration::from_secs(60);
        let id = name();
        let primary_id = id.clone();
        let (ready, wait_ready) = std::sync::mpsc::channel();
        let (activated, messages) = std::sync::mpsc::channel();
        // Dropped once every launch has returned, or when one of them failed.
        let (launching, launched) = std::sync::mpsc::channel::<()>();
        let primary = std::thread::spawn(move || {
            let _owner = acquire(&primary_id, &[]).unwrap().unwrap();
            ready.send(()).unwrap();
            // The ownership gate intentionally precedes the window/event loop.
            std::thread::sleep(Duration::from_millis(100));
            let window = receiver(
                &primary_id,
                Box::new(move |args| {
                    activated.send(args).unwrap();
                }),
            )
            .unwrap();
            while launched.recv_timeout(Duration::from_millis(2)) == Err(RecvTimeoutError::Timeout)
            {
                let mut msg = MSG::default();
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
            }
            unsafe {
                DestroyWindow(HWND(window as *mut _)).unwrap();
            }
        });
        wait_ready.recv().unwrap();
        let launches: Vec<_> = (0..4)
            .map(|i| {
                let id = id.clone();
                std::thread::spawn(move || {
                    acquire_with_timeout(&id, &[format!("argus-{i}")], HUNG, HUNG)
                        .unwrap()
                        .is_none()
                })
            })
            .collect();
        for launch in launches {
            assert!(launch.join().unwrap());
        }
        drop(launching);
        primary.join().unwrap();
        let mut received: Vec<_> = messages.try_iter().map(|a| a[0].clone()).collect();
        received.sort();
        assert_eq!(received, ["argus-0", "argus-1", "argus-2", "argus-3"]);
        assert!(acquire(&id, &[]).unwrap().is_some());
    }
}

#[cfg(test)]
mod fuzz {
    /// A message any program on the desktop can send, and arguments.
    #[test]
    fn fuzz_instance_messages() {
        argus_fuzz::Fuzz::new(
            "host-instance-messages",
            [
                &b"1|--hidden|--page|processes\0"[..],
                b"4|\0",
                b"Ctrl+Shift+Numpad1\0",
                b"1|--after-exit|1234\0",
            ],
        )
        .words(&[
            "|",
            "\0",
            "+",
            "--after-exit",
            "Ctrl",
            "F24",
            "4294967295",
            "é",
        ])
        .run(|input| {
            if let Some(args) = super::decode(input) {
                std::hint::black_box(crate::restart::parse_after_exit(&args));
            }
            let text = String::from_utf8_lossy(input);
            let _ = std::hint::black_box(crate::hotkey::parse(&text));
        });
    }
}
