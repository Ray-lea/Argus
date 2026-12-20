#![cfg(target_os = "windows")]

//! Subpixel text on a translucent window that knows the colour behind it
//! (`Window::set_subpixel_backdrop`): composited over that colour, the
//! window's surface shows what the same text shows on an opaque background
//! of that colour.

use gpui_kit::gpui::{
    AppContext, Context, Hsla, IntoElement, ParentElement, Render, Styled, TextRenderingMode,
    Window, WindowBackgroundAppearance, WindowOptions, div, px, rgb, rgba,
};
use gpui_windows as _;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos},
};

const BACKDROP: u32 = 0xf3f3f3;
const WIDTH: u32 = 460;
const HEIGHT: u32 = 260;
// Strokes of neighbouring glyphs meet in "tt", "ff" and "fi", and their
// bounds overlap in "AV" and "Tj".
const LINE: &str = "ttffiill AVWA Tj rn 快捷键与外观 0123";

struct Text {
    /// Whether the backdrop's colour is painted under the text, in place of
    /// a backdrop behind the window.
    painted: bool,
}

impl Render for Text {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let white: Hsla = rgb(0xffffff).into();
        let root = div()
            .size_full()
            .p_2()
            .gap_2()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .text_color(rgb(0x1b1c22))
            // Bare: every pixel of a glyph's edge lets the backdrop through.
            .child(div().p_1().child(LINE))
            // A translucent card of nearly the backdrop's colour.
            .child(div().p_1().bg(white.opacity(0.6)).child(LINE))
            // A translucent box of a colour far from it, with light text.
            .child(
                div()
                    .p_1()
                    .bg(rgba(0x0067c080))
                    .text_color(white)
                    .child(LINE),
            )
            // An opaque box: nothing of the backdrop shows.
            .child(div().p_1().bg(rgb(0x202020)).text_color(white).child(LINE))
            // Faded text.
            .child(div().p_1().opacity(0.5).child(LINE));
        if self.painted {
            root.bg(rgb(BACKDROP))
        } else {
            root
        }
    }
}

#[test]
fn text_over_the_expected_backdrop_matches_text_on_an_opaque_background() {
    gpui_kit::application().run(|cx| {
        cx.set_text_rendering_mode(TextRenderingMode::Subpixel);
        let opened = gpui_kit::gpui::App::open_window(
            cx,
            WindowOptions {
                show: false,
                focus: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|_| Text { painted: false });
                let text = view.clone();
                window.defer(cx, move |window, cx| {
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
                            WIDTH as i32,
                            HEIGHT as i32,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
                        )
                        .unwrap();
                    }
                    window.bounds_changed(cx);
                    window.set_subpixel_backdrop(Some(rgb(BACKDROP)));
                    let _ = window.draw(cx);
                    let over_backdrop = window.render_to_image().unwrap();
                    // The text is blended by colour channel.
                    assert!(!window.rendered_scene().subpixel_sprites.is_empty());
                    text.update(cx, |text, cx| {
                        text.painted = true;
                        cx.notify();
                    });
                    let _ = window.draw(cx);
                    let painted = window.render_to_image().unwrap();

                    let backdrop = [
                        (BACKDROP >> 16) as u8,
                        (BACKDROP >> 8) as u8,
                        BACKDROP as u8,
                    ];
                    let (mut translucent, mut worst) = (0, 0u8);
                    for (x, y, pixel) in over_backdrop.enumerate_pixels() {
                        let [red, green, blue, alpha] = pixel.0;
                        let expected = painted.get_pixel(x, y).0;
                        assert_eq!(expected[3], 255, "painted background at ({x}, {y})");
                        translucent += usize::from(alpha > 0 && alpha < 255);
                        for (channel, shown) in [red, green, blue].into_iter().enumerate() {
                            // What the compositor shows over the backdrop.
                            let through =
                                (u32::from(backdrop[channel]) * u32::from(255 - alpha) + 127) / 255;
                            let composed = (u32::from(shown) + through).min(255) as u8;
                            let off = composed.abs_diff(expected[channel]);
                            assert!(
                                off <= 2,
                                "({x}, {y}) channel {channel}: {composed} over the backdrop from \
                                 {pixel:?}, {} on the painted background",
                                expected[channel]
                            );
                            worst = worst.max(off);
                        }
                    }
                    // The surface lets the backdrop show around and through the text.
                    assert!(translucent > 2000, "{translucent} translucent pixels");
                    println!("worst difference {worst}, {translucent} translucent pixels");
                    cx.quit();
                });
                view
            },
        );
        // GPUI opens windows from a task.
        cx.spawn(async move |_| {
            opened.await.unwrap();
        })
        .detach();
    });
}
