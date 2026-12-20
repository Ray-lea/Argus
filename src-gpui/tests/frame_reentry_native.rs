#![cfg(target_os = "windows")]
//! The native path of `frame_reentry`: a hidden window shown with
//! `ShowWindow` from within an App update receives `WM_SHOWWINDOW`, whose
//! handler in the vendored Windows platform draws it at once. An animation
//! that asks for its next step only from its own next-frame callback (as
//! Argus's chart tick does) must keep running after that show. The request
//! once took the callback pending since the window was hidden and dropped it,
//! and the curves then moved only when something else redrew the window
//! (Argus issue 288: opened through Ctrl+Shift+Esc or the taskbar's Task
//! Manager item while Argus ran in the background).

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::gpui::{
    AppContext, Context, IntoElement, Render, Styled, Window, WindowKind, WindowOptions, div,
};
// The native Windows backend, which owns the frame clock.
use gpui_windows as _;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
    },
};

struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn hwnd(window: &Window) -> HWND {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).unwrap().as_raw()
    else {
        panic!("Windows fixture");
    };
    HWND(handle.hwnd.get() as _)
}

/// One step per frame, each asked for by the step before it.
fn tick(ticks: Rc<Cell<u32>>, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        ticks.set(ticks.get() + 1);
        tick(ticks, window);
    });
}

#[test]
fn an_animation_keeps_running_after_a_show_from_within_an_update() {
    let readings = Rc::new(Cell::new(None::<(u32, u32, u32)>));
    let reported = readings.clone();
    gpui_kit::application().run(move |cx| {
        let opened = cx.open_window(
            WindowOptions {
                titlebar: None,
                show: false,
                focus: false,
                kind: WindowKind::PopUp,
                inactive_frame_interval: None,
                ..Default::default()
            },
            |_, cx| cx.new(|_| EmptyView),
        );
        // GPUI opens windows from a task.
        cx.spawn(async move |cx| {
            let handle = opened.await.unwrap();
            let hwnd = handle.update(cx, |_, window, _| hwnd(window)).unwrap();
            unsafe {
                // Far off screen, not activated, small enough for a 1024×768 CI
                // screen: the frame clock serves shown windows.
                SetWindowPos(
                    hwnd,
                    None,
                    -4000,
                    -4000,
                    160,
                    100,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                )
                .unwrap();
            }
            let ticks = Rc::new(Cell::new(0));
            handle
                .update(cx, |_, window, _| tick(ticks.clone(), window))
                .unwrap();

            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            wait(300).await;
            let shown = ticks.get();

            // Hidden, the window draws no frame: the next step stays pending.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            wait(200).await;
            let hidden_at = ticks.get();
            wait(200).await;
            let hidden = ticks.get() - hidden_at;

            handle
                .update(cx, |_, _, _| unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOWNA);
                })
                .unwrap();
            let reshown_at = ticks.get();
            wait(400).await;
            let reshown = ticks.get() - reshown_at;

            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            reported.set(Some((shown, hidden, reshown)));
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let (shown, hidden, reshown) = readings.take().expect("the measurement did not finish");
    eprintln!("ticks: shown={shown} hidden={hidden} reshown={reshown}");
    assert!(shown >= 5, "the animation did not run while shown: {shown}");
    assert!(hidden <= 1, "a hidden window kept drawing: {hidden}");
    // 0.4 s at 60 Hz is 24 steps. A dropped callback leaves none.
    assert!(
        reshown >= 5,
        "the animation stopped after the show: {reshown} steps"
    );
}
