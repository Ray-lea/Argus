#![cfg(target_os = "windows")]
//! While `dwm.exe` is gone, a window drawn through DirectComposition has
//! nowhere to show its frames, yet the compositor clock keeps ticking and
//! presenting succeeds. Windows then leaves two handles open per frame, so an
//! animated window must stop drawing until the compositor is back.

use std::{
    cell::Cell,
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use gpui_kit::gpui::{
    AppContext, Context, IntoElement, Render, Styled, Window, WindowKind, WindowOptions, div,
};
// The native Windows backend, which owns the frame clock.
use gpui_windows as _;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::HWND,
    System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess, GetProcessHandleCount},
    UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos},
};

/// Ends the compositor of this session. `winlogon.exe` would start it again
/// at once, so it is suspended meanwhile. A process of its own resumes it
/// even if the test fails. Each line it prints is one step done.
const WITHOUT_COMPOSITOR: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Native -Name Process -MemberDefinition '[DllImport("ntdll")] public static extern int NtSuspendProcess(IntPtr h); [DllImport("ntdll")] public static extern int NtResumeProcess(IntPtr h);'
[Diagnostics.Process]::EnterDebugMode()
$session = (Get-Process -Id $PID).SessionId
$dwm = Get-Process dwm | Where-Object SessionId -eq $session
$logon = Get-Process winlogon | Where-Object SessionId -eq $session
if ([Native.Process]::NtSuspendProcess($logon.Handle) -ne 0) { throw 'cannot suspend winlogon.exe' }
try {
    $dwm.Kill()
    if (-not $dwm.WaitForExit(5000)) { throw 'dwm.exe did not exit' }
    'stopped'
    Start-Sleep -Seconds 7
} finally {
    [void][Native.Process]::NtResumeProcess($logon.Handle)
}
'resumed'
"#;

struct Animated(Rc<Cell<u32>>);

impl Render for Animated {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        window.request_animation_frame();
        div().size_full()
    }
}

fn handles() -> u32 {
    let mut count = 0;
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
    count
}

#[derive(Debug, Default)]
struct Readings {
    steps: u32,
    frames_before: u32,
    frames_without: u32,
    handles_without: i64,
    resumed_after: Option<Duration>,
    handles_after: i64,
}

#[test]
#[ignore = "ends dwm.exe: only on a disposable machine, elevated, with ARGUS_VM_TEST=1"]
fn an_animated_window_pauses_without_a_compositor() {
    assert_eq!(
        std::env::var("ARGUS_VM_TEST").as_deref(),
        Ok("1"),
        "this test ends the desktop compositor; run it on a disposable machine only"
    );
    let result = Rc::new(Cell::new(None::<Readings>));
    let reported = result.clone();
    gpui_kit::application().run(move |cx| {
        let frames = Rc::new(Cell::new(0));
        let view = frames.clone();
        let opened = cx.open_window(
            WindowOptions {
                titlebar: None,
                show: false,
                focus: false,
                kind: WindowKind::PopUp,
                inactive_frame_interval: None,
                ..Default::default()
            },
            |_, cx| cx.new(|_| Animated(view)),
        );
        cx.spawn(async move |cx| {
            let window = opened.await.unwrap();
            window
                .update(cx, |_, window, cx| {
                    let RawWindowHandle::Win32(handle) =
                        HasWindowHandle::window_handle(window).unwrap().as_raw()
                    else {
                        panic!("Windows fixture");
                    };
                    let (hwnd, flags) = (
                        HWND(handle.hwnd.get() as _),
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                    );
                    unsafe { SetWindowPos(hwnd, None, -4000, -4000, 160, 100, flags) }.unwrap();
                    cx.notify();
                })
                .unwrap();
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            let mut readings = Readings::default();
            wait(1000).await;
            let before = frames.get();
            wait(1000).await;
            readings.frames_before = frames.get() - before;

            let steps = Arc::new(AtomicU32::new(0));
            let mut helper = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(WITHOUT_COMPOSITOR)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
                .unwrap();
            let output = BufReader::new(helper.stdout.take().unwrap());
            let seen = steps.clone();
            std::thread::spawn(move || {
                for line in output.lines().map_while(Result::ok) {
                    if matches!(line.trim(), "stopped" | "resumed") {
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            let reaches = async |step: u32, limit: u64| {
                let started = Instant::now();
                while steps.load(Ordering::Relaxed) < step
                    && started.elapsed() < Duration::from_secs(limit)
                {
                    wait(20).await;
                }
                steps.load(Ordering::Relaxed) >= step
            };

            // PowerShell compiles the declarations first: over 30 s on a cold runner.
            if reaches(1, 90).await {
                // The clock may finish the frame it was waiting for.
                wait(1500).await;
                let (drawn, open) = (frames.get(), handles());
                wait(3000).await;
                readings.frames_without = frames.get() - drawn;
                readings.handles_without = i64::from(handles()) - i64::from(open);
                if reaches(2, 30).await {
                    let (drawn, resumed) = (frames.get(), Instant::now());
                    while frames.get() < drawn + 10 && resumed.elapsed() < Duration::from_secs(30) {
                        wait(20).await;
                    }
                    readings.resumed_after =
                        (frames.get() >= drawn + 10).then(|| resumed.elapsed());
                    wait(1000).await;
                    readings.handles_after = i64::from(handles()) - i64::from(open);
                }
            }
            readings.steps = steps.load(Ordering::Relaxed);
            let _ = helper.wait();
            reported.set(Some(readings));
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let readings = result.take().expect("the measurement did not finish");
    eprintln!("{readings:?}");
    assert_eq!(
        readings.steps, 2,
        "the compositor was not ended: {readings:?}"
    );
    assert!(readings.frames_before > 10, "no animation: {readings:?}");
    assert!(
        readings.frames_without <= 2 && readings.handles_without < 20,
        "the window kept drawing without a compositor: {readings:?}"
    );
    assert!(
        readings.resumed_after.is_some() && readings.handles_after < 100,
        "drawing did not resume cleanly: {readings:?}"
    );
}
