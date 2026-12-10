//! A frame request that arrives while the App is already being updated, but
//! no draw is in progress: on Windows, `ShowWindow` from an action or host
//! event handler sends `WM_SHOWWINDOW`, whose handler draws the window at
//! once. The request cannot reach the App then. Next-frame callbacks queued
//! before it (the charts' animation tick, queued before the window was
//! hidden) must survive it and run at the next frame; they were once taken
//! and dropped, which stopped the curve animation until a restart (Argus
//! issue 288).
use gpui_test::{Context, IntoElement, Render, RequestFrameOptions, TestAppContext, Window, div};
use std::{cell::Cell, rc::Rc};

struct EmptyView;
impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[test]
fn next_frame_callbacks_survive_a_frame_request_during_an_app_update() {
    let mut cx = TestAppContext::single();
    let window = cx.add_window(|_, _| EmptyView);
    let platform = cx.test_window(window.into());
    // The test window is inactive, and the inactive-window throttle would
    // defer requests that follow each other closely before they reach the
    // callbacks. A request that must present is never throttled.
    let request = || RequestFrameOptions {
        require_presentation: true,
        ..Default::default()
    };
    platform.simulate_frame_request(request());

    let ran = Rc::new(Cell::new(0));
    window
        .update(&mut cx, {
            let ran = ran.clone();
            move |_, window, _| window.on_next_frame(move |_, _| ran.set(ran.get() + 1))
        })
        .unwrap();

    let baseline = platform.frame_wake_count();
    window
        .update(&mut cx, |_, _, _| {
            platform.simulate_frame_request(request());
        })
        .unwrap();
    assert_eq!(ran.get(), 0, "the request cannot run callbacks mid-update");
    assert!(
        platform.frame_wake_count() > baseline,
        "the deferred request re-arms the frame source"
    );

    platform.simulate_frame_request(request());
    assert_eq!(
        ran.get(),
        1,
        "the next frame runs the pending callback once"
    );
}
