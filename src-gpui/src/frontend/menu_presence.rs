//! Whether a context menu is open. Apart from `menus`, so that the shared
//! controls can ask without depending on it.
use gpui_kit::{App, Global};

/// Whether a menu is open.
#[derive(Default)]
pub(super) struct Presence {
    pub(super) open: bool,
}

impl Global for Presence {}

/// Whether a menu is open. No hover hint shows meanwhile
/// (`widgets::tooltip`): a hint's delay and the element it belongs to know
/// nothing of a menu opened over them, and the hint would show on top of it.
pub(super) fn in_the_way(cx: &App) -> bool {
    cx.try_global::<Presence>()
        .is_some_and(|presence| presence.open)
}
