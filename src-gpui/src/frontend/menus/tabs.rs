//! Submenu pages share a tab strip so a choice never opens a third flyout.
use super::*;

const TAB_HEIGHT: f32 = ROW + 7.;
const TAB_PADDING: f32 = 8.;

/// Reserve the largest page for placement. The surface hugs the current
/// choices, but the tabs stay under the pointer near either window edge.
pub(super) fn measure_panel(tabs: &[MenuItem], window: &Window, cx: &App) -> MenuLayout {
    let mut layout = measure(&[], window, cx);
    let mut width = px(2. * (INSET + 1.));
    for tab in tabs {
        width += theme::text_width(&tab.label, theme::font(13.), window, cx).ceil()
            + px(2. * TAB_PADDING);
        let page = measure(&tab.children, window, cx);
        layout.size.width = layout.size.width.max(page.size.width);
        layout.size.height = layout.size.height.max(page.size.height);
    }
    layout.size.width = layout.size.width.max(width).max(px(246.));
    layout.size.height += px(TAB_HEIGHT);
    layout
}

impl Popup {
    pub(super) fn tabs(&self) -> &[MenuItem] {
        self.sub
            .as_ref()
            .and_then(|sub| self.items.get(sub.owner))
            .filter(|owner| owner.tabbed)
            .map_or(&[], |owner| &owner.children)
    }

    fn select_tab(&mut self, index: usize, keyboard: bool) {
        if index >= self.tabs().len() {
            return;
        }
        if let Some(sub) = &mut self.sub {
            sub.tab = index;
        }
        self.timer = None;
        self.hovered = None;
        self.focus = MenuFocus::Tab;
        self.focus_visible = keyboard;
        self.submenu_scroll.set_offset(point(px(0.), px(0.)));
    }

    /// The strip follows the interface direction even if the submenu had
    /// to open on the other side. Esc returns to the main menu as usual.
    pub(super) fn tab_key(&mut self, key: &str) -> bool {
        let count = self.tabs().len();
        let Some(sub) = &self.sub else { return false };
        if count == 0 {
            return false;
        }
        let header = self.focus == MenuFocus::Tab;
        let first = enabled(self.children()).next();
        match mirror::logical_key(key) {
            "left" if header => self.select_tab((sub.tab + count - 1) % count, true),
            "right" if header => self.select_tab((sub.tab + 1) % count, true),
            "up" if first.map(MenuFocus::Sub) == Some(self.focus) => self.select_tab(sub.tab, true),
            "down" if enabled(self.children()).last().map(MenuFocus::Sub) == Some(self.focus) => {
                self.select_tab(sub.tab, true)
            }
            "down" | "enter" | "space" | "up" if header => {
                let target = if key == "up" {
                    enabled(self.children()).last()
                } else {
                    first
                };
                if let Some(index) = target {
                    self.focus = MenuFocus::Sub(index);
                }
            }
            _ => return false,
        }
        self.timer = None;
        self.focus_visible = true;
        true
    }
}

impl Desktop {
    pub(super) fn menu_tabs(&self, popup: &Popup, cx: &Context<Self>) -> Div {
        let p = self.nav.palette;
        let current = popup.sub.as_ref().map(|sub| sub.tab);
        div()
            .flex()
            .flex_shrink_0()
            .h(px(TAB_HEIGHT - 3.))
            .mb(px(3.))
            .border_b_1()
            .border_color(p.stroke)
            .children(popup.tabs().iter().enumerate().map(|(index, tab)| {
                let selected = current == Some(index);
                let focused = selected && popup.focus_visible && popup.focus == MenuFocus::Tab;
                div()
                    .id(("menu-tab", index))
                    .role(Role::Tab)
                    .aria_label(tab.label.clone())
                    .aria_selected(selected)
                    .relative()
                    .flex()
                    .flex_grow(1.)
                    .items_center()
                    .justify_center()
                    .px(px(TAB_PADDING))
                    .rounded(px(4.))
                    .text_color(if selected { p.ink } else { p.muted })
                    // The keys on the tab: a focus ring, inside the tab so
                    // that the menu's edge does not cut it, not the hover fill.
                    .when(focused, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(4.))
                                .border_2()
                                .border_color(p.ink),
                        )
                    })
                    .hover(move |d| d.bg(p.hover))
                    .child(tab.label.clone())
                    .when(selected, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(TAB_PADDING))
                                .right(px(TAB_PADDING))
                                .bottom_0()
                                .h(px(2.))
                                .rounded(px(1.))
                                .bg(p.accent),
                        )
                    })
                    .child(layout::anchor_probe(
                        format!("menu-tab-{index}"),
                        self.nav.anchors.clone(),
                    ))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(popup) = &mut this.overlay.popup {
                            popup.select_tab(index, false);
                            window.refresh();
                            cx.notify();
                        }
                    }))
            }))
    }
}
