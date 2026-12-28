use super::*;
use crate::{security, taskmgr::ready};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW,
    },
    UI::WindowsAndMessaging::*,
};

thread_local! {
    static RECEIVED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

// An isolated, invisible receiver. Acknowledge the packet synchronously,
// then perform the launcher's real ready/commit/done exchange off the wndproc.
unsafe extern "system" fn receive(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && l.0 != 0 {
        let packet = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        if packet.dwData == instance::MESSAGE
            && !packet.lpData.is_null()
            && packet.cbData as usize <= instance::MAX_MESSAGE
        {
            let bytes = unsafe {
                std::slice::from_raw_parts(packet.lpData.cast::<u8>(), packet.cbData as usize)
            };
            RECEIVED.with_borrow_mut(|queue| queue.push(bytes.to_vec()));
            return LRESULT(1);
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

#[test]
fn resident_completes_show_without_a_launchable_interface() {
    let id = crate::taskmgr::id().unwrap();
    let sid = security::current_sid().unwrap();
    let name = instance::mutex_name(&id);
    let mutex = Handle(unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }.unwrap());
    let (class, title) = instance::window_names(&id);
    let class = PCWSTR(class.as_ptr());
    let module = unsafe { GetModuleHandleW(None) }.unwrap();
    let definition = WNDCLASSW {
        lpfnWndProc: Some(receive),
        hInstance: module.into(),
        lpszClassName: class,
        ..Default::default()
    };
    assert_ne!(unsafe { RegisterClassW(&definition) }, 0);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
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
    }
    .unwrap();
    let sender = std::thread::spawn(move || {
        let show = || Activation::Show {
            identifier: &id,
            admin_enabled: |_| false,
        };
        assert!(forward(Activation::Probe, &sid, &[]).unwrap().is_none());
        assert!(forward(show(), "S-1-0-0", &[]).unwrap().is_none());
        let missing = std::env::temp_dir().join(format!("{id}.exe"));
        ready::activate(&missing, &sid, show()).unwrap();
    });
    let started = Instant::now();
    let mut requests = 0;
    while !sender.is_finished() && started.elapsed() < Duration::from_secs(20) {
        let mut msg = MSG::default();
        let _ = unsafe { PeekMessageW(&mut msg, Some(window), 0, 0, PM_NOREMOVE) };
        for packet in RECEIVED.take() {
            let payload = std::str::from_utf8(&packet).unwrap();
            let args: Vec<_> = payload
                .strip_prefix('|')
                .unwrap()
                .strip_suffix('\0')
                .unwrap()
                .split('|')
                .map(str::to_owned)
                .collect();
            let request = ready::parse(&args, false).unwrap();
            let completion = ready::complete_with(
                request,
                &std::env::current_exe().unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
            assert!(completion.should_show());
            assert!(completion.acknowledge());
            requests += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    unsafe {
        DestroyWindow(window).unwrap();
        UnregisterClassW(class, Some(module.into())).unwrap();
        ReleaseMutex(mutex.0).unwrap();
    }
    sender.join().unwrap();
    assert_eq!(requests, 1);
}

#[test]
fn an_unowned_mutex_and_a_pending_elevation_use_normal_startup() {
    let id = crate::taskmgr::id().unwrap();
    let name = instance::mutex_name(&id);
    let mutex = Handle(unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.unwrap());
    assert!(!held(&id));
    assert!(std::thread::spawn(move || !held(&id)).join().unwrap());
    drop(mutex);
    let sid = security::current_sid().unwrap();
    let existing = launch::resident(std::process::id(), &sid, || true);
    assert_eq!(existing.is_some(), argus_core::privilege::is_elevated());
}
