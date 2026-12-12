use gpui_test::{
    AppContext, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, Context, DevicePixels, Entity,
    LiveTransform, LiveTransformValue, PagePaintCapture, ParentElement, PlatformPagePaintTexture,
    Render, StyleRefinement, Styled, TestAppContext, TileId, Window, canvas, div, fill, point, px,
    rgb, size, transparent_black,
};
use std::{cell::Cell, rc::Rc};

const PAGE_BACKGROUND: u32 = 0x654321;

struct FakePageTexture(AtlasTile);

impl PlatformPagePaintTexture for FakePageTexture {
    fn tile(&self) -> Option<AtlasTile> {
        Some(self.0)
    }

    fn discard(&self) {}
}

struct Page(Rc<Cell<usize>>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_test::IntoElement {
        self.0.set(self.0.get() + 1);
        canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let page = Bounds::new(
                    bounds.origin + point(px(20.), px(20.)),
                    size(px(40.), px(30.)),
                );
                window.with_page_paint(page, rgb(PAGE_BACKGROUND).into(), |window| {
                    window.paint_quad(fill(bounds, rgb(0x123456)));
                });
            },
        )
        .size_full()
    }
}

struct Desktop(Entity<Page>);

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_test::IntoElement {
        div()
            .relative()
            .size_full()
            .bg(rgb(PAGE_BACKGROUND))
            .child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    |bounds, _, window, _| {
                        let page = Bounds::new(
                            bounds.origin + point(px(20.), px(20.)),
                            size(px(40.), px(30.)),
                        );
                        window.with_page_paint(page, rgb(PAGE_BACKGROUND).into(), |window| {
                            window.paint_quad(fill(page, rgb(0xabcdef)));
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

#[test]
fn capture_keeps_all_page_layers_through_a_cached_repaint() {
    let mut cx = TestAppContext::single();
    let renders = Rc::new(Cell::new(0));
    let window = cx.add_window(|_, cx| Desktop(cx.new(|_| Page(renders.clone()))));
    cx.run_until_parked();
    window
        .update(&mut cx, |_, window, cx| {
            window.request_view_redraw(cx.entity_id());
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(&mut cx, |_, window, _| {
            let (clip, page) = window.rendered_scene().page_paint().expect("page paint");
            let scale = window.scale_factor();
            assert_eq!(
                clip,
                Bounds::new(point(px(20.), px(20.)), size(px(40.), px(30.))).scale(scale)
            );
            assert_eq!(page.quads.len(), 3);
            assert_eq!(
                page.quads[0].background.as_solid(),
                Some(rgb(PAGE_BACKGROUND).into())
            );
            assert_eq!(
                page.quads[1].background.as_solid(),
                Some(rgb(0x123456).into())
            );
            assert_eq!(
                page.quads[2].background.as_solid(),
                Some(rgb(0xabcdef).into())
            );
            assert!(
                page.quads
                    .iter()
                    .all(|quad| quad.content_mask.bounds == clip)
            );
            assert!(window.capture_page_paint().is_none());
        })
        .unwrap();
    assert_eq!(renders.get(), 1);
}

#[test]
fn capture_uses_the_painted_value_of_a_live_transform() {
    struct MovingPage(LiveTransform);

    impl Render for MovingPage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_test::IntoElement {
            let transform = self.0.clone();
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    window.with_page_paint(bounds, transparent_black(), |window| {
                        window.with_live_transform(&transform, bounds.origin, |window| {
                            let ink = Bounds::new(
                                bounds.origin + point(px(10.), px(10.)),
                                size(px(10.), px(10.)),
                            );
                            window.paint_quad(fill(ink, rgb(0x123456)));
                        });
                    });
                },
            )
            .size_full()
        }
    }

    let mut cx = TestAppContext::single();
    let transform = LiveTransform::new(LiveTransformValue {
        offset: point(px(15.), px(0.)),
        ..Default::default()
    });
    let window = cx.add_window(|_, _| MovingPage(transform.clone()));
    cx.run_until_parked();
    transform.set(LiveTransformValue {
        offset: point(px(45.), px(0.)),
        ..Default::default()
    });

    window
        .update(&mut cx, |_, window, _| {
            let (_, page) = window.rendered_scene().page_paint().expect("page paint");
            assert_eq!(
                page.quads[0].bounds.left(),
                px(25.).scale(window.scale_factor())
            );
        })
        .unwrap();
}

#[test]
fn replay_paints_a_capture_at_its_offset_and_opacity() {
    struct ReplayPage {
        capture: Option<PagePaintCapture>,
    }

    impl Render for ReplayPage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_test::IntoElement {
            let capture = self.capture.clone();
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    if let Some(capture) = capture.as_ref() {
                        window.paint_page_capture(capture, point(px(10.), px(5.)), 0.5);
                    } else {
                        window.with_page_paint(bounds, transparent_black(), |window| {
                            window.paint_quad(fill(bounds, rgb(0x123456)));
                        });
                    }
                },
            )
            .size_full()
        }
    }

    let mut cx = TestAppContext::single();
    let window = cx.add_window(|_, _| ReplayPage { capture: None });
    cx.run_until_parked();

    window
        .update(&mut cx, |view, window, _| {
            let (clip, _) = window.rendered_scene().page_paint().expect("page paint");
            let tile = AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Polychrome,
                },
                tile_id: TileId(0),
                padding: 0,
                bounds: Bounds::new(
                    point(DevicePixels(0), DevicePixels(0)),
                    size(DevicePixels(40), DevicePixels(30)),
                ),
            };
            view.capture = Some(PagePaintCapture::new_for_test(
                window.window_handle().window_id(),
                window.viewport_size(),
                window.scale_factor(),
                clip,
                std::rc::Rc::new(FakePageTexture(tile)),
            ));
            window.refresh();
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(&mut cx, |_, window, _| {
            let scene = window.rendered_scene();
            let sprite = scene
                .polychrome_sprites
                .first()
                .expect("replayed page capture");
            assert_eq!(sprite.opacity, 0.5);
            assert_eq!(sprite.tile.texture_id.kind, AtlasTextureKind::Polychrome);
            assert_eq!(sprite.tile.tile_id, TileId(0));
            assert!(sprite.bounds.origin.x.0 > 0.);
            assert!(sprite.bounds.origin.y.0 > 0.);
        })
        .unwrap();
}
