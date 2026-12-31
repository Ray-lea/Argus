//! Wheel glides of the vendored GPUI (`smooth_scroll` in its div.rs): their
//! curves, and glides at a fractional scale factor, where a scroller's far
//! edge can lie between device pixels and snapping can fall on either side
//! of the limit.
use gpui_test::{
    AppContext, Context, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement, Styled,
    TestAppContext, TouchPhase, UniformListScrollHandle, VisualTestContext, Window, div, point, px,
    smooth_scroll::{self, Motion, WheelCurve},
    uniform_list,
};
use std::time::{Duration, Instant};

/// Past the longest glide of the curve new glides take, with a margin for
/// the frame that lands it.
fn past_longest() -> Duration {
    smooth_scroll::curve().longest() + Duration::from_millis(50)
}

const REST: Motion = Motion {
    rate: 0.,
    accel: 0.,
};

/// Where `notches` of 100 px each, at their times (seconds), have taken the
/// spring by `t`, with its velocity: the sum of each notch's own motion.
fn notches_at(notches: &[f32], t: f32) -> (f32, f32) {
    notches
        .iter()
        .filter(|&&at| at <= t)
        .map(|&at| WheelCurve::Spring.progress(REST, f32::INFINITY, t - at))
        .fold((0., 0.), |(p, v), (y, motion)| {
            (p + 100. * y, v + 100. * motion.rate)
        })
}

#[test]
fn spring_glides_settle_in_a_time_that_barely_grows_with_the_distance() {
    let spring = |distance: f32| WheelCurve::Spring.duration(distance, REST);
    // A notch: within half a pixel of its end at 170 ms, inside the 200 ms
    // WebKit gives an animated scroll.
    assert!((0.16..0.18).contains(&spring(100.)), "{}", spring(100.));
    assert_eq!(spring(-100.), spring(100.));
    // Ten times as far takes only a fifth longer.
    assert!((0.2..0.23).contains(&spring(1000.)), "{}", spring(1000.));
    assert!(spring(100_000.) < 0.35, "{}", spring(100_000.));
    // Past anything a scroller holds, the segment still ends.
    assert_eq!(spring(1e12), 0.4);
    assert_eq!(WheelCurve::Spring.longest(), Duration::from_millis(400));
    // Less than the settling distance lands at once.
    assert_eq!(spring(0.4), 0.);
    assert_eq!(smooth_scroll::curve(), WheelCurve::Spring);
}

/// Issue 582: with reduced motion a segment takes no time at all, whatever
/// its distance or the motion it would carry.
#[test]
fn immediate_segments_end_where_they_start() {
    for distance in [0.4, 100., -100., 1e6] {
        assert_eq!(WheelCurve::Immediate.duration(distance, REST), 0.);
    }
    let moving = Motion {
        rate: 12.,
        accel: -300.,
    };
    assert_eq!(WheelCurve::Immediate.duration(100., moving), 0.);
    assert_eq!(WheelCurve::Immediate.longest(), Duration::ZERO);
    let (y, end) = WheelCurve::Immediate.progress(moving, 0., 0.);
    assert_eq!((y, end), (1., REST));
}

#[test]
fn a_notch_starts_at_once_without_a_jolt_and_eases_out() {
    let at = |t: f32| WheelCurve::Spring.progress(REST, f32::INFINITY, t);
    // From rest, with neither velocity nor acceleration: no jolt.
    let (y, start) = at(0.);
    assert_eq!((y, start.rate, start.accel), (0., 0., 0.));
    // Yet it moves at once: 6 px of 100 in the first 16 ms.
    assert!((0.05..0.07).contains(&at(0.016).0), "{}", at(0.016).0);
    // Fastest at 2/ω, about 36 ms in, at 1,500 px/s for 100 px.
    let peak = at(2. / smooth_scroll::SPRING_OMEGA).1.rate;
    assert!((14.5..15.5).contains(&peak), "{peak}");
    assert!(at(0.02).1.rate < peak && at(0.06).1.rate < peak);
    // Then it eases out: half the way at 49 ms, 99 % at 155 ms.
    assert!((0.47..0.53).contains(&at(0.049).0), "{}", at(0.049).0);
    assert!(at(0.155).0 > 0.99);
}

#[test]
fn the_spring_rises_monotonically_to_its_end_with_the_motion_it_carries() {
    // The motion a glide has 25 ms into a notch, carried into a segment
    // toward a second notch's target: velocity and acceleration over the
    // segment's distance.
    let (p, v) = notches_at(&[0.], 0.025);
    let (_, motion) = WheelCurve::Spring.progress(REST, f32::INFINITY, 0.025);
    let carried = Motion {
        rate: v / (200. - p),
        accel: 100. * motion.accel / (200. - p),
    };
    let decelerating = Motion {
        rate: 3.,
        accel: -200.,
    };
    let curve = WheelCurve::Spring;
    for motion in [REST, carried, decelerating] {
        let duration = curve.duration(100., motion);
        assert_eq!(curve.progress(motion, duration, 0.).0, 0.);
        assert_eq!(curve.progress(motion, duration, duration).0, 1.);
        let mut prev = 0f32;
        for step in 0..=400 {
            let t = duration * step as f32 / 400.;
            let (y, at) = curve.progress(motion, duration, t);
            assert!(
                y + 1e-5 >= prev && y <= 1.,
                "the spring went back or past its end: {y} after {prev} at {t}, {motion:?}"
            );
            assert!(at.rate >= -1e-3, "the spring reversed at {t}, {motion:?}");
            prev = y;
        }
    }
}

#[test]
fn the_spring_starts_with_the_motion_it_carries() {
    // A retargeted glide keeps its velocity and its acceleration: neither
    // jumps.
    let motion = Motion {
        rate: 4.,
        accel: -150.,
    };
    let (_, start) = WheelCurve::Spring.progress(motion, 1., 0.);
    assert!((start.rate - 4.).abs() < 1e-4 && (start.accel + 150.).abs() < 1e-2);
}

#[test]
fn a_notch_during_a_glide_adds_its_own_motion_to_it() {
    // The glide toward the extended target, carrying the glide's motion,
    // goes where the two notches would each have gone on their own.
    let turn = 0.03;
    let (p, v) = notches_at(&[0.], turn);
    let (_, motion) = WheelCurve::Spring.progress(REST, f32::INFINITY, turn);
    let distance = 200. - p;
    let carried = Motion {
        rate: v / distance,
        accel: 100. * motion.accel / distance,
    };
    let duration = WheelCurve::Spring.duration(distance, carried);
    for step in 0..=60 {
        let t = turn + 0.005 * step as f32;
        let chained = p + distance * WheelCurve::Spring.progress(carried, duration, t - turn).0;
        let (summed, _) = notches_at(&[0., turn], t);
        assert!(
            (chained - summed).abs() < 0.5,
            "at {t}: the chained glide is at {chained}, the two notches at {summed}"
        );
    }
}

#[test]
fn a_quickly_turned_wheel_scrolls_at_an_even_speed_and_stops_soon_after() {
    // Twenty notches 30 ms apart: over the last interval the speed varies
    // by less than a tenth, where a curve restarted at each notch dips.
    let notches: Vec<f32> = (0..20).map(|i| 0.03 * i as f32).collect();
    let last = *notches.last().unwrap();
    let speeds: Vec<f32> = (0..30)
        .map(|ms| notches_at(&notches, last - 0.03 + ms as f32 / 1000.).1)
        .collect();
    let (low, high) = speeds.iter().fold((f32::MAX, 0f32), |(low, high), &v| {
        (low.min(v), high.max(v))
    });
    assert!(high / low < 1.1, "{low}..{high} px/s");
    // Within a pixel of the end 0.2 s after the last notch, however long
    // the wheel turned.
    let (end, _) = notches_at(&notches, last + 0.2);
    assert!(2000. - end < 1., "{} px short", 2000. - end);
}

/// A 50 px box with content specified in device pixels at 1.5x.
struct Tall {
    scroll: ScrollHandle,
    content_pixels: f32,
}
impl Render for Tall {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("list")
                .h(px(50.))
                .w(px(100.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().w_full().h(px(self.content_pixels / 1.5))),
        )
    }
}

#[test]
fn a_wheel_glide_leaves_a_bottom_edge_between_device_pixels() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 254.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    cx.update_window(window.into(), |_, window, _| window.set_scale_factor(1.5))
        .unwrap();
    frame(&mut cx);
    let max = scroll.max_offset().y;
    assert!(
        (f32::from(max) * 1.5).fract().abs() > 1e-3,
        "the bottom edge {max:?} lies on a device pixel; the case needs one between them"
    );
    scroll.set_offset(point(px(0.), -max));
    frame(&mut cx);
    assert_eq!(scroll.offset().y, -max);

    // A notch up, through the scroller's own wheel listener. Its first steps
    // barely move and snap past the edge; they must not end the glide.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_event(ScrollEvent {
        position: point(px(50.), px(25.)),
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    for _ in 0..3 {
        frame(&mut cx);
        assert!(scroll.offset().y >= -max, "a step went past the edge");
    }
    // Past the longest glide, the last step lands on the target.
    std::thread::sleep(past_longest());
    frame(&mut cx);
    let target = -max + px(100.);
    assert!(
        (scroll.offset().y - target).abs() < px(1.),
        "the glide up from the bottom stopped at {:?}, not near {target:?}",
        scroll.offset().y
    );
}

#[test]
fn a_glide_reaches_the_edge_even_when_snapping_would_stop_short() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 253.,
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.set_scale_factor(1.5);
        window.refresh();
        window.draw(cx).clear(cx);
        let end = -scroll.max_offset().y;
        assert!(window.pixel_snap(end) > end);
        assert!(scroll.scroll_by_lines(point(0., -30.)));
        window.refresh();
        window.draw(cx).clear(cx);
        std::thread::sleep(past_longest());
        window.refresh();
        window.draw(cx).clear(cx);
        assert_eq!(scroll.offset().y, end);
        // The next notch can now go to the surrounding scroller.
        assert!(!scroll.scroll_by_lines(point(0., -3.)));
    })
    .unwrap();
}

/// A box `height` px tall over 2000 px of content.
struct Page {
    scroll: ScrollHandle,
    height: f32,
}
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("page")
                .h(px(self.height))
                .w(px(100.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().w_full().h(px(2000.))),
        )
    }
}

/// Wheel notches over a [`Page`] at a scale factor, each glide run to its end.
struct Paging {
    cx: TestAppContext,
    window: gpui_test::WindowHandle<Page>,
    scroll: ScrollHandle,
}
impl Paging {
    fn new(height: f32, scale_factor: f32) -> Self {
        let mut cx = TestAppContext::single();
        let scroll = ScrollHandle::new();
        let window = cx.add_window({
            let scroll = scroll.clone();
            move |_, _| Page { scroll, height }
        });
        cx.update_window(window.into(), |_, window, _| {
            window.set_scale_factor(scale_factor)
        })
        .unwrap();
        let mut paging = Self { cx, window, scroll };
        paging.settle();
        paging
    }

    /// Two frames: the first starts a glide, the second, past the longest
    /// one, lands it.
    fn settle(&mut self) {
        for wait in [Duration::ZERO, past_longest()] {
            std::thread::sleep(wait);
            self.frame();
        }
    }

    fn frame(&mut self) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    /// A notch of `lines` through the scroller's own wheel listener. The
    /// simulated event draws the frame that starts the glide.
    fn wheel(&mut self, lines: f32) {
        let mut visual = VisualTestContext::from_window(self.window.into(), &self.cx);
        visual.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Lines(point(0., lines)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
    }

    fn notch(&mut self, pages: f32) -> f32 {
        let mut visual = VisualTestContext::from_window(self.window.into(), &self.cx);
        visual.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            ..ScrollEvent::page_wheel(point(0., pages))
        });
        self.settle();
        f32::from(self.scroll.offset().y)
    }
}

/// Issue 256: under "one screen at a time" a notch jumped to the end.
#[test]
fn a_page_notch_glides_by_most_of_the_scrollers_height() {
    let mut paging = Paging::new(200., 1.);
    // 87.5% of the box, as Chromium pages.
    assert_eq!(paging.notch(-1.), -175.);
    assert_eq!(paging.notch(-2.), -525.);
    assert_eq!(paging.notch(3.), 0.);

    // A scroller driven through its handle (the tables) pages by its own size.
    let scroll = paging.scroll.clone();
    paging
        .cx
        .update_window(paging.window.into(), |_, window, _| {
            assert!(scroll.scroll_by_pages(point(0., -1.), window.scale_factor()));
        })
        .unwrap();
    paging.settle();
    assert_eq!(scroll.offset().y, px(-175.));
}

/// A notch from rest is past half of its 100 px at 50 ms and still easing
/// out at 120 ms, then lands on its target.
#[test]
fn a_notch_glides_from_rest_and_eases_out_to_its_target() {
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    let start = Instant::now();
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    std::thread::sleep(Duration::from_millis(50));
    paging.frame();
    let moved = -f32::from(scroll.offset().y);
    // Later frames only add to it: at 50 ms the spring is at 52 px.
    assert!(moved >= 45., "50 ms into the notch it moved {moved} px");
    if start.elapsed() < Duration::from_millis(120) {
        assert!(moved < 100., "the notch ended without easing out");
    }
    paging.settle();
    assert_eq!(scroll.offset().y, px(-100.));
}

/// Reduced motion for the length of a test, put back even when it fails.
struct ReducedMotion;
impl ReducedMotion {
    fn new() -> Self {
        smooth_scroll::set_curve(WheelCurve::Immediate);
        Self
    }
}
impl Drop for ReducedMotion {
    fn drop(&mut self) {
        smooth_scroll::set_curve(WheelCurve::Spring);
    }
}

/// A glide keeps the curve it started with: one running when motion is
/// reduced goes on gliding, and the next notch lands in the next frame.
#[test]
fn glides_take_the_curve_set_when_they_start() {
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    let start = Instant::now();
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    paging.frame();
    let _reduced = ReducedMotion::new();
    paging.frame();
    if start.elapsed() < Duration::from_millis(100) {
        assert!(
            scroll.gliding(),
            "the spring's glide stopped with the curve"
        );
        assert!(scroll.offset().y > px(-100.), "the spring's glide jumped");
    }
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    paging.frame();
    assert_eq!(scroll.offset().y, px(-200.));
    assert!(!scroll.gliding());
}

/// Issue 582: with reduced motion a notch, through the scroller's own
/// listener or its handle (the tables), a page and a glide to an offset
/// (the tables' page keys) each land in the next frame, where the scroller
/// stops gliding.
#[test]
fn with_reduced_motion_scrolling_lands_in_the_next_frame() {
    let _reduced = ReducedMotion::new();
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    paging.wheel(-3.);
    paging.frame();
    assert_eq!(scroll.offset().y, px(-100.));
    assert!(!scroll.gliding());
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    paging.frame();
    assert_eq!(scroll.offset().y, px(-200.));
    paging
        .cx
        .update_window(paging.window.into(), |_, window, _| {
            assert!(scroll.scroll_by_pages(point(0., -1.), window.scale_factor()));
        })
        .unwrap();
    paging.frame();
    assert_eq!(scroll.offset().y, px(-375.));
    assert!(scroll.glide_to(point(px(0.), px(-1000.))));
    paging.frame();
    assert_eq!(scroll.offset().y, px(-1000.));
    assert!(!scroll.gliding());
}

/// Notches that come before the next frame add up. One turned back starts
/// from where the content shows, as it does during a glide. (A simulated
/// wheel event draws a frame of its own; the handle does not.)
#[test]
fn with_reduced_motion_notches_before_a_frame_add_up() {
    let _reduced = ReducedMotion::new();
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert_eq!(scroll.offset().y, px(0.));
    assert_eq!(scroll.wheel_target().y, px(-200.));
    paging.frame();
    assert_eq!(scroll.offset().y, px(-200.));
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert!(scroll.scroll_by_lines(point(0., 3.)));
    paging.frame();
    assert_eq!(scroll.offset().y, px(-100.));
}

/// At 150 % the far edge lies between device pixels: reduced motion lands on
/// it exactly, so that the next notch goes on to the scroller around.
#[test]
fn with_reduced_motion_a_notch_lands_exactly_on_an_edge_between_device_pixels() {
    let _reduced = ReducedMotion::new();
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 253.,
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.set_scale_factor(1.5);
        window.refresh();
        window.draw(cx).clear(cx);
        let end = -scroll.max_offset().y;
        assert!(window.pixel_snap(end) > end);
        assert!(scroll.scroll_by_lines(point(0., -30.)));
        window.refresh();
        window.draw(cx).clear(cx);
        assert_eq!(scroll.offset().y, end);
        assert!(!scroll.scroll_by_lines(point(0., -3.)));
    })
    .unwrap();
}

/// At 125 % a page of a box 251 device pixels tall (219.625 of them) is cut
/// to 219: a glide lands on whole device pixels, and two pages back up from
/// two pages down stopped a device pixel short of the top.
#[test]
fn paging_down_and_back_up_returns_to_the_top_at_a_fractional_scale() {
    let mut paging = Paging::new(251. / 1.25, 1.25);
    paging.notch(-1.);
    let down = paging.notch(-1.);
    assert!(
        (down + 2. * 219. / 1.25).abs() < 1e-3,
        "two pages down: {down}"
    );
    assert_eq!(paging.notch(2.), 0.);
}

#[test]
fn a_page_counts_as_the_default_notch_where_the_extent_is_unknown() {
    let mut pages = ScrollEvent::page_wheel(point(0., -1.));
    assert!(!pages.delta.precise());
    assert_eq!(pages.delta.pixel_delta(px(20.)), point(px(0.), px(-60.)));
    assert_eq!(
        pages.pixel_delta_in(px(20.), gpui_test::size(px(300.), px(400.)), 1.),
        point(px(0.), px(-350.))
    );
    pages.delta = pages.delta.coalesce(pages.delta);
    assert_eq!(pages.page_delta(), Some(point(0., -2.)));
    pages.delta = pages
        .delta
        .coalesce(ScrollEvent::page_wheel(point(0., 0.25)).delta);
    assert_eq!(pages.page_delta(), Some(point(0., 0.25)));
}

#[test]
fn uniform_list_uses_the_scroll_handles_bottom_edge() {
    struct Rows(UniformListScrollHandle);
    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                uniform_list("rows", 12, |range, _, _| {
                    range.map(|_| div().h(px(30.))).collect()
                })
                .track_scroll(&self.0)
                .w(px(100.))
                .h(px(398. / 1.5)),
            )
        }
    }

    let mut cx = TestAppContext::single();
    let rows = UniformListScrollHandle::new();
    let scroll = rows.0.borrow().base_handle.clone();
    let window = cx.add_window(|_, _| Rows(rows.clone()));
    cx.update_window(window.into(), |_, window, cx| {
        window.set_scale_factor(1.5);
        // The last row and the scrollbar must agree where a glide starts.
        scroll.scroll_to_bottom();
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(scroll.max_offset().y > px(90.));
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        assert_eq!(rows.is_scrolled_to_end(), Some(true));
    })
    .unwrap();
}

#[test]
fn reversing_during_fast_downward_glide_moves_up_immediately_without_whip() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 30_000.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    cx.update_window(window.into(), |_, window, _| window.set_scale_factor(1.25))
        .unwrap();
    frame(&mut cx);

    // Build up high downward velocity and unconsumed target wind-up.
    for _ in 0..8 {
        for _ in 0..4 {
            assert!(scroll.scroll_by_lines(point(0., -3.)));
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
        frame(&mut cx);
    }
    let at_turn = scroll.offset().y;
    let windup_before = scroll.wheel_target().y;
    assert!(
        windup_before < at_turn - px(500.),
        "expected unconsumed downward travel: offset={at_turn:?}, target={windup_before:?}"
    );

    // Reverse upward mid-flight: unconsumed downward wind-up is dropped immediately,
    // and every subsequent frame moves strictly upward without whipping downward.
    assert!(scroll.scroll_by_lines(point(0., 3.)));
    let reversed_target = scroll.wheel_target().y;
    assert!(
        reversed_target > at_turn,
        "reversal target {reversed_target:?} did not move above {at_turn:?}"
    );
    let mut prev = at_turn;
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(6));
        frame(&mut cx);
        let y = scroll.offset().y;
        assert!(
            y >= prev - px(0.01) && y <= reversed_target + px(1.),
            "reversal whipped or overshot: prev={prev:?}, now={y:?}, target={reversed_target:?}"
        );
        prev = y;
    }
}

#[test]
fn div_wheel_reversal_mid_glide_discards_windup_and_stays_monotonic() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 30_000.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    frame(&mut cx);
    // From the middle: the reversed notch must not run into the top, which
    // a curve that starts slowly from rest leaves close by.
    scroll.set_offset(point(px(0.), px(-10_000.)));
    frame(&mut cx);
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    for _ in 0..6 {
        for _ in 0..3 {
            visual.simulate_event(ScrollEvent {
                position: point(px(50.), px(25.)),
                delta: ScrollDelta::Lines(point(0., -3.)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
        frame(&mut cx);
    }
    let at_turn = scroll.offset().y;
    assert!(scroll.wheel_target().y < at_turn - px(300.));

    // Input can arrive between paints. The last frame is still on screen.
    std::thread::sleep(std::time::Duration::from_millis(20));
    visual.simulate_event(ScrollEvent {
        position: point(px(50.), px(25.)),
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    let target = scroll.wheel_target().y;
    assert!(
        (target - at_turn - px(100.)).abs() < px(0.01),
        "reversed notch did not start at the last paint: offset={at_turn:?}, target={target:?}"
    );
    let mut prev = at_turn;
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(8));
        frame(&mut cx);
        let y = scroll.offset().y;
        assert!(
            y >= prev - px(0.01) && y <= target + px(1.),
            "div wheel reversal moved backwards or overshot: prev={prev:?}, now={y:?}, target={target:?}"
        );
        prev = y;
    }
}
