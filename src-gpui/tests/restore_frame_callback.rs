#![cfg(target_os = "windows")]
//! A minimized window can receive `WM_SIZE` / `SIZE_MINIMIZED` more than once
//! before it is restored: Windows sends another when the client size of the
//! minimized window changes. The frame callback parked by the first one must
//! survive, or the restored window never draws again (Argus issue 1320).

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::gpui::{
    AppContext, Context, IntoElement, Render, Styled, Window, WindowKind, WindowOptions, div,
};
// The native Windows backend, which owns the frame clock.
use gpui_windows as _;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        SIZE_MINIMIZED, SIZE_RESTORED, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW,
        SetWindowPos, WM_SIZE,
    },
};

struct CountingView(Rc<Cell<u32>>);

impl Render for CountingView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        div().size_full()
    }
}

#[test]
fn a_window_minimized_twice_still_draws_after_restore() {
    let readings = Rc::new(Cell::new(None::<[u32; 2]>));
    let reported = readings.clone();
    gpui_kit::application().run(move |cx| {
        let renders = Rc::new(Cell::new(0));
        let counted = renders.clone();
        let opened = cx.open_window(
            WindowOptions {
                titlebar: None,
                show: false,
                focus: false,
                kind: WindowKind::PopUp,
                inactive_frame_interval: None,
                ..Default::default()
            },
            |_, cx| cx.new(|_| CountingView(counted)),
        );
        // GPUI opens windows from a task.
        cx.spawn(async move |cx| {
            let handle = opened.await.unwrap();
            let hwnd = handle
                .update(cx, |_, window, _| {
                    let RawWindowHandle::Win32(raw) =
                        HasWindowHandle::window_handle(window).unwrap().as_raw()
                    else {
                        panic!("Windows fixture");
                    };
                    HWND(raw.hwnd.get() as _)
                })
                .unwrap();
            unsafe {
                // Far off screen, not activated: the frame clock serves shown
                // windows only.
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
            let executor = cx.background_executor().clone();
            let wait = || executor.timer(Duration::from_millis(300));
            wait().await;
            let send = |wparam: u32, lparam: isize| unsafe {
                SendMessageW(
                    hwnd,
                    WM_SIZE,
                    Some(WPARAM(wparam as usize)),
                    Some(LPARAM(lparam)),
                );
            };
            let mut drawn = [0; 2];
            // One minimize first: it shows that a healthy restore is seen.
            for (times, drawn) in [1, 2].into_iter().zip(&mut drawn) {
                // The messages alone, so that nothing reaches the taskbar.
                for _ in 0..times {
                    send(SIZE_MINIMIZED, 0);
                }
                send(SIZE_RESTORED, (100 << 16) | 160);
                let before = renders.get();
                handle.update(cx, |_, _, cx| cx.notify()).unwrap();
                wait().await;
                *drawn = renders.get() - before;
            }
            reported.set(Some(drawn));
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let [once, twice] = readings.take().expect("the measurement did not finish");
    eprintln!("frames after restore: minimized once={once} twice={twice}");
    assert!(once > 0, "the window drew no frame after one minimize");
    assert!(twice > 0, "the window drew no frame after two minimizes");
}
