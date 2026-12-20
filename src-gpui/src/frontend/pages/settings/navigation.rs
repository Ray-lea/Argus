//! The editor always lists every page, including those hidden in the navigation.
use super::*;
use crate::frontend::{layout::anchor_probe, widgets::ButtonExt};

#[derive(Clone, Copy)]
struct PageDrag(Page, Palette);

impl Render for PageDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self(page, p) = *self;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .h(px(32.))
            .rounded(px(4.))
            .bg(p.control_face)
            .border_1()
            .border_color(p.accent)
            .text_color(p.ink)
            .child(icon(PAGES[page.index()].1, p.ink))
            .child(label(&format!("shell.page.{page}")))
    }
}

impl Desktop {
    fn edit_navigation(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Navigation)) {
        let mut next = self.nav.items.clone();
        edit(&mut next);
        if next == self.nav.items {
            return;
        }
        self.prefs.set(NAV_ITEMS, next.value());
        self.nav.items = next;
        self.reset_navigation_layout();
        cx.notify();
    }

    pub(super) fn navigation_setting(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let title = label("settings.navigation.itemsTitle");
        let desc = label("settings.navigation.itemsDesc");
        let open = self.nav.editing_navigation;
        let mut controls = Vec::new();
        if open {
            controls.push(
                self.btn(
                    "nav-items-reset",
                    label("settings.navigation.reset"),
                    Some("ResetIcon"),
                    Tone::Plain,
                )
                .inert_dimmed(self.nav.items == Navigation::default())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit_navigation(cx, |items| *items = Navigation::default());
                }))
                .into_any_element(),
            );
        }
        controls.push(
            self.btn(
                "nav-items-edit",
                label(if open {
                    "common.collapse"
                } else {
                    "settings.navigation.customize"
                }),
                Some(if open { "ChevronUp" } else { "ChevronDown" }),
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.nav.editing_navigation = !open;
                cx.notify();
            }))
            .into_any_element(),
        );
        let body = open.then(|| {
            div()
                .flex()
                .flex_col()
                .children(
                    self.nav
                        .items
                        .order()
                        .iter()
                        .enumerate()
                        .map(|(index, &page)| self.navigation_row(page, index, window, cx)),
                )
                .into_any_element()
        });
        let card = self.setting_card(
            NAV_ITEMS,
            self.glyph("OrderIcon"),
            title.clone(),
            Some(desc.clone().into_any_element()),
            None,
            controls,
            body,
        );
        SectionCard::new(card, [title, desc, label("settings.navigation.customize")])
    }

    fn navigation_row(
        &self,
        page: Page,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let name = label(&format!("shell.page.{page}"));
        let visible = self.nav.items.is_visible(page);
        let visibility = if page.always_visible() {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("settings.navigation.always"))
                .into_any_element()
        } else {
            self.toggle(
                format!("nav-visible-{page}"),
                name.clone(),
                visible,
                false,
                move |this, show, _, cx| {
                    this.edit_navigation(cx, |items| items.set_visible(page, show));
                },
                window,
                cx,
            )
        };
        let move_button = |up: bool, cx: &mut Context<Self>| {
            let (direction, glyph, tip, target) = if up {
                (
                    "up",
                    "ChevronUp",
                    "processes.columns.moveUp",
                    index.checked_sub(1),
                )
            } else {
                (
                    "down",
                    "ChevronDown",
                    "processes.columns.moveDown",
                    (index + 1 < self.nav.items.order().len()).then_some(index + 1),
                )
            };
            let tip = label(tip);
            self.btn_small(
                format!("nav-{direction}-{page}"),
                "",
                Some(glyph),
                Tone::Ghost,
            )
            .accessibility_label(format!("{tip} {name}"))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .inert_dimmed(target.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(at) = target {
                    this.edit_navigation(cx, |items| items.move_to(page, at));
                }
            }))
        };
        div()
            .id(SharedString::from(format!("nav-item-{page}")))
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(38.))
            .border_t_1()
            .border_color(p.stroke)
            .hover(move |s| s.bg(p.hover))
            .drag_over::<PageDrag>(move |s, drag, _, _| {
                if drag.0 == page {
                    s
                } else {
                    s.bg(p.accent.opacity(0.14))
                }
            })
            .on_drop(cx.listener(move |this, drag: &PageDrag, _, cx| {
                this.edit_navigation(cx, |items| items.move_to(drag.0, index));
            }))
            .child(
                div()
                    .id(SharedString::from(format!("nav-grip-{page}")))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .cursor_grab()
                    .text_color(if visible { p.ink } else { p.muted })
                    .child(icon("GripIcon", p.muted).size(px(14.)))
                    .child(icon(PAGES[page.index()].1, p.muted).size(px(16.)))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .when(self.options.test, |d| {
                        d.child(anchor_probe(
                            format!("nav-grip-{page}"),
                            self.nav.anchors.clone(),
                        ))
                    })
                    .on_drag(PageDrag(page, p), |drag, _, _, cx| cx.new(|_| *drag)),
            )
            .child(visibility)
            .child(move_button(true, cx))
            .child(move_button(false, cx))
            .into_any_element()
    }
}
