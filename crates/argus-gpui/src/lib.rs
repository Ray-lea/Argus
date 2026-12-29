//! The Windows host uses GPUI Kit's components directly. The cross-platform
//! launcher would also resolve the Linux backends into the workspace lockfile.

use std::cell::OnceCell;
use std::rc::Rc;

pub use gpui::{self, *};
pub use gpui_base as base;
pub use gpui_component::{self as component, init};
pub use gpui_kit_assets as assets;

#[cfg(windows)]
pub fn application() -> Application {
    let platform = gpui_platform_windows::WindowsPlatform::new(false)
        .expect("failed to initialize Windows platform");
    Application::with_platform(Rc::new(platform))
}

/// Install the Kit root while returning the application's own entity once
/// GPUI has completed the window request, including any platform error.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<V>)>> {
    let content = Rc::new(OnceCell::new());
    let result = content.clone();
    let opening = cx.open_window(options, move |window, cx| {
        let view = content.get_or_init(|| build(window, cx));
        cx.new(|cx| base::Root::new(view.clone(), window, cx))
    });
    cx.spawn(async move |_| {
        let handle = opening.await?;
        let view = result.get().expect("window opened without a root view");
        Ok((handle.into(), view.clone()))
    })
}
