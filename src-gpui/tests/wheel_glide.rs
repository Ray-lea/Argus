//! Wheel glides of the vendored GPUI (`smooth_scroll` in its div.rs) at a
//! fractional scale factor, where a scroller's far edge can lie between
//! device pixels and snapping can fall on either side of the limit.
use gpui_test::{
    AppContext, Context, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement, Styled,
    TestAppContext, TouchPhase, UniformListScrollHandle, VisualTestContext, Window, div, point, px,
    uniform_list,
};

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
    // Past the longest glide (200 ms), the last step lands on the target.
    std::thread::sleep(std::time::Duration::from_millis(250));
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
        std::thread::sleep(std::time::Duration::from_millis(250));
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
    /// one (200 ms), lands it.
    fn settle(&mut self) {
        for wait in [0, 250] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            self.cx
                .update_window(self.window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .unwrap();
        }
    }

    fn notch(&mut self, pages: f32) -> f32 {
        let mut visual = VisualTestContext::from_window(self.window.into(), &self.cx);
        visual.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pages(point(0., pages)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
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
    let pages = ScrollDelta::Pages(point(0., -1.));
    assert!(!pages.precise());
    assert_eq!(pages.pixel_delta(px(20.)), point(px(0.), px(-60.)));
    assert_eq!(
        pages.pixel_delta_in(px(20.), gpui_test::size(px(300.), px(400.)), 1.),
        point(px(0.), px(-350.))
    );
    let summed = ScrollDelta::Pages(point(0., -1.)).coalesce(pages);
    assert!(matches!(summed, ScrollDelta::Pages(p) if p.y == -2.));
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

#[test]
fn cancel_glide_and_set_offset_stop_running_glide_immediately() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 3_000.,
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
    assert_eq!(scroll.offset(), point(px(0.), px(0.)));

    // 1. Explicit `cancel_glide` at the edge stops a newly started glide before
    //    its first advance frame so subsequent frames stay at the edge.
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert!(scroll.gliding());
    assert!(scroll.wheel_target().y < px(0.));
    scroll.cancel_glide();
    assert!(!scroll.gliding());
    assert_eq!(scroll.wheel_target(), point(px(0.), px(0.)));
    std::thread::sleep(std::time::Duration::from_millis(20));
    frame(&mut cx);
    assert_eq!(scroll.offset(), point(px(0.), px(0.)));

    // 2. Writing the same offset via `set_offset` at the edge (as a clamped
    //    gesture or scrollbar drag returning to its start does) also cancels
    //    the glide instead of letting `advance` keep running it.
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert!(scroll.gliding());
    let current = scroll.offset();
    scroll.set_offset(current);
    assert!(!scroll.gliding());
    assert_eq!(scroll.wheel_target(), current);
    std::thread::sleep(std::time::Duration::from_millis(20));
    frame(&mut cx);
    assert_eq!(scroll.offset(), current);

    // 3. Writing a different offset via `set_offset` clears `gliding()` and
    //    `wheel_target()` immediately, before the next prepaint.
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    assert!(scroll.gliding());
    let direct = point(px(0.), px(-24.));
    scroll.set_offset(direct);
    assert!(!scroll.gliding());
    assert_eq!(scroll.wheel_target(), direct);
    std::thread::sleep(std::time::Duration::from_millis(20));
    frame(&mut cx);
    assert_eq!(scroll.offset(), direct);
}
