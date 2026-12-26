#![cfg(target_os = "windows")]
//! The vendored Windows platform's frame clock (`frame_clock.rs` in
//! gpui_platform_windows) invalidates a window only when it asks for a frame. A
//! shown window with nothing to draw receives no `WM_PAINT`, a notification is
//! drawn at the next vblank, and an animation draws every vblank without
//! waking the windows beside it. The clock once invalidated every shown window
//! on every vblank, so an idle window woke the UI thread at the refresh rate.
//! A cloaked window, as on another virtual desktop, counts as hidden, and
//! uncloaking it wakes an idle clock at once. While nobody can see the desktop
//! (`set_desktop_unseen`), an animation stops drawing; it resumes, with what
//! changed meanwhile, as soon as the desktop returns.

use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

use gpui_kit::gpui::{
    AppContext, AsyncApp, Context, IntoElement, Render, Styled, Window, WindowHandle, WindowKind,
    WindowOptions, WindowVisibility, div,
};
// The native Windows backend, which owns the frame clock.
use gpui_windows::set_desktop_unseen;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, WM_PAINT,
        },
    },
};

static ANIMATED_PAINTS: AtomicU32 = AtomicU32::new(0);
static IDLE_PAINTS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn count_paints(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    counter: usize,
) -> LRESULT {
    if message == WM_PAINT {
        // SAFETY: `counter` is the address of one of the statics above.
        unsafe { &*(counter as *const AtomicU32) }.fetch_add(1, Ordering::Relaxed);
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

#[derive(Default)]
struct Probe {
    renders: Cell<u32>,
    last_render: Cell<Option<Instant>>,
    /// The first render since this was cleared.
    first_render: Cell<Option<Instant>>,
    animate: Cell<bool>,
}

struct ProbeView(Rc<Probe>);

impl Render for ProbeView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.renders.set(self.0.renders.get() + 1);
        let now = Instant::now();
        self.0.last_render.set(Some(now));
        if self.0.first_render.get().is_none() {
            self.0.first_render.set(Some(now));
        }
        if self.0.animate.get() {
            window.request_animation_frame();
        }
        div().size_full()
    }
}

/// The share of an animation's frames that has to be drawn. A clock that
/// waited a vblank extra per frame would draw half of them, however often they
/// are counted; a busy machine gets to draw most of them in one of several
/// counts.
const DRAWN_SHARE: f64 = 0.6;
const ANIMATION_COUNTS: u32 = 8;

/// A round of readings in which a wait ended this late is taken again: the
/// window thread did not get its turn then, and every latency read in it says
/// so. A wake the clock lost leaves the waits on time.
const LATE: Duration = Duration::from_millis(80);
const ROUNDS: u32 = 5;

#[derive(Debug, Default)]
struct Readings {
    refresh: Option<Duration>,
    idle_paints: u32,
    idle_renders: u32,
    notify_latency: Option<Duration>,
    /// The best share of the frames drawn in half a second, and how often it
    /// was counted.
    animation_share: f64,
    animation_counts: u32,
    neighbour_paints: u32,
    paints_after_animation: u32,
    hidden_after_cloak: Option<Duration>,
    visible_after_uncloak: Option<Duration>,
    hidden_after_unseen: Option<Duration>,
    renders_unseen: u32,
    paints_unseen: u32,
    drawn_after_return: Option<Duration>,
    frames_after_return: u32,
}

/// Cloaks the window as switching to another virtual desktop does; DWM sends
/// the window no message either way.
fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let value = u32::from(cloaked);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            size_of::<u32>() as u32,
        )
    }
    .unwrap();
}

fn hwnd(window: &Window) -> HWND {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).unwrap().as_raw()
    else {
        panic!("Windows fixture");
    };
    HWND(handle.hwnd.get() as _)
}

#[test]
fn a_shown_window_paints_only_when_it_asks_for_a_frame() {
    let readings = Rc::new(Cell::new(None::<Readings>));
    let reported = readings.clone();
    gpui_kit::application().run(move |cx| {
        let mut open = || {
            let probe = Rc::new(Probe::default());
            let view = probe.clone();
            let opened = cx.open_window(
                WindowOptions {
                    titlebar: None,
                    show: false,
                    focus: false,
                    kind: WindowKind::PopUp,
                    // Never activated: without this, GPUI limits the
                    // animation to its inactive-window rate.
                    inactive_frame_interval: None,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| ProbeView(view)),
            );
            (probe, opened)
        };
        let (animated, animated_opened) = open();
        let (_idle, idle_opened) = open();

        // GPUI opens windows from a task.
        cx.spawn(async move |cx| {
            let show = |handle: WindowHandle<ProbeView>,
                        counter: &'static AtomicU32,
                        x: i32,
                        cx: &mut AsyncApp| {
                let (hwnd, refresh) = handle
                    .update(cx, |_, window, cx| {
                        (hwnd(window), window.refresh_interval(cx))
                    })
                    .unwrap();
                unsafe {
                    assert!(
                        SetWindowSubclass(
                            hwnd,
                            Some(count_paints),
                            1,
                            counter as *const _ as usize
                        )
                        .as_bool()
                    );
                    // Shown far off screen, not activated, small enough for a
                    // 1024×768 CI screen: the frame clock serves shown windows.
                    SetWindowPos(
                        hwnd,
                        None,
                        -4000 + x,
                        -4000,
                        160,
                        100,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                    )
                    .unwrap();
                }
                (hwnd, refresh)
            };
            let animated_view = animated_opened.await.unwrap();
            let (animated_hwnd, refresh) = show(animated_view, &ANIMATED_PAINTS, 0, cx);
            let idle_view = idle_opened.await.unwrap();
            let (idle_hwnd, _) = show(idle_view, &IDLE_PAINTS, 400, cx);
            let changes = Rc::new(Cell::new(None::<(WindowVisibility, Instant)>));
            let observed = changes.clone();
            let _visibility = idle_view
                .update(cx, |_, window, _| {
                    window.observe_window_visibility(move |visibility, _, _| {
                        observed.set(Some((visibility, Instant::now())));
                    })
                })
                .unwrap();
            let executor = cx.background_executor().clone();
            let late = Cell::new(Duration::ZERO);
            let wait = |ms| {
                let (asked, time) = (Instant::now(), Duration::from_millis(ms));
                let (timer, late) = (executor.timer(time), &late);
                async move {
                    timer.await;
                    late.set(late.get().max(asked.elapsed().saturating_sub(time)));
                }
            };
            let paints =
                || ANIMATED_PAINTS.load(Ordering::Relaxed) + IDLE_PAINTS.load(Ordering::Relaxed);
            let mut round = 0;
            let readings = loop {
                round += 1;
                late.set(Duration::ZERO);
                changes.set(None);
                let mut readings = Readings {
                    refresh,
                    ..Default::default()
                };
                // Let the first frames and the show settle.
                wait(500).await;

                let (paints_before, renders_before) = (paints(), animated.renders.get());
                wait(600).await;
                readings.idle_paints = paints() - paints_before;
                readings.idle_renders = animated.renders.get() - renders_before;

                let renders_before = animated.renders.get();
                let notified = Instant::now();
                animated_view.update(cx, |_, _, cx| cx.notify()).unwrap();
                wait(250).await;
                if animated.renders.get() > renders_before {
                    readings.notify_latency = animated
                        .last_render
                        .get()
                        .map(|rendered| rendered.saturating_duration_since(notified));
                }

                let idle_before = IDLE_PAINTS.load(Ordering::Relaxed);
                animated.animate.set(true);
                animated_view.update(cx, |_, _, cx| cx.notify()).unwrap();
                let interval = refresh.unwrap_or(Duration::from_micros(16_667));
                while readings.animation_counts < ANIMATION_COUNTS
                    && readings.animation_share < DRAWN_SHARE
                {
                    let (renders_before, started) = (animated.renders.get(), Instant::now());
                    wait(500).await;
                    let expected = started.elapsed().as_secs_f64() / interval.as_secs_f64();
                    let share = f64::from(animated.renders.get() - renders_before) / expected;
                    readings.animation_share = readings.animation_share.max(share);
                    readings.animation_counts += 1;
                }
                animated.animate.set(false);
                readings.neighbour_paints = IDLE_PAINTS.load(Ordering::Relaxed) - idle_before;

                wait(300).await;
                let paints_before = paints();
                wait(600).await;
                readings.paints_after_animation = paints() - paints_before;

                // Both windows are idle now: only a wake makes the clock see the
                // change before its one-second timeout.
                let since = |cloaked: Instant, wanted| {
                    changes.get().and_then(|(visibility, at)| {
                        (visibility == wanted).then(|| at.saturating_duration_since(cloaked))
                    })
                };
                let cloaked = Instant::now();
                set_cloaked(idle_hwnd, true);
                wait(400).await;
                readings.hidden_after_cloak = since(cloaked, WindowVisibility::Hidden);
                let uncloaked = Instant::now();
                set_cloaked(idle_hwnd, false);
                wait(400).await;
                readings.visible_after_uncloak = since(uncloaked, WindowVisibility::Visible);

                // The session locks while an animation runs. Windows leaves the
                // windows visible and uncloaked.
                animated.animate.set(true);
                animated_view.update(cx, |_, _, cx| cx.notify()).unwrap();
                wait(200).await;
                let locked = Instant::now();
                set_desktop_unseen(true);
                // A frame already under way may still finish.
                wait(100).await;
                readings.hidden_after_unseen = since(locked, WindowVisibility::Hidden);
                let (paints_before, renders_before) = (paints(), animated.renders.get());
                for _ in 0..6 {
                    // Samples go on arriving.
                    animated_view.update(cx, |_, _, cx| cx.notify()).unwrap();
                    wait(100).await;
                }
                readings.renders_unseen = animated.renders.get() - renders_before;
                readings.paints_unseen = paints() - paints_before;
                let renders_before = animated.renders.get();
                let returned = Instant::now();
                animated.first_render.set(None);
                set_desktop_unseen(false);
                wait(400).await;
                readings.drawn_after_return = animated
                    .first_render
                    .get()
                    .map(|at| at.saturating_duration_since(returned));
                readings.frames_after_return = animated.renders.get() - renders_before;
                animated.animate.set(false);
                if late.get() < LATE || round == ROUNDS {
                    break readings;
                }
                eprintln!(
                    "round {round}: a wait ended {:?} late: {readings:?}",
                    late.get()
                );
            };

            unsafe {
                let _ = RemoveWindowSubclass(animated_hwnd, Some(count_paints), 1);
                let _ = RemoveWindowSubclass(idle_hwnd, Some(count_paints), 1);
            }
            reported.set(Some(readings));
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let readings = readings.take().expect("the measurement did not finish");
    eprintln!("{readings:?}");
    // The always-running clock painted both windows on every vblank: 36 times
    // each in 0.6 s at 60 Hz, 96 at 160 Hz.
    assert!(
        readings.idle_paints <= 2 && readings.idle_renders == 0,
        "idle windows painted: {readings:?}"
    );
    // A lost wake would leave the request to the clock's one-second
    // device-health timeout.
    assert!(
        readings
            .notify_latency
            .is_some_and(|latency| latency < Duration::from_millis(200)),
        "a notification was drawn late or not at all: {readings:?}"
    );
    // An animation asking for every frame.
    assert!(
        readings.animation_share >= DRAWN_SHARE,
        "the animation drew too few of its frames, {:?} apart: {readings:?}",
        readings.refresh
    );
    assert!(
        readings.neighbour_paints <= 2,
        "an animation woke the idle window beside it: {readings:?}"
    );
    assert!(
        readings.paints_after_animation <= 2,
        "the clock kept painting after the animation ended: {readings:?}"
    );
    let prompt =
        |latency: Option<Duration>| latency.is_some_and(|l| l < Duration::from_millis(200));
    assert!(
        prompt(readings.hidden_after_cloak) && prompt(readings.visible_after_uncloak),
        "a cloaked or uncloaked window was noticed late or not at all: {readings:?}"
    );
    // The animation would have drawn 0.6 s of frames: 36 at 60 Hz.
    assert!(
        prompt(readings.hidden_after_unseen)
            && readings.renders_unseen == 0
            && readings.paints_unseen <= 1,
        "windows were drawn while nobody could see the desktop: {readings:?}"
    );
    assert!(
        prompt(readings.drawn_after_return) && readings.frames_after_return > 5,
        "drawing resumed late or not at all once the desktop returned: {readings:?}"
    );
}
