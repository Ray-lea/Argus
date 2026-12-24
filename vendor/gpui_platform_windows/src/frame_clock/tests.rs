use super::{
    ClockDriver, ClockTick, CompositorClockGuard, DECAY_CLEAN_TICKS, FrameDemand, FrameWake,
    remaining_refresh_sleep,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};

fn window() -> (Arc<FrameWake>, FrameDemand) {
    let clock = Arc::new(FrameWake::default());
    (clock.clone(), FrameDemand::new(clock))
}

#[test]
fn animation_posts_coalesce_and_never_replace_an_in_flight_paint() {
    let (_, window) = window();
    assert!(!window.post_frame(|| false));
    assert!(!window.take_posted());
    assert!(window.post_frame(|| true));
    assert!(window.post_frame(|| panic!("duplicate frame")));
    assert!(window.take_posted());
    assert!(!window.take_posted());
    {
        let _guard = window.paint();
        assert!(!window.post_frame(|| panic!("painting")));
        assert!(!window.take_posted());
    }
    assert!(window.post_frame(|| true));
    assert!(window.take_posted());
}

#[test]
fn a_posted_frame_refused_by_a_hidden_window_keeps_its_demand() {
    let (_, window) = window();
    let post = |window: &FrameDemand| {
        window.request();
        assert!(window.take_at_vblank());
        assert!(window.post_frame(|| true));
        assert!(!window.is_pending());
    };
    post(&window);
    assert!(window.accept_posted(|| true));
    assert!(!window.is_pending());
    post(&window);
    assert!(!window.accept_posted(|| false));
    assert!(window.is_pending());
    assert!(window.take_at_vblank());
    // Another draw has taken the frame: nothing is left to ask for.
    post(&window);
    assert!(window.take_posted());
    assert!(!window.accept_posted(|| panic!("already drawn")));
    assert!(!window.is_pending());
}

#[test]
fn visibility_change_before_wait_is_not_lost() {
    let wake = FrameWake::default();
    let epoch = wake.epoch();
    wake.wake();
    assert!(wake.wait_since(epoch, &AtomicBool::new(false), Duration::from_secs(1)));
}

#[test]
fn idle_wait_wakes_on_restore_and_stop() {
    for stopping in [false, true] {
        let wake = Arc::new(FrameWake::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = {
            let wake = wake.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                let epoch = wake.epoch();
                ready_tx.send(()).unwrap();
                done_tx
                    .send(wake.wait_since(epoch, &stop, Duration::from_secs(5)))
                    .unwrap();
            })
        };
        ready_rx.recv().unwrap();
        assert!(done_rx.try_recv().is_err());
        if stopping {
            stop.store(true, Ordering::Release);
        }
        wake.wake();
        assert!(done_rx.recv_timeout(Duration::from_secs(5)).unwrap());
        worker.join().unwrap();
    }
}

#[test]
fn an_idle_clock_still_checks_device_health_after_its_timeout() {
    let wake = FrameWake::default();
    assert!(!wake.wait_since(
        wake.epoch(),
        &AtomicBool::new(false),
        Duration::from_millis(10)
    ));
}

#[test]
fn a_window_without_demand_leaves_the_clock_idle() {
    let (clock, window) = window();
    let epoch = clock.epoch();
    assert!(!window.is_pending());
    assert!(!window.take_at_vblank());
    assert_eq!(clock.epoch(), epoch);
}

#[test]
fn a_request_is_served_by_the_next_vblank_alone() {
    let (clock, window) = window();
    let epoch = clock.epoch();
    // GPUI repeats requests (frame waker, `schedule_frame`): one wake.
    window.request();
    window.request();
    assert_eq!(clock.epoch(), epoch.wrapping_add(1));
    assert!(window.is_pending());
    assert!(window.take_at_vblank());
    assert!(!window.is_pending());
    assert!(!window.take_at_vblank());
}

#[test]
fn a_request_before_the_clock_waits_is_not_lost() {
    let (clock, window) = window();
    // The clock reads the epoch, then finds no demand...
    let epoch = clock.epoch();
    assert!(!window.is_pending());
    // ...and the window asks for a frame before the clock waits.
    window.request();
    assert!(clock.wait_since(epoch, &AtomicBool::new(false), Duration::from_secs(5)));
    assert!(window.take_at_vblank());
}

#[test]
fn a_request_wakes_a_waiting_clock_at_once() {
    let (clock, window) = window();
    let (ready_tx, ready_rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let epoch = clock.epoch();
        ready_tx.send(()).unwrap();
        let waited = Instant::now();
        let woken = clock.wait_since(epoch, &AtomicBool::new(false), Duration::from_secs(10));
        (woken, waited.elapsed())
    });
    ready_rx.recv().unwrap();
    window.request();
    let (woken, waited) = worker.join().unwrap();
    assert!(woken, "the clock waited for its timeout");
    assert!(
        waited < Duration::from_secs(5),
        "the clock woke after {waited:?}"
    );
    assert!(window.take_at_vblank());
}

#[test]
fn a_paint_wakes_the_clock_and_each_vblank_during_it_invalidates_the_window() {
    let (clock, window) = window();
    let epoch = clock.epoch();
    {
        let _painting = window.paint();
        // The clock watches the vblanks during a paint it did not start.
        assert_eq!(clock.epoch(), epoch.wrapping_add(1));
        assert!(window.is_pending());
        // Overrunning frames: every vblank during the paint leaves an
        // invalidation behind, so the next frame follows at once.
        assert!(window.take_at_vblank());
        assert!(window.take_at_vblank());
    }
    assert!(!window.is_pending());
    assert!(!window.take_at_vblank());
}

#[test]
fn a_request_made_while_painting_outlives_the_paint() {
    let (_clock, window) = window();
    {
        let _painting = window.paint();
        // An animation step scheduled during the draw.
        window.request();
    }
    assert!(window.is_pending());
    assert!(window.take_at_vblank());
    assert!(!window.is_pending());
}

#[test]
fn multi_vblank_requests_count_down_and_yield_to_immediate_requests() {
    let (clock, window) = window();
    let epoch = clock.epoch();
    window.request_after_vblanks(3);
    assert_eq!(clock.epoch(), epoch.wrapping_add(1));
    assert!(window.is_pending());
    assert!(!window.take_at_vblank());
    assert!(window.is_pending());
    assert!(!window.take_at_vblank());
    assert!(window.is_pending());
    assert!(window.take_at_vblank());
    assert!(!window.is_pending());

    // An immediate request upgrades a deferred multi-vblank wait to the next vblank,
    // and a later deferred request never pushes it back out.
    window.request_after_vblanks(4);
    window.request();
    window.request_after_vblanks(4);
    assert!(window.take_at_vblank());
    assert!(!window.is_pending());
}

#[test]
fn compositor_clock_timeout_scales_with_refresh_interval_and_respects_bounds() {
    assert_eq!(
        CompositorClockGuard::new(Duration::from_micros(6_060)).timeout_ms(),
        36
    );
    assert_eq!(
        CompositorClockGuard::new(Duration::from_micros(16_666)).timeout_ms(),
        36
    );
    assert_eq!(
        CompositorClockGuard::new(Duration::from_micros(33_333)).timeout_ms(),
        66
    );
    assert_eq!(
        CompositorClockGuard::new(Duration::from_secs(1)).timeout_ms(),
        100
    );
}

#[test]
fn compositor_clock_retires_across_idle_wake_stalls_and_forgives_isolated_hiccups() {
    // A single transient timeout forgiven after sustained clean ticks does not retire.
    let transient = CompositorClockGuard::new(Duration::from_millis(8));
    assert_eq!(
        transient.record_status(WAIT_TIMEOUT.0),
        (ClockTick::LocalSchedule, false)
    );
    assert!(!transient.is_retired());
    for _ in 0..DECAY_CLEAN_TICKS {
        assert_eq!(
            transient.record_status(WAIT_OBJECT_0.0),
            (ClockTick::Native, false)
        );
    }
    assert_eq!(
        transient.record_status(WAIT_TIMEOUT.0),
        (ClockTick::LocalSchedule, false)
    );
    assert!(!transient.is_retired());

    // Under windowed VRR, an idle wake can time out, wake DWM for a handful of
    // frames once Present1 runs, then time out again on the next scroll: retire.
    let vrr = CompositorClockGuard::new(Duration::from_millis(8));
    assert_eq!(
        vrr.record_status(WAIT_TIMEOUT.0),
        (ClockTick::LocalSchedule, false)
    );
    for _ in 0..24 {
        assert_eq!(
            vrr.record_status(WAIT_OBJECT_0.0),
            (ClockTick::Native, false)
        );
    }
    assert_eq!(
        vrr.record_status(WAIT_TIMEOUT.0),
        (ClockTick::LocalSchedule, true)
    );
    assert!(vrr.is_retired());
}

#[test]
fn remaining_sleep_skips_extra_delay_after_timeout_and_paces_early_returns() {
    let interval = Duration::from_micros(8_333);
    assert_eq!(
        remaining_refresh_sleep(interval, Duration::from_millis(36)),
        None
    );
    assert_eq!(remaining_refresh_sleep(interval, interval), None);
    assert_eq!(
        remaining_refresh_sleep(interval, Duration::from_micros(333)),
        Some(Duration::from_millis(8))
    );
}

#[test]
fn clock_driver_retires_stalled_compositor_to_dwm_flush_without_retiring_occlusion() {
    const STATUS_GRAPHICS_PRESENT_OCCLUDED: u32 = 0xC01E_05A6;
    let occluded = ClockDriver::new(
        Duration::ZERO,
        Some(Box::new(|_| STATUS_GRAPHICS_PRESENT_OCCLUDED)),
        Box::new(|| unreachable!("occlusion must not retire compositor clock")),
        false,
    );
    for _ in 0..8 {
        assert_eq!(
            occluded.wait(Duration::from_millis(1)).0,
            ClockTick::LocalSchedule
        );
    }

    let compositor_calls = Rc::new(Cell::new(0u32));
    let flush_calls = Rc::new(Cell::new(0u32));
    let compositor_seen = compositor_calls.clone();
    let flush_seen = flush_calls.clone();
    let driver = ClockDriver::new(
        Duration::from_millis(8),
        Some(Box::new(move |timeout_ms| {
            assert_eq!(timeout_ms, 36);
            compositor_seen.set(compositor_seen.get() + 1);
            std::thread::sleep(Duration::from_millis(10));
            WAIT_TIMEOUT.0
        })),
        Box::new(move || {
            flush_seen.set(flush_seen.get() + 1);
            std::thread::sleep(Duration::from_millis(2));
            true
        }),
        false,
    );

    assert_eq!(
        driver.wait(Duration::from_millis(1)).0,
        ClockTick::LocalSchedule
    );
    assert_eq!((compositor_calls.get(), flush_calls.get()), (1, 0));
    assert_eq!(
        driver.wait(Duration::from_millis(1)).0,
        ClockTick::LocalSchedule
    );
    assert_eq!((compositor_calls.get(), flush_calls.get()), (2, 0));
    // Once retired, subsequent waits bypass the stalled compositor clock and use DwmFlush.
    assert_eq!(driver.wait(Duration::from_millis(1)).0, ClockTick::Native);
    assert_eq!((compositor_calls.get(), flush_calls.get()), (2, 1));
}
