//! A tool's window of its own beside the main one: the rules window and the
//! monitors' editor open the same way.
use super::*;

/// What tells one tool's window from another as it opens.
pub(in crate::frontend) struct ToolWindow {
    /// Its size at first and the least it can be made, at an interface scale
    /// of 100 %.
    pub size: Size<f32>,
    pub least: Size<f32>,
    /// Over the main window; otherwise in the middle of the primary screen,
    /// as the main one hidden in the tray is nowhere to open beside.
    pub beside: bool,
    /// What the log calls a window that could not be made.
    pub creation: &'static str,
}

/// Bounds of `wanted` around `middle`, moved onto `screen`.
fn on_screen(
    wanted: Size<Pixels>,
    middle: Point<Pixels>,
    screen: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let mut bounds = Bounds::centered_at(middle, wanted);
    if let Some(screen) = screen {
        let last = screen.bottom_right() - point(bounds.size.width, bounds.size.height);
        bounds.origin = bounds.origin.min(&last).max(&screen.origin);
    }
    bounds
}

impl Desktop {
    /// Opens `tool`'s window. `opening` is where the desktop notes that it is
    /// on its way; `view` makes its view, and `opened` takes it up before the
    /// first frame.
    pub(in crate::frontend) fn open_tool_window<V: Render>(
        &mut self,
        tool: ToolWindow,
        opening: impl Fn(&mut Desktop) -> &mut bool + 'static,
        view: impl FnOnce(WeakEntity<Desktop>, FocusHandle) -> V + 'static,
        opened: impl FnOnce(&mut Desktop, &Entity<V>, &mut Window, &mut Context<Desktop>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scale = self.nav.ui_scale as f32 / 100.;
        let screen = tool
            .beside
            .then(|| window.display(cx))
            .flatten()
            .or_else(|| cx.primary_display())
            .map(|display| display.visible_bounds());
        let within = |wanted: Size<f32>| {
            let wanted = size(px(wanted.width * scale), px(wanted.height * scale));
            screen.map_or(wanted, |screen| wanted.min(&screen.size))
        };
        let middle = match screen {
            Some(screen) if !tool.beside => screen.center(),
            _ => window.bounds().center(),
        };
        let bounds = on_screen(within(tool.size), middle, screen);
        // A test instance's windows stay beneath the desktop's.
        let test = self.options.test;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            focus: !test,
            show: !test,
            app_id: Some(self.options.identifier.clone()),
            window_min_size: Some(within(tool.least)),
            window_background: if crate::platform::supports_backdrop() {
                WindowBackgroundAppearance::MicaBackdrop
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..TitleBar::window_options()
        };
        let owner = cx.weak_entity();
        let creating = crate::graphics_startup::hold();
        let made = gpui_kit::open_window(options, cx, move |window, cx| {
            crate::graphics_startup::opened(creating, window);
            let view = cx.new(|cx| view(owner.clone(), cx.focus_handle()));
            let _ = owner.update(cx, |this, cx| opened(this, &view, window, cx));
            // GPUI updates DWM dark mode from Windows's appearance on
            // `ImmersiveColorSet` before this deferred observer runs; keep
            // Mica tool windows aligned with Argus's chosen theme.
            let theme_owner = owner.clone();
            window
                .observe_window_appearance(move |window, cx| {
                    if let Ok(dark) = theme_owner.read_with(cx, |this, _| {
                        crate::platform::is_dark(this.host.settings().get().theme)
                    }) {
                        crate::platform::dark_frame(window, dark);
                    }
                })
                .detach();
            if test {
                crate::platform::show_beneath(window, bounds);
                window.bounds_changed(cx);
                window.refresh();
            }
            view
        });
        *opening(self) = true;
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |this, _| {
                *opening(this) = false;
                if let Err(error) = made {
                    argus_core::diagnostics::warn(
                        tool.creation,
                        argus_core::diagnostics::error_chain(error.as_ref()),
                    );
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::on_screen;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn a_window_over_one_at_the_edge_stays_on_the_screen() {
        let screen = Bounds::new(point(px(-1920.), px(0.)), size(px(1920.), px(1040.)));
        let wanted = size(px(980.), px(700.));
        let middle = screen.center();
        assert_eq!(on_screen(wanted, middle, Some(screen)).center(), middle);
        let corner = on_screen(wanted, screen.bottom_right(), Some(screen));
        assert_eq!(corner.bottom_right(), screen.bottom_right());
        let corner = on_screen(wanted, screen.origin, Some(screen));
        assert_eq!(corner.origin, screen.origin);
        // No screen known: around the main window all the same.
        assert_eq!(
            on_screen(wanted, screen.origin, None).center(),
            screen.origin
        );
    }
}
