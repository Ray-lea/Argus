//! Context menu geometry, entries and keyboard/pointer interaction.
use super::*;

/// `.menu-item`: row height, and its padding and the gap between icon, label and hint.
const ROW: f32 = 30.;
const GAP: f32 = 10.;
const ICON: f32 = 16.;
/// The submenu arrow (`ChevronRight size={12}`).
const CHEVRON: f32 = 12.;
/// `.menu`: padding inside its 1 px border, and its minimum width.
const INSET: f32 = 4.;
const MIN_WIDTH: f32 = 220.;
/// `.menu-sep`: a 1 px line with 4 px above and below.
const SEPARATOR: f32 = 9.;
/// Room kept from the window's edges.
const MARGIN: f32 = 8.;
/// How long after a press on a menu's control closed the menu the click
/// it makes still leaves the menu closed (`Desktop::menu_shut`).
const SHUT_CLICK: Duration = Duration::from_secs(1);
/// Hover time before a submenu opens or another item closes it (Windows uses about 400 ms).
const SUBMENU_DELAY: Duration = Duration::from_millis(250);
/// `flyout-in`. A menu or submenu that closes goes at once.
const ENTER_SECONDS: f32 = 0.167;
/// The scale `flyout-in` starts from. The menu position depends on its size
/// at that moment, so one that opens up or left of the pointer overlaps it
/// by the difference once grown; menus here are placed the same way.
const ENTER_SCALE: f32 = 0.96;

/// Where the keyboard is in an open menu. The first item
/// takes it when the menu opens, and the highlight shows once a key moves it
/// (`:focus-visible`).
#[derive(Clone, Copy, PartialEq)]
enum MenuFocus {
    None,
    Top(usize),
    Sub(usize),
}

/// An entry of the menu itself or of its open submenu.
#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Top(usize),
    Sub(usize),
}

struct Submenu {
    /// The item of the menu that owns it.
    owner: usize,
    opened: Instant,
}

/// A surface of a menu.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Menu,
    Submenu,
}

/// An open context menu.
pub(super) struct Popup {
    items: Vec<MenuItem>,
    /// The pointer when it opened: the menu grows from there toward free space.
    position: Point<Pixels>,
    /// The window's size then; resizing the window closes the menu.
    viewport: Size<Pixels>,
    opened: Instant,
    focus_handle: FocusHandle,
    focus: MenuFocus,
    focus_visible: bool,
    hovered: Option<Entry>,
    sub: Option<Submenu>,
    /// The pending hover change of the submenu.
    timer: Option<Task<()>>,
    /// The control the menu drops from (`Desktop::open_anchored`).
    anchor: Option<String>,
}

impl Popup {
    fn children(&self) -> &[MenuItem] {
        self.sub
            .as_ref()
            .and_then(|sub| self.items.get(sub.owner))
            .map_or(&[], |owner| &owner.children)
    }
    fn item(&self, entry: Entry) -> Option<&MenuItem> {
        match entry {
            Entry::Top(index) => self.items.get(index),
            Entry::Sub(index) => self.children().get(index),
        }
    }
    /// Whether the keyboard is in the submenu.
    fn in_sub(&self) -> bool {
        matches!(self.focus, MenuFocus::Sub(_)) && self.sub.is_some()
    }
}

/// Items that take the keyboard and clicks.
fn enabled(items: &[MenuItem]) -> impl Iterator<Item = usize> + '_ {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| !item.separator && !item.disabled)
        .map(|(index, _)| index)
}

/// Separators only between items, one at a time.
fn tidy(items: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut out: Vec<MenuItem> = Vec::with_capacity(items.len());
    for mut item in items {
        if item.separator && out.last().is_none_or(|last| last.separator) {
            continue;
        }
        item.children = tidy(std::mem::take(&mut item.children));
        out.push(item);
    }
    if out.last().is_some_and(|last| last.separator) {
        out.pop();
    }
    out
}

/// Flips a staying check where it is drawn; an owner showing a count of its
/// checked entries counts again.
fn toggle_in_place(popup: &mut Popup, entry: Entry) {
    match entry {
        Entry::Top(index) => {
            if let Some(item) = popup.items.get_mut(index) {
                item.checked = !item.checked;
            }
        }
        Entry::Sub(index) => {
            let Some(owner) = popup
                .sub
                .as_ref()
                .and_then(|sub| popup.items.get_mut(sub.owner))
            else {
                return;
            };
            if let Some(item) = owner.children.get_mut(index) {
                item.checked = !item.checked;
            }
            if owner.detail.is_some() {
                let entries = owner.children.iter().filter(|item| !item.separator);
                let checked = entries.clone().filter(|item| item.checked).count();
                owner.detail = Some(format!("{checked}/{}", entries.count()));
            }
        }
    }
}

/// How much shows of a surface that opened at `since` (`flyout-in`).
fn entered(since: Instant, reduce: bool) -> f32 {
    if reduce {
        1.
    } else {
        theme::ease_out((since.elapsed().as_secs_f32() / ENTER_SECONDS).min(1.))
    }
}

/// Whether a menu is open.
#[derive(Default)]
struct Presence {
    open: bool,
}

impl Global for Presence {}

/// Whether a menu is open. No hover hint shows meanwhile
/// (`widgets::tooltip`): a hint's delay and the element it belongs to know
/// nothing of a menu opened over them, and the hint would show on top of it.
pub(super) fn in_the_way(cx: &App) -> bool {
    cx.try_global::<Presence>()
        .is_some_and(|presence| presence.open)
}

/// Whether a menu of `rows` items fits a window `height` tall. A menu does
/// not scroll: a list that may outgrow the window is checked before it is
/// offered.
pub(super) fn fits(rows: usize, height: Pixels) -> bool {
    px(ROW * rows as f32 + 2. * (INSET + 1. + MARGIN)) <= height
}

/// A menu's border box and where each entry starts in it.
struct MenuLayout {
    size: Size<Pixels>,
    tops: Vec<f32>,
}

/// The menu's size: as wide as its widest row
/// (no narrower than 220 px), 30 px per item and 9 px per separator.
fn measure(items: &[MenuItem], window: &Window, cx: &App) -> MenuLayout {
    let text = theme::font(13.);
    let hint = theme::font(12.);
    let width = |s: &str, size| f32::from(theme::text_width(s, size, window, cx).ceil());
    let mut widest = MIN_WIDTH;
    let mut y = 1. + INSET;
    let mut tops = Vec::with_capacity(items.len());
    for item in items {
        tops.push(y);
        if item.separator {
            y += SEPARATOR;
            continue;
        }
        let mut row = GAP + ICON + GAP + width(&item.label, text) + GAP;
        if let Some(hint_text) = item.hint {
            row += GAP + width(hint_text, hint);
        }
        if let Some(detail) = &item.detail {
            row += GAP + width(detail, hint);
        }
        if !item.children.is_empty() {
            row += GAP + CHEVRON;
        }
        widest = widest.max(row + 2. * (INSET + 1.));
        y += ROW;
    }
    MenuLayout {
        size: size(px(widest), px(y + INSET + 1.)),
        tops,
    }
}

/// The menu at the pointer, opening toward the free side as Windows menus do.
/// `menu` is its size as placed (`ENTER_SCALE`).
fn menu_origin(at: Point<Pixels>, menu: Size<Pixels>, viewport: Size<Pixels>) -> Point<Pixels> {
    let margin = px(MARGIN);
    let x = if at.x + menu.width > viewport.width - margin {
        (at.x - menu.width).max(margin)
    } else {
        at.x
    };
    let y = if at.y + menu.height > viewport.height - margin {
        (at.y - menu.height).max(margin)
    } else {
        at.y
    };
    point(x.max(px(0.)), y.max(px(0.)))
}

/// A submenu beside its owner, toward the free side, its first item level
/// with the owner. `sub` is its width as placed (`ENTER_SCALE`) and its
/// height once grown, so that a long one moved up from the bottom stays
/// inside the window.
fn submenu_origin(
    menu: Point<Pixels>,
    menu_size: Size<Pixels>,
    owner_top: f32,
    sub: Size<Pixels>,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let margin = px(MARGIN);
    let left = menu.x + px(1. + INSET);
    let right = menu.x + menu_size.width - px(1. + INSET);
    let top = menu.y + px(owner_top);
    let x = if right + sub.width > viewport.width - margin {
        (left - sub.width + px(4.)).max(margin)
    } else {
        right - px(4.)
    };
    let y = (top - px(5.))
        .min(viewport.height - margin - sub.height)
        .max(margin);
    point(x, y)
}

impl Desktop {
    /// Opens `items` at the pointer, taking the keyboard.
    pub(in crate::frontend) fn open_popup(
        &mut self,
        items: Vec<MenuItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = window.mouse_position();
        self.open_popup_at(items, at, window, cx);
    }

    /// Opens `items` at `at`, taking the keyboard.
    pub(in crate::frontend) fn open_popup_at(
        &mut self,
        items: Vec<MenuItem>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let interval = self.interval;
        let items = tidy(
            items
                .into_iter()
                .map(|item| {
                    let checked = item.checked
                        || matches!(item.action, FrontendAction::Interval(ms) if ms == interval);
                    item.checked(checked)
                })
                .collect(),
        );
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        // A right press on a table row also opens the table's own (empty)
        // menu, which takes the keyboard once this press is through: take it back.
        let handle = focus_handle.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this
                .overlay
                .popup
                .as_ref()
                .is_some_and(|popup| popup.focus_handle == handle)
            {
                handle.focus(window, cx);
            }
        });
        let first = enabled(&items).next();
        self.overlay.popup = Some(Popup {
            focus: first.map_or(MenuFocus::None, MenuFocus::Top),
            items,
            position: at,
            viewport: window.viewport_size(),
            opened: Instant::now(),
            focus_handle,
            focus_visible: false,
            hovered: None,
            sub: None,
            timer: None,
            anchor: None,
        });
        cx.set_global(Presence { open: true });
        window.refresh();
        cx.notify();
    }

    /// Marks the open menu as dropping from the control `anchor`.
    pub(in crate::frontend) fn anchor_menu(&mut self, anchor: &str) {
        if let Some(popup) = &mut self.overlay.popup {
            popup.anchor = Some(anchor.to_owned());
        }
    }

    /// Whether a press on the control `anchor` has just closed its menu: the
    /// click it makes leaves the menu closed instead of opening it again.
    pub(in crate::frontend) fn menu_just_shut(&mut self, anchor: &str) -> bool {
        self.overlay
            .menu_shut
            .take()
            .is_some_and(|(shut, at)| shut == anchor && at.elapsed() < SHUT_CLICK)
    }

    /// Drops the menu as its page goes.
    pub(in crate::frontend) fn drop_menu(&mut self, cx: &mut Context<Self>) {
        if self.overlay.popup.take().is_some() {
            cx.set_global(Presence::default());
        }
    }

    /// Replaces the open menu's entries with others of the same arrangement,
    /// after a staying item changed what the rest say or allow. The keyboard
    /// and an open submenu stay where they are.
    pub(in crate::frontend) fn update_popup(&mut self, items: Vec<MenuItem>) {
        let items = tidy(items);
        if let Some(popup) = &mut self.overlay.popup
            && popup.items.len() == items.len()
        {
            popup.items = items;
        }
    }

    /// The open menu as tests see it: whether it has the keyboard, the item
    /// the keyboard is on, and the open submenu (test control `inspectMenu`).
    pub(in crate::frontend) fn menu_state(&self, window: &Window) -> Value {
        let Some(popup) = &self.overlay.popup else {
            return json!({"open": false});
        };
        let item = |items: &[MenuItem], index: usize| {
            items
                .get(index)
                .map(|item| json!({"label": item.label, "checked": item.checked}))
        };
        let (place, index) = match popup.focus {
            MenuFocus::None => ("none", None),
            MenuFocus::Top(index) => ("menu", Some(index)),
            MenuFocus::Sub(index) => ("submenu", Some(index)),
        };
        let focused = index.and_then(|index| match popup.focus {
            MenuFocus::Sub(_) => item(popup.children(), index),
            _ => item(&popup.items, index),
        });
        json!({
            "open": true,
            "keyboard": popup.focus_handle.is_focused(window),
            "focus": {"in": place, "index": index, "item": focused},
            "submenu": popup.sub.as_ref().map(|sub| sub.owner),
            "items": popup.items.iter().map(|item| &item.label).collect::<Vec<_>>(),
            "disabled": popup.items.iter().map(|item| item.disabled).collect::<Vec<_>>(),
            "checked": popup.items.iter().map(|item| item.checked).collect::<Vec<_>>(),
        })
    }

    /// Closes the menu, which goes at once. The keyboard goes back to the
    /// window unless an item gave it to something else.
    pub(in crate::frontend) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.overlay.popup.take() else {
            return;
        };
        if popup.focus_handle.contains_focused(window, cx) {
            self.nav.focus.focus(window, cx);
        }
        cx.set_global(Presence::default());
        // The rows re-sort once the input that closed the menu is through: a
        // press on another row must still find the rows it was aimed at.
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, _, cx| {
                let hold = this.holds_order();
                this.rebuild_rows(hold, cx);
                cx.notify();
            });
        })
        .detach();
        window.refresh();
        cx.notify();
    }

    /// The window going to the background or changing size closes the menu,
    /// as the interface's did on `blur` and `resize`.
    pub(in crate::frontend) fn watch_menu_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.close_menu(window, cx);
                }
            }));
        self.subscriptions
            .push(cx.observe_window_bounds(window, |this, window, cx| {
                if this
                    .overlay
                    .popup
                    .as_ref()
                    .is_some_and(|popup| popup.viewport != window.viewport_size())
                {
                    this.close_menu(window, cx);
                }
            }));
    }

    /// Opens the submenu of the menu's item `owner`, moving the keyboard into it if `focus`.
    fn open_submenu(&mut self, owner: usize, focus: bool) {
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        if popup.sub.as_ref().is_none_or(|sub| sub.owner != owner) {
            // Another item's submenu gives way to this one.
            popup.sub = Some(Submenu {
                owner,
                opened: Instant::now(),
            });
        }
        let first = enabled(popup.children()).next();
        if focus && let Some(first) = first {
            popup.focus = MenuFocus::Sub(first);
        }
    }

    /// Closes the submenu; `refocus` gives the keyboard back to its owner.
    fn close_submenu(&mut self, refocus: bool) {
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        let owner = popup.sub.take().map(|sub| sub.owner);
        popup.hovered = popup.hovered.filter(|entry| matches!(entry, Entry::Top(_)));
        match (refocus, owner) {
            (true, Some(owner)) => popup.focus = MenuFocus::Top(owner),
            // The item that had the keyboard is gone.
            _ if matches!(popup.focus, MenuFocus::Sub(_)) => popup.focus = MenuFocus::None,
            _ => {}
        }
    }

    /// Opens or closes the submenu after the hover delay.
    fn submenu_later(&mut self, open: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SUBMENU_DELAY).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // This task is the one running: let it finish rather than cancel it.
                if let Some(task) = this
                    .overlay
                    .popup
                    .as_mut()
                    .and_then(|popup| popup.timer.take())
                {
                    task.detach();
                }
                match open {
                    Some(owner) => this.open_submenu(owner, false),
                    None => this.close_submenu(false),
                }
                window.refresh();
                cx.notify();
            });
        });
        if let Some(popup) = &mut self.overlay.popup {
            popup.timer = Some(task);
        }
    }

    /// The pointer entering or leaving an entry.
    fn menu_hover(
        &mut self,
        entry: Entry,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        if hovered {
            popup.hovered = Some(entry);
        } else if popup.hovered == Some(entry) {
            popup.hovered = None;
        }
        // Only the menu's own items open and close the submenu.
        if hovered && let Entry::Top(index) = entry {
            popup.timer = None;
            let owner = !popup.items[index].children.is_empty();
            let open = popup.sub.is_some();
            if owner {
                self.submenu_later(Some(index), window, cx);
            } else if open {
                self.submenu_later(None, window, cx);
            }
        }
        window.refresh();
        cx.notify();
    }

    /// A click on an entry, or Enter or Space on the focused one.
    fn menu_activate(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        let Some((owner, action, stay)) = popup
            .item(entry)
            .filter(|item| !item.disabled && !item.separator)
            .map(|item| (!item.children.is_empty(), item.action.clone(), item.stay))
        else {
            return;
        };
        popup.timer = None;
        if stay {
            toggle_in_place(popup, entry);
            self.act(action, window, cx);
            window.refresh();
            cx.notify();
            return;
        }
        if let Entry::Top(index) = entry
            && owner
        {
            self.open_submenu(index, true);
            window.refresh();
            cx.notify();
            return;
        }
        self.close_menu(window, cx);
        self.act(action, window, cx);
    }

    /// Keys while a menu is open; it takes them all, as the interface's menu
    /// blocked the window's shortcuts.
    pub(in crate::frontend) fn menu_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        let in_sub = popup.in_sub();
        match key {
            "escape" if in_sub => {
                popup.timer = None;
                self.close_submenu(true);
            }
            "escape" => {
                self.close_menu(window, cx);
                return;
            }
            "left" if in_sub => {
                popup.timer = None;
                self.close_submenu(true);
            }
            "right" | "enter" | "space" => {
                let entry = match popup.focus {
                    MenuFocus::Top(index) => Entry::Top(index),
                    MenuFocus::Sub(index) if in_sub => Entry::Sub(index),
                    _ => return,
                };
                let owner = popup
                    .item(entry)
                    .is_some_and(|item| !item.children.is_empty());
                if key == "right" && !owner {
                    return;
                }
                popup.focus_visible = true;
                self.menu_activate(entry, window, cx);
                return;
            }
            "down" | "up" => {
                let (list, current) = if in_sub {
                    let current = match popup.focus {
                        MenuFocus::Sub(index) => Some(index),
                        _ => None,
                    };
                    (enabled(popup.children()).collect::<Vec<_>>(), current)
                } else {
                    let current = match popup.focus {
                        MenuFocus::Top(index) => Some(index),
                        _ => None,
                    };
                    (enabled(&popup.items).collect::<Vec<_>>(), current)
                };
                if list.is_empty() {
                    return;
                }
                let len = list.len() as isize;
                let at = current
                    .and_then(|current| list.iter().position(|index| *index == current))
                    .map_or(-1, |at| at as isize);
                let next = if key == "down" {
                    (at + 1).rem_euclid(len)
                } else {
                    (at - 1 + len).rem_euclid(len)
                } as usize;
                popup.focus = if in_sub {
                    MenuFocus::Sub(list[next])
                } else {
                    MenuFocus::Top(list[next])
                };
                popup.focus_visible = true;
            }
            _ => return,
        }
        window.refresh();
        cx.notify();
    }

    /// The open menu and its submenu over everything.
    pub(in crate::frontend) fn menu_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let popup = self.overlay.popup.as_ref()?;
        let viewport = window.viewport_size();
        let mut animating = false;
        let surfaces = self.menu_surfaces(popup, &mut animating, window, cx);
        if animating {
            window.request_animation_frame();
        }
        let layer = div()
            .id("menu-layer")
            .w(viewport.width)
            .h(viewport.height)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            // A press anywhere else closes the menu and still reaches what is there.
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // On the menu's own control, the press only closes it.
                let anchor = this
                    .overlay
                    .popup
                    .as_ref()
                    .and_then(|popup| popup.anchor.clone());
                this.overlay.menu_shut = anchor
                    .filter(|anchor| {
                        this.nav
                            .anchors
                            .borrow()
                            .get(anchor.as_str())
                            .is_some_and(|bounds| bounds.contains(&event.position))
                    })
                    .map(|anchor| (anchor, Instant::now()));
                this.close_menu(window, cx);
            }))
            .children(surfaces);
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(layer))
                .with_priority(gpui_kit::base::POPUP_PRIORITY)
                .into_any_element(),
        )
    }

    /// A menu's surfaces, lowest first: the menu and its open submenu.
    /// `animating` is set while either is on its way in.
    fn menu_surfaces(
        &self,
        popup: &Popup,
        animating: &mut bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let reduce = cx.reduce_motion();
        let viewport = window.viewport_size();
        let placed = |size: Size<Pixels>| {
            if reduce {
                size
            } else {
                gpui_kit::size(size.width * ENTER_SCALE, size.height * ENTER_SCALE)
            }
        };
        let layout = measure(&popup.items, window, cx);
        let origin = menu_origin(popup.position, placed(layout.size), viewport);
        let opacity = entered(popup.opened, reduce);
        *animating |= opacity < 1.;
        let mut surfaces = vec![
            self.menu_surface(
                popup,
                &popup.items,
                Part::Menu,
                origin,
                &layout,
                opacity,
                cx,
            )
            .into_any_element(),
        ];
        if let Some((sub, owner)) = popup
            .sub
            .as_ref()
            .and_then(|sub| Some((sub, popup.items.get(sub.owner)?)))
        {
            let sub_layout = measure(&owner.children, window, cx);
            let sub_origin = submenu_origin(
                origin,
                layout.size,
                layout.tops[sub.owner],
                gpui_kit::size(placed(sub_layout.size).width, sub_layout.size.height),
                viewport,
            );
            let sub_opacity = entered(sub.opened, reduce);
            *animating |= sub_opacity < 1.;
            surfaces.push(
                self.menu_surface(
                    popup,
                    &owner.children,
                    Part::Submenu,
                    sub_origin,
                    &sub_layout,
                    sub_opacity,
                    cx,
                )
                .into_any_element(),
            );
        }
        surfaces
    }

    /// One menu (`.menu`): items and separators on the flyout surface.
    #[allow(clippy::too_many_arguments)]
    fn menu_surface(
        &self,
        popup: &Popup,
        items: &[MenuItem],
        part: Part,
        origin: Point<Pixels>,
        layout: &MenuLayout,
        opacity: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.nav.palette;
        let sub = part != Part::Menu;
        let entry = |index| {
            if sub {
                Entry::Sub(index)
            } else {
                Entry::Top(index)
            }
        };
        let focused = |index| match (popup.focus, sub) {
            (MenuFocus::Top(focus), false) | (MenuFocus::Sub(focus), true) => focus == index,
            _ => false,
        };
        let open_owner = popup.sub.as_ref().map(|sub| sub.owner);
        let rows = items.iter().enumerate().map(|(index, item)| {
            if item.separator {
                return div()
                    .id(("menu-separator", index))
                    .flex_shrink_0()
                    .h(px(1.))
                    .mx(px(-INSET))
                    .my(px(INSET))
                    .bg(p.stroke);
            }
            let this_entry = entry(index);
            let owner = !sub && !item.children.is_empty();
            // `:hover`, `:focus-visible` and the item whose submenu is open;
            // never a disabled item, which keys pass over too.
            let lit = !item.disabled
                && (popup.hovered == Some(this_entry)
                    || (popup.focus_visible && focused(index))
                    || (owner && open_owner == Some(index)));
            // A disabled item looks it, a dangerous one too: in red it
            // would look as if it could be chosen.
            let color = if item.disabled {
                p.faint
            } else if item.danger {
                p.danger
            } else {
                p.ink
            };
            let glyph = if item.checked {
                Some("CheckIcon")
            } else {
                item.icon
            };
            div()
                .id((if sub { "submenu-item" } else { "menu-item" }, index))
                .role(Role::MenuItem)
                .aria_label(item.label.clone())
                .when(owner, |d| d.aria_expanded(open_owner == Some(index)))
                .when_some(item.hint, |d, hint| d.aria_keyshortcuts(hint))
                .flex()
                .flex_shrink_0()
                .items_center()
                .h(px(ROW))
                .px(px(GAP))
                .gap(px(GAP))
                .rounded(px(4.))
                .text_color(color)
                .when(lit, |d| d.bg(p.hover))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .size(px(ICON))
                        .when_some(glyph, |d, glyph| d.child(icon(glyph, color))),
                )
                .child(item.label.clone())
                .when_some(item.hint, |d, hint| {
                    d.child(
                        div()
                            .ml_auto()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .child(hint),
                    )
                })
                .when_some(item.detail.clone(), |d, detail| {
                    d.child(
                        div()
                            .ml_auto()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .child(detail),
                    )
                })
                .when(owner, |d| {
                    d.child(
                        div()
                            .when(item.detail.is_none(), |d| d.ml_auto())
                            .flex_shrink_0()
                            .child(icon("ChevronRight", p.faint).size(px(CHEVRON))),
                    )
                })
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                    this.menu_hover(this_entry, *hovered, window, cx);
                }))
                .when(!item.disabled, |d| {
                    d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(popup) = &mut this.overlay.popup {
                            popup.focus_visible = false;
                        }
                        this.menu_activate(this_entry, window, cx);
                    }))
                })
        });
        div()
            .id(match part {
                Part::Menu => "menu",
                Part::Submenu => "submenu",
            })
            .role(Role::Menu)
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .w(layout.size.width)
            .flex()
            .flex_col()
            .p(px(INSET))
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            // Opaque menu faces stay readable over the page without a shadow.
            .bg(widgets::solid(p.flyout))
            .opacity(opacity)
            .text_size(theme::font(13.))
            .line_height(relative(1.4))
            .whitespace_nowrap()
            .when(!sub, |d| d.track_focus(&popup.focus_handle))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .when(sub, |d| {
                // Reaching the submenu keeps it open.
                d.on_hover(cx.listener(|this, hovered: &bool, _, _| {
                    if *hovered && let Some(popup) = &mut this.overlay.popup {
                        popup.timer = None;
                    }
                }))
            })
            .children(rows)
    }
}
/// Task Manager's order, highest first.
const PRIORITIES: [&str; 6] = [
    "realtime",
    "high",
    "aboveNormal",
    "normal",
    "belowNormal",
    "idle",
];
impl MenuItem {
    pub(super) fn separator() -> Self {
        let mut item = Self::new(String::new(), FrontendAction::CloseOverlay);
        item.separator = true;
        item
    }
    pub(super) fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub(super) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub(super) fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }
    pub(super) fn submenu(mut self, children: Vec<MenuItem>) -> Self {
        self.children = children;
        self
    }
    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    /// A check toggled in place, the menu staying open.
    pub(super) fn stay(mut self) -> Self {
        self.stay = true;
        self
    }
}
impl Desktop {
    /// Opens the menu of the row at `index`, as a right press on it does. The
    /// press selects the row first, as a left one does. A heading is never
    /// selected (a left press folds it), and only a user's heading has a menu.
    pub(in crate::frontend) fn open_row_menu(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Taken whether or not a menu opens, so that it is never stale.
        let column = self.take_context_column(cx);
        let Some(row) = self.process.rows.get(index).cloned() else {
            return;
        };
        // The table outlines the row it was pressed on until told otherwise:
        // the selection shows it instead, and a heading shows nothing.
        if let Some(table) = &self.table_chrome.table {
            table.update(cx, |state, cx| state.set_right_clicked_row(None, cx));
        }
        // A right press on one of the rows picked together keeps them and
        // opens what acts on all of them; on another row it picks that one.
        if self.nav.page == Page::Processes && row.section.is_none() && self.is_picked(&row.key) {
            self.process.deselect_due = None;
            let items = self.selection_menu(column, cx);
            self.open_popup(items, window, cx);
            cx.notify();
            return;
        }
        if row.section.is_none() {
            self.process.deselect_due = None;
            if self.nav.page == Page::Processes {
                self.end_picks(Some(&row.key));
            }
            let before = self.process.selected.insert(self.nav.page, row.key.clone());
            // The details pane shows the row now: read what it lists, as a
            // left press does.
            if self.nav.page == Page::Processes && before.as_ref() != Some(&row.key) {
                self.details_track(&row.key, window, cx);
                self.sync_extra_counters(true);
            }
        } else if row.user.is_none() {
            return;
        }
        // The other lists copy the cells shown as their details, taken now:
        // a connection can leave the list while its menu is open.
        let details = self.cells_text(&row, cx);
        // Their name column is what Ctrl+C copies; it gets its own item, as
        // the process list's copy submenu has "Name".
        let first = tables::first_column(self.nav.page);
        let name_cell = details
            .is_some()
            .then(|| self.cell_copy(&row, first, cx))
            .flatten();
        let cell = column
            .filter(|key| {
                row.section.is_none()
                    && self.nav.page.is_list()
                    && !(name_cell.is_some() && *key == first)
            })
            .and_then(|key| self.cell_copy(&row, key, cx));
        let mut items = self.row_menu(&row);
        let column_item = |(name, value): (String, String)| {
            let nothing = value.is_empty() || value == label("format.missing");
            MenuItem::new(
                tr!("processes.menu.copyColumn", column = &name),
                FrontendAction::CopyAs(value, tr!("processes.menu.columnWhat", column = &name)),
            )
            .disabled(nothing)
        };
        // The other lists gather their copies in one submenu, the clicked
        // column's too, so the menu keeps its height whatever it holds (a
        // note adds a row): the page's own copies, the name (Ctrl+C), the
        // column, then the details (Ctrl+Shift+C).
        if let Some(details) = details {
            let mut more = Vec::new();
            if let Some((name, value)) = name_cell {
                more.push(
                    MenuItem::new(
                        name,
                        FrontendAction::CopyAs(value, label("actions.copyWhat.name")),
                    )
                    .hint("Ctrl+C"),
                );
            }
            more.extend(cell.map(column_item));
            more.push(MenuItem::separator());
            more.push(
                MenuItem::new(
                    label("processes.menu.details"),
                    FrontendAction::CopyAs(details, label("actions.copyWhat.details")),
                )
                .hint("Ctrl+Shift+C"),
            );
            items = list_copy::gather_copies(items, more, label("common.edit.copy"));
        } else if let Some(cell) = cell {
            // The process list's cell copy follows its copy submenu.
            items.insert(list_copy::copy_position(&items), column_item(cell));
        }
        self.open_popup(items, window, cx);
        cx.notify();
    }
    pub(in crate::frontend) fn row_menu(&self, row: &Row) -> Vec<MenuItem> {
        if row.section.is_some() {
            let mut items = vec![
                MenuItem::new(
                    label(if row.expanded {
                        "common.collapse"
                    } else {
                        "common.expand"
                    }),
                    FrontendAction::Fold(row.key.clone()),
                )
                // Every match shows while searching: headings cannot fold.
                .disabled(!self.process.query.trim().is_empty()),
            ];
            items.extend(self.user_menu(row));
            return items;
        }
        let mut items = match self.nav.page {
            Page::Processes => self.process_menu(row),
            Page::Services => self.service_menu(row),
            Page::Startup => {
                let Some(item) = row.startup_info() else {
                    return Vec::new();
                };
                let path = item.path.as_deref().filter(|p| !p.is_empty());
                // Asks first. A packaged task belongs to its app, which only
                // lets it be disabled.
                let delete = MenuItem::new(
                    label("common.delete"),
                    FrontendAction::Dialog(
                        "deleteStartup".into(),
                        json!({
                            "id": item.id,
                            "name": item.name,
                            "entry": item.entry,
                            "location": item.location,
                        }),
                    ),
                )
                .icon("TrashIcon")
                .danger();
                let delete = if item.location == "package" {
                    delete
                        .disabled(true)
                        .detail(label("startup.delete.disableOnly"))
                } else {
                    delete
                };
                vec![
                    MenuItem::new(
                        label(if item.enabled {
                            "common.disable"
                        } else {
                            "common.enable"
                        }),
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetStartupEnabled {
                            id: item.id.clone(),
                            name: Some(item.name.clone()),
                            enabled: !item.enabled,
                        }),
                    )
                    .disabled(item.blocked.is_some()),
                    MenuItem::separator(),
                    MenuItem::new(
                        label("common.openFileLocation"),
                        FrontendAction::Invoke(crate::app_command::UiCommand::RevealInExplorer {
                            path: path.unwrap_or_default().to_owned(),
                        }),
                    )
                    .icon("FolderIcon")
                    .disabled(!item.exists || path.is_none()),
                    MenuItem::new(
                        label("common.command"),
                        FrontendAction::Copy(item.command.clone(), "startup.copied.command"),
                    )
                    .icon("CopyIcon")
                    .disabled(item.command.is_empty()),
                    MenuItem::separator(),
                    delete,
                    MenuItem::separator(),
                ]
            }
            Page::Network => self.connection_menu(row),
            _ => vec![],
        };
        // A program's heading has no mark of its own: its connections do.
        if self.nav.page != Page::Processes && !(self.nav.page == Page::Network && row.expandable) {
            items.extend(self.mark_menu(row));
        }
        items
    }
    fn process_menu(&self, row: &Row) -> Vec<MenuItem> {
        let members: Vec<&argus_core::ProcessRow> = row.members().collect();
        let Some(&primary) = members.first() else {
            return Vec::new();
        };
        let group = members.len() > 1;
        let identity_ready = members.iter().all(|member| member.create_time.0 >= 0);
        let args = json!({"members": &members, "name": row.title});
        let mut items = Vec::new();
        if self.process.view == ProcessView::Tree && row.expandable {
            for (expand, name, glyph) in [
                (true, "common.expand", "ChevronDown"),
                (false, "common.collapse", "ChevronRight"),
            ] {
                items.push(
                    MenuItem::new(
                        label(name),
                        FrontendAction::TreeExpand(row.key.clone(), expand),
                    )
                    .icon(glyph)
                    .disabled(!self.process.query.trim().is_empty() || row.expanded == expand),
                );
            }
            items.push(MenuItem::separator());
        }
        items.push(
            MenuItem::new(
                if group {
                    tr!("processes.menu.endAll", count = members.len())
                } else {
                    label("common.endProcess")
                },
                FrontendAction::Dialog("end".into(), args.clone()),
            )
            .icon("EndIcon")
            .hint("Del")
            .disabled(!identity_ready)
            .danger(),
        );
        if !group {
            items.push(
                MenuItem::new(
                    label("common.endProcessTree"),
                    FrontendAction::Dialog("endTree".into(), args.clone()),
                )
                .icon("BranchEndIcon")
                .disabled(!identity_ready),
            );
        }
        if let Some(shell) = desktop_shell_member(&members, self.held.desktop_shell.get()) {
            items.push(
                MenuItem::new(
                    label("tasks.explorer.restart"),
                    FrontendAction::Dialog("restartExplorer".into(), json!(shell)),
                )
                .icon("RestartIcon"),
            );
        }
        items.push(MenuItem::separator());
        items.extend(self.batch_items(&members, &args, identity_ready));
        items.push(MenuItem::new(
            label("processes.menu.addRule"),
            FrontendAction::Dialog("ruleScope".into(), json!({"name": primary.name})),
        ));
        let watch_target = members
            .iter()
            .copied()
            .find(|member| member.create_time.0 > 0);
        items.push(
            MenuItem::new(
                label("history.watch.start"),
                FrontendAction::WatchProcess(watch_target.map_or(Value::Null, |target| {
                    json!({
                        "op": "start",
                        "pid": target.pid,
                        "createTime": target.create_time.0,
                        "name": target.name,
                    })
                })),
            )
            .icon("EyeIcon")
            .disabled(watch_target.is_none()),
        );
        items.push(MenuItem::separator());
        if row.expandable && self.process.view != ProcessView::Tree {
            items.push(MenuItem::new(
                label(if row.expanded {
                    "common.collapse"
                } else {
                    "common.expand"
                }),
                FrontendAction::Fold(row.key.clone()),
            ));
        }
        // Task Manager's "Debug" and "Create memory dump file", for one
        // process: "Debug" only where a debugger is registered, as there.
        if !group {
            let pid = primary.pid;
            let target = json!({
                "pid": pid,
                "createTime": primary.create_time.0,
                "name": row.title,
            });
            // The System process and Idle have no program to debug or dump.
            let kernel = pid == 0 || pid == 4;
            if let Some(debugger) = self.held.debugger.get() {
                let mut args = target.clone();
                args["debugger"] = json!(debugger);
                items.push(
                    MenuItem::new(
                        label("processes.menu.debug"),
                        FrontendAction::Dialog("debug".into(), args),
                    )
                    .icon("BugIcon")
                    .disabled(!identity_ready || kernel),
                );
            }
            let dump = MenuItem::new(
                label("processes.menu.createDump"),
                FrontendAction::Dialog("dump".into(), target),
            )
            .icon("DumpIcon")
            .disabled(!identity_ready || kernel);
            items.push(if argus_core::dump::holds_credentials(&primary.name) {
                dump.disabled(true)
                    .detail(label("processes.menu.dumpCredentials"))
            } else {
                dump
            });
        }
        if let Some(window_menu) = self.process_window_menu(row) {
            items.push(window_menu);
        }
        let path = primary.path.as_deref().filter(|p| !p.is_empty());
        items.push(
            MenuItem::new(
                label("common.openFileLocation"),
                FrontendAction::Invoke(crate::app_command::UiCommand::RevealInExplorer {
                    path: path.unwrap_or_default().to_owned(),
                }),
            )
            .icon("FolderIcon")
            .disabled(path.is_none()),
        );
        // What a process's row can copy; the details come together as
        // the pane lists them.
        let mut copies = vec![
            MenuItem::new(
                label("processes.column.name.label"),
                FrontendAction::Copy(row.title.clone(), "actions.copyWhat.name"),
            )
            .hint("Ctrl+C"),
            MenuItem::new(
                label("processes.column.imageName.label"),
                FrontendAction::Copy(primary.name.to_string(), "actions.copyWhat.imageName"),
            ),
        ];
        if !group {
            copies.push(MenuItem::new(
                label("processes.column.pid.label"),
                FrontendAction::Copy(primary.pid.to_string(), "processes.menu.copyPidWhat"),
            ));
        }
        copies.push(
            MenuItem::new(
                label("processes.column.path.label"),
                FrontendAction::Copy(path.unwrap_or_default().into(), "actions.copyWhat.path"),
            )
            .disabled(path.is_none()),
        );
        if !group {
            let command = self
                .held
                .details
                .get(&row.key)
                .and_then(|info| info.command_line.as_deref())
                .or(primary.facts.command_line.as_deref())
                .filter(|command| !command.is_empty());
            copies.push(
                MenuItem::new(
                    label("processes.column.commandLine.label"),
                    FrontendAction::Copy(
                        command.unwrap_or_default().into(),
                        "actions.copyWhat.commandLine",
                    ),
                )
                .disabled(command.is_none()),
            );
        }
        copies.push(MenuItem::separator());
        copies.push(
            MenuItem::new(
                label("processes.menu.details"),
                FrontendAction::CopyDetails(row.key.clone()),
            )
            .hint("Ctrl+Shift+C"),
        );
        items.push(
            MenuItem::new(label("common.edit.copy"), FrontendAction::CloseOverlay)
                .icon("CopyIcon")
                .submenu(copies),
        );
        items.push(MenuItem::separator());
        items.push(
            MenuItem::new(
                label("processes.menu.details"),
                FrontendAction::OpenDetails(Some(row.key.clone())),
            )
            .icon("InfoIcon")
            .hint("Enter"),
        );
        items
    }
    /// System Informer's "Window" submenu for a foreground process; hidden when
    /// no controllable taskbar window is available (background processes,
    /// multi-window groups, or unresolved process identities).
    fn process_window_menu(&self, row: &Row) -> Option<MenuItem> {
        use argus_core::app_windows::WindowState;

        let target = window_target(row)?;
        let pid = target.pid;
        let state = if self.options.fixture.is_some() {
            if !target.app_window {
                return None;
            }
            let raw = self.fixture_raw_process(pid, target.create_time.0);
            match raw.and_then(|p| p["windowState"].as_str()) {
                Some("minimized") => WindowState::Minimized,
                Some("maximized") => WindowState::Maximized,
                _ => WindowState::Normal,
            }
        } else {
            crate::platform::process_window_state(pid)?
        };
        Some(window_submenu(pid, target.create_time.0, &row.title, state))
    }
    /// What acts on every one of `members` alike: the priority, I/O and
    /// memory priority submenus (checked where all of them agree), efficiency
    /// mode, and suspending or resuming. Each item's dialog takes `base`
    /// (the members and how to name them) with its own choice.
    pub(super) fn batch_items(
        &self,
        members: &[&argus_core::ProcessRow],
        base: &Value,
        identity_ready: bool,
    ) -> Vec<MenuItem> {
        let with = |field: &str, value: Value| {
            let mut args = base.clone();
            args[field] = value;
            args
        };
        let mut items = Vec::new();
        // The priority every process shares, if they agree.
        let priorities = members
            .iter()
            .map(|member| model::priority_class(member))
            .collect::<HashSet<_>>();
        let current = (priorities.len() == 1)
            .then(|| priorities.into_iter().next().flatten())
            .flatten();
        let efficient = members.iter().all(|member| member.efficiency);
        items.push(
            MenuItem::new(
                label("processes.menu.setPriority"),
                FrontendAction::CloseOverlay,
            )
            .disabled(!identity_ready)
            .icon("GaugeIcon")
            .submenu(
                PRIORITIES
                    .into_iter()
                    .map(|priority| {
                        MenuItem::new(
                            label(&format!("processes.priority.{priority}")),
                            FrontendAction::Dialog(
                                "priority".into(),
                                with("priority", json!(priority)),
                            ),
                        )
                        .checked(current == Some(priority))
                    })
                    .collect(),
            ),
        );
        // I/O and memory priority submenus, checked where every member agrees.
        for (kind, levels, glyph, value_of) in [
            (
                "ioPriority",
                &IO_PRIORITIES[..],
                "DiskIcon",
                (|m: &argus_core::ProcessRow| m.io_priority.map(|p| p.as_str()))
                    as fn(&argus_core::ProcessRow) -> Option<&'static str>,
            ),
            (
                "memoryPriority",
                &MEMORY_PRIORITIES[..],
                "MemoryIcon",
                (|m: &argus_core::ProcessRow| m.memory_priority.map(|p| p.as_str()))
                    as fn(&argus_core::ProcessRow) -> Option<&'static str>,
            ),
        ] {
            let current = shared_text(members, value_of);
            items.push(
                MenuItem::new(
                    label(&format!("processes.menu.{kind}")),
                    FrontendAction::CloseOverlay,
                )
                .disabled(!identity_ready)
                .icon(glyph)
                .submenu(
                    levels
                        .iter()
                        .map(|&level| {
                            MenuItem::new(
                                label(&format!("processes.{kind}.{level}")),
                                FrontendAction::Dialog(kind.into(), with("priority", json!(level))),
                            )
                            .checked(current == Some(level))
                        })
                        .collect(),
                ),
            );
        }
        items.push(
            MenuItem::new(
                label("common.efficiencyMode"),
                FrontendAction::Dialog("efficiency".into(), with("on", json!(!efficient))),
            )
            .icon("LeafIcon")
            .disabled(!identity_ready)
            .checked(efficient),
        );
        // Suspending nests (each call adds one to every thread's suspend count
        // and a resume takes one off), so each action only takes the members
        // in the other state: suspending a process twice would leave it
        // suspended after one resume. Members whose app started new processes
        // after being suspended offer both. Members Windows froze (packaged
        // apps in the background) are Windows's to thaw: resuming does not,
        // so neither item takes them.
        let (suspended, running): (Vec<_>, Vec<_>) = members
            .iter()
            .copied()
            .filter(|member| !member.frozen)
            .partition(|member| member.suspended);
        for (members, on, name, glyph) in [
            (running, true, "processes.menu.suspend", "PauseIcon"),
            (suspended, false, "processes.menu.resume", "PlayIcon"),
        ] {
            if members.is_empty() {
                continue;
            }
            let mut args = with("on", json!(on));
            args["members"] = json!(members);
            items.push(
                MenuItem::new(label(name), FrontendAction::Dialog("suspend".into(), args))
                    .icon(glyph)
                    .disabled(!identity_ready),
            );
        }
        items
    }
    fn service_menu(&self, row: &Row) -> Vec<MenuItem> {
        use argus_core::services::{ServiceAction, StartType};
        let Some(service) = row.service_info() else {
            return Vec::new();
        };
        let name = service.name.as_str();
        let display = service.display_name.as_str();
        let state = service.state;
        let pending = state.ends_with("Pending");
        let control = |action: ServiceAction| {
            FrontendAction::Invoke(crate::app_command::UiCommand::ControlService {
                name: name.to_owned(),
                action,
                display: (!display.is_empty()).then(|| display.to_owned()),
            })
        };
        // The binary is the first token of the image path, quoted or not.
        let command = service.path.as_deref().unwrap_or("").trim();
        let binary = command
            .strip_prefix('"')
            .and_then(|rest| rest.split('"').next())
            .or_else(|| command.split_whitespace().next())
            .filter(|binary| !binary.is_empty());
        // A start type written for the next boot is the one the user chose.
        let current = service
            .pending_start_type
            .or(service.start_type)
            .unwrap_or("");
        let registry_allowed = service.registry_start_type_allowed;
        let mut items = vec![
            MenuItem::new(label("common.start"), control(ServiceAction::Start))
                .icon("PlayIcon")
                .disabled(state == "running" || pending),
            MenuItem::new(label("common.stop"), control(ServiceAction::Stop))
                .icon("StopIcon")
                .disabled(!service.can_stop || pending),
            MenuItem::new(label("common.restart"), control(ServiceAction::Restart))
                .icon("RestartIcon")
                .disabled(!service.can_stop || pending),
            MenuItem::separator(),
        ];
        for (start_key, start_type) in [
            ("auto", StartType::Auto),
            ("autoDelayed", StartType::AutoDelayed),
            ("manual", StartType::Manual),
            ("disabled", StartType::Disabled),
        ] {
            items.push(
                MenuItem::new(
                    // `type` is a keyword, so the placeholder is passed by name.
                    argus_core::i18n::format(
                        "services.menu.startType",
                        &[(
                            "type",
                            &label(&format!("services.startType.{start_key}"))
                                as &dyn std::fmt::Display,
                        )],
                    ),
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetServiceStartType {
                        name: name.to_owned(),
                        start_type,
                        display: (!display.is_empty()).then(|| display.to_owned()),
                        registry_start_type_allowed: registry_allowed,
                    }),
                )
                .checked(current == start_key),
            );
        }
        let pid = service.pid;
        items.extend([
            MenuItem::separator(),
            MenuItem::new(
                label("common.goToProcess"),
                FrontendAction::RevealProcess(json!({"pid": pid})),
            )
            .icon("GoToIcon")
            .disabled(pid == 0),
            MenuItem::new(
                label("common.openFileLocation"),
                FrontendAction::Invoke(crate::app_command::UiCommand::RevealInExplorer {
                    path: binary.unwrap_or_default().to_owned(),
                }),
            )
            .icon("FolderIcon")
            .disabled(binary.is_none()),
            MenuItem::new(
                label("common.name"),
                FrontendAction::Copy(name.into(), "services.copied.name"),
            )
            .icon("CopyIcon"),
            MenuItem::separator(),
            // Asks first. Argus's own service goes with its uninstall.
            MenuItem::new(
                label("common.delete"),
                FrontendAction::Dialog(
                    "deleteService".into(),
                    json!({
                        "name": name,
                        "title": display,
                        "path": command,
                        "state": state,
                    }),
                ),
            )
            .icon("TrashIcon")
            .danger()
            .disabled(argus_service::is_own_service(name)),
            MenuItem::separator(),
        ]);
        items
    }
    fn connection_menu(&self, row: &Row) -> Vec<MenuItem> {
        let pid = row.pid().unwrap_or(0);
        let process = (pid != 0).then(|| self.process(pid)).flatten();
        let name = process
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| format!("PID {pid}"));
        let reveal = MenuItem::new(
            label("common.goToProcess"),
            FrontendAction::RevealProcess(json!({"pid": pid})),
        )
        .icon("GoToIcon")
        .disabled(process.is_none());
        let end = MenuItem::new(
            tr!("connections.menu.end", name = name),
            FrontendAction::Dialog(
                "end".into(),
                json!({"members": process.into_iter().collect::<Vec<_>>(), "name": name}),
            ),
        )
        .icon("EndIcon")
        .danger()
        .disabled(pid <= 4 || process.is_none());
        // A program's heading: its PID is there when one process owns them all.
        if row.expandable {
            return vec![
                MenuItem::new(
                    label(if row.expanded {
                        "common.collapse"
                    } else {
                        "common.expand"
                    }),
                    FrontendAction::Fold(row.key.clone()),
                )
                // Every match shows while searching: headings cannot fold.
                .disabled(!self.process.query.trim().is_empty()),
                MenuItem::separator(),
                reveal,
                end,
            ];
        }
        let Some(conn) = row.connection_info() else {
            return Vec::new();
        };
        let v6 = conn.ipv6;
        let endpoint = |address: &str, port: Option<u16>| match port {
            Some(port) if v6 => format!("[{address}]:{port}"),
            Some(port) => format!("{address}:{port}"),
            None => address.to_owned(),
        };
        let closable = conn.protocol == "tcp" && !v6 && conn.state == Some("established");
        let remote = conn.remote_address.as_deref();
        vec![
            reveal,
            end,
            MenuItem::new(
                label("connections.menu.close"),
                FrontendAction::Invoke(crate::app_command::UiCommand::CloseConnection {
                    local_address: conn.local_address.clone(),
                    local_port: conn.local_port,
                    remote_address: remote.unwrap_or_default().to_owned(),
                    remote_port: conn.remote_port.unwrap_or(0),
                }),
            )
            .icon("DismissIcon")
            .disabled(!closable),
            MenuItem::separator(),
            MenuItem::new(
                label("connections.column.localAddress"),
                FrontendAction::Copy(
                    endpoint(&conn.local_address, Some(conn.local_port)),
                    "connections.copied.local",
                ),
            )
            .icon("CopyIcon"),
            MenuItem::new(
                label("connections.column.remoteAddress"),
                FrontendAction::Copy(
                    remote
                        .map(|r| endpoint(r, conn.remote_port))
                        .unwrap_or_default(),
                    "connections.copied.remote",
                ),
            )
            .disabled(remote.is_none()),
            MenuItem::separator(),
        ]
    }
    /// Pin and note items, kept under the row's mark key.
    fn mark_menu(&self, row: &Row) -> Vec<MenuItem> {
        let key = row.mark_key.clone();
        let pinned = row.pinned;
        let mut items = vec![
            MenuItem::new(
                label(if pinned {
                    "common.marks.unpin"
                } else {
                    "common.marks.pin"
                }),
                FrontendAction::Pin(key.clone()),
            )
            .icon(if pinned { "UnpinIcon" } else { "PinIcon" })
            .disabled(key.is_none()),
            MenuItem::new(
                label(if row.note.is_some() {
                    "common.marks.editNote"
                } else {
                    "common.marks.addNote"
                }),
                FrontendAction::Dialog(
                    "note".into(),
                    json!({"key":key,"name":row.title,"note":row.note}),
                ),
            )
            .icon("NoteIcon")
            .disabled(key.is_none()),
        ];
        if let (Some(key), Some(_)) = (&row.mark_key, &row.note) {
            items.push(
                MenuItem::new(
                    label("common.marks.deleteNote"),
                    FrontendAction::DeleteNote(key.clone()),
                )
                .icon("TrashIcon"),
            );
        }
        items
    }
    fn fixture_raw_process(&self, pid: u32, create_time: i64) -> Option<&Value> {
        self.fixture_raw
            .as_ref()?
            .get("processes")?
            .as_array()?
            .iter()
            .find(|p| {
                p["pid"].as_u64() == Some(u64::from(pid))
                    && (create_time <= 0 || p["createTime"].as_i64() == Some(create_time))
            })
    }
}
/// The I/O priorities a user can set; Windows keeps high and critical.
const IO_PRIORITIES: [&str; 3] = ["veryLow", "low", "normal"];
const MEMORY_PRIORITIES: [&str; 5] = ["veryLow", "low", "medium", "belowNormal", "normal"];

/// The text value `value_of` gives that every member shares; None when they differ or one lacks it.
fn shared_text(
    members: &[&argus_core::ProcessRow],
    value_of: fn(&argus_core::ProcessRow) -> Option<&'static str>,
) -> Option<&'static str> {
    let first = value_of(members.first()?)?;
    members
        .iter()
        .all(|member| value_of(member) == Some(first))
        .then_some(first)
}

/// The member that is the desktop's own Explorer, whose identity a restart
/// must name. An app group stands for its earliest-started member, and after
/// a restart the new shell is usually the latest of the Explorer processes
/// (a folder window may run in a process of its own).
fn desktop_shell_member<'a>(
    members: &[&'a argus_core::ProcessRow],
    shell: Option<&crate::explorer::Identity>,
) -> Option<&'a argus_core::ProcessRow> {
    let shell = shell?;
    members
        .iter()
        .copied()
        .find(|member| member.pid == shell.pid && member.create_time == shell.create_time)
}

/// The single member of `row` whose window a "Window" submenu may
/// control: the sole member of a single-process row, or the one member of an
/// app group that owns a taskbar window (e.g. a Chromium/Electron host process
/// grouped with its windowless helpers).
fn window_target(row: &Row) -> Option<&argus_core::ProcessRow> {
    let count = row.member_count();
    let target = if count == 1 {
        row.primary_process()?
    } else {
        let mut owners = row.members().filter(|m| m.app_window);
        let only = owners.next()?;
        if owners.next().is_some() {
            return None;
        }
        only
    };
    if target.create_time.0 < 0 {
        return None;
    }
    let pid = target.pid;
    (pid != 0 && pid != 4).then_some(target)
}

fn window_submenu(
    pid: u32,
    create_time: i64,
    name: &str,
    state: argus_core::app_windows::WindowState,
) -> MenuItem {
    use argus_core::app_windows::{WindowAction, WindowState};

    let invoke = |action: WindowAction| {
        FrontendAction::Invoke(crate::app_command::UiCommand::ControlProcessWindow {
            pid,
            create_time,
            action,
            name: (!name.is_empty()).then(|| name.to_owned()),
        })
    };
    MenuItem::new(
        label("processes.window.label"),
        FrontendAction::CloseOverlay,
    )
    .icon("AppIcon")
    .submenu(vec![
        MenuItem::new(
            label("processes.window.bringToFront"),
            invoke(WindowAction::BringToFront),
        ),
        MenuItem::new(
            label("processes.window.restore"),
            invoke(WindowAction::Restore),
        )
        .disabled(state == WindowState::Normal),
        MenuItem::new(
            label("processes.window.minimize"),
            invoke(WindowAction::Minimize),
        )
        .disabled(state == WindowState::Minimized),
        MenuItem::new(
            label("processes.window.maximize"),
            invoke(WindowAction::Maximize),
        )
        .disabled(state == WindowState::Maximized),
        MenuItem::separator(),
        MenuItem::new(label("common.close"), invoke(WindowAction::Close)),
    ])
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        FrontendAction, MenuItem, desktop_shell_member, menu_origin, submenu_origin, tidy,
        window_submenu, window_target,
    };
    use argus_core::app_windows::WindowState;
    use gpui_kit::{point, px, size};

    fn item(label: &str) -> MenuItem {
        MenuItem::new(label, FrontendAction::CloseOverlay)
    }

    #[test]
    fn separators_only_between_items() {
        let items = tidy(vec![
            MenuItem::separator(),
            item("a"),
            MenuItem::separator(),
            MenuItem::separator(),
            item("b").submenu(vec![MenuItem::separator(), item("c")]),
            MenuItem::separator(),
        ]);
        let shape = items
            .iter()
            .map(|item| if item.separator { "-" } else { "x" })
            .collect::<String>();
        assert_eq!(shape, "x-x");
        assert_eq!(items[2].children.len(), 1);
    }

    #[test]
    fn menu_opens_toward_the_free_side() {
        let viewport = size(px(800.), px(600.));
        let menu = size(px(220.), px(300.));
        assert_eq!(
            menu_origin(point(px(100.), px(100.)), menu, viewport),
            point(px(100.), px(100.))
        );
        // Too close to the right and bottom edges: left of and above the pointer.
        assert_eq!(
            menu_origin(point(px(700.), px(500.)), menu, viewport),
            point(px(480.), px(200.))
        );
        // Neither side has room: kept 8 px from the window's edge.
        assert_eq!(
            menu_origin(
                point(px(100.), px(200.)),
                size(px(220.), px(590.)),
                viewport
            ),
            point(px(100.), px(8.))
        );
    }

    #[test]
    fn submenu_sits_beside_its_owner() {
        let viewport = size(px(800.), px(600.));
        let menu = point(px(100.), px(100.));
        let menu_size = size(px(220.), px(300.));
        let sub = size(px(220.), px(190.));
        // 4 px over the owner's right edge, its first item level with the owner.
        assert_eq!(
            submenu_origin(menu, menu_size, 74., sub, viewport),
            point(px(311.), px(169.))
        );
        // No room on the right: on the left, overlapping the owner by 4 px.
        assert_eq!(
            submenu_origin(point(px(500.), px(100.)), menu_size, 74., sub, viewport),
            point(px(289.), px(169.))
        );
        // Near the bottom: moved up to stay 8 px inside the window.
        assert_eq!(
            submenu_origin(point(px(100.), px(400.)), menu_size, 74., sub, viewport).y,
            px(402.)
        );
    }

    #[test]
    fn explorer_restart_names_the_shell_rather_than_the_group_lead() {
        use crate::explorer::Identity;
        use argus_core::{ProcessBirthMs, ProcessRow};

        let explorer = |pid, create_time| ProcessRow {
            pid,
            create_time: ProcessBirthMs(create_time),
            ..Default::default()
        };
        // A folder window's own process, then the shell Windows restarted after it.
        let folder = explorer(9100, 1_792_249_514_645);
        let shell = explorer(10_240, 1_792_249_600_000);
        let members = [&folder, &shell];
        let identity = Identity {
            pid: 10_240,
            create_time: ProcessBirthMs(1_792_249_600_000),
        };
        let target = desktop_shell_member(&members, Some(&identity)).map(|p| p.pid);
        assert_eq!(target, Some(10_240));
        // A reused PID is another process; an unknown shell offers no restart.
        let reused = Identity {
            pid: 9100,
            create_time: ProcessBirthMs(1_792_249_700_000),
        };
        assert!(desktop_shell_member(&members, Some(&reused)).is_none());
        assert!(desktop_shell_member(&members, None).is_none());
    }

    #[test]
    fn window_target_accepts_single_process_or_sole_window_owner_in_group() {
        use crate::frontend::model::{GroupKind, Row};
        use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};
        use std::sync::Arc;

        let make = |rows: Vec<ProcessRow>| {
            let snap = Arc::new(Snapshot {
                processes: rows,
                ..Default::default()
            });
            let indices: Vec<u32> = (0..snap.processes.len() as u32).collect();
            if indices.len() == 1 {
                Row::process(&snap, 0, "0:0".into(), String::new(), String::new())
            } else {
                Row::process_group(
                    &snap,
                    indices,
                    GroupKind::App,
                    "g:app".into(),
                    String::new(),
                    String::new(),
                )
            }
        };
        let row = make(vec![ProcessRow {
            pid: 120,
            create_time: ProcessBirthMs(10),
            ..Default::default()
        }]);
        assert_eq!(window_target(&row).map(|p| p.pid), Some(120));
        // Unresolved identity or kernel pseudo-PIDs cannot be targeted.
        let unresolved = make(vec![ProcessRow {
            pid: 120,
            create_time: ProcessBirthMs(-1),
            ..Default::default()
        }]);
        assert!(window_target(&unresolved).is_none());
        let kernel = make(vec![ProcessRow {
            pid: 4,
            create_time: ProcessBirthMs(0),
            ..Default::default()
        }]);
        assert!(window_target(&kernel).is_none());
        // Multi-process app with one host window and background helpers.
        let group = make(vec![
            ProcessRow {
                pid: 200,
                create_time: ProcessBirthMs(10),
                app_window: true,
                ..Default::default()
            },
            ProcessRow {
                pid: 201,
                create_time: ProcessBirthMs(11),
                app_window: false,
                ..Default::default()
            },
        ]);
        assert_eq!(window_target(&group).map(|p| p.pid), Some(200));
        // Background group or group with two separate window processes stays hidden.
        let no_window = make(vec![
            ProcessRow {
                pid: 200,
                create_time: ProcessBirthMs(10),
                app_window: false,
                ..Default::default()
            },
            ProcessRow {
                pid: 201,
                create_time: ProcessBirthMs(11),
                app_window: false,
                ..Default::default()
            },
        ]);
        assert!(window_target(&no_window).is_none());
        let two_windows = make(vec![
            ProcessRow {
                pid: 200,
                create_time: ProcessBirthMs(10),
                app_window: true,
                ..Default::default()
            },
            ProcessRow {
                pid: 201,
                create_time: ProcessBirthMs(11),
                app_window: true,
                ..Default::default()
            },
        ]);
        assert!(window_target(&two_windows).is_none());
    }

    #[test]
    fn window_submenu_disables_the_item_matching_current_placement() {
        let disabled = |state| {
            window_submenu(300, 50, "Editor", state)
                .children
                .into_iter()
                .map(|item| (item.separator, item.disabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            disabled(WindowState::Normal),
            vec![
                (false, false),
                (false, true),
                (false, false),
                (false, false),
                (true, false),
                (false, false),
            ]
        );
        assert_eq!(
            disabled(WindowState::Minimized),
            vec![
                (false, false),
                (false, false),
                (false, true),
                (false, false),
                (true, false),
                (false, false),
            ]
        );
        assert_eq!(
            disabled(WindowState::Maximized),
            vec![
                (false, false),
                (false, false),
                (false, false),
                (false, true),
                (true, false),
                (false, false),
            ]
        );
    }
}
