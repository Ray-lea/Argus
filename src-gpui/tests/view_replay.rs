//! The vendored GPUI's view cache and interaction redraws, as the interface
//! relies on them: a region stays replayable after the view around it was
//! replayed whole, and a hover that only fills an element draws no view again
//! where an element around it allows that.
use gpui_test::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    StatefulInteractiveElement, StyleRefinement, Styled, TestAppContext, VisualTestContext, Window,
    div, point, px, rgb,
};
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn a_cached_composition_overlay_replays_at_its_current_draw_order() {
    use gpui_test::OverlayFade;
    use std::time::{Duration, Instant};
    struct Overlay(Rc<Cell<usize>>, OverlayFade);
    impl Render for Overlay {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            let fade = self.1;
            gpui_test::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    window.paint_fading_overlay(bounds, rgb(0x667788).into(), fade);
                },
            )
            .size_full()
        }
    }

    struct Page {
        fills: usize,
        overlay: Entity<Overlay>,
    }
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .children((0..self.fills).map(|_| {
                    // Ordinary overlapping quads can share an order. Reserve each
                    // fill so adding one actually moves the overlay boundary.
                    gpui_test::canvas(
                        |_, _, _| {},
                        |bounds, _, window, _| {
                            window.paint_reserved_layer(bounds, |window| {
                                window.paint_quad(gpui_test::fill(bounds, rgb(0x223344)));
                            });
                        },
                    )
                    .absolute()
                    .inset_0()
                }))
                .child(
                    self.overlay
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
        }
    }

    fn boundary(window: &Window, count: usize, fade: OverlayFade) -> (u32, f32) {
        let scene = window.rendered_scene();
        let order = scene.composition_overlay.expect("visible overlay");
        assert_eq!(scene.overlay_fade, Some((fade, rgb(0x667788).into())));
        let mut below = 0;
        let mut alpha = None;
        for quad in &scene.quads {
            if quad.background.as_solid() == Some(rgb(0x223344).into()) {
                assert!(quad.order < order);
                below += 1;
            } else if quad.order == order {
                let color = quad.background.as_solid().unwrap();
                assert_eq!(color, gpui_test::Hsla::from(rgb(0x667788)).opacity(color.a));
                assert!(alpha.replace(color.a).is_none());
            }
        }
        assert_eq!(below, count);
        (order, alpha.expect("replayed fill"))
    }

    let mut cx = TestAppContext::single();
    let renders = Rc::new(Cell::new(0));
    let fade = OverlayFade::from_level(Instant::now(), Duration::from_secs(120), true, 0.5);
    let window = cx.add_window(|_, cx| Page {
        fills: 1,
        overlay: cx.new(|_| Overlay(renders.clone(), fade)),
    });
    cx.run_until_parked();
    let first = window
        .update(&mut cx, |page, window, cx| {
            let order = boundary(window, 1, fade);
            page.fills = 2;
            cx.notify();
            order
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(3));
    cx.run_until_parked();
    let second = window
        .update(&mut cx, |_, window, _| boundary(window, 2, fade))
        .unwrap();
    assert!(second.0 > first.0);
    assert!(second.1 > first.1);
    assert_eq!(renders.get(), 1);
}

#[test]
fn a_replayed_pane_splits_the_card_until_a_dialog_takes_over() {
    use gpui_test::{OverlayFade, canvas, fill};
    use std::time::{Duration, Instant};

    struct Pane(Rc<Cell<usize>>);
    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    window.paint_quad(fill(bounds, rgb(0x112233)));
                    let mut card = bounds;
                    card.origin.y += px(32.);
                    card.size.height -= px(32.);
                    window.separate_composition_layers(card);
                    window.paint_quad(fill(bounds, rgb(0x334455)));
                },
            )
            .size_full()
        }
    }

    struct Page(Entity<Pane>, Option<OverlayFade>);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .child(
                    self.0
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
                .children(self.1.map(|fade| {
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            window.paint_fading_overlay(bounds, rgb(0x000000).into(), fade);
                        },
                    )
                    .absolute()
                    .inset_0()
                }))
        }
    }

    let mut cx = TestAppContext::single();
    let renders = Rc::new(Cell::new(0));
    let window = cx.add_window(|_, cx| Page(cx.new(|_| Pane(renders.clone())), None));
    let fade = OverlayFade::from_level(Instant::now(), Duration::from_secs(1), true, 0.);
    for next in [Some(fade), None, None] {
        cx.run_until_parked();
        window
            .update(&mut cx, |page, window, cx| {
                let scene = window.rendered_scene();
                let split = scene.composition_overlay.unwrap();
                let order = |color| {
                    scene
                        .quads
                        .iter()
                        .find(|q| q.background.as_solid() == Some(rgb(color).into()))
                        .unwrap()
                        .order
                };
                assert!(order(0x112233) < split);
                assert_eq!(scene.overlay_fade.map(|(fade, _)| fade), page.1);
                let top = if page.1.is_some() { 0. } else { 32. };
                assert_eq!(scene.composition_overlay_top.0, top * window.scale_factor());
                assert_eq!(order(0x334455) < split, page.1.is_some());
                assert_ne!(order(0x334455), split);
                page.1 = next;
                cx.notify();
            })
            .unwrap();
    }
    assert_eq!(renders.get(), 1);
}

#[test]
fn a_moved_image_keeps_its_bounds_across_replay() {
    use gpui_test::{Bounds, RenderImage, size};

    /// A chart image, as wide and as tall as given, 8 pixels into the window.
    fn chart(top: f32, height: f32) -> Bounds<gpui_test::Pixels> {
        Bounds::new(point(px(8.), px(top)), size(px(12.), px(height)))
    }
    struct Chart(
        Rc<Cell<usize>>,
        Rc<Cell<Option<gpui_test::PaintedPrimitive>>>,
        std::sync::Arc<RenderImage>,
    );
    impl Render for Chart {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            let (handle, image) = (self.1.clone(), self.2.clone());
            gpui_test::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let painted = window.paint_image_subpixel_in_scene(chart(8., 20.), image, 0);
                    handle.set(painted.unwrap());
                },
            )
            .size_full()
        }
    }
    struct Page(Entity<Chart>);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
        }
    }
    let mut cx = TestAppContext::single();
    let renders = Rc::new(Cell::new(0));
    let handle = Rc::new(Cell::new(None));
    let frame = image::Frame::new(image::RgbaImage::new(12, 20));
    let image = std::sync::Arc::new(RenderImage::new(vec![frame]));
    let window =
        cx.add_window(|_, cx| Page(cx.new(|_| Chart(renders.clone(), handle.clone(), image))));
    for (before, after) in [
        (chart(8., 20.), chart(12., 16.)),
        // Replayed into this scene, the image is where it was moved to, and
        // the handle of the paint before no longer reaches it.
        (chart(12., 16.), chart(12., 16.)),
    ] {
        cx.run_until_parked();
        window
            .update(&mut cx, |_, window, cx| {
                let shown = |window: &Window| {
                    let scene = window.rendered_scene();
                    assert_eq!(scene.polychrome_sprites.len(), 1);
                    let image = &scene.polychrome_sprites[0];
                    assert_eq!(scene.animated_order, Some(image.order));
                    image.bounds
                };
                let scale = window.scale_factor();
                assert_eq!(shown(window), before.scale(scale));
                let moved = window.update_painted_bounds(&handle.get().unwrap(), after);
                assert_eq!(moved, before != after);
                assert_eq!(shown(window), after.scale(scale));
                cx.notify();
            })
            .unwrap();
    }
    assert_eq!(renders.get(), 1);
}

#[derive(Clone, Default)]
struct Counts {
    outer: Rc<Cell<usize>>,
    inner: Rc<Cell<usize>>,
    clicks: Rc<Cell<usize>>,
    plain: Rc<Cell<usize>>,
}

fn bump(count: &Rc<Cell<usize>>) {
    count.set(count.get() + 1);
}

/// The innermost cached view, with something to click.
struct Inner {
    counts: Counts,
}
impl Render for Inner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.inner);
        let clicks = self.counts.clicks.clone();
        div()
            .id("inner-target")
            .size_full()
            .on_click(move |_, _, _| bump(&clicks))
    }
}

/// A cached view around another cached view, as the page region is around
/// the details and the resource cards.
struct Outer {
    counts: Counts,
    inner: Entity<Inner>,
}
impl Render for Outer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.outer);
        div().size_full().child(
            self.inner
                .clone()
                .cached(StyleRefinement::default().w(px(200.)).h(px(100.))),
        )
    }
}

/// A view beside them that draws on its own, as the chart layer does.
struct Layer;
impl Render for Layer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Root {
    outer: Entity<Outer>,
    layer: Entity<Layer>,
}
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                self.outer
                    .clone()
                    .cached(StyleRefinement::default().w(px(300.)).h(px(200.))),
            )
            .child(self.layer.clone())
    }
}

#[test]
fn a_view_inside_a_replayed_view_still_replays() {
    let mut cx = TestAppContext::single();
    let counts = Counts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        |_, cx| {
            let inner = cx.new(|_| Inner {
                counts: counts.clone(),
            });
            let outer = cx.new(|_| Outer { counts, inner });
            let layer = cx.new(|_| Layer);
            Root { outer, layer }
        }
    });
    cx.run_until_parked();
    let (outer, inner, layer) = window
        .update(&mut cx, |root, _, cx| {
            (
                root.outer.clone(),
                root.outer.read(cx).inner.clone(),
                root.layer.clone(),
            )
        })
        .unwrap();
    assert_eq!((counts.outer.get(), counts.inner.get()), (1, 1));

    for round in 1..=3 {
        // Frames that draw the layer alone replay the outer view whole: the
        // inner view is not visited in them.
        for _ in 0..round {
            layer.update(&mut cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        assert_eq!(
            (counts.outer.get(), counts.inner.get()),
            (round, 1),
            "a frame of the layer rendered a cached view"
        );
        // The outer view then draws again without having changed, as a view
        // does around a region that changed or for an animation of its own.
        window
            .update(&mut cx, |_, window, _| {
                window.request_view_redraw(outer.entity_id())
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(counts.outer.get(), round + 1);
        assert_eq!(
            counts.inner.get(),
            1,
            "the inner view rendered again after the view around it was replayed"
        );
    }

    // What the replays carried along is where it was drawn: the element
    // inside still takes its click.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_click(point(px(20.), px(20.)), Modifiers::default());
    assert_eq!(counts.clicks.get(), 1);
    assert_eq!(
        counts.inner.get(),
        3,
        "the press and the release each draw the view they are in again"
    );

    // A notification still renders the view it names.
    inner.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(counts.inner.get(), 4);
}

/// Elements under the pointer in turn. Inside an element that lets hover
/// fills change in place: one whose hover style is a background alone, and
/// one whose hover style also colors its text. Outside it: another whose
/// hover style is a background alone.
struct Hovered {
    counts: Counts,
}
impl Render for Hovered {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.plain);
        let fill = |style: StyleRefinement| style.bg(rgb(0x334455));
        div()
            .size_full()
            .child(
                div()
                    .hover_fills_in_place()
                    .child(div().id("fill-only").w(px(100.)).h(px(40.)).hover(fill))
                    .child(
                        div()
                            .id("fill-and-text")
                            .w(px(100.))
                            .h(px(40.))
                            .hover(move |style| fill(style).text_color(rgb(0xffffff))),
                    ),
            )
            .child(
                div()
                    .id("fill-elsewhere")
                    .w(px(100.))
                    .h(px(40.))
                    .hover(fill),
            )
    }
}

#[test]
fn a_hover_fill_draws_no_view_again_where_fills_change_in_place() {
    let mut cx = TestAppContext::single();
    let counts = Counts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        |_, _| Hovered { counts }
    });
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    let renders = counts.plain.clone();
    let outside = point(px(10.), px(300.));
    let mut pointer_to = |y: f32| {
        visual.simulate_mouse_move(point(px(10.), px(y)), None, Modifiers::default());
    };
    let settled = renders.get();

    // Onto the element and off it: its quad is filled in the scene on screen.
    pointer_to(10.);
    pointer_to(f32::from(outside.y));
    pointer_to(10.);
    assert_eq!(
        renders.get(),
        settled,
        "a hover fill rendered the view again"
    );

    // A hover style that sets more than a background still draws the view.
    pointer_to(50.);
    assert!(
        renders.get() > settled,
        "a hover style with a text color did not draw its view again"
    );

    // So does a fill alone where nothing allows it in place: what counts on
    // a hover drawing its view again keeps working there.
    pointer_to(f32::from(outside.y));
    let settled = renders.get();
    pointer_to(90.);
    assert!(
        renders.get() > settled,
        "a hover fill outside the element that allows it did not draw its view again"
    );
}

/// An element with a hover fill that comes to lie under a resting pointer
/// when its view renders, nowhere that fills change in place.
struct Arriving {
    counts: Counts,
    shown: bool,
}
impl Render for Arriving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.plain);
        let root = div().size_full();
        if !self.shown {
            return root;
        }
        root.child(
            div()
                .id("arrives")
                .w(px(100.))
                .h(px(40.))
                .hover(|style| style.bg(rgb(0x334455))),
        )
    }
}

#[test]
fn an_element_painted_under_a_resting_pointer_is_left_like_any_other() {
    let mut cx = TestAppContext::single();
    let counts = Counts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        |_, _| Arriving {
            counts,
            shown: false,
        }
    });
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::default());
    // The element is laid out under the pointer, which did not move: it is
    // painted with its hover fill.
    window
        .update(&mut cx, |view, _, cx| {
            view.shown = true;
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    let settled = counts.plain.get();

    // The pointer leaves it: its view draws again, without the fill, although
    // the pointer's last move before this one was not onto the element.
    visual.simulate_mouse_move(point(px(10.), px(300.)), None, Modifiers::default());
    assert!(
        counts.plain.get() > settled,
        "an element painted hovered kept its fill after the pointer left it"
    );
}

/// A cached view inside an element that is hidden at times: hidden, the view
/// is prepainted and not painted.
struct Veiled {
    inner: Entity<Inner>,
    hidden: bool,
}
impl Render for Veiled {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let veil = div().size_full();
        let veil = if self.hidden { veil.invisible() } else { veil };
        veil.child(
            self.inner
                .clone()
                .cached(StyleRefinement::default().w(px(200.)).h(px(100.))),
        )
    }
}

#[test]
fn a_view_that_was_not_painted_in_the_last_frame_renders() {
    let mut cx = TestAppContext::single();
    let counts = Counts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        |_, cx| Veiled {
            inner: cx.new(|_| Inner { counts }),
            hidden: true,
        }
    });
    cx.run_until_parked();
    let renders = counts.inner.clone();
    assert_eq!(renders.get(), 1);
    // The view around it draws again without having been notified, as for a
    // hover or a press, which replays the cached views inside it.
    let mut draw = |hidden: bool| {
        window
            .update(&mut cx, |view, window, cx| {
                view.hidden = hidden;
                window.request_view_redraw(cx.entity_id());
            })
            .unwrap();
        cx.run_until_parked();
    };

    draw(false);
    assert_eq!(
        renders.get(),
        2,
        "a view that was never painted replayed its paint"
    );
    draw(false);
    assert_eq!(renders.get(), 2, "a view drawn in the last frame rendered");
    // Hidden, its prepaint replays and nothing paints it.
    draw(true);
    assert_eq!(renders.get(), 2);
    draw(false);
    assert_eq!(
        renders.get(),
        3,
        "a view replayed a paint older than the last frame"
    );
}

/// What each view of [`Spliced`] counts: renders, and clicks and keys on it.
#[derive(Clone, Default)]
struct SpliceCounts {
    page: Rc<Cell<usize>>,
    side: Rc<Cell<usize>>,
    frame: Rc<Cell<usize>>,
    rows: Rc<Cell<usize>>,
    page_clicks: Rc<Cell<usize>>,
    side_clicks: Rc<Cell<usize>>,
    row_clicks: Rc<Cell<usize>>,
    page_keys: Rc<Cell<usize>>,
    row_keys: Rc<Cell<usize>>,
}

/// An uncached view that animates, as the table's rows glide.
struct Rows {
    counts: SpliceCounts,
    focus: gpui_test::FocusHandle,
}
impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.rows);
        let (clicks, keys) = (self.counts.row_clicks.clone(), self.counts.row_keys.clone());
        div()
            .id("rows")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(move |_, _, _| bump(&keys))
            .on_click(move |_, _, _| bump(&clicks))
    }
}

/// The cached view around the rows, as the table frame is.
struct RowsFrame {
    counts: SpliceCounts,
    rows: Entity<Rows>,
}
impl Render for RowsFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.frame);
        div().size_full().child(self.rows.clone())
    }
}

/// A cached view beside the frame, drawn before it.
struct Side {
    counts: SpliceCounts,
}
impl Render for Side {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.side);
        let clicks = self.counts.side_clicks.clone();
        div()
            .id("side")
            .size_full()
            .on_click(move |_, _, _| bump(&clicks))
    }
}

/// A cached view around both, with elements of its own after them and a
/// key listener around them, as the page region is.
struct SplicePage {
    counts: SpliceCounts,
    side: Entity<Side>,
    frame: Entity<RowsFrame>,
}
impl Render for SplicePage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.page);
        let (clicks, keys) = (
            self.counts.page_clicks.clone(),
            self.counts.page_keys.clone(),
        );
        let cell = |view: gpui_test::AnyView| {
            view.cached(StyleRefinement::default().w(px(100.)).h(px(100.)))
        };
        div()
            .size_full()
            .flex()
            .on_key_down(move |_, _, _| bump(&keys))
            .child(cell(self.side.clone().into()))
            .child(cell(self.frame.clone().into()))
            .child(
                div()
                    .id("page-own")
                    .w(px(50.))
                    .h(px(100.))
                    .on_click(move |_, _, _| bump(&clicks)),
            )
    }
}

struct Spliced {
    page: Entity<SplicePage>,
    layer: Entity<Layer>,
}
impl Render for Spliced {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                self.page
                    .clone()
                    .cached(StyleRefinement::default().w(px(300.)).h(px(200.))),
            )
            .child(self.layer.clone())
    }
}

#[test]
fn an_isolated_frame_draws_only_the_cached_view_around_the_animation() {
    let mut cx = TestAppContext::single();
    let counts = SpliceCounts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        move |_, cx| {
            let rows = cx.new(|cx| Rows {
                counts: counts.clone(),
                focus: cx.focus_handle(),
            });
            let frame = cx.new(|_| RowsFrame {
                counts: counts.clone(),
                rows,
            });
            let side = cx.new(|_| Side {
                counts: counts.clone(),
            });
            let page = cx.new(|_| SplicePage {
                counts: counts.clone(),
                side,
                frame,
            });
            let layer = cx.new(|_| Layer);
            Spliced { page, layer }
        }
    });
    cx.run_until_parked();
    let (page, rows, layer) = window
        .update(&mut cx, |root, _, cx| {
            let frame = root.page.read(cx).frame.clone();
            (
                root.page.clone(),
                frame.read(cx).rows.clone(),
                root.layer.clone(),
            )
        })
        .unwrap();
    let renders = |counts: &SpliceCounts| {
        (
            counts.page.get(),
            counts.side.get(),
            counts.frame.get(),
            counts.rows.get(),
        )
    };
    assert_eq!(renders(&counts), (1, 1, 1, 1));
    let used = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, _| window.used_element_states())
            .unwrap()
    };
    let rendered = used(&mut cx);
    let isolated = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, _| {
                window.request_isolated_view_redraw(rows.entity_id())
            })
            .unwrap();
        cx.run_until_parked();
    };

    // The rows draw again in their frame, in place: the page around them and
    // the view beside them replay.
    for round in 1..=3 {
        isolated(&mut cx);
        assert_eq!(
            renders(&counts),
            (1, 1, 1 + round, 1 + round),
            "an isolated frame drew more than the cached view around the rows"
        );
        // Each element state is used once, as when the page renders: what
        // replays around the rows does not repeat the frame's own use.
        assert_eq!(
            used(&mut cx),
            rendered,
            "drawing the rows in place changed the element states the frame uses"
        );
    }
    // Also after a frame that replayed the whole page.
    layer.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    isolated(&mut cx);
    assert_eq!(renders(&counts), (1, 1, 5, 5));

    // What replayed before and after the rows, and the rows drawn in place,
    // take their clicks where they were drawn.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_click(point(px(50.), px(50.)), Modifiers::default());
    visual.simulate_click(point(px(150.), px(50.)), Modifiers::default());
    visual.simulate_click(point(px(225.), px(50.)), Modifiers::default());
    assert_eq!(
        (
            counts.side_clicks.get(),
            counts.row_clicks.get(),
            counts.page_clicks.get()
        ),
        (1, 1, 1)
    );

    // A key on the rows reaches the listener the page put around them: the
    // rows drawn in place hang under the page's replayed elements.
    let focus = rows.read_with(&cx, |rows, _| rows.focus.clone());
    window
        .update(&mut cx, |_, window, cx| window.focus(&focus, cx))
        .unwrap();
    cx.run_until_parked();
    isolated(&mut cx);
    let keys = (counts.row_keys.get(), counts.page_keys.get());
    visual.simulate_keystrokes("a");
    assert_eq!(
        (counts.row_keys.get(), counts.page_keys.get()),
        (keys.0 + 1, keys.1 + 1),
        "a key on the rows drawn in place did not bubble to the page"
    );

    // A notification still renders the page and the cached views inside it.
    page.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (page_renders, side_renders, ..) = renders(&counts);
    assert!(page_renders >= 2 && side_renders >= 2);
}

/// What each view of [`Following`] counts: renders.
#[derive(Clone, Default)]
struct FollowCounts {
    frame: Rc<Cell<usize>>,
    table: Rc<Cell<usize>>,
    body: Rc<Cell<usize>>,
}

/// A cached view that shows its table's state, as the table's own body does.
struct Body {
    counts: FollowCounts,
}
impl Render for Body {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.body);
        div().size_full()
    }
}

/// An uncached view around it, as the table is.
struct Table {
    counts: FollowCounts,
    body: Entity<Body>,
}
impl Render for Table {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.table);
        div().size_full().child(
            self.body
                .clone()
                .cached(StyleRefinement::default().size_full())
                .following(),
        )
    }
}

/// The cached view around the table, as the table frame is.
struct TableHolder {
    counts: FollowCounts,
    table: Entity<Table>,
}
impl Render for TableHolder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.counts.frame);
        div().size_full().child(self.table.clone())
    }
}

struct Following {
    frame: Entity<TableHolder>,
    layer: Entity<Layer>,
}
impl Render for Following {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                self.frame
                    .clone()
                    .cached(StyleRefinement::default().w(px(300.)).h(px(200.))),
            )
            .child(self.layer.clone())
    }
}

#[test]
fn a_following_view_renders_with_the_view_around_it_and_alone_when_isolated() {
    let mut cx = TestAppContext::single();
    let counts = FollowCounts::default();
    let window = cx.add_window({
        let counts = counts.clone();
        move |_, cx| {
            let body = cx.new(|_| Body {
                counts: counts.clone(),
            });
            let table = cx.new(|_| Table {
                counts: counts.clone(),
                body,
            });
            let frame = cx.new(|_| TableHolder {
                counts: counts.clone(),
                table,
            });
            let layer = cx.new(|_| Layer);
            Following { frame, layer }
        }
    });
    cx.run_until_parked();
    let (table, body, layer) = window
        .update(&mut cx, |root, _, cx| {
            let table = root.frame.read(cx).table.clone();
            let body = table.read(cx).body.clone();
            (table, body, root.layer.clone())
        })
        .unwrap();
    let renders =
        |counts: &FollowCounts| (counts.frame.get(), counts.table.get(), counts.body.get());
    assert_eq!(renders(&counts), (1, 1, 1));

    // The table changes without the body being told: the body renders with
    // it, where a cached view would replay its last frame.
    table.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(
        renders(&counts),
        (2, 2, 2),
        "the following view replayed while the view around it rendered"
    );

    // An animation of the body draws it alone, in place.
    for round in 1..=2 {
        window
            .update(&mut cx, |_, window, _| {
                window.request_isolated_view_redraw(body.entity_id())
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            renders(&counts),
            (2, 2, 2 + round),
            "an isolated frame of the following view drew the views around it"
        );
    }

    // Frames that draw something else replay all three.
    layer.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(renders(&counts), (2, 2, 4));
}

/// A row as wide as its view, filled under the pointer, and a box beside it.
struct Wide {
    renders: Rc<Cell<usize>>,
}
impl Render for Wide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bump(&self.renders);
        div()
            .size_full()
            .hover_fills_in_place()
            .child(
                div()
                    .id("row")
                    .w_full()
                    .h(px(40.))
                    .bg(rgb(0x223344))
                    .hover(|style| style.bg(rgb(0x334455))),
            )
            .child(div().w(px(20.)).h(px(20.)).bg(rgb(0x556677)))
    }
}

#[test]
fn one_side_of_a_replayed_view_fades_alone_across_its_fills() {
    use gpui_test::{LiveTransform, LiveTransformValue};

    /// The view, the part of it from `EDGE` on at the opacity of `fade`.
    struct Page {
        fade: LiveTransform,
        fading: bool,
        wide: Entity<Wide>,
    }
    const EDGE: f32 = 100.;
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let wide = self
                .wide
                .clone()
                .cached(StyleRefinement::default().size_full());
            div().size_full().child(Banded {
                child: wide.into_any_element(),
                fade: self.fading.then(|| self.fade.clone()),
            })
        }
    }
    struct Banded {
        child: gpui_test::AnyElement,
        fade: Option<LiveTransform>,
    }
    impl gpui_test::Element for Banded {
        type RequestLayoutState = ();
        type PrepaintState = ();
        fn id(&self) -> Option<gpui_test::ElementId> {
            None
        }
        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }
        fn request_layout(
            &mut self,
            _: Option<&gpui_test::GlobalElementId>,
            _: Option<&gpui_test::InspectorElementId>,
            window: &mut Window,
            cx: &mut gpui_test::App,
        ) -> (gpui_test::LayoutId, ()) {
            (self.child.request_layout(window, cx), ())
        }
        fn prepaint(
            &mut self,
            _: Option<&gpui_test::GlobalElementId>,
            _: Option<&gpui_test::InspectorElementId>,
            _: gpui_test::Bounds<gpui_test::Pixels>,
            _: &mut (),
            window: &mut Window,
            cx: &mut gpui_test::App,
        ) {
            self.child.prepaint(window, cx);
        }
        fn paint(
            &mut self,
            _: Option<&gpui_test::GlobalElementId>,
            _: Option<&gpui_test::InspectorElementId>,
            bounds: gpui_test::Bounds<gpui_test::Pixels>,
            _: &mut (),
            _: &mut (),
            window: &mut Window,
            cx: &mut gpui_test::App,
        ) {
            match self.fade.take() {
                Some(fade) => window.with_live_band(&fade, px(EDGE), bounds.right(), |window| {
                    self.child.paint(window, cx)
                }),
                None => self.child.paint(window, cx),
            }
        }
    }

    /// What the scene shows of `fill`: each part's visible left and right
    /// edge in logical pixels, and its opacity.
    fn parts(window: &Window, fill: u32) -> Vec<(f32, f32, f32)> {
        let color = gpui_test::Hsla::from(rgb(fill));
        let mut parts: Vec<_> = window
            .rendered_scene()
            .quads
            .iter()
            .filter_map(|quad| {
                let shown = quad.background.as_solid()?;
                (shown.opacity(1.) == color.opacity(shown.a)).then(|| {
                    let seen = quad.bounds.intersect(&quad.content_mask.bounds);
                    let scale = window.scale_factor();
                    (seen.left().0 / scale, seen.right().0 / scale, shown.a)
                })
            })
            .collect();
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        parts
    }

    let mut cx = TestAppContext::single();
    let renders = Rc::new(Cell::new(0));
    let faded = |opacity: f32| LiveTransformValue {
        opacity,
        ..LiveTransformValue::default()
    };
    let fade = LiveTransform::new(faded(0.25));
    let window = cx.add_window({
        let (renders, fade) = (renders.clone(), fade.clone());
        |_, cx| Page {
            fade,
            fading: true,
            wide: cx.new(|_| Wide { renders }),
        }
    });
    cx.run_until_parked();
    // The pointer rests at the window's corner, on the row.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_mouse_move(point(px(10.), px(200.)), None, Modifiers::default());
    let settled = renders.get();
    let width = window
        .update(&mut cx, |_, window, cx| {
            let width = f32::from(window.viewport_size().width);
            assert_eq!(
                parts(window, 0x223344),
                [(0., EDGE, 1.), (EDGE, width, 0.25)]
            );
            // What lies on one side is drawn whole.
            assert_eq!(parts(window, 0x556677), [(0., 20., 1.)]);
            fade.set(faded(0.75));
            cx.notify();
            width
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(&mut cx, |_, window, _| {
            assert_eq!(
                parts(window, 0x223344),
                [(0., EDGE, 1.), (EDGE, width, 0.75)]
            );
        })
        .unwrap();
    assert_eq!(
        renders.get(),
        settled,
        "a new opacity rendered the view again"
    );

    // A hover cannot fill one quad in place there: the view draws again, and
    // both sides show the fill.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::default());
    window
        .update(&mut cx, |page, window, cx| {
            assert_eq!(
                parts(window, 0x334455),
                [(0., EDGE, 1.), (EDGE, width, 0.75)]
            );
            page.fading = false;
            cx.notify();
        })
        .unwrap();
    // Drawn whole again, it changes in place as before.
    cx.run_until_parked();
    let settled = renders.get();
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_mouse_move(point(px(10.), px(200.)), None, Modifiers::default());
    window
        .update(&mut cx, |_, window, _| {
            assert_eq!(parts(window, 0x223344), [(0., width, 1.)]);
        })
        .unwrap();
    assert_eq!(
        renders.get(),
        settled,
        "a hover fill rendered the view again"
    );
}
