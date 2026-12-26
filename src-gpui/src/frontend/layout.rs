//! Application layout uses the native component rhythm and theme roles.
use super::units::ByteUnitExt as _;
use super::*;
use crate::updater::{UpdatePhase, UpdateStatus};
use gpui_kit::base::ElementExt;
use gpui_kit::base::motion::MotionStatus;
use gpui_kit::component::ActiveTheme;

/// The narrowest page beside the side navigation: a narrower window moves
/// the navigation to the top for as long as it stays that narrow.
const MIN_PAGE_CONTENT_WIDTH: f32 = 160.;
/// The page width the side navigation gives way to: below it the
/// navigation narrows (down to the rail), its saved width unchanged.
const MIN_INTERACTIVE_PAGE_WIDTH: f32 = 256.;
const NAV_INSET: f32 = 4.;
const NAV_SPACING: f32 = 12.;
/// The page bar's compact levels (`fit_toolbar`), after the full bar (0):
/// the labelled choices fold into drop-downs, the top navigation's tabs show
/// only their icons, and last the page's controls take a row of their own
/// (and the tabs may wrap).
const FOLD: u8 = 1;
const ICONS: u8 = 2;
const OWN_ROW: u8 = 3;
/// The least of the page bar's drag stretch, before it steps down a level.
const BAR_STRETCH: f32 = 16.;
/// The page bar's inset after "More", as the title row's before the caption buttons.
const BAR_INSET: f32 = 12.;
/// The page bar's window picker and "More" button, and the status bar's
/// refresh control: their menus or actions hang from them.
pub(in crate::frontend) const PICK_WINDOW: &str = "toolbar-pick-window";
pub(in crate::frontend) const MORE: &str = "toolbar-more";
/// The distribution view's metric chooser; its menu hangs from it.
pub(in crate::frontend) const TREEMAP_METRIC: &str = "toolbar-treemap-metric";
pub(in crate::frontend) const PERFORMANCE_DEVICE_PICKER: &str = "performance-device-picker";
const RATE: &str = "status-rate";
/// The search box's shortcut, as the menus write shortcuts.
const SEARCH_HINT: &str = "Ctrl+F";
/// The search box's share of the window's width, between its placeholder's
/// width and `searchWidth`.
const SEARCH_SHARE: f32 = 0.3;

fn search_fit_key(placeholder: &str, font_epoch: u32) -> String {
    format!("{font_epoch}|{placeholder}")
}
/// The refresh rates on offer, in milliseconds.
const INTERVALS: [u64; 4] = [500, 1000, 2000, 5000];

/// The icon of a process view in the compact bar's menu.
fn process_view_glyph(view: ProcessView) -> &'static str {
    match view {
        ProcessView::Apps => "AppsIcon",
        ProcessView::Tree => "TreeIcon",
        ProcessView::List => "ListIcon",
        ProcessView::Treemap => "TreemapIcon",
    }
}
type SelectedTabGeometry = (usize, Bounds<Pixels>, Bounds<Pixels>);

/// Keep the icon in the same place as on the rail. Only the gap after it
/// and the trailing inset yield to the labels, without rounding either
/// independently: a narrower pane must never fit *more* letters.
fn side_labels(
    names: &[String; PAGES.len()],
    width: f32,
    window: &Window,
    cx: &App,
) -> (f32, [Option<SharedString>; PAGES.len()]) {
    let size = cx.theme().font_size;
    let widths = names
        .each_ref()
        .map(|name| theme::text_width(name, size, window, cx));
    let widest = widths.into_iter().max().unwrap_or_default().ceil() + px(1.);
    let room = px(width - 2. * NAV_INSET - NAV_SPACING) - window.rem_size();
    let spare = f32::from(room - widest);
    let gap = (spare / 2.).clamp(6., NAV_SPACING);
    let end = (spare - gap).clamp(1., NAV_SPACING);
    let available = room - px(gap + end);
    let labels = std::array::from_fn(|i| {
        let name = &names[i];
        if widths[i] <= available {
            return Some(name.clone().into());
        }
        let run = theme::text_run(name, FontWeight::NORMAL, cx);
        let (line, _) = gpui_kit::gpui::shape_single_line_truncated(
            name.clone().into(),
            &run.font,
            size,
            std::slice::from_ref(&run),
            Some(available),
            "…",
            TruncateFrom::End,
            window,
            cx,
        )?;
        (!line.text.is_empty() && line.text.as_ref() != "…").then_some(line.text)
    });
    (gap, labels)
}

/// The top tabs' horizontal scroll in a window too narrow for them.
#[derive(Default)]
struct TopTabScroll {
    handle: ScrollHandle,
    /// The selected tab and the geometry it was last revealed at.
    last_layout: Cell<Option<SelectedTabGeometry>>,
}

impl TopTabScroll {
    /// Scrolls the selected tab into view once its page or the layout
    /// changes, leaving a scroll made by hand alone until then.
    fn reveal_selected(&self, selected: usize, window: &mut Window) {
        let viewport = self.handle.bounds();
        let Some(tab) = self.handle.bounds_for_item(selected) else {
            return;
        };
        if viewport.size.width <= px(0.) || tab.size.width <= px(0.) {
            return;
        }
        let layout = Some((selected, viewport, tab));
        if self.last_layout.replace(layout) == layout {
            return;
        }
        // Mirrored, the offset moves the tabs the other way.
        let left = if self.handle.is_mirrored() {
            tab.left() - self.handle.offset().x
        } else {
            tab.left() + self.handle.offset().x
        };
        let last_left = viewport.right() - tab.size.width.min(viewport.size.width);
        if left < viewport.left() || left > last_left {
            self.handle.scroll_to_item(selected);
            window.defer_presentation_until_layout();
            window.request_animation_frame();
        }
    }
}

/// Where a menu opens from its control.
#[derive(Clone, Copy)]
pub(in crate::frontend) enum Side {
    /// Under its left edge.
    Under,
    /// Under it, by its right edge.
    Below,
    /// Above it, by its right edge.
    Above,
}
impl Desktop {
    pub(in crate::frontend) fn set_theme(
        &mut self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        theme::apply(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            window,
            cx,
        );
        scrollbar::style_library(dark, cx);
        self.nav.palette = Palette::current(cx);
        for (table, frame) in self.table_chrome.tables.values() {
            table.update(cx, |_, cx| cx.notify());
            frame.update(cx, |_, cx| cx.notify());
        }
        self.restyle_monitors(cx);
        self.restyle_rules(cx);
        self.restyle_editor(cx);
        cx.notify();
    }
    fn save_side_nav(&mut self) {
        let nav = &self.nav.side_nav;
        if nav.expanded() && nav.width() != self.prefs.get("navWidth", side_nav::DEFAULT) {
            self.prefs.set("navWidth", nav.width());
        }
        if nav.expanded() != self.prefs.get("navExpanded", false) {
            self.prefs.set("navExpanded", nav.expanded());
        }
    }
    fn side_nav_limit(window: &Window) -> f32 {
        (f32::from(window.viewport_size().width) - MIN_INTERACTIVE_PAGE_WIDTH).max(side_nav::RAIL)
    }
    /// The side navigation's width as drawn: its width now, narrowed while
    /// the window leaves the page less than `MIN_INTERACTIVE_PAGE_WIDTH`.
    pub(in crate::frontend) fn visible_side_nav_width(&self, window: &Window) -> f32 {
        self.nav.side_width.min(Self::side_nav_limit(window))
    }
    /// Reserve the charts' extra inset gradually as the names appear.
    pub(in crate::frontend) fn chart_nav_width(&self, window: &Window) -> f32 {
        if self.navigation_at_top(window) {
            return 0.;
        }
        let width = self.visible_side_nav_width(window);
        width + 8. * side_nav::label_progress(width)
    }
    fn resizing_nav(&self) -> bool {
        self.nav
            .drag
            .as_ref()
            .is_some_and(|(kind, _, _)| kind == "nav")
    }
    /// The drag itself has no lag. On release, toggle or keyboard input
    /// the whole layout eases from the last displayed width to its target.
    fn sample_side_width(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.nav.side_nav.width();
        let policy = if self.resizing_nav() || self.navigation_at_top(window) {
            gpui_kit::base::motion::Transition::new(Duration::ZERO)
        } else {
            theme::fluent(167, theme::ease_move)
        };
        self.nav.side_width =
            gpui_kit::base::motion::transition("side-nav-width", target, policy, window, cx);
    }
    /// Whether the navigation is at the top: chosen there, or moved there
    /// while the window is too narrow for it beside the page.
    pub(in crate::frontend) fn navigation_at_top(&self, window: &Window) -> bool {
        self.nav.nav_top
            || f32::from(window.viewport_size().width)
                < self.nav.side_nav.width() + MIN_PAGE_CONTENT_WIDTH
    }
    /// The side navigation's edge, also on the rail: drag it, use the arrow keys,
    /// Home or End, or double-click to go back to the default width.
    fn nav_splitter(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let focus = window
            .use_keyed_state("nav-splitter-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let dragging = self.resizing_nav();
        let shown = dragging || focus.is_focused(window);
        let grip = div()
            .absolute()
            .top(relative(0.5))
            .mt(px(-16.))
            .left(px(3.))
            .w(px(2.))
            .h(px(32.))
            .rounded(px(1.))
            .bg(if dragging {
                p.accent
            } else {
                theme::token("stroke-strong", p.dark)
            })
            .when(!shown, |grip| {
                grip.opacity(0.)
                    .group_hover("nav-splitter", |style| style.opacity(1.))
            });
        div()
            .id("nav-splitter")
            .group("nav-splitter")
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-4.))
            .w(px(8.))
            .cursor_col_resize()
            .track_focus(&focus)
            .role(Role::Splitter)
            .aria_label(label("shell.nav.resize"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // Stopping the press also skips the default focus transfer.
                    focus.focus(window, cx);
                    if event.click_count >= 2 {
                        this.nav.drag = None;
                        this.nav.side_nav = SideNav::new(true, side_nav::DEFAULT);
                        this.save_side_nav();
                    } else {
                        let start = this.visible_side_nav_width(window);
                        // A new press can interrupt an unfinished slide.
                        if this.nav.side_width != this.nav.side_nav.width() {
                            this.nav.side_nav.drag_to(start);
                        }
                        this.nav.drag = Some(("nav".into(), event.position, start));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let nav = &mut this.nav.side_nav;
                match mirror::logical_key(event.keystroke.key.as_str()) {
                    "left" => nav.step(false),
                    "right" => nav.step(true),
                    "home" => *nav = SideNav::new(true, side_nav::MIN),
                    "end" => *nav = SideNav::new(true, side_nav::MAX),
                    _ => return,
                }
                this.save_side_nav();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(grip)
            .when(self.options.test, |d| {
                d.child(anchor_probe("nav-splitter", self.nav.anchors.clone()))
            })
            .into_any_element()
    }
    pub(in crate::frontend) fn navigation(
        &self,
        top: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let selected = PAGES
            .iter()
            .position(|page| page.0 == self.nav.page)
            .unwrap_or(0);
        let names = PAGES.map(|(page, _)| label(&format!("shell.page.{page}")));
        let nav_scroll = window
            .use_keyed_state("page-navigation-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let scrolls = nav_scroll.max_offset().y >= px(0.5);
        let expanded = self.nav.side_nav.expanded();
        let side_width = self.visible_side_nav_width(window);
        let reveal = side_nav::label_progress(side_width);
        let (gap, labels) = if !top && reveal > 0. {
            // Keep the minimum-width spelling while fading to icons. No
            // intermediate ellipsis, and reversing the drag retraces it.
            let width = side_width.max(side_nav::MIN) - if scrolls { scrollbar::SIZE } else { 0. };
            side_labels(&names, width, window, cx)
        } else {
            (NAV_SPACING, [const { None }; PAGES.len()])
        };
        // Short of room (the compact level `ICONS`), the top tabs show only
        // their icons, as the collapsed side rail does. In between they morph
        // on the selection mark's timing: their widths ease from the names'
        // to the icons' (or back) as the names fade out and the icons in.
        let (morph, fade, morphing) = if top {
            let target = if self.nav.toolbar_fit.borrow().level >= ICONS {
                1.
            } else {
                0.
            };
            // A page opened in place has its bar in place as well: the level
            // the bar settles on for it is no change to watch.
            let slow = if self.nav.page_direction == 0. && self.nav.bar_settling.get() {
                gpui_kit::base::motion::Transition::new(Duration::ZERO)
            } else {
                theme::transition_slow(cx)
            };
            let eased = slow.clone();
            let linear = slow.ease(|t| t);
            let mut sample = |id: &'static str, policy| {
                let motion =
                    gpui_kit::base::motion::transition_with_status(id, target, policy, window, cx);
                match motion.status {
                    MotionStatus::Delayed | MotionStatus::Running => {
                        (motion.value.clamp(0., 1.), true)
                    }
                    _ => (target, false),
                }
            };
            // The widths ease; the names and icons fade on the clock, or
            // the eased start would swap them within two frames.
            let (morph, easing) = sample("page-navigation-icons", eased);
            let (fade, fading) = sample("page-navigation-icons-fade", linear);
            // A first frame is still at the start: drawn as the morph all
            // the same, so the tabs already give way to the end controls.
            (morph, fade, easing || fading)
        } else {
            (0., 0., false)
        };
        let icons = !morphing && morph >= 1.;
        let icon_tab = window.rem_size() + px(2. * NAV_SPACING);
        // Each tab's width while morphing: its name's in the selected weight
        // (as the tab reserves at rest), or the icon's, and the insets.
        let widths = if morphing {
            let size = cx.theme().font_size;
            names
                .iter()
                .map(|name| {
                    let named = window
                        .text_system()
                        .layout_line(
                            name,
                            size,
                            &[theme::text_run(name, theme::LABEL_WEIGHT, cx)],
                            None,
                        )
                        .width
                        + px(2. * NAV_SPACING);
                    named + (icon_tab - named) * morph
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut last_mark = self.nav.mark.get();
        if last_mark.top != top {
            self.nav
                .navigation_regions
                .borrow_mut()
                .fill(Bounds::default());
            last_mark.top = top;
            last_mark.epoch += 1;
            self.nav.mark.set(last_mark);
        }
        let regions = *self.nav.navigation_regions.borrow();
        let owner = cx.entity().downgrade();
        let hover = p.hover;
        let press = p.press;
        let hover_strong = p.hover_strong;
        let update_waiting = self.held.updates.get().is_some_and(|status| {
            matches!(status.state, UpdatePhase::Ready | UpdatePhase::Available)
        });
        let marker_width = theme::dimension("navigationIndicatorWidth");
        // Where the selection mark is: across on top, down at the side. The
        // regions describe the position they were measured in (the entries'
        // container is a row on top, a column at the side); just after a
        // switch they still describe the other one, and the mark waits the
        // frame it takes to measure the new one.
        let marker = (regions[0].size.height > px(0.) && regions[selected + 1].size.width > px(0.))
            .then(|| {
                let mut mark = self.nav.mark.get();
                if mark.selected == selected
                    && (mark.size.height != regions[0].size.height
                        || (top && mark.size.width != regions[0].size.width))
                {
                    mark.epoch += 1;
                }
                mark.selected = selected;
                mark.size = regions[0].size;
                self.nav.mark.set(mark);
                if morphing {
                    // The morphing tabs keep one row and their widths are
                    // known now: the mark follows the chosen one in the same
                    // frame, not a measured frame behind.
                    let before = widths[..selected]
                        .iter()
                        .fold(px(0.), |left, width| left + *width + px(2.));
                    let x = before + widths[selected] / 2. - marker_width / 2.;
                    // Right to left, the row starts at the right.
                    return if gpui_kit::gpui::is_right_to_left_interface() {
                        regions[0].size.width - x - marker_width
                    } else {
                        x
                    };
                }
                let chosen = regions[selected + 1];
                let (id, target) = if top {
                    (
                        "page-navigation-indicator",
                        chosen.center().x - regions[0].left() - marker_width / 2.,
                    )
                } else {
                    (
                        "page-navigation-pane-indicator",
                        chosen.center().y - regions[0].top() - px(8.),
                    )
                };
                gpui_kit::base::motion::transition(
                    format!("{id}-{}", mark.epoch),
                    target,
                    theme::transition_slow(cx),
                    window,
                    cx,
                )
            });
        let top_tabs = window
            .use_keyed_state("page-navigation-top-scroll", cx, |_, _| {
                Rc::new(TopTabScroll::default())
            })
            .read(cx)
            .clone();
        let top_nav_scroll = if top && !morphing && self.compact_process_toolbar(window) {
            Some(top_tabs.handle.clone())
        } else {
            top_tabs.last_layout.set(None);
            None
        };
        let entry_scroll = if top {
            top_nav_scroll.as_ref()
        } else {
            Some(&nav_scroll)
        };
        let container_scroll = entry_scroll.cloned();
        let track_container =
            track_region(0, top, self.nav.navigation_regions.clone(), owner.clone());
        let measure_container = move |bounds, window: &mut Window, cx: &mut App| {
            track_container(
                navigation_content_bounds(bounds, container_scroll.as_ref()),
                window,
                cx,
            );
        };
        let entry = |index: usize, page: Page, glyph: &'static str| {
            let name = &names[index];
            let chosen = index == selected;
            let control = SharedString::from(format!("page-nav-{page}"));
            let title = tr!("shell.pageTitle", page = name.clone(), key = index + 1);
            let has_dot = page == Page::Settings && update_waiting;
            let dot =
                move || has_dot.then(|| div().absolute().size(px(6.)).rounded_full().bg(p.accent));
            gpui_kit::base::Tab::new(("page", index))
                .selected(chosen)
                .line_height(theme::line_height())
                .set_position(index + 1, PAGES.len())
                .accessibility_label(name.clone())
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .rounded(px(4.))
                .px(px(NAV_SPACING))
                .text_color(if chosen { p.ink } else { p.muted })
                // The chosen page keeps its stronger fill while hovered or pressed.
                .hover(move |s| {
                    s.bg(if chosen { hover_strong } else { hover })
                        .text_color(p.ink)
                })
                .active(move |s| s.bg(if chosen { hover_strong } else { press }))
                .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx))
                .on_prepaint({
                    // While the tabs morph they move every frame: note where
                    // they are, without drawing the desktop again each time.
                    let track = track_region(
                        index + 1,
                        top,
                        self.nav.navigation_regions.clone(),
                        owner.clone(),
                    );
                    let regions = self.nav.navigation_regions.clone();
                    let scroll = entry_scroll.cloned();
                    let test_anchor = self
                        .options
                        .test
                        .then(|| (self.nav.anchors.clone(), control.clone()));
                    move |bounds, window, cx| {
                        if let Some((anchors, key)) = &test_anchor {
                            anchors.borrow_mut().insert(key.clone(), bounds);
                        }
                        let bounds = navigation_content_bounds(bounds, scroll.as_ref());
                        if morphing {
                            regions.borrow_mut()[index + 1] = bounds;
                        } else {
                            track(bounds, window, cx);
                        }
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(FrontendAction::Page(page), window, cx);
                }))
                .when(page == Page::History, |tab| {
                    tab.on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                        if *hovered {
                            this.history_prefetch(window, cx);
                        }
                    }))
                })
                .when(top && morphing, |tab| {
                    // The name and the icon over each other, centred in the
                    // easing width: the name fades out over the first 45 % of
                    // the time, the icon in from 35 % (the other way back).
                    let name_alpha = (1. - fade / 0.45).clamp(0., 1.);
                    let icon_alpha = ((fade - 0.35) / 0.65).clamp(0., 1.);
                    let layer = || {
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                    };
                    tab.h(px(32.))
                        .w(widths[index])
                        .px_0()
                        .overflow_hidden()
                        .child(
                            layer().opacity(name_alpha).child(
                                div()
                                    .relative()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .when(chosen, |d| d.font_weight(theme::LABEL_WEIGHT))
                                    .child(name.clone())
                                    .children(dot().map(|dot| dot.top(px(-1.)).right(px(-7.)))),
                            ),
                        )
                        .child(
                            layer().opacity(icon_alpha).child(
                                div()
                                    .relative()
                                    .flex_shrink_0()
                                    .child(theme::glyph(glyph))
                                    .children(dot().map(|dot| dot.top(px(-2.)).right(px(-3.)))),
                            ),
                        )
                })
                .when(top && !morphing && icons, |tab| {
                    // The collapsed side rail's entry, as wide as its icon
                    // and insets; the tooltip names the page.
                    tab.h(px(32.))
                        .w(icon_tab)
                        .px_0()
                        .justify_center()
                        .child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .child(self.moving_icon(&control, glyph, None, None))
                                .children(dot().map(|dot| dot.top(px(-2.)).right(px(-3.)))),
                        )
                        .child(self.icon_probe(&control))
                })
                .when(top && !morphing && !icons, |tab| {
                    // Reserve the selected weight so choosing a tab never moves its neighbors.
                    tab.h(px(32.)).child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .invisible()
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .justify_center()
                                    .when(chosen, |d| d.font_weight(theme::LABEL_WEIGHT))
                                    .child(name.clone()),
                            )
                            .children(dot().map(|dot| dot.top(px(-1.)).right(px(-7.)))),
                    )
                })
                .when(!top, |tab| {
                    tab.h(px(36.))
                        .justify_start()
                        .pr(px(0.))
                        // Give the fading name its gap back before the edge
                        // reaches the last glyph. The icon never moves.
                        .gap(px(gap * reveal * reveal))
                        .when(chosen, |tab| tab.bg(hover_strong))
                        .child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                // In the entry's colour, which brightens on hover.
                                .child(self.moving_icon(&control, glyph, None, None))
                                .children(dot().map(|dot| dot.top(px(-2.)).right(px(-3.)))),
                        )
                        .child(self.icon_probe(&control))
                        .when_some(labels[index].clone(), |tab, label| {
                            let name = div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .child(Text::new_inaccessible(label));
                            if reveal < 1. {
                                tab.child(
                                    div()
                                        .flex()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .opacity(reveal)
                                        .child(crop::partly_shown(name, point(true, false))),
                                )
                            } else {
                                tab.child(name)
                            }
                        })
                })
        };
        if top {
            // Up to the last compact level the tabs keep one row and the page
            // bar steps down a level instead; then they wrap beside "More".
            // Morphing, they keep one row and give way to the end controls:
            // what does not fit yet is cut off at the drag stretch.
            let wrap = self.nav.toolbar_fit.borrow().level >= OWN_ROW
                && !morphing
                && top_nav_scroll.is_none();
            let tabs = gpui_kit::base::Tabs::new("page-navigation")
                .relative()
                .flex()
                .flex_wrap()
                .gap(px(2.))
                .when(wrap, |tabs| tabs.flex_shrink(1.).min_w_0())
                .when(morphing, |tabs| {
                    tabs.flex_nowrap()
                        .flex_shrink(1.)
                        .min_w_0()
                        .overflow_hidden()
                })
                .when(!wrap && !morphing, |tabs| tabs.flex_shrink_0())
                .children(
                    PAGES
                        .iter()
                        .enumerate()
                        .map(|(index, (page, glyph))| entry(index, *page, glyph)),
                )
                .when_some(top_nav_scroll.clone(), |tabs, scroll| {
                    tabs.flex_nowrap()
                        .flex_shrink(1.)
                        .min_w_0()
                        .overflow_x_scroll()
                        .track_scroll(&scroll)
                        .pr(px(scrollbar::SIZE))
                        .child(
                            scrollbar::scrollbar("page-navigation-top-scrollbar", &scroll, p.dark)
                                .horizontal(),
                        )
                        .on_prepaint(move |_, window, _| top_tabs.reveal_selected(selected, window))
                })
                .on_prepaint(measure_container)
                .when_some(marker, |tabs, marker_x| {
                    tabs.child(
                        div()
                            .absolute()
                            // 2 px above the bottom of the chosen tab's row.
                            .top(
                                regions[selected + 1].bottom()
                                    - regions[0].top()
                                    - px(2.)
                                    - theme::dimension("navigationIndicatorHeight"),
                            )
                            .left_at(marker_x)
                            .w(marker_width)
                            .h(theme::dimension("navigationIndicatorHeight"))
                            .rounded(px(2.))
                            .bg(p.accent),
                    )
                });
            return self.page_bar(tabs.into_any_element(), window, cx);
        }
        let toggle_tip = label(if expanded {
            "shell.nav.collapse"
        } else {
            "shell.nav.expand"
        });
        let side_scroll = nav_scroll.clone();
        let side_owner = owner.clone();
        let mut items = gpui_kit::base::Tabs::new("page-navigation")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&nav_scroll)
            .gap(px(4.))
            .when(scrolls, |tabs| tabs.pr(px(scrollbar::SIZE)))
            .on_prepaint(move |bounds, window, cx| {
                measure_container(bounds, window, cx);
                if scrolls != (side_scroll.max_offset().y >= px(0.5)) {
                    window.defer_presentation_until_layout();
                    let owner = side_owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.refresh_region(regions::RegionKind::Navigation, cx);
                        });
                    });
                }
            });
        for (index, (page, glyph)) in PAGES.iter().enumerate() {
            // Components, Settings and About sit apart at the end.
            if *page == Page::Components {
                items = items.child(div().flex_1());
            }
            items = items.child(entry(index, *page, glyph));
        }
        if let Some(marker_y) = marker {
            items = items.child(
                div()
                    .absolute()
                    .left_0()
                    .top(marker_y)
                    .w(px(3.))
                    .h(px(16.))
                    .rounded(px(2.))
                    .bg(p.accent)
                    .when(self.options.test, |d| {
                        d.child(anchor_probe("page-nav-marker", self.nav.anchors.clone()))
                    }),
            );
        }
        div()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(NAV_INSET))
            .pb(px(8.))
            .relative()
            .w(px(self.visible_side_nav_width(window)))
            .child(
                // An entry like the pages': its icon lines up with theirs,
                // at the start of the open pane (Button centres by default).
                Button::new("nav-toggle")
                    .h(px(36.))
                    .px(px(NAV_SPACING))
                    .flex()
                    .items_center()
                    .justify_start()
                    .rounded(px(4.))
                    .text_color(p.muted)
                    .hover(move |s| s.bg(hover).text_color(p.ink))
                    .active(move |s| s.bg(press))
                    .accessibility_label(toggle_tip)
                    .aria_expanded(expanded)
                    .child(theme::glyph("MenuIcon"))
                    .when(self.options.test, |button| {
                        button.child(anchor_probe("nav-toggle", self.nav.anchors.clone()))
                    })
                    .tooltip({
                        // Named for what a click does now: a tip that comes
                        // up after a click must not name the previous state.
                        let owner = owner.clone();
                        move |window, cx| {
                            let expanded = owner
                                .upgrade()
                                .is_some_and(|desktop| desktop.read(cx).nav.side_nav.expanded());
                            widgets::tooltip(
                                label(if expanded {
                                    "shell.nav.collapse"
                                } else {
                                    "shell.nav.expand"
                                }),
                                window,
                                cx,
                            )
                        }
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(
                            FrontendAction::Preference(
                                "navExpanded".into(),
                                json!(!this.nav.side_nav.expanded()),
                            ),
                            window,
                            cx,
                        )
                    })),
            )
            .child(items)
            .child(scrollbar::scrollbar(
                "page-navigation-scrollbar",
                &nav_scroll,
                self.nav.palette.dark,
            ))
            .child(self.nav_splitter(window, cx))
            .into_any_element()
    }
    /// A toolbar button with the shared button style: 32 px, a stroke border with a
    /// stronger bottom edge, the control surface, and the accent while pressed.
    /// Without text it is a square icon button.
    pub(in crate::frontend) fn tool_button(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        glyph: Option<&str>,
        action: FrontendAction,
        pressed: bool,
        cx: &Context<Self>,
    ) -> Button {
        self.tool_face(id, text, glyph, pressed)
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
    }
    /// A toolbar button's face without what a click does.
    pub(in crate::frontend) fn tool_face(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        glyph: Option<&str>,
        pressed: bool,
    ) -> Button {
        let text = text.into();
        let id: SharedString = id.into();
        let p = self.nav.palette;
        let color = if pressed { p.accent } else { p.ink };
        Button::new(id.clone())
            .relative()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .when(text.is_empty(), |b| b.w(px(32.)))
            .when(!text.is_empty(), |b| b.px(px(12.)))
            .rounded(px(4.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .text_color(color)
            .hover(move |s| s.bg(p.control_hover))
            .active(move |s| s.bg(p.press).text_color(p.muted))
            .child(widgets::control_edge(&p))
            .accessibility_label(text.clone())
            .when_some(glyph, |b, name| {
                b.child(self.moving_icon(&id, name, Some(color), None))
                    .child(self.icon_probe(&id))
            })
            .when(!text.is_empty(), |b| b.child(text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
    /// The title row: the brand, the current page's search box and the
    /// window's caption buttons. Everything else in it drags the window.
    pub(in crate::frontend) fn toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let navigation_at_top = self.navigation_at_top(window);
        let window_brand: SharedString = argus_app::config::app_title().into();
        let owner = cx.entity().downgrade();
        let height = theme::dimension("toolbarHeight");
        let start = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(4.))
            .flex_shrink_0()
            // Spanning the side pane lines the search box up with the page.
            .when(!navigation_at_top, |d| {
                d.min_w(px(self.visible_side_nav_width(window)) - px(8.))
            })
            .text_size(theme::font(14.))
            .text_color(p.ink)
            // 24 px: a pixel master at every standard scaling
            // (24/30/36/42/48 device pixels, as on the taskbar).
            .child(widgets::logo(24.))
            .child(window_brand)
            .on_prepaint(track_title(
                0,
                self.nav.toolbar_regions.clone(),
                owner.clone(),
            ));
        let mut toolbar = div()
            .relative()
            .w_full()
            .h(height)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.background)
            .child(
                self.title_row(
                    div()
                        // Exactly the room before the caption buttons.
                        .size_full()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .pl(px(12.))
                        .pr(px(4.))
                        .child(start)
                        .on_prepaint(track_title(2, self.nav.toolbar_regions.clone(), owner)),
                    height,
                    window,
                    cx,
                ),
            );
        if self.has_search() {
            let regions = *self.nav.toolbar_regions.borrow();
            // The row's 4 px inset before the caption buttons, and 8 px more;
            // right to left, the brand is on the right and they on the left.
            let (left, right) = if gpui_kit::gpui::is_right_to_left_interface() {
                (regions[2].left() + px(12.), regions[0].left() - px(8.))
            } else {
                (regions[0].right() + px(8.), regions[2].right() - px(12.))
            };
            if right <= left {
                // No room for the box: forget where it was drawn last.
                self.nav.toolbar_regions.borrow_mut()[1] = Bounds::default();
            } else {
                let filled = !self.process.query.trim().is_empty();
                let focused = self
                    .process
                    .search
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                let empty = self.process.search.read(cx).value().is_empty();
                let placeholder: SharedString = label(self.search_placeholder()).into();
                // A share of the window's width: narrow windows keep more of
                // the title row to drag by. No narrower than its placeholder,
                // no wider than `searchWidth`, and never past its neighbours.
                let fit = self.search_fit(window, cx);
                let width = (window.viewport_size().width * SEARCH_SHARE)
                    .max(fit)
                    .min(theme::dimension("searchWidth"))
                    .min(right - left);
                // The shortcut rests at the end of an empty, idle box that
                // has room for it beside the whole placeholder.
                let hint_width = theme::text_width(SEARCH_HINT, theme::font(11.), window, cx)
                    .ceil()
                    + px(10. + 2. + 8.);
                let hint = empty && !focused && width >= fit + hint_width;
                // Short of room for the whole placeholder, the box says only
                // what it is, and nothing once even that would be cut short.
                let shown: Option<SharedString> = if width >= fit {
                    Some(placeholder.clone())
                } else {
                    let short = label("shell.search.short");
                    let room = theme::text_width(&short, theme::font(13.), window, cx).ceil()
                        + px(34. + 12. + 2.);
                    (room <= width).then(|| short.into())
                };
                // Search input: `Palette::control_face` with a stronger bottom
                // edge; focused, a 2 px accent bottom on `Palette::layer_strong`;
                // while filtering the list, tinted with `Palette::accent`.
                let hover = p.control_hover;
                let (border, background) = if filled {
                    (
                        p.accent.opacity(0.55),
                        theme::mix(p.control_face, p.accent, 0.09),
                    )
                } else if focused {
                    (p.stroke, p.layer_strong)
                } else {
                    (p.stroke, p.control_face)
                };
                // The accent bottom: 2 px while focused, 1 px while filtering.
                let edge = if focused {
                    Some(px(2.))
                } else {
                    filled.then_some(px(1.))
                };
                let face = div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(border)
                    .bg(background)
                    .when(!filled && !focused, |d| d.hover(move |s| s.bg(hover)))
                    .when(edge.is_none(), |d| d.child(widgets::control_edge(&p)))
                    // Icon sits 10 px from the left edge; text starts at 34 px.
                    .when_some(shown.filter(|_| empty), |d, shown| {
                        d.child(widgets::placeholder(
                            shown,
                            px(34.),
                            if hint { hint_width } else { px(12.) },
                            &p,
                        ))
                    })
                    .child(
                        widgets::input(&self.process.search)
                            .appearance(false)
                            .cleanable(true)
                            .h_full()
                            .pl(px(9.))
                            .gap(px(9.))
                            .text_size(theme::font(13.))
                            .aria_label(placeholder)
                            .prefix(icon("SearchIcon", if filled { p.accent } else { p.muted })),
                    )
                    .when(hint, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right(px(7.))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .px(px(5.))
                                        .border_1()
                                        .border_color(p.stroke_strong)
                                        .rounded(px(3.))
                                        .text_size(theme::font(11.))
                                        .text_color(p.faint)
                                        .child(SEARCH_HINT),
                                ),
                        )
                    });
                let anchors = self.nav.toolbar_regions.clone();
                let owner = cx.entity().downgrade();
                let track = track_title(1, anchors, owner);
                let centered = (window.viewport_size().width - width) / 2.;
                let search = div()
                    .id("toolbar-search")
                    .relative()
                    .h(px(32.))
                    .occlude()
                    .child(face)
                    .when_some(edge, |d, width| {
                        d.child(widgets::accent_edge(p.accent, width))
                    })
                    .child(
                        canvas(
                            move |bounds, window, cx| track(bounds, window, cx),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .absolute()
                    .left_at(centered.max(left).min(right - width))
                    .top((height - px(32.)) / 2.)
                    .w(width);
                toolbar = toolbar.child(search);
            }
        }
        toolbar.into_any_element()
    }
    /// The page bar: `leading` (the tabs, or the page's name), a stretch that
    /// drags the window, the page's own controls and "More". At the last
    /// compact level the controls take a row of their own below.
    fn page_bar(
        &self,
        leading: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        // The compact level `fit_toolbar` chose for this frame; the regions
        // measured below belong to it.
        let level = {
            let mut fit = self.nav.toolbar_fit.borrow_mut();
            fit.drawn = Some(fit.level);
            fit.level
        };
        let owner = cx.entity().downgrade();
        let regions = self.nav.bar_regions.clone();
        let settling = self.nav.bar_settling.clone();
        let probe = move |index: usize| {
            let track = track_bar(
                index,
                regions.clone(),
                owner.clone(),
                settling.clone(),
                level,
            );
            canvas(
                move |bounds, window, cx| track(bounds, window, cx),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let controls = self.page_bar_controls(level, window, cx);
        let (inline, own_row) = if level < OWN_ROW {
            (controls, None)
        } else {
            (None, controls)
        };
        let trailing = div()
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .occlude()
            .when_some(inline, |d, controls| {
                d.child(controls)
                    .child(div().w(px(1.)).h(px(20.)).mx_1().bg(p.stroke))
            })
            .child(self.window_picker_button(cx))
            .child(self.more_button(cx))
            .child(probe(0));
        let stretch = div()
            .relative()
            .flex_1()
            .min_w(px(BAR_STRETCH))
            .h(px(32.))
            .window_control_area(WindowControlArea::Drag)
            .child(probe(2));
        div()
            .relative()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .pl(px(if self.navigation_at_top(window) {
                12.
            } else {
                16.
            }))
            .pr(px(BAR_INSET))
            .pb(px(if self.compact_process_toolbar(window) {
                2.
            } else {
                6.
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .child(leading)
                    .child(stretch)
                    .child(trailing),
            )
            .when_some(own_row, |d, controls| {
                // A row too narrow for them all scrolls across, as the top
                // tabs do, rather than cutting the last off at the edge.
                d.child(
                    div()
                        .id("page-bar-controls")
                        .flex()
                        .pt(px(6.))
                        .overflow_x_scroll()
                        .child(controls),
                )
            })
            .child(probe(1))
            .into_any_element()
    }
    /// The current page's own controls in the page bar, if it has any. From
    /// the compact level `FOLD` the labelled choices drop down from a button
    /// instead, until the controls have a row of their own.
    fn page_bar_controls(
        &self,
        level: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.has_controls(window) {
            return None;
        }
        let compact = (FOLD..OWN_ROW).contains(&level);
        let row = div().flex().items_center().gap_2().flex_shrink_0();
        // The services and connections filters are in their columns' headers
        // (`NativeTable::header_filter`).
        let row = match self.nav.page {
            Page::Processes => {
                // Icons only: the names are in the tooltips.
                let views = ProcessView::ALL
                    .iter()
                    .map(|&mode| {
                        (
                            String::new(),
                            Some(process_view_glyph(mode)),
                            FrontendAction::View(mode),
                            self.process.view == mode,
                        )
                    })
                    .collect();
                // The metric chooser comes and goes with its view, at the end
                // of the controls that is free, so that choosing a view moves
                // no button: they end at the bar's far side, and start at the
                // near side of a row of their own.
                let metric =
                    (self.process.view == ProcessView::Treemap).then(|| self.metric_button(cx));
                let (before, after) = if level < OWN_ROW {
                    (metric, None)
                } else {
                    (None, metric)
                };
                row.children(before)
                    .child(self.segments("process-view", views, cx))
                    .child(self.featured_button(cx))
                    .child(self.visibility_controls(cx))
                    .child(self.details_button(cx))
                    .children(after)
            }
            Page::Services => row.child(self.service_actions(cx)),
            Page::Performance => row.child(self.compact_device_controls(cx)),
            Page::Network => {
                // Every connection on its own, or gathered under its program.
                let views = ConnectionView::ALL
                    .iter()
                    .map(|&mode| {
                        let glyph = match mode {
                            ConnectionView::Apps => "AppsIcon",
                            ConnectionView::List => "ListIcon",
                        };
                        (
                            String::new(),
                            Some(glyph),
                            FrontendAction::ConnectionView(mode),
                            self.net_lists.connection_view == mode,
                        )
                    })
                    .collect();
                row.child(self.segments("connection-view", views, cx))
                    .child(self.visibility_controls(cx))
            }
            _ => row.child(self.page_controls(compact, window, cx)),
        };
        Some(row.into_any_element())
    }
    /// Beside the side navigation: the page's name leads the page bar.
    pub(in crate::frontend) fn page_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let title = div()
            .flex()
            .items_center()
            .h(px(32.))
            .flex_shrink_0()
            .font_family(theme::display_font())
            .text_size(theme::font(20.))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(p.ink)
            .whitespace_nowrap()
            .child(label(&format!("shell.page.{}", self.nav.page)));
        self.page_bar(title.into_any_element(), window, cx)
    }
    /// The details pane's button: three modes in turn (always, when a process
    /// is selected, never), a right click picks one. Lit while the pane can
    /// show; the automatic mode has its own glyph.
    fn details_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.process.details_mode;
        let name = |mode: DetailsMode| label(&format!("shell.details.mode.{}", mode.key()));
        let tip = format!(
            "{}\n{}",
            tr!("shell.details.current", mode = name(mode)),
            tr!("shell.details.next", mode = name(mode.next()))
        );
        self.tool_button(
            "details",
            String::new(),
            Some(if mode == DetailsMode::Auto {
                "PanelAutoIcon"
            } else {
                "PanelIcon"
            }),
            FrontendAction::Details(None),
            mode != DetailsMode::Closed,
            cx,
        )
        .accessibility_label(label("shell.details.label"))
        .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.details_menu(window, cx);
            }),
        )
        .into_any_element()
    }
    /// The crosshair window picker, beside "More" on every page: press and
    /// drag onto a target window on screen, then release to locate its process.
    fn window_picker_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let active = self.process.picking_window;
        let title = label("shell.pickWindow.label");
        let tip = format!("{title}\n{}", label("shell.pickWindow.hint"));
        div()
            .relative()
            .flex_shrink_0()
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left {
                    this.begin_window_pick(cx);
                }
            }))
            .child(
                self.tool_face(PICK_WINDOW, "", Some("CrosshairIcon"), active)
                    .when(active, |b| b.border_color(p.accent))
                    .accessibility_label(title)
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.options.fixture.is_some() && this.process.picking_window {
                            this.window_picked(
                                &crate::native_runtime::WindowPickOutcome::Clicked,
                                window,
                                cx,
                            );
                        }
                    })),
            )
            .child(anchor_probe(PICK_WINDOW, self.nav.anchors.clone()))
            .into_any_element()
    }
    /// "More", at the page bar's end on every page: the tools that belong to
    /// no page.
    fn more_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = label("shell.more.label");
        div()
            .relative()
            .flex_shrink_0()
            .child(
                self.tool_face(MORE, "", Some("MoreIcon"), false)
                    .accessibility_label(title.clone())
                    .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| this.open_more_menu(window, cx))),
            )
            .child(anchor_probe(MORE, self.nav.anchors.clone()))
            .into_any_element()
    }
    /// The distribution view's metric: one button, the choices in its menu.
    fn metric_button(&self, cx: &Context<Self>) -> Div {
        let mode = self.process.treemap_mode;
        div()
            .relative()
            .flex_shrink_0()
            .child(
                self.tool_face(
                    TREEMAP_METRIC,
                    label(&format!("processes.treemap.mode.{mode}")),
                    None,
                    false,
                )
                .child(
                    theme::glyph("ChevronDown")
                        .size(px(12.))
                        .text_color(self.nav.palette.ink.opacity(0.78)),
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_metric_menu(window, cx))),
            )
            .child(anchor_probe(TREEMAP_METRIC, self.nav.anchors.clone()))
    }
    fn open_metric_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<MenuItem> = TreemapMode::ALL
            .iter()
            .map(|&mode| {
                MenuItem::new(
                    label(&format!("processes.treemap.mode.{mode}")),
                    FrontendAction::TreemapMode(mode),
                )
                .checked(self.process.treemap_mode == mode)
            })
            .collect();
        self.open_anchored(items, TREEMAP_METRIC, Side::Under, window, cx);
    }

    fn open_more_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![
            MenuItem::new(
                label("shell.more.runTask"),
                FrontendAction::Dialog("task".into(), json!({})),
            )
            .icon("RunTaskIcon")
            .hint("Ctrl+N"),
            MenuItem::new(
                label("shell.more.fileLock"),
                FrontendAction::Dialog("filelock".into(), json!({})),
            )
            .icon("LockIcon")
            .detail(label("shell.more.fileLockDetail")),
            MenuItem::new(
                label("shell.more.rules"),
                FrontendAction::Dialog("rule".into(), json!({})),
            )
            .icon("RulesIcon"),
        ];
        if self.compact_process_toolbar(window) {
            let mut controls = ProcessView::ALL
                .iter()
                .map(|&mode| {
                    MenuItem::new(
                        label(&format!("shell.viewMode.{mode}.label")),
                        FrontendAction::View(mode),
                    )
                    .icon(process_view_glyph(mode))
                    .checked(self.process.view == mode)
                })
                .collect::<Vec<_>>();
            let preference = visibility::preference(Page::Processes);
            let filtered = self.prefs.get::<bool>(preference, false);
            controls.push(MenuItem::separator());
            let featured_only = self.featured_only();
            controls.push(
                MenuItem::new(
                    label("processes.featured.showOnly"),
                    FrontendAction::FeaturedOnly(!featured_only),
                )
                .icon("StarIcon")
                .checked(featured_only),
            );
            controls.push(
                MenuItem::new(
                    label("processes.visibility.toggle"),
                    FrontendAction::Preference(preference.into(), json!(!filtered)),
                )
                .icon("EyeOffIcon")
                .checked(filtered),
            );
            controls.push(
                MenuItem::new(label("shell.details.label"), FrontendAction::Details(None))
                    .icon("PanelIcon")
                    .checked(self.process.details_mode != DetailsMode::Closed),
            );
            // The metric choices have no room on a compact bar; they belong in
            // this menu while the distribution view is the one shown.
            if self.process.view == ProcessView::Treemap {
                controls.push(MenuItem::separator());
                for &mode in TreemapMode::ALL {
                    controls.push(
                        MenuItem::new(
                            label(&format!("processes.treemap.mode.{mode}")),
                            FrontendAction::TreemapMode(mode),
                        )
                        .checked(self.process.treemap_mode == mode),
                    );
                }
            }
            items.push(
                MenuItem::new(label("shell.page.processes"), FrontendAction::CloseOverlay)
                    .icon("AppsIcon")
                    .submenu(controls),
            );
        }
        if self.nav.page.is_list() {
            items.push(
                MenuItem::new(
                    label("shell.more.exportCsv"),
                    FrontendAction::ExportTableCsv,
                )
                .icon("DownloadIcon")
                .disabled(self.exportable_table(cx).is_none()),
            );
        }
        if self.nav.page == Page::History {
            items.push(MenuItem::separator());
            items.extend(self.history_more_items());
        }
        if self.nav.page == Page::Processes {
            items.push(
                MenuItem::new(
                    label("processes.featured.manage"),
                    FrontendAction::Dialog("featured".into(), json!({})),
                )
                .icon("StarIcon"),
            );
        }
        if self.nav.page == Page::Services {
            items.push(
                MenuItem::new(
                    label("services.control.openConsoleTitle"),
                    FrontendAction::Invoke(crate::app_command::UiCommand::OpenServicesConsole),
                )
                .icon("ExternalIcon"),
            );
        }
        // On the history page the chart's keys and gestures come open.
        let open = if self.nav.page == Page::History {
            json!({ "open": { "history": true, "historyMouse": true } })
        } else {
            json!({})
        };
        items.push(MenuItem::separator());
        items.push(
            MenuItem::new(
                label("settings.shortcuts.title"),
                FrontendAction::Dialog("shortcuts".into(), open),
            )
            .icon("KeyboardIcon"),
        );
        self.open_anchored(items, MORE, Side::Below, window, cx);
    }
    /// A list column's filter, under its button in the column's header.
    pub(in crate::frontend) fn open_column_filter(
        &mut self,
        column: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(filter) = tables::column_filter(self.nav.page, column) else {
            return;
        };
        let items = self.filter_menu(filter);
        self.open_anchored(items, &filter.anchor(), Side::Under, window, cx);
    }
    /// Opens `items` from the control recorded as `anchor`: under its left
    /// edge, or by its right edge (above or below it), turning toward the
    /// free side as menus do. Unrecorded, the menu opens at the pointer.
    pub(in crate::frontend) fn open_anchored(
        &mut self,
        items: Vec<MenuItem>,
        anchor: &str,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A second click on the control closes its menu, as in Windows.
        if self.menu_just_shut(anchor) {
            return;
        }
        let bounds = self.nav.anchors.borrow().get(anchor).copied();
        let at = bounds.map_or_else(
            || window.mouse_position(),
            |b| match side {
                Side::Under => point(b.left(), b.bottom() + px(4.)),
                Side::Below => point(b.right(), b.bottom() + px(4.)),
                Side::Above => point(b.right(), b.top() - px(4.)),
            },
        );
        self.open_popup_with_anchor(items, at, Some(anchor), window, cx);
    }
    pub(in crate::frontend) fn has_search(&self) -> bool {
        self.nav.page.is_list()
    }
    /// Whether the process page moves its controls into the "⋯" menu: while
    /// the regular bar, as last measured at this width and navigation, would
    /// leave the table less than one row.
    pub(in crate::frontend) fn compact_process_toolbar(&self, window: &Window) -> bool {
        let viewport = window.viewport_size();
        self.nav.page == Page::Processes
            && self.process.regular_chrome.get().is_some_and(|chrome| {
                chrome.bar_width == self.page_bar_width(window)
                    && chrome.top_navigation == self.navigation_at_top(window)
                    && viewport.height - chrome.reserved_height
                        < self.minimum_process_table_height()
            })
    }

    /// Pages with controls of their own in the page bar.
    fn has_controls(&self, window: &Window) -> bool {
        if self.compact_process_toolbar(window) {
            return false;
        }
        matches!(
            self.nav.page,
            Page::Processes | Page::Services | Page::Network | Page::History
        ) || (self.nav.page == Page::Performance && self.compact_device_layout(window))
    }
    /// The update state the toolbar's update button shows, if it shows one.
    fn update_button(&self) -> Option<&UpdateStatus> {
        self.held
            .updates
            .get()
            .filter(|status| {
                matches!(
                    status.state,
                    UpdatePhase::Ready | UpdatePhase::Available | UpdatePhase::Downloading
                )
            })
            .filter(|status| {
                self.prefs.get::<String>("updateDismissed", String::new())
                    != status.version.as_deref().unwrap_or_default()
            })
    }
    /// Minimum search box width: placeholder plus icon/padding, measured for
    /// the current font face and size.
    fn search_fit(&self, window: &Window, cx: &App) -> Pixels {
        let placeholder = label(self.search_placeholder());
        let size = theme::font(13.);
        let key = search_fit_key(&placeholder, theme::font_epoch());
        if let Some((text, at, fit)) = self.nav.search_fit.borrow().as_ref()
            && *text == key
            && *at == size
        {
            return *fit;
        }
        // The icon and padding on the left, padding on the right, the borders.
        let fit = theme::text_width(&placeholder, size, window, cx).ceil() + px(34. + 12. + 2.);
        *self.nav.search_fit.borrow_mut() = Some((key, size, fit));
        fit
    }
    /// Keeps the page bar inside the window, as the interface's `fitToolbar`:
    /// while its end controls run past the row (the drag stretch before them
    /// already at its least) the bar goes one compact level further each
    /// frame, learning the room the level wanted; it goes back once the bar
    /// has that room. `FOLD` turns the labelled choices into drop-downs
    /// (pages without any skip it), `ICONS` shows the top tabs as their icons
    /// (the side navigation skips it), `OWN_ROW` moves the page's controls to
    /// a row of their own. Each page, text size, language, navigation and the
    /// history page's "Latest" button keeps what it learned: coming back, the
    /// bar starts at the level that room allows. Until a level fits, the
    /// frames drawn at the others are not presented (`track_bar`). Returns the
    /// level to draw.
    pub(in crate::frontend) fn fit_toolbar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u8 {
        let navigation_at_top = self.navigation_at_top(window);
        // The metric chooser shows in the distribution view alone, as wide as
        // the metric's name.
        let metric = self
            .shows_treemap()
            .then(|| self.process.treemap_mode.as_str());
        let key = format!(
            "{}|{}|{}|{}|{:?}|{}|{}",
            self.nav.page,
            self.nav.font_size,
            theme::font_epoch(),
            navigation_at_top,
            argus_core::i18n::revision(),
            // The history page's live button names what a click does.
            self.nav.page == Page::History && self.history_follows(),
            metric.unwrap_or_default()
        );
        let regions = *self.nav.bar_regions.borrow();
        let room = self.page_bar_width(window);
        let mut state = self.nav.toolbar_fit.borrow_mut();
        if state.key != key {
            let mut learned = std::mem::take(&mut state.learned);
            let previous = std::mem::take(&mut state.key);
            if !previous.is_empty() {
                learned.insert(previous, state.need);
            }
            let need = learned.get(&key).copied().unwrap_or_default();
            // The first level this room does not rule out (an unknown need fits).
            let mut level = 0;
            while level < OWN_ROW
                && need[level as usize] > px(0.)
                && room + px(0.5) < need[level as usize]
            {
                level += 1;
            }
            *state = widgets::ToolbarFit {
                key,
                level,
                need,
                drawn: None,
                learned,
            };
            self.nav.bar_settling.set(true);
        }
        let before = state.level;
        while state.level > 0 && room + px(0.5) >= state.need[state.level as usize - 1] {
            state.level -= 1;
        }
        // The regions measure the level last drawn: once the current one is
        // drawn, see whether it fits.
        if state.drawn == Some(state.level)
            && regions[0].size.width > px(0.)
            && regions[1].size.width > px(0.)
        {
            let overflow = trailing_overflow(regions[0], regions[1]);
            if overflow > px(0.5) && state.level < OWN_ROW {
                let need = room + overflow;
                let mut level = state.level;
                state.need[level as usize] = need;
                level += 1;
                // A level that would draw the same bar needs the same room.
                while level < OWN_ROW && !self.draws_level(level, navigation_at_top) {
                    state.need[level as usize] = need;
                    level += 1;
                }
                state.level = level;
            } else {
                self.nav.bar_settling.set(false);
            }
        }
        let level = state.level;
        if level != before {
            // Measure the new level on the next frame even if nothing in the
            // bar changes size.
            let owner = cx.entity().downgrade();
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |_, cx| cx.notify());
            });
        }
        level
    }
    /// The bar's room: the window, less the side navigation beside it.
    pub(in crate::frontend) fn page_bar_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width
            - if self.navigation_at_top(window) {
                px(0.)
            } else {
                px(self.visible_side_nav_width(window))
            }
    }
    /// The page bar's compact level, and whether the top tabs show their
    /// icons at it (`inspectLayout`).
    pub(in crate::frontend) fn bar_state(&self, window: &Window) -> (u8, bool) {
        let level = self.nav.toolbar_fit.borrow().level;
        (level, self.navigation_at_top(window) && level >= ICONS)
    }
    /// Pages whose bar has labelled choices to fold into drop-downs (`FOLD`).
    fn has_choices(&self) -> bool {
        false
    }
    /// Whether the compact `level` draws the bar otherwise than the one
    /// before it: `fit_toolbar` passes over those that do not.
    fn draws_level(&self, level: u8, navigation_at_top: bool) -> bool {
        match level {
            FOLD => self.has_choices(),
            ICONS => navigation_at_top,
            _ => true,
        }
    }
    /// The page bar's height below its first row: the controls' own row at
    /// the last compact level.
    fn bar_extra(&self, level: u8, window: &Window) -> Pixels {
        if level >= OWN_ROW && self.has_controls(window) {
            px(32. + 6.)
        } else {
            px(0.)
        }
    }
    /// What can be done to the selected service, after the services filter.
    /// The service is looked up among the rows the list shows: a selected
    /// service that the filter or the search hides stays selected, but, as
    /// on the process page (`open_selected_action`), nothing acts on a row
    /// that does not show.
    fn service_actions(&self, cx: &Context<Self>) -> Div {
        let selected = self.process.selected.get(&Page::Services).and_then(|name| {
            self.process
                .rows
                .iter()
                .find(|row| row.key == *name)
                .and_then(|row| row.service_info())
                .map(|service| &**service)
        });
        let pending = selected.is_none_or(|s| s.state.ends_with("Pending"));
        let mut row = div().flex().items_center().gap_2();
        for (id, glyph, action, action_key, title, disabled) in [
            (
                "svc-start",
                "PlayIcon",
                argus_core::services::ServiceAction::Start,
                "start",
                "common.start",
                pending || selected.is_some_and(|s| s.state == "running"),
            ),
            (
                "svc-stop",
                "StopIcon",
                argus_core::services::ServiceAction::Stop,
                "stop",
                "common.stop",
                pending || !selected.is_some_and(|s| s.can_stop),
            ),
            (
                "svc-restart",
                "RestartIcon",
                argus_core::services::ServiceAction::Restart,
                "restart",
                "common.restart",
                pending || !selected.is_some_and(|s| s.can_stop),
            ),
        ] {
            let name = selected.map(|s| s.name.clone()).unwrap_or_default();
            let display = selected.map(|s| s.display_name.clone()).unwrap_or_default();
            let tip = label(title);
            row = row.child(
                self.tool_button(
                    id,
                    String::new(),
                    Some(glyph),
                    FrontendAction::Invoke(crate::app_command::UiCommand::ControlService {
                        name,
                        action,
                        display: (!display.is_empty()).then_some(display),
                    }),
                    false,
                    cx,
                )
                .disabled(disabled)
                .when(disabled, |b| b.opacity(0.4))
                .accessibility_label(label(&format!("services.control.{action_key}")))
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx)),
            );
        }
        row
    }
    pub(in crate::frontend) fn statusbar(
        &self,
        compact: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let sys = self.snapshot.as_ref().map(|s| &s.system);
        let version = match self.update_button() {
            Some(updates) => self.update_badge(updates, cx),
            None => self.version_badge(cx),
        };
        let mut figures = div()
            .flex()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            // One line (`height: 1lh`): figures that do not fit drop out whole.
            .h(px(17.) + theme::text_growth(12., 1.4))
            .overflow_hidden()
            // The first line holds this much at least, a line high, so that
            // the first figure too wraps out of sight when it does not fit
            // rather than being cut off; the space between figures is theirs
            // to keep it off the line's start.
            .child(div().w(px(0.)).h_full());
        let cached = super::units::ByteUnit::current().figure(
            sys.map_or(0., |s| s.cached as f64),
            super::units::GIGA,
            1,
        );
        for (index, (key, value)) in [
            (
                "shell.status.threads",
                theme::count(sys.map_or(0., |s| f64::from(s.thread_count))),
            ),
            (
                "shell.status.handles",
                theme::count(sys.map_or(0., |s| f64::from(s.handle_count))),
            ),
            ("shell.status.cached", cached),
            (
                "shell.status.pagedPool",
                theme::memory(sys.map_or(0., |s| s.kernel_paged as f64)),
            ),
            (
                "shell.status.uptime",
                units::status_uptime(sys.map_or(0., |s| s.uptime_ms as f64) / 1000.),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            figures = figures.child(
                div()
                    .flex()
                    .gap_1()
                    .when(index > 0, |figure| figure.pl(px(20.)))
                    .whitespace_nowrap()
                    .child(label(key))
                    .child(div().text_color(p.muted).child(value)),
            );
        }
        let privilege = if self.held.info.elevated {
            "admin"
        } else if self.privileged() {
            "service"
        } else {
            "standard"
        };
        let badge_color = match privilege {
            "admin" => p.accent,
            "service" => p.network,
            _ => p.muted,
        };
        let badge_border = if privilege == "standard" {
            p.stroke
        } else {
            badge_color.opacity(0.4)
        };
        let hint = label(&format!("settings.about.{privilege}"));
        let order_held = self.order_held()
            && self.table_chrome.pointer_in_table
            && self.hover_holds_order()
            && !self.paused;
        let narrow = self.statusbar_narrow(privilege, order_held, window, cx);
        div()
            .pt(px(if compact { 0. } else { 6. }))
            .pb(px(if compact { 1. } else { 8. }))
            .px(px(if narrow { 8. } else { 16. }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(if narrow { 4. } else { 20. }))
            .text_size(theme::font(12.))
            .text_color(p.faint)
            .whitespace_nowrap()
            .child(version)
            // The figures make way first: none come back into the room the
            // narrow bar leaves.
            .child(if narrow { div().flex_1() } else { figures })
            .when(order_held, |d| {
                // A badge in the accent, as the privilege badge beside it;
                // the pointer, not the pause button beside it.
                d.child(
                    div()
                        .id("order-held")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .h(px(20.))
                        .my(px(-2.))
                        .px(px(8.))
                        .border_1()
                        .border_color(p.accent.opacity(0.4))
                        .bg(p.accent.opacity(0.08))
                        .rounded_full()
                        .text_color(p.accent)
                        .child(icon("PointerIcon", p.accent).size(px(12.)))
                        .when(!narrow, |badge| {
                            badge.child(label("shell.status.orderHeld"))
                        })
                        .tooltip(|window, cx| {
                            widgets::wrapping_tooltip(
                                label("shell.status.orderHeldHint").into(),
                                px(320.),
                                window,
                                cx,
                            )
                        }),
                )
            })
            .child(self.refresh_control(narrow, cx))
            .child(
                div()
                    .id("privilege-badge")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(20.))
                    .my(px(-2.))
                    .px(px(8.))
                    .border_1()
                    .border_color(badge_border)
                    .rounded_full()
                    .text_color(badge_color)
                    .child(icon("ShieldIcon", badge_color).size(px(12.)))
                    .when(!narrow, |badge| {
                        badge.child(label(&format!("shell.elevation.{privilege}")))
                    })
                    .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx)),
            )
            .into_any_element()
    }
    /// Whether the status bar keeps only the icons of its badges and of the
    /// refresh control, closer together: while the page column is narrower
    /// than the bar with their names (the figures drop out whole first).
    /// Measured from the text, so that it does not change between frames.
    fn statusbar_narrow(
        &self,
        privilege: &str,
        order_held: bool,
        window: &Window,
        cx: &App,
    ) -> bool {
        let size = theme::font(12.);
        let text = |text: &str| theme::text_width(text, size, window, cx).ceil();
        // An outlined badge's insets and border, with an icon and a gap
        // before its name.
        let badge = px(8. * 2. + 2.);
        let named = badge + px(12. + 5.);
        let lead = match self.update_button() {
            Some(updates) => named + text(&update_texts(updates).0),
            None => badge + text(&self.version_text()),
        };
        // The border; the reading's insets, dot, gaps and chevron; the
        // divider; the pause button.
        let refresh = px(2. + (7. + 6. + 6. + 6. + 12. + 6.) + 1. + (6. + 12. + 6.))
            + text(&self.refresh_reading());
        let privilege = named + text(&label(&format!("shell.elevation.{privilege}")));
        // The version, the figures, the refresh control and the privilege.
        let mut need = px(16. * 2. + 20. * 3.) + lead + refresh + privilege;
        if order_held {
            need += px(20.) + named + text(&label("shell.status.orderHeld"));
        }
        need > self.page_bar_width(window)
    }
    /// The version in the status bar: a test build's commit count with it.
    fn version_text(&self) -> String {
        let build = self.shown_version();
        let short = match build.split_once('+') {
            Some((release, meta)) => {
                format!("{release}+{}", meta.split('.').next().unwrap_or(meta))
            }
            None => build.to_owned(),
        };
        tr!("shell.status.version", version = short)
    }
    /// The refresh control's reading: the rate, or that sampling is paused.
    fn refresh_reading(&self) -> String {
        if self.paused {
            tr!("shell.status.paused")
        } else {
            tr!(
                "shell.status.interval",
                seconds = crate::regional::seconds(self.interval)
            )
        }
    }
    /// The version, a test build's commit count with it (the hash is in the
    /// tooltip): it opens this version's notes, and copies the full version
    /// on a right click.
    fn version_badge(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let build = self.shown_version().to_owned();
        let copied = build.clone();
        let version_hint = tr!(
            "shell.status.versionHint",
            version = build,
            build = self.build_label()
        );
        Button::new("version-badge")
            .flex()
            .items_center()
            .h(px(20.))
            .my(px(-2.))
            .px(px(8.))
            .border_1()
            .border_color(p.stroke)
            .rounded_full()
            .text_color(p.muted)
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .hover(move |s| s.bg(p.hover).text_color(p.ink))
            .active(move |s| s.bg(p.press))
            .accessibility_label(version_hint.clone())
            .tooltip(move |window, cx| widgets::tooltip(version_hint.clone(), window, cx))
            .child(self.version_text())
            .when(self.options.test, |d| {
                d.child(anchor_probe("version-badge", self.nav.anchors.clone()))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_dialog("whatsnew", json!({}), window, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.act(
                        FrontendAction::Copy(copied.clone(), "actions.copyWhat.version"),
                        window,
                        cx,
                    );
                }),
            )
            .into_any_element()
    }
    /// The version badge while an update waits: the download's progress
    /// fills it; ready to install, or a newer portable build out, it wears the
    /// accent. It opens the update; a right click offers to skip the version.
    fn update_badge(&self, updates: &UpdateStatus, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let version = updates.version.clone().unwrap_or_default();
        let (title, hint) = update_texts(updates);
        let progress = update_progress(updates).unwrap_or(0.);
        let filled = updates.state != UpdatePhase::Downloading;
        let color = if filled { p.on_accent } else { p.ink };
        Button::new("update-status")
            .relative()
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(20.))
            .my(px(-2.))
            .px(px(8.))
            .rounded_full()
            .overflow_hidden()
            .text_color(color)
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .when(filled, |b| b.bg(p.accent).hover(|s| s.opacity(0.92)))
            .when(!filled, |b| {
                b.border_1()
                    .border_color(p.stroke)
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(relative(progress as f32))
                            .bg(p.accent.opacity(0.22)),
                    )
            })
            .child(icon("UpdateIcon", color).size(px(12.)))
            .child(title)
            .accessibility_label(hint.clone())
            .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
            .on_click(cx.listener(|this, _, window, cx| {
                this.act(
                    FrontendAction::Dialog("update".into(), json!({})),
                    window,
                    cx,
                )
            }))
            .on_mouse_down(MouseButton::Right, {
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let items = vec![
                        MenuItem::new(
                            label("updates.menu.view"),
                            FrontendAction::Dialog("update".into(), json!({})),
                        )
                        .icon("UpdateIcon"),
                        MenuItem::new(
                            label("updates.menu.dismiss"),
                            FrontendAction::Preference("updateDismissed".into(), json!(version)),
                        )
                        .icon("DismissIcon"),
                    ];
                    this.act(FrontendAction::Popup(items), window, cx);
                })
            })
            .into_any_element()
    }
    /// Sampling in the status bar: a press pauses or resumes every page, the
    /// reading beside it opens the refresh rate.
    fn refresh_control(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let paused = self.paused;
        let color = if paused { p.accent } else { p.muted };
        let pause = label(if paused {
            "shell.resume"
        } else {
            "shell.pause"
        });
        let pause_tip = format!("{pause}\n{}", label("shell.status.holdHint"));
        let rate = label("shell.interval.label");
        let reading = self.refresh_reading();
        div()
            .id("status-rate")
            .relative()
            .flex()
            .items_center()
            .h(px(20.))
            .my(px(-2.))
            .border_1()
            .border_color(if paused {
                p.accent.opacity(0.55)
            } else {
                p.stroke
            })
            .rounded_full()
            .overflow_hidden()
            .text_color(color)
            // The reading, then the pause button at the end: the button stays
            // where it is as the reading changes length with the state.
            .child(
                Button::new("status-interval")
                    .h_full()
                    .pl(px(7.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .hover(move |s| s.bg(p.hover))
                    .active(move |s| s.bg(p.press))
                    .accessibility_label(rate.clone())
                    .child(div().size(px(6.)).rounded_full().bg(if paused {
                        p.faint
                    } else {
                        p.cpu
                    }))
                    .when(!narrow, |button| button.child(reading))
                    .child(icon("ChevronUp", color).size(px(12.)))
                    .tooltip(move |window, cx| widgets::tooltip(rate.clone(), window, cx))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_interval_menu(window, cx)),
                    ),
            )
            .child(div().w(px(1.)).h_full().bg(p.stroke))
            .child(
                Button::new("status-pause")
                    .h_full()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .hover(move |s| s.bg(p.hover))
                    .active(move |s| s.bg(p.press))
                    .accessibility_label(pause)
                    .child(icon(if paused { "PlayIcon" } else { "PauseIcon" }, color).size(px(12.)))
                    .tooltip(move |window, cx| widgets::tooltip(pause_tip.clone(), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(FrontendAction::Pause, window, cx)
                    })),
            )
            .child(anchor_probe(RATE, self.nav.anchors.clone()))
            .into_any_element()
    }
    fn open_interval_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The menu ticks the current one (`open_popup_at`).
        let items = INTERVALS
            .iter()
            .map(|ms| {
                MenuItem::new(
                    tr!(
                        "shell.interval.option",
                        seconds = crate::regional::seconds(*ms)
                    ),
                    FrontendAction::Interval(*ms),
                )
            })
            .collect();
        self.open_anchored(items, RATE, Side::Above, window, cx);
    }
    /// While a splitter is dragged: follows the pointer and ends the drag on
    /// release wherever they happen. The listeners are the window's, in the
    /// capture phase: the root's own move and release listeners need its
    /// hitbox hovered, so a pane over it (the details pane occludes the list)
    /// swallowed them and a press left the splitter dragging after release.
    fn drag_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moving = desktop.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moving.update(cx, |this, cx| this.mouse_move(event, window, cx));
                    }
                });
                let ending = desktop.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = ending.update(cx, |this, cx| this.end_drag(cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
    /// Ends a splitter drag and keeps the size it left.
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if let Some((kind, _, _)) = self.nav.drag.take() {
            if kind == "details" {
                self.prefs.set("detailsWidth", self.process.details_width);
            } else if kind == "perf-sidebar" {
                self.prefs.set("perfSideWidth", self.perf.sidebar_width);
            } else if kind == "nav" {
                self.nav.side_nav.finish_drag();
                self.save_side_nav();
            } else if kind == "vitals" {
                self.finish_vitals_drag(cx);
            }
        }
        cx.notify();
    }
    pub(in crate::frontend) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A release can come before the listeners above are painted (a click
        // within one frame); a move without the button means it came.
        if self.nav.drag.is_some() && event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        if let Some((kind, origin, start)) = &self.nav.drag {
            if kind == "details" {
                self.process.details_width = Self::clamp_details_width(
                    *start - mirror::logical_x(event.position.x - origin.x),
                    window,
                );
                cx.notify();
            } else if kind == "perf-sidebar" {
                self.perf.sidebar_width =
                    (*start + mirror::logical_x(event.position.x - origin.x)).clamp(200., 440.);
                cx.notify();
            } else if kind == "vitals" {
                self.drag_vitals(*start, f32::from(event.position.y - origin.y), cx);
            } else if kind == "nav" {
                let width = *start + mirror::logical_x(event.position.x - origin.x);
                let limit = Self::side_nav_limit(window);
                let nav = &mut self.nav.side_nav;
                let before = nav.width();
                if *start >= limit && width >= *start {
                    // An edge already constrained by the window hasn't moved.
                    nav.set_expanded(true);
                } else {
                    nav.drag_to(width.min(limit));
                }
                if nav.width() != before {
                    cx.notify();
                }
            }
        }
    }
}
impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = (self.options.test
            && std::env::var_os("ARGUS_GPUI_VIEW_TRACE").is_some())
        .then(Instant::now);
        self.nav
            .render_count
            .set(self.nav.render_count.get().wrapping_add(1));
        if std::mem::take(&mut self.nav.page_enter_pending) {
            // Start the entrance motion on first paint, after page-switch work finishes.
            self.nav.page_switched = Instant::now();
            self.hold_entrance(window, cx);
        }
        let p = self.nav.palette;
        self.sample_side_width(window, cx);
        let navigation_at_top = self.navigation_at_top(window);
        let bar_level = self.fit_toolbar(window, cx);
        let bar_extra = self.bar_extra(bar_level, window);
        let toolbar = self.region(
            regions::RegionKind::Toolbar,
            StyleRefinement::default()
                .w_full()
                .h(theme::dimension("toolbarHeight"))
                .flex_shrink_0(),
            cx,
        );
        // Beside the side navigation the page bar heads the page: its row
        // (32 px and the 6 px gap below) and the controls' own row.
        let header = (!navigation_at_top).then(|| {
            self.region(
                regions::RegionKind::Header,
                StyleRefinement::default()
                    .w_full()
                    .h(px(32. + 6.) + bar_extra)
                    .flex_shrink_0(),
                cx,
            )
        });
        // The page is a region: an animation inside the toolbar or a page
        // entrance replays it, and its own frames redraw only it.
        let content = self.region(
            regions::RegionKind::Page,
            StyleRefinement::default().size_full(),
            cx,
        );
        let compact_process = self.compact_process_toolbar(window);
        let table_minimum = if compact_process {
            self.minimum_process_table_height()
                .min(window.viewport_size().height)
        } else {
            px(0.)
        };
        let footer = self.statusbar(compact_process, window, cx);
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .when(!navigation_at_top, |d| {
                let width = px(self.visible_side_nav_width(window));
                d.child(self.region(
                    regions::RegionKind::Navigation,
                    StyleRefinement::default().w(width).h_full().flex_shrink_0(),
                    cx,
                ))
            })
            .child(
                div()
                    .id("page-and-status")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(compact_process, |pane| pane.overflow_y_scroll())
                    .children(header)
                    .child(
                        div()
                            .flex_1()
                            .min_h(table_minimum)
                            .child(self.enter(content, window, cx)),
                    )
                    .child(footer),
            );
        let overlays = self.render_overlays(window, cx);
        let composer = self.search_composer(window, cx);
        self.schedule_chart_tick(window, cx);
        let result = div()
            .id("argus-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.ink)
            .font_family(cx.theme().font_family.clone())
            .text_size(cx.theme().font_size)
            .track_focus(&self.nav.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_drop(cx.listener(Self::accept_dropped_files))
            // Before any text input, which then takes over from it.
            .children(composer)
            .when(self.nav.drag.is_some(), |d| d.child(self.drag_capture(cx)))
            // First, so its press and wheel listeners precede the page's.
            .child(self.table_chrome.tip_layer.clone())
            .child(toolbar)
            .when(navigation_at_top, |d| {
                // The tabs (32 px a row) and their 6 px gap below. With large
                // text or scale they wrap onto more rows (as last laid out).
                // (Just moved from the side, the bounds are the pane's.)
                let tabs = self.nav.navigation_regions.borrow()[0].size;
                let tabs = if self.nav.mark.get().top {
                    tabs.height
                } else {
                    px(32.)
                };
                d.child(
                    self.region(
                        regions::RegionKind::Navigation,
                        StyleRefinement::default()
                            .w_full()
                            .h(tabs.max(px(32.)) + px(6.) + bar_extra)
                            .flex_shrink_0(),
                        cx,
                    ),
                )
            })
            .child(body)
            // Keep the resize cursor and suppress tab hover while dragging
            // across the rail. The window capture listeners still get input.
            .when(self.resizing_nav(), |d| {
                d.child(div().absolute().inset_0().occlude().cursor_col_resize())
            })
            .when(self.resizing_vitals(), |d| {
                // The table observes moves at window level for column edges.
                // Keep it from highlighting a column as the band slides down.
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor_row_resize()
                        .on_mouse_move(|_, _, cx| cx.stop_propagation()),
                )
            })
            .children(overlays);
        if let Some(render_started) = render_started {
            println!(
                "{}",
                json!({"event":"ui-render-cost","micros":render_started.elapsed().as_micros(),"page":self.nav.page})
            );
        }
        result
    }
}

fn navigation_content_bounds(
    entry: Bounds<Pixels>,
    scroll: Option<&ScrollHandle>,
) -> Bounds<Pixels> {
    scroll.map_or(entry, |scroll| {
        unscrolled(entry, scroll.offset(), scroll.is_mirrored())
    })
}

/// `entry` where it lies unscrolled, painted at `offset` by a scroller whose
/// children are `mirrored`: they move the other way then.
fn unscrolled(mut entry: Bounds<Pixels>, offset: Point<Pixels>, mirrored: bool) -> Bounds<Pixels> {
    if mirrored {
        entry.origin.x += offset.x;
    } else {
        entry.origin.x -= offset.x;
    }
    entry.origin.y -= offset.y;
    entry
}

fn track_region<const N: usize>(
    index: usize,
    top: bool,
    regions: Rc<RefCell<[Bounds<Pixels>; N]>>,
    owner: WeakEntity<Desktop>,
) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, cx| {
        let scale = window.scale_factor();
        let previous = regions.borrow()[index];
        if !state::bounds_changed(previous, bounds, scale) {
            return;
        }
        regions.borrow_mut()[index] = bounds;
        // Only vertical changes can move the side marker. A changing
        // divider would otherwise queue another render for every tab.
        if !top
            && previous.origin.y == bounds.origin.y
            && previous.size.height == bounds.size.height
        {
            return;
        }
        // The entries' container (the first region) only longer or shorter
        // along its row or column, as when the window is resized, moves none
        // of the entries (those that move are measured themselves): it is
        // noted for the next render rather than drawing the desktop again.
        let row = |b: Bounds<Pixels>| b.size.width > b.size.height;
        let stretched = index == 0
            && !state::measurement_changed(previous.origin.x, bounds.origin.x, scale)
            && !state::measurement_changed(previous.origin.y, bounds.origin.y, scale)
            && row(previous) == row(bounds)
            && if row(bounds) {
                !state::measurement_changed(previous.size.height, bounds.size.height, scale)
            } else {
                !state::measurement_changed(previous.size.width, bounds.size.width, scale)
            };
        if stretched {
            return;
        }
        let owner = owner.clone();
        window.defer(cx, move |_, cx| {
            let _ = owner.update(cx, |_, cx| cx.notify());
        });
    }
}

/// Measures the title row's brand and the row itself (the search box sits
/// between them), and the search box for tests. When the brand or the row
/// moves, the toolbar alone draws again to place the search box: a desktop
/// notification would draw the whole page again, in the middle of its entrance.
fn track_title(
    index: usize,
    regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    owner: WeakEntity<Desktop>,
) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, cx| {
        let scale = window.scale_factor();
        if !state::bounds_changed(regions.borrow()[index], bounds, scale) {
            return;
        }
        regions.borrow_mut()[index] = bounds;
        if index == 1 {
            return;
        }
        let owner = owner.clone();
        window.defer(cx, move |_, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.refresh_region(regions::RegionKind::Toolbar, cx)
            });
        });
    }
}

/// How far the page bar's end controls `trailing` reach past the bar's end
/// inset: past its right edge, or its left edge in a right-to-left
/// interface, where they end the row on the left.
fn trailing_overflow(trailing: Bounds<Pixels>, bar: Bounds<Pixels>) -> Pixels {
    if gpui_kit::gpui::is_right_to_left_interface() {
        bar.left() + px(BAR_INSET) - trailing.left()
    } else {
        trailing.right() - (bar.right() - px(BAR_INSET))
    }
}

/// Measures the page bar's end controls and the bar (`fit_toolbar`), and its
/// drag stretch for tests. Another page's controls move them on its first
/// frame: the bar steps to another level (and the desktop draws again) only
/// if it no longer fits at the level drawn. While the bar is `settling`, a
/// frame at a `level` that does not fit is only measured: the controls never
/// show at the end of the row and then jump below it.
fn track_bar(
    index: usize,
    regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    owner: WeakEntity<Desktop>,
    settling: Rc<Cell<bool>>,
    level: u8,
) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, cx| {
        let scale = window.scale_factor();
        if !state::bounds_changed(regions.borrow()[index], bounds, scale) {
            return;
        }
        regions.borrow_mut()[index] = bounds;
        if index == 2 {
            return;
        }
        if settling.get() && level < OWN_ROW {
            let [trailing, bar, _] = *regions.borrow();
            if trailing.size.width > px(0.)
                && bar.size.width > px(0.)
                && trailing_overflow(trailing, bar) > px(0.5)
            {
                window.defer_presentation_until_layout();
            }
        }
        let owner = owner.clone();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.fit_toolbar(window, cx);
            });
        });
    }
}

/// Records an element's bounds under `key`: a menu it opens hangs from them,
/// and tests reach it there (`clickAnchor`).
pub(in crate::frontend) fn anchor_probe(
    key: impl Into<SharedString>,
    anchors: Rc<RefCell<HashMap<SharedString, Bounds<Pixels>>>>,
) -> impl IntoElement {
    let key = key.into();
    canvas(
        move |bounds, _, _| {
            anchors.borrow_mut().insert(key, bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The share of an update received, once the installer's size is known.
fn update_progress(updates: &UpdateStatus) -> Option<f64> {
    updates
        .total
        .filter(|total| *total > 0)
        .map(|total| (updates.received as f64 / total as f64).clamp(0., 1.))
}

/// The update badge's text and its tooltip.
fn update_texts(updates: &UpdateStatus) -> (String, String) {
    let version = updates.version.clone().unwrap_or_default();
    match updates.state {
        UpdatePhase::Downloading => (
            match update_progress(updates) {
                Some(progress) => tr!(
                    "settings.update.status.downloadingPercent",
                    version = version,
                    percent = (progress * 100.).floor() as u64
                ),
                None => tr!("settings.update.status.downloading", version = version),
            },
            tr!("updates.button.downloadingTitle", version = version),
        ),
        UpdatePhase::Available => (
            tr!("updates.badge.available", version = version),
            tr!("updates.button.availableTitle", version = version),
        ),
        // Of the rest, only a ready update has a button (`update_button`).
        UpdatePhase::Ready
        | UpdatePhase::Disabled
        | UpdatePhase::Idle
        | UpdatePhase::Checking
        | UpdatePhase::UpToDate
        | UpdatePhase::Installing
        | UpdatePhase::Error => (
            tr!("updates.badge.ready", version = version),
            tr!("updates.button.title", version = version),
        ),
    }
}

#[cfg(test)]
mod navigation_marker_tests {
    use super::unscrolled;
    use gpui_kit::gpui::{Bounds, point, px, size};

    #[test]
    fn search_width_expires_when_only_the_font_family_changes() {
        use super::search_fit_key;
        assert_ne!(search_fit_key("Search", 10), search_fit_key("Search", 11));
        assert_ne!(search_fit_key("Search", 11), search_fit_key("Find", 11));
    }

    #[test]
    fn scrolling_an_entry_keeps_the_indicator_at_its_centre() {
        let fixed = Bounds::new(point(px(30.), px(175.)), size(px(120.), px(36.)));
        for offset in [
            point(px(0.), px(0.)),
            point(px(0.), px(-80.)),
            point(px(-45.), px(0.)),
        ] {
            let painted = Bounds::new(fixed.origin + offset, fixed.size);
            let content = unscrolled(painted, offset, false);
            assert_eq!(content, fixed);
            assert_eq!(content.center() + offset, painted.center());
            // Mirrored, the same offset moved it the other way.
            let painted = Bounds::new(
                point(fixed.left() - offset.x, fixed.top() + offset.y),
                fixed.size,
            );
            assert_eq!(unscrolled(painted, offset, true), fixed);
        }
    }
}
