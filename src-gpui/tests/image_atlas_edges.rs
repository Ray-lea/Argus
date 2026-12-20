#![cfg(target_os = "windows")]

use gpui_kit::gpui::{
    AppContext, Bounds, Context, Corners, Hsla, IntoElement, ParentElement, Render, RenderImage,
    ScaledPixels, SharedString, Styled, TransformationMatrix, Window, WindowOptions, canvas, div,
    point, px, radians, rgb, size,
};
use gpui_windows as _;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::Arc;
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos},
};

struct ImageEdges;

// Tile size, drawn size, alpha and expected composited gray over the background.
const CASES: [(u32, u32, u8, u8); 4] = [
    (4, 64, 255, 40),
    (4, 80, 128, 60),
    (1, 48, 255, 40),
    (4, 2, 255, 40),
];

// Poses matching Argus's button hover motions (Pop, Blink, Nudge, Spin/Swing)
// that place rasterized pixel centers within half a source texel of the tile edge.
const ICON_CENTERS: [f32; 4] = [48., 112., 176., 240.];
const FULL_OPAQUE_NEIGHBORS_X: f32 = 320.;
const FULL_EMPTY_NEIGHBORS_X: f32 = 384.;
const ICON_Y: f32 = 160.;
const ICON_SIDE: f32 = 16.;

const CENTER_DOT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect x="14" y="14" width="4" height="4" fill="black"/></svg>"#;
const FULL_TILE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" fill="black"/></svg>"#;
const EMPTY_TILE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"></svg>"#;

impl Render for ImageEdges {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x505050)).child(
            canvas(
                |_, _, _| {},
                |_, _, window, cx| {
                    // A cropped tile with vivid neighbors makes atlas bleed
                    // deterministic, independent of process icons or allocation order.
                    let scale = window.scale_factor();
                    let bounds = |x, y, w, h| {
                        Bounds::new(
                            point(px(x / scale), px(y / scale)),
                            size(px(w / scale), px(h / scale)),
                        )
                    };
                    for (index, (tile, drawn, alpha, _)) in CASES.into_iter().enumerate() {
                        let image = image::RgbaImage::from_fn(tile + 2, tile + 2, |x, y| {
                            image::Rgba(if x == 0 || y == 0 || x == tile + 1 || y == tile + 1 {
                                [0, 0, 255, 255]
                            } else {
                                [40, 40, 40, alpha]
                            })
                        });
                        let image = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
                        let x = 32. + index as f32 * 112.;
                        let drawn = drawn as f32;
                        let padding = drawn / tile as f32;
                        window
                            .paint_image(
                                bounds(x, 32., drawn, drawn),
                                bounds(
                                    x - padding,
                                    32. - padding,
                                    drawn + 2. * padding,
                                    drawn + 2. * padding,
                                ),
                                Corners::default(),
                                image,
                                0,
                                false,
                            )
                            .unwrap();
                    }

                    // Surround a 32x32 monochrome SVG tile on all four sides in the
                    // R8 atlas with full-bleed opaque neighbors (65 = 1 mod 4, 8, 16, 32).
                    let neighbor = |window: &mut Window, slot: usize| {
                        let svg = format!(
                            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" fill="black"/><desc>{slot}</desc></svg>"#
                        );
                        window
                            .paint_svg(
                                bounds(480., 200., ICON_SIDE, ICON_SIDE),
                                SharedString::from(format!("__bleed_neighbor_{slot}")),
                                Some(svg.as_bytes()),
                                Default::default(),
                                Hsla::transparent_black(),
                                cx,
                            )
                            .unwrap();
                    };
                    for slot in 0..65 {
                        neighbor(window, slot);
                    }
                    let transforms = [
                        TransformationMatrix::unit().scale(size(1.08, 1.08)),
                        TransformationMatrix::unit().scale(size(1.0, 0.95)),
                        TransformationMatrix::unit()
                            .translate(point(ScaledPixels(0.35), ScaledPixels(0.35))),
                        TransformationMatrix::unit().rotate(radians(0.42)),
                    ];
                    for (cx_px, local) in ICON_CENTERS.into_iter().zip(transforms) {
                        let icon_bounds = bounds(
                            cx_px - ICON_SIDE * 0.5,
                            ICON_Y - ICON_SIDE * 0.5,
                            ICON_SIDE,
                            ICON_SIDE,
                        );
                        let center = icon_bounds.center().scale(scale);
                        let matrix = TransformationMatrix::unit()
                            .translate(center)
                            .compose(local)
                            .translate(point(-center.x, -center.y));
                        window
                            .paint_svg(
                                icon_bounds,
                                SharedString::from("__bleed_center_dot"),
                                Some(CENTER_DOT_SVG),
                                matrix,
                                rgb(0xffffff).into(),
                                cx,
                            )
                            .unwrap();
                    }
                    for slot in 65..130 {
                        neighbor(window, slot);
                    }

                    // Also compare a full-bleed 32x32 monochrome tile (ink up to texel 0
                    // and 31, like a tightly cropped glyph) surrounded by opaque tiles vs
                    // surrounded by empty tiles: both must produce identical, faded edges.
                    let scaled_at = |cx_px: f32| {
                        let b = bounds(
                            cx_px - ICON_SIDE * 0.5,
                            ICON_Y - ICON_SIDE * 0.5,
                            ICON_SIDE,
                            ICON_SIDE,
                        );
                        let c = b.center().scale(scale);
                        let m = TransformationMatrix::unit()
                            .translate(c)
                            .compose(TransformationMatrix::unit().scale(size(1.08, 1.08)))
                            .translate(point(-c.x, -c.y));
                        (b, m)
                    };
                    let (full_opaque_bounds, full_opaque_matrix) =
                        scaled_at(FULL_OPAQUE_NEIGHBORS_X);
                    window
                        .paint_svg(
                            full_opaque_bounds,
                            SharedString::from("__bleed_full_with_opaque_neighbors"),
                            Some(FULL_TILE_SVG),
                            full_opaque_matrix,
                            rgb(0xffffff).into(),
                            cx,
                        )
                        .unwrap();
                    for slot in 130..195 {
                        neighbor(window, slot);
                    }
                    let empty_neighbor = |window: &mut Window, slot: usize| {
                        window
                            .paint_svg(
                                bounds(480., 200., ICON_SIDE, ICON_SIDE),
                                SharedString::from(format!("__bleed_empty_{slot}")),
                                Some(EMPTY_TILE_SVG),
                                Default::default(),
                                Hsla::transparent_black(),
                                cx,
                            )
                            .unwrap();
                    };
                    for slot in 0..65 {
                        empty_neighbor(window, slot);
                    }
                    let (full_empty_bounds, full_empty_matrix) = scaled_at(FULL_EMPTY_NEIGHBORS_X);
                    window
                        .paint_svg(
                            full_empty_bounds,
                            SharedString::from("__bleed_full_with_empty_neighbors"),
                            Some(FULL_TILE_SVG),
                            full_empty_matrix,
                            rgb(0xffffff).into(),
                            cx,
                        )
                        .unwrap();
                    for slot in 65..130 {
                        empty_neighbor(window, slot);
                    }
                },
            )
            .size_full(),
        )
    }
}

#[test]
fn stretched_image_does_not_sample_neighboring_atlas_texels() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let opened = gpui_kit::open_window(
            WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            },
            cx,
            |window, cx| {
                window.defer(cx, |window, cx| {
                    // Draw and read only the hidden window's private GPU target.
                    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw()
                    else {
                        panic!("Windows fixture");
                    };
                    unsafe {
                        SetWindowPos(
                            HWND(handle.hwnd.get() as _),
                            None,
                            0,
                            0,
                            640,
                            360,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
                        )
                        .unwrap();
                    }
                    window.bounds_changed(cx);
                    let _ = window.draw(cx);
                    let image = window.render_to_image().unwrap();
                    for (index, (_, drawn, _, gray)) in CASES.into_iter().enumerate() {
                        let left = 32 + index as u32 * 112;
                        for y in 32..32 + drawn {
                            for x in left..left + drawn {
                                let pixel = image.get_pixel(x, y).0;
                                assert!(
                                    pixel[..3].iter().all(|channel| channel.abs_diff(gray) <= 1)
                                        && pixel[3] == 255,
                                    "atlas bleed in case {index} at ({x}, {y}): {pixel:?}"
                                );
                            }
                        }
                    }
                    // Transformed monochrome SVG icons (issue #296): center dot
                    // must paint while the transparent outer ring never bleeds
                    // neighboring opaque atlas tiles onto the 0x505050 backdrop.
                    for (pose_index, cx_px) in ICON_CENTERS.into_iter().enumerate() {
                        let cx_u = cx_px as u32;
                        let cy_u = ICON_Y as u32;
                        let center_px = image.get_pixel(cx_u, cy_u).0;
                        assert!(
                            center_px[0] > 160,
                            "center dot missing for pose {pose_index}: {center_px:?}"
                        );
                        for y in cy_u - 14..=cy_u + 14 {
                            for x in cx_u - 14..=cx_u + 14 {
                                if x.abs_diff(cx_u) <= 4 && y.abs_diff(cy_u) <= 4 {
                                    continue;
                                }
                                let pixel = image.get_pixel(x, y).0;
                                assert!(
                                    pixel[..3].iter().all(|channel| channel.abs_diff(0x50) <= 1)
                                        && pixel[3] == 255,
                                    "monochrome SVG atlas bleed in pose {pose_index} at ({x}, {y}): {pixel:?}"
                                );
                            }
                        }
                    }
                    let ax = FULL_OPAQUE_NEIGHBORS_X as u32;
                    let bx = FULL_EMPTY_NEIGHBORS_X as u32;
                    let cy_u = ICON_Y as u32;
                    for dy in 0..=28u32 {
                        let y = cy_u - 14 + dy;
                        for dx in 0..=28u32 {
                            let pa = image.get_pixel(ax - 14 + dx, y).0;
                            let pb = image.get_pixel(bx - 14 + dx, y).0;
                            assert_eq!(
                                pa, pb,
                                "full-bleed monochrome tile differed by neighbor at offset ({dx}, {dy})"
                            );
                        }
                    }
                    let outer_edge_gray = image.get_pixel(ax, cy_u - 9).0[0];
                    assert!(
                        (0x55..0xf5).contains(&outer_edge_gray),
                        "expected antialiased half-texel border fade at top edge, got {outer_edge_gray}"
                    );
                    cx.quit();
                });
                cx.new(|_| ImageEdges)
            },
        );
        // GPUI opens windows from a task.
        cx.spawn(async move |_| {
            opened.await.unwrap();
        })
        .detach();
    });
}
