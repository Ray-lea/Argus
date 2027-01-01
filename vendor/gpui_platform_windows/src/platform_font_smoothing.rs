//! The hidden platform window receives settings broadcasts even in the tray.
use super::{WindowsPlatformInner, for_each_recovery_window, window_from_hwnd};

impl WindowsPlatformInner {
    pub(super) fn refresh_font_smoothing(&self) -> Option<isize> {
        let system = self.direct_write.upgrade()?;
        if system.refresh_font_smoothing()
            && let Some(windows) = self.raw_window_handles.upgrade()
        {
            for_each_recovery_window(&windows, |tracked| {
                if let Some(window) = window_from_hwnd(tracked.as_raw()) {
                    // Repaint cached views as well as newly shaped text. Hidden
                    // windows consume the forced frame when they become visible.
                    window.state.force_render_pending.set(true);
                    tracked.frame_demand.request();
                }
            });
        }
        // Preserve DefWindowProc's handling of the system notification.
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::WindowsPlatform;
    use gpui::{
        App, AppContext, Application, Context, FontId, IntoElement, ParentElement,
        PlatformTextSystem, Render, Styled, TextRenderingMode, Window, WindowBackgroundAppearance,
        WindowOptions, div, px, rgb,
    };
    use std::rc::Rc;
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetWindowPos, WM_SETTINGCHANGE,
    };

    struct Sample;

    impl Render for Sample {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .p_2()
                .text_size(px(14.))
                .text_color(rgb(0x202020))
                .child("0123456789")
        }
    }

    #[test]
    fn settings_broadcast_refreshes_a_hidden_window_without_changing_the_desktop() {
        let platform = Rc::new(WindowsPlatform::new(false).unwrap());
        Application::with_platform(platform.clone()).run(move |cx| {
            let opened = App::open_window(
                cx,
                WindowOptions {
                    show: false,
                    focus: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                move |window, cx| {
                    window.defer(cx, move |window, cx| {
                        let system = platform.inner.direct_write.upgrade().unwrap();
                        let mode = || system.recommended_rendering_mode(FontId(0), px(13.));
                        let actual = mode();
                        let hwnd = platform.raw_window_handles.read()[0].as_raw();
                        let inner = platform.window_from_hwnd(hwnd).unwrap();
                        unsafe {
                            SetWindowPos(
                                hwnd, None, 0, 0, 360, 160, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
                            ).unwrap();
                        }
                        window.bounds_changed(cx);
                        window.set_subpixel_backdrop(Some(rgb(0xf3f3f3)));
                        // Exercise both atlas paths and a switch back to the system
                        // after drawing an explicit override. Never call SPI_SET*.
                        for (lcd, selected, expected) in [
                            (true, TextRenderingMode::PlatformDefault, true),
                            (false, TextRenderingMode::PlatformDefault, false),
                            (true, TextRenderingMode::GrayscaleHybrid, false),
                            (true, TextRenderingMode::PlatformDefault, true),
                        ] {
                            system.simulate_font_smoothing(lcd);
                            cx.set_text_rendering_mode(selected);
                            window.refresh();
                            let _ = window.draw(cx);
                            #[cfg(feature = "test-support")]
                            {
                                let scene = window.rendered_scene();
                                let rgb = scene.subpixel_sprites.len();
                                let gray = scene.monochrome_sprites.len();
                                assert_eq!((rgb > 0, gray > 0), (expected, !expected),
                                    "selected={selected:?} recommended={:?} rgb={rgb} gray={gray} viewport={:?}",
                                    mode(), window.viewport_size());
                            }
                            #[cfg(not(feature = "test-support"))]
                            let _ = expected;
                        }
                        // Put the cached recommendation opposite the real one. A
                        // notification to our own platform HWND must repair it.
                        system.simulate_font_smoothing(actual != TextRenderingMode::Subpixel);
                        assert_ne!(mode(), actual);
                        inner.state.force_render_pending.set(false);
                        let send = || unsafe {
                            SendMessageW(platform.handle, WM_SETTINGCHANGE, None, None)
                        };
                        send();
                        assert_eq!(mode(), actual);
                        assert!(inner.state.force_render_pending.take());
                        send();
                        assert!(!inner.state.force_render_pending.get());
                        cx.quit();
                    });
                    cx.new(|_| Sample)
                },
            );
            cx.spawn(async move |_| {
                opened.await.unwrap();
            })
            .detach();
        });
    }
}
