//! Context menu geometry, entries and keyboard/pointer interaction.
use super::*;

mod tabs;

/// Menu row height, padding, and gap between icon, label, and hint.
const ROW: f32 = 30.;
const GAP: f32 = 10.;
const ICON: f32 = 16.;
/// The submenu arrow (`ChevronRight size={12}`).
const CHEVRON: f32 = 12.;
/// Menu padding inside its 1 px border, and its minimum width.
const INSET: f32 = 4.;
const MIN_WIDTH: f32 = 220.;
/// Menu separator height: a 1 px line with 4 px above and below.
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

/// Where the keyboard focus sits in an open menu. The first item takes it
/// when the menu opens, and the focus highlight shows once a key moves it.
#[derive(Clone, Copy, PartialEq)]
enum MenuFocus {
    None,
    Top(usize),
    Tab,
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
    tab: usize,
    opened: Instant,
    viewport_origin: Cell<Option<Point<Pixels>>>,
    retained_origin: Option<Point<Pixels>>,
    parent_scroll_at_refresh: Cell<Option<Pixels>>,
    /// Whether it was placed left of its owner, once drawn.
    on_left: Cell<Option<bool>>,
}

impl Submenu {
    fn new(owner: usize) -> Self {
        Self {
            owner,
            tab: 0,
            opened: Instant::now(),
            viewport_origin: Cell::new(None),
            retained_origin: None,
            parent_scroll_at_refresh: Cell::new(None),
            on_left: Cell::new(None),
        }
    }

    fn retain_for_owner(&mut self, owner: usize) {
        self.owner = owner;
        self.retained_origin = self.viewport_origin.get();
        self.parent_scroll_at_refresh.set(None);
    }

    fn place(
        &self,
        beside_owner: Point<Pixels>,
        parent_scroll: Pixels,
        submenu_size: Size<Pixels>,
        viewport: Size<Pixels>,
    ) -> Point<Pixels> {
        let origin = if let Some(retained) = self.retained_origin {
            let initial_scroll = self.parent_scroll_at_refresh.get().unwrap_or(parent_scroll);
            self.parent_scroll_at_refresh.set(Some(initial_scroll));
            point(retained.x, retained.y + (parent_scroll - initial_scroll))
        } else {
            beside_owner
        };
        let margin = px(MARGIN);
        let origin = point(
            origin
                .x
                .min(viewport.width - submenu_size.width - margin)
                .max(margin),
            origin
                .y
                .min(viewport.height - submenu_size.height - margin)
                .max(margin),
        );
        self.viewport_origin.set(Some(origin));
        origin
    }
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
    scrollable: bool,
    menu_scroll: ScrollHandle,
    submenu_scroll: ScrollHandle,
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
        let Some(sub) = &self.sub else { return &[] };
        let Some(owner) = self.items.get(sub.owner) else {
            return &[];
        };
        if owner.tabbed {
            owner.children.get(sub.tab).map_or(&[], |tab| &tab.children)
        } else {
            &owner.children
        }
    }
    fn item(&self, entry: Entry) -> Option<&MenuItem> {
        match entry {
            Entry::Top(index) => self.items.get(index),
            Entry::Sub(index) => self.children().get(index),
        }
    }
    /// Whether the keyboard is in the submenu.
    fn in_sub(&self) -> bool {
        matches!(self.focus, MenuFocus::Tab | MenuFocus::Sub(_)) && self.sub.is_some()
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

/// A menu's border box and where each entry starts in it.
struct MenuLayout {
    size: Size<Pixels>,
    tops: Vec<f32>,
    needs_scrollbar: bool,
    limited_width: bool,
}

impl MenuLayout {
    fn opening_size(&self, scale: f32) -> Size<Pixels> {
        let width = if self.limited_width {
            self.size.width
        } else {
            self.size.width * scale
        };
        size(width, self.size.height * scale)
    }
}

fn constrain_menu_layout(layout: &mut MenuLayout, viewport: Size<Pixels>, scrollable: bool) {
    let max_height = (viewport.height - px(2. * MARGIN)).max(px(0.));
    if scrollable && layout.size.height > max_height {
        layout.size.height = max_height;
        layout.size.width += px(scrollbar::SIZE);
        layout.needs_scrollbar = true;
    }
    let max_width = (viewport.width - px(2. * MARGIN)).max(px(0.));
    if layout.size.width > max_width {
        layout.size.width = max_width;
        layout.limited_width = true;
    }
}

fn same_item_identity(old_item: &MenuItem, new_item: &MenuItem) -> bool {
    if old_item.separator || new_item.separator {
        return old_item.separator == new_item.separator;
    }
    match (&old_item.action, &new_item.action) {
        (FrontendAction::Device(old_device_id), FrontendAction::Device(new_device_id)) => {
            old_device_id == new_device_id
        }
        (
            FrontendAction::SetDeviceHidden(old_change),
            FrontendAction::SetDeviceHidden(new_change),
        ) => old_change.get("key") == new_change.get("key"),
        (
            FrontendAction::SetDeviceNameHidden(old_change),
            FrontendAction::SetDeviceNameHidden(new_change),
        ) => old_change.get("key") == new_change.get("key"),
        _ => {
            old_item.label == new_item.label
                && std::mem::discriminant(&old_item.action)
                    == std::mem::discriminant(&new_item.action)
        }
    }
}

fn same_item_sequence(old_items: &[MenuItem], new_items: &[MenuItem]) -> bool {
    old_items.len() == new_items.len()
        && old_items
            .iter()
            .zip(new_items)
            .all(|(old, new)| same_item_identity(old, new))
}

fn replacement_submenu(
    old_items: &[MenuItem],
    new_items: &[MenuItem],
    owner_index: usize,
) -> Option<(usize, bool)> {
    let old_owner = old_items.get(owner_index)?;
    let matches_owner =
        |item: &MenuItem| !item.children.is_empty() && same_item_identity(old_owner, item);
    let current_owner = new_items
        .get(owner_index)
        .filter(|item| matches_owner(item));
    let exact_children = new_items.iter().enumerate().find(|(_, item)| {
        matches_owner(item) && same_item_sequence(&old_owner.children, &item.children)
    });
    let (new_owner_index, new_owner) = current_owner
        .map(|item| (owner_index, item))
        .or(exact_children)
        .or_else(|| {
            new_items
                .iter()
                .enumerate()
                .find(|(_, item)| matches_owner(item))
        })?;
    Some((
        new_owner_index,
        same_item_sequence(&old_owner.children, &new_owner.children),
    ))
}

fn menu_needs_scroll(layout: &MenuLayout, viewport: Size<Pixels>) -> bool {
    layout.size.height + px(2. * MARGIN) > viewport.height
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
        needs_scrollbar: false,
        limited_width: false,
    }
}

/// The menu at the pointer, opening toward the free side as Windows menus do:
/// to the right, or to the left in a right-to-left interface.
/// `menu` is its size as placed (`MenuLayout::opening_size`).
fn menu_origin(at: Point<Pixels>, menu: Size<Pixels>, viewport: Size<Pixels>) -> Point<Pixels> {
    menu_origin_in(
        at,
        menu,
        viewport,
        gpui_kit::gpui::is_right_to_left_interface(),
    )
}

/// `menu_origin` in an interface read right to left or not.
fn menu_origin_in(
    at: Point<Pixels>,
    menu: Size<Pixels>,
    viewport: Size<Pixels>,
    right_to_left: bool,
) -> Point<Pixels> {
    let margin = px(MARGIN);
    let fits_right = at.x + menu.width <= viewport.width - margin;
    let fits_left = at.x - menu.width >= margin;
    let x = if !fits_right || (right_to_left && fits_left) {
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
    submenu_origin_in(
        menu,
        menu_size,
        owner_top,
        sub,
        viewport,
        gpui_kit::gpui::is_right_to_left_interface(),
    )
}

/// `key` inside a submenu placed `on_left` of its owner or not, named the
/// way a submenu on the right reads them: "right" goes in, "left" goes back.
fn submenu_key(key: &str, on_left: bool) -> &str {
    match key {
        "left" if on_left => "right",
        "right" if on_left => "left",
        other => other,
    }
}

/// `submenu_origin` in an interface read right to left or not.
fn submenu_origin_in(
    menu: Point<Pixels>,
    menu_size: Size<Pixels>,
    owner_top: f32,
    sub: Size<Pixels>,
    viewport: Size<Pixels>,
    right_to_left: bool,
) -> Point<Pixels> {
    let margin = px(MARGIN);
    let left = menu.x + px(1. + INSET);
    let right = menu.x + menu_size.width - px(1. + INSET);
    let top = menu.y + px(owner_top);
    let fits_right = right + sub.width <= viewport.width - margin;
    let fits_left = left - sub.width + px(4.) >= margin;
    // When neither side fits, cover as little of the parent as possible.
    let on_left = match (fits_left, fits_right) {
        (false, false) => left > viewport.width - right,
        (true, true) => right_to_left,
        (left_only, _) => left_only,
    };
    let x = if on_left {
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
        self.open_popup_with_anchor(items, at, None, window, cx);
    }

    pub(in crate::frontend) fn open_popup_with_anchor(
        &mut self,
        items: Vec<MenuItem>,
        at: Point<Pixels>,
        anchor: Option<&str>,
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
        let scrollable = anchor == Some(super::layout::PERFORMANCE_DEVICE_PICKER)
            || menu_needs_scroll(&measure(&items, window, cx), window.viewport_size());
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
        let menu_scroll_handle = ScrollHandle::new();
        if scrollable && let Some(first) = first {
            menu_scroll_handle.scroll_to_item(first);
        }
        self.overlay.popup = Some(Popup {
            focus: first.map_or(MenuFocus::None, MenuFocus::Top),
            items,
            scrollable,
            menu_scroll: menu_scroll_handle,
            submenu_scroll: ScrollHandle::new(),
            position: at,
            viewport: window.viewport_size(),
            opened: Instant::now(),
            focus_handle,
            focus_visible: false,
            hovered: None,
            sub: None,
            timer: None,
            anchor: anchor.map(str::to_owned),
        });
        cx.set_global(Presence { open: true });
        window.refresh();
        cx.notify();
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
        let Some(popup) = &mut self.overlay.popup else {
            return;
        };
        let top_level_shape_changed = popup.items.len() != items.len();
        if !popup.scrollable {
            if !top_level_shape_changed {
                popup.items = items;
            }
            return;
        }
        let top_level_shape_changed = !same_item_sequence(&popup.items, &items);
        let open_owner = popup.sub.as_ref().map(|sub| sub.owner);
        let updated_owner =
            open_owner.and_then(|owner| replacement_submenu(&popup.items, &items, owner));
        let keep_submenu = updated_owner.is_some_and(|(_, same_children)| same_children);
        popup.items = items;
        if let (Some(sub), Some((owner, true))) = (&mut popup.sub, updated_owner) {
            sub.retain_for_owner(owner);
        } else if popup.sub.is_some() {
            popup.sub = None;
            popup.hovered = popup.hovered.filter(|entry| matches!(entry, Entry::Top(_)));
            popup.timer = None;
        }
        if top_level_shape_changed {
            popup.hovered = None;
            popup.timer = None;
            if let Some((owner, true)) = updated_owner {
                popup.focus = match popup.focus {
                    MenuFocus::Sub(index) => MenuFocus::Sub(index),
                    _ => MenuFocus::Top(owner),
                };
            } else {
                popup.focus = enabled(&popup.items)
                    .next()
                    .map_or(MenuFocus::None, MenuFocus::Top);
            }
        } else if !keep_submenu && matches!(popup.focus, MenuFocus::Sub(_)) {
            popup.focus = enabled(&popup.items)
                .next()
                .map_or(MenuFocus::None, MenuFocus::Top);
        }
        match popup.focus {
            MenuFocus::Top(index)
                if popup
                    .items
                    .get(index)
                    .is_none_or(|item| item.disabled || item.separator) =>
            {
                popup.focus = enabled(&popup.items)
                    .next()
                    .map_or(MenuFocus::None, MenuFocus::Top);
            }
            MenuFocus::Sub(index) => {
                let focus_owner = popup.sub.as_ref().map(|sub| sub.owner);
                if let Some(owner_index) = focus_owner
                    && let Some(owner) = popup.items.get(owner_index)
                {
                    if owner
                        .children
                        .get(index)
                        .is_none_or(|item| item.disabled || item.separator)
                    {
                        popup.focus = enabled(&owner.children)
                            .next()
                            .map_or(MenuFocus::Top(owner_index), MenuFocus::Sub);
                    }
                } else {
                    popup.focus = enabled(&popup.items)
                        .next()
                        .map_or(MenuFocus::None, MenuFocus::Top);
                }
            }
            _ => {}
        }
        popup.hovered = popup.hovered.filter(|entry| {
            popup
                .item(*entry)
                .is_some_and(|item| !item.disabled && !item.separator)
        });
        if !popup.focus_visible {
            return;
        }
        if let MenuFocus::Top(index) = popup.focus
            && popup.scrollable
        {
            popup.menu_scroll.scroll_to_item(index);
        }
        if let MenuFocus::Sub(index) = popup.focus
            && popup
                .sub
                .as_ref()
                .and_then(|sub| popup.items.get(sub.owner))
                .is_some_and(|owner| owner.scrollable)
        {
            popup.submenu_scroll.scroll_to_item(index);
        }
    }

    pub(in crate::frontend) fn device_picker_is_open(&self) -> bool {
        self.overlay
            .popup
            .as_ref()
            .and_then(|popup| popup.anchor.as_deref())
            == Some(super::layout::PERFORMANCE_DEVICE_PICKER)
    }

    pub(in crate::frontend) fn scrollable_menu_center(
        &self,
        menu_surface: &str,
    ) -> Option<Point<Pixels>> {
        let popup = self.overlay.popup.as_ref()?;
        let scroll_handle = match menu_surface {
            "menu" if popup.scrollable => &popup.menu_scroll,
            "submenu"
                if popup
                    .sub
                    .as_ref()
                    .and_then(|sub| popup.items.get(sub.owner))
                    .is_some_and(|owner| owner.scrollable) =>
            {
                &popup.submenu_scroll
            }
            _ => return None,
        };
        let bounds = scroll_handle.bounds();
        (bounds.size.width > px(0.) && bounds.size.height > px(0.)).then(|| bounds.center())
    }

    pub(in crate::frontend) fn scrollable_menu_item_center(
        &self,
        menu_surface: &str,
        item_index: usize,
    ) -> Option<Point<Pixels>> {
        let popup = self.overlay.popup.as_ref()?;
        let (menu_items, scroll_handle) = match menu_surface {
            "menu" if popup.scrollable => (popup.items.as_slice(), &popup.menu_scroll),
            "submenu"
                if popup
                    .sub
                    .as_ref()
                    .and_then(|sub| popup.items.get(sub.owner))
                    .is_some_and(|owner| owner.scrollable) =>
            {
                (popup.children(), &popup.submenu_scroll)
            }
            _ => return None,
        };
        let menu_item = menu_items.get(item_index)?;
        if menu_item.separator || menu_item.disabled {
            return None;
        }
        let bounds = scroll_handle.bounds();
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return None;
        }
        let preceding_height = menu_items
            .iter()
            .take(item_index)
            .map(|menu_item| if menu_item.separator { SEPARATOR } else { ROW })
            .sum::<f32>();
        let top = bounds.top() + px(INSET + preceding_height) + scroll_handle.offset().y;
        let center = point(bounds.center().x, top + px(ROW / 2.));
        bounds.contains(&center).then_some(center)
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
            MenuFocus::Tab => ("tab", popup.sub.as_ref().map(|sub| sub.tab)),
            MenuFocus::Sub(index) => ("submenu", Some(index)),
        };
        let focused = index.and_then(|index| match popup.focus {
            MenuFocus::Tab => popup
                .tabs()
                .get(index)
                .map(|tab| json!({"label":tab.label, "checked":true})),
            MenuFocus::Sub(_) => item(popup.children(), index),
            _ => item(&popup.items, index),
        });
        let hovered = popup.hovered.and_then(|entry| {
            let (part, row) = match entry {
                Entry::Top(row) => ("menu", row),
                Entry::Sub(row) => ("submenu", row),
            };
            let menu_item = popup.item(entry)?;
            Some(json!({"in":part,"index":row,"label":menu_item.label,"checked":menu_item.checked,"disabled":menu_item.disabled}))
        });
        let viewport = window.viewport_size();
        let scroll_details = |handle: &ScrollHandle| {
            let bounds = handle.bounds();
            let within_viewport = bounds.size.width > px(0.)
                && bounds.size.height > px(0.)
                && bounds.left() >= px(0.)
                && bounds.top() >= px(0.)
                && bounds.right() <= viewport.width
                && bounds.bottom() <= viewport.height;
            json!({"withinViewport":within_viewport,"left":f32::from(bounds.left()),"top":f32::from(bounds.top()),
                "right":f32::from(bounds.right()),"bottom":f32::from(bounds.bottom()),
                "offsetY":f32::from(handle.offset().y),"maxY":f32::from(handle.max_offset().y)})
        };
        json!({
            "open": true,
            "keyboard": popup.focus_handle.is_focused(window),
            "hovered": hovered,
            "menuScroll": scroll_details(&popup.menu_scroll),
            "submenuScroll": scroll_details(&popup.submenu_scroll),
            "submenuItems": popup.children().iter().map(|item| json!({"label":item.label,"checked":item.checked,"disabled":item.disabled})).collect::<Vec<_>>(),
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
            if popup.in_sub() {
                popup.focus = MenuFocus::Top(owner);
            }
            popup.submenu_scroll.set_offset(point(px(0.), px(0.)));
            popup.sub = Some(Submenu::new(owner));
        }
        let first = enabled(popup.children()).next();
        if focus && popup.items[owner].tabbed {
            popup.focus = MenuFocus::Tab;
        } else if focus && let Some(first) = first {
            popup.focus = MenuFocus::Sub(first);
        }
        if popup.items[owner].scrollable
            && let Some(first) = first
        {
            popup.submenu_scroll.scroll_to_item(first);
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
            _ if matches!(popup.focus, MenuFocus::Tab | MenuFocus::Sub(_)) => {
                popup.focus = MenuFocus::None
            }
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
            let owner = !popup.items[index].disabled && !popup.items[index].children.is_empty();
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
        let stale_device = self.device_picker_is_open()
            && matches!(&action, FrontendAction::Device(id) if !self.device_exists(id));
        self.close_menu(window, cx);
        if !stale_device {
            self.act(action, window, cx);
        }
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
        if in_sub && popup.tab_key(key) {
            window.refresh();
            cx.notify();
            return;
        }
        // Inside the open submenu or on its owner, left and right follow the
        // side it was placed on, which is the other one when only that side
        // had room; elsewhere the side the interface reads to, as another
        // owner's submenu may open on either.
        let placed = popup.sub.as_ref().and_then(|sub| {
            (in_sub || popup.focus == MenuFocus::Top(sub.owner))
                .then(|| sub.on_left.get())
                .flatten()
        });
        let key = match placed {
            Some(on_left) => submenu_key(key, on_left),
            None => mirror::logical_key(key),
        };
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
                if in_sub
                    && popup
                        .sub
                        .as_ref()
                        .and_then(|sub| popup.items.get(sub.owner))
                        .is_some_and(|owner| owner.scrollable)
                {
                    popup.submenu_scroll.scroll_to_item(list[next]);
                } else if !in_sub && popup.scrollable {
                    popup.menu_scroll.scroll_to_item(list[next]);
                }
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
        let enter_scale = if reduce { 1. } else { ENTER_SCALE };
        let mut layout = measure(&popup.items, window, cx);
        let content_height = layout.size.height;
        constrain_menu_layout(&mut layout, viewport, popup.scrollable);
        let origin = menu_origin(popup.position, layout.opening_size(enter_scale), viewport);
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
            let mut sub_layout = if owner.tabbed {
                tabs::measure_panel(&owner.children, window, cx)
            } else {
                measure(&owner.children, window, cx)
            };
            constrain_menu_layout(&mut sub_layout, viewport, owner.scrollable);
            let parent_scroll = popup
                .menu_scroll
                .offset()
                .y
                .clamp(layout.size.height - content_height, px(0.));
            let beside_owner = submenu_origin(
                origin,
                layout.size,
                layout.tops[sub.owner] + f32::from(parent_scroll),
                size(sub_layout.size.width * enter_scale, sub_layout.size.height),
                viewport,
            );
            let sub_origin = sub.place(beside_owner, parent_scroll, sub_layout.size, viewport);
            sub.on_left.set(Some(sub_origin.x < origin.x));
            let sub_opacity = entered(sub.opened, reduce);
            *animating |= sub_opacity < 1.;
            surfaces.push(
                self.menu_surface(
                    popup,
                    popup.children(),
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

    /// One menu surface: items and separators on `Palette::flyout`.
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
        let rows = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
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
                // Highlight when hovered, keyboard-focused, or owning an open
                // submenu; never a disabled item, which keys pass over too.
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
                let label = div()
                    .when(layout.limited_width, |label| label.min_w_0().truncate())
                    .child(item.label.clone());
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
                    .child(label)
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
                                popup.focus = match this_entry {
                                    Entry::Top(index) => MenuFocus::Top(index),
                                    Entry::Sub(index) => MenuFocus::Sub(index),
                                };
                                popup.focus_visible = false;
                            }
                            this.menu_activate(this_entry, window, cx);
                        }))
                    })
            })
            .collect::<Vec<_>>();
        let scroll_handle = match part {
            Part::Menu => &popup.menu_scroll,
            Part::Submenu => &popup.submenu_scroll,
        };
        let scroll_id = match part {
            Part::Menu => "menu-scroll-content",
            Part::Submenu => "submenu-scroll-content",
        };
        let scrollbar_id = match part {
            Part::Menu => "menu-scrollbar",
            Part::Submenu => "submenu-scrollbar",
        };
        let mut surface = div()
            .id(match part {
                Part::Menu => "menu",
                Part::Submenu => "submenu",
            })
            .role(Role::Menu)
            .absolute()
            .left_at(origin.x)
            .top(origin.y)
            .w(layout.size.width)
            .flex()
            .flex_col()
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
            .when(sub && !popup.tabs().is_empty(), |d| {
                d.child(self.menu_tabs(popup, cx))
            })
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
            });
        if layout.needs_scrollbar {
            surface = surface
                .h(layout.size.height)
                .child(
                    div()
                        .id(scroll_id)
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(scroll_handle)
                        .flex()
                        .flex_col()
                        .pt(px(INSET))
                        .pb(px(INSET))
                        .pl(px(INSET))
                        .pr(px(INSET + scrollbar::SIZE))
                        .children(rows),
                )
                .child(scrollbar::scrollbar(scrollbar_id, scroll_handle, p.dark).border(1.));
        } else {
            surface = surface.p(px(INSET)).children(rows);
        }
        surface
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
    fn tabbed(mut self, tabs: Vec<MenuItem>) -> Self {
        self.tabbed = true;
        self.submenu(tabs)
    }
    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    pub(super) fn scrollable(mut self) -> Self {
        self.scrollable = true;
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
            self.process.details_hold = None;
            let items = self.selection_menu(column, cx);
            self.open_popup(items, window, cx);
            cx.notify();
            return;
        }
        if row.section.is_none() {
            self.process.details_hold = None;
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
        let add_cell = |copies: &mut Vec<MenuItem>| {
            if let Some((name, value)) = cell {
                let nothing = value.is_empty() || value == label("format.missing");
                list_copy::add_column(copies, &name, value, nothing);
            }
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
            add_cell(&mut more);
            more.push(MenuItem::separator());
            more.push(
                MenuItem::new(
                    label("processes.menu.details"),
                    FrontendAction::CopyAs(details, label("actions.copyWhat.details")),
                )
                .hint("Ctrl+Shift+C"),
            );
            items = list_copy::gather_copies(items, more, label("common.edit.copy"));
        } else {
            add_cell(&mut items);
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
                .disabled(self.process.searching()),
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
            // A record is read-only and has no marks: a log keeps it as written.
            Page::Events => {
                let Some(record) = row.event_info() else {
                    return Vec::new();
                };
                let description = argus_view_logic::events::full_text(record);
                return vec![
                    MenuItem::new(
                        label("events.details.open"),
                        FrontendAction::Dialog(
                            "eventDetails".into(),
                            dialogs::event_details::dialog_args(record),
                        ),
                    )
                    .icon("InfoIcon")
                    .hint("Enter"),
                    MenuItem::new(
                        label("events.details.copy"),
                        FrontendAction::Copy(description.clone(), "events.copied.description"),
                    )
                    .icon("CopyIcon")
                    .disabled(description.is_empty()),
                ];
            }
            _ => vec![],
        };
        // A program's heading has no mark of its own: its connections do.
        if self.nav.page != Page::Processes && !(self.nav.page == Page::Network && row.expandable) {
            items.extend(self.mark_menu(row));
        }
        items
    }
    fn process_menu(&self, row: &Row) -> Vec<MenuItem> {
        if let Some((shown, owner)) = row.window() {
            return self.window_row_menu(row, shown, owner);
        }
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
                    .disabled(self.process.searching() || row.expanded == expand),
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
        let hybrid = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| hybrid_cpu(&snapshot.hardware.cpu));
        items.extend(Self::batch_items(&members, &args, identity_ready, hybrid));
        let mut advanced = Vec::new();
        if !group && primary.create_time.0 > 0 {
            advanced.push(
                MenuItem::new(
                    label("details.inspector.title"),
                    FrontendAction::Dialog(
                        "inspector".into(),
                        json!({
                            "pid": primary.pid,
                            "createTime": primary.create_time,
                            "name": primary.name,
                        }),
                    ),
                )
                .icon("SearchIcon"),
            );
        }
        advanced.push(
            MenuItem::new(
                label("processes.menu.addRule"),
                FrontendAction::Dialog("ruleScope".into(), json!({"name": primary.name})),
            )
            .icon("AddRuleIcon"),
        );
        // Task Manager's "Debug" and "Create memory dump file", for one
        // process: "Debug" only where a debugger is registered, as there.
        if !group {
            advanced.push(MenuItem::separator());
            let pid = primary.pid;
            let target = json!({
                "pid": pid,
                "createTime": primary.create_time.0,
                "name": row.title,
            });
            // The System process and Idle have no program to debug or dump.
            let kernel = pid == 0 || pid == 4;
            let dump = MenuItem::new(
                label("processes.menu.createDump"),
                FrontendAction::Dialog("dump".into(), target.clone()),
            )
            .icon("DumpIcon")
            .disabled(!identity_ready || kernel);
            advanced.push(if argus_core::dump::holds_credentials(&primary.name) {
                dump.disabled(true)
                    .detail(label("processes.menu.dumpCredentials"))
            } else {
                dump
            });
            if let Some(debugger) = self.held.debugger.get() {
                let mut args = target;
                args["debugger"] = json!(debugger);
                advanced.push(
                    MenuItem::new(
                        label("processes.menu.debug"),
                        FrontendAction::Dialog("debug".into(), args),
                    )
                    .icon("BugIcon")
                    .disabled(!identity_ready || kernel),
                );
            }
        }
        items.push(
            MenuItem::new(
                label("processes.menu.advanced"),
                FrontendAction::CloseOverlay,
            )
            .icon("AdvancedIcon")
            .submenu(advanced),
        );
        items.push(MenuItem::separator());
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
        items.push(self.featured_menu_item(&members));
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
    /// A window row's menu: what Windows does with that window, and its
    /// title. Nothing here acts on the process that shows it.
    fn window_row_menu(
        &self,
        row: &Row,
        shown: &argus_core::app_windows::TaskbarWindow,
        owner: &argus_core::ProcessRow,
    ) -> Vec<MenuItem> {
        use argus_core::app_windows::{ProcessWindow, WindowState};

        let state = if self.options.fixture.is_some() {
            // A mock window has no placement: it shows as a normal one.
            Some(WindowState::Normal)
        } else {
            crate::platform::window_state(shown.handle)
        };
        let Some(state) = state else {
            // The window closed since the list showed it.
            return Vec::new();
        };
        let mut items = window_actions(
            owner.pid,
            owner.create_time.0,
            &row.title,
            ProcessWindow {
                handle: shown.handle,
                state,
            },
        );
        // Enter and a double click bring it to the front, as in Windows Task Manager.
        if let Some(front) = items.first_mut() {
            front.hint = Some("Enter");
        }
        items.push(MenuItem::separator());
        items.push(
            MenuItem::new(
                label("processes.window.copyTitle"),
                FrontendAction::Copy(row.title.clone(), "actions.copyWhat.windowTitle"),
            )
            .icon("CopyIcon")
            .hint("Ctrl+C"),
        );
        items
    }
    /// System Informer's "Window" submenu for a foreground process; hidden when
    /// no controllable taskbar window is available (background processes,
    /// multi-window groups, or unresolved process identities).
    fn process_window_menu(&self, row: &Row) -> Option<MenuItem> {
        use argus_core::app_windows::{ProcessWindow, WindowState};

        let target = window_target(row)?;
        let pid = target.pid;
        let shown = if self.options.fixture.is_some() {
            if !target.app_window {
                return None;
            }
            let raw = self.fixture_raw_process(pid, target.create_time.0);
            ProcessWindow {
                // A mock process has no window, and its requests are only
                // recorded, never sent: no handle names one.
                handle: 0,
                state: match raw.and_then(|p| p["windowState"].as_str()) {
                    Some("minimized") => WindowState::Minimized,
                    Some("maximized") => WindowState::Maximized,
                    _ => WindowState::Normal,
                },
            }
        } else {
            crate::platform::process_window(pid)?
        };
        Some(window_submenu(pid, target.create_time.0, &row.title, shown))
    }
    /// Actions shared by single processes, groups and multiple selections.
    /// Each item's dialog takes `base` (the members and how to name them)
    /// with its own choice.
    pub(super) fn batch_items(
        members: &[&argus_core::ProcessRow],
        base: &Value,
        identity_ready: bool,
        hybrid: bool,
    ) -> Vec<MenuItem> {
        let with = |field: &str, value: Value| {
            let mut args = base.clone();
            args[field] = value;
            args
        };
        let mut items = Vec::new();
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
            if base["picked"].is_u64() {
                args["name"] = json!(picks::named(
                    members.iter().map(|member| member.name.as_ref())
                ));
            }
            args["members"] = json!(members);
            items.push(
                MenuItem::new(label(name), FrontendAction::Dialog("suspend".into(), args))
                    .icon(glyph)
                    .disabled(!identity_ready),
            );
        }
        let efficient = members.iter().all(|member| member.efficiency);
        items.push(
            MenuItem::new(
                label("common.efficiencyMode"),
                FrontendAction::Dialog("efficiency".into(), with("on", json!(!efficient))),
            )
            .icon("LeafIcon")
            .disabled(!identity_ready)
            .checked(efficient),
        );
        let page = |title: &str, kind: &str, levels: &[&str], current: Option<&str>| {
            let mut choices: Vec<_> = levels
                .iter()
                .map(|&level| {
                    MenuItem::new(
                        label(&format!("processes.{kind}.{level}")),
                        FrontendAction::Dialog(kind.into(), with("priority", json!(level))),
                    )
                    .checked(current == Some(level))
                })
                .collect();
            // Core sets chosen elsewhere are visible but cannot be applied.
            if current == Some("custom") {
                choices.push(
                    MenuItem::new(
                        label("processes.cpuSets.custom"),
                        FrontendAction::CloseOverlay,
                    )
                    .checked(true)
                    .disabled(true),
                );
            }
            MenuItem::new(label(title), FrontendAction::CloseOverlay).submenu(choices)
        };
        let mut tabs = vec![
            page(
                "details.section.process",
                "priority",
                &PRIORITIES,
                shared_text(members, model::priority_class),
            ),
            page(
                "processes.column.io.label",
                "ioPriority",
                &IO_PRIORITIES,
                shared_text(members, |m| m.io_priority.map(|p| p.as_str())),
            ),
            page(
                "common.resource.memory",
                "memoryPriority",
                &MEMORY_PRIORITIES,
                shared_text(members, |m| m.memory_priority.map(|p| p.as_str())),
            ),
        ];
        // The service may still set cores when a member's current set is unknown.
        if hybrid {
            tabs.push(page(
                "processes.menu.cpuSets",
                "cpuSets",
                &CPU_SETS,
                shared_text(members, |m| m.cpu_sets.map(|s| s.as_str())),
            ));
        }
        let title = if hybrid {
            "processes.menu.priorityAndCores"
        } else {
            "details.priority"
        };
        items.push(
            MenuItem::new(label(title), FrontendAction::CloseOverlay)
                .icon("GaugeIcon")
                .disabled(!identity_ready)
                .tabbed(tabs),
        );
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
                .disabled(self.process.searching()),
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
/// The CPU Sets a user can choose on a hybrid CPU.
const CPU_SETS: [&str; 3] = ["all", "performance", "efficient"];

/// Whether the CPU has performance and efficiency cores: the topology the
/// core sets are built from counts its performance cores only then.
pub(super) fn hybrid_cpu(cpu: &argus_core::hardware::CpuInfo) -> bool {
    cpu.performance_cores > 0
}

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

/// The "Window" submenu for the window `shown`, as it was when the menu
/// opened. Each item names that window, so one that closes while the menu is
/// open fails the action instead of passing it to another of the process's
/// windows.
fn window_submenu(
    pid: u32,
    create_time: i64,
    name: &str,
    shown: argus_core::app_windows::ProcessWindow,
) -> MenuItem {
    let mut items = window_actions(pid, create_time, name, shown);
    // In the process's menu the window is the submenu's: "Close" says enough.
    if let Some(close) = items.last_mut() {
        close.label = label("common.close");
    }
    MenuItem::new(
        label("processes.window.label"),
        FrontendAction::CloseOverlay,
    )
    .icon("AppIcon")
    .submenu(items)
}

/// What can be done with the window `shown` of the process `pid`, as it was
/// when the menu opened: bring it to the front, restore, minimize or
/// maximize it, or close it.
fn window_actions(
    pid: u32,
    create_time: i64,
    name: &str,
    shown: argus_core::app_windows::ProcessWindow,
) -> Vec<MenuItem> {
    use argus_core::app_windows::{WindowAction, WindowState};

    let state = shown.state;
    let invoke = |action: WindowAction| {
        FrontendAction::Invoke(crate::app_command::UiCommand::ControlProcessWindow {
            pid,
            create_time,
            window: shown.handle,
            action,
            name: (!name.is_empty()).then(|| name.to_owned()),
        })
    };
    vec![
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
        MenuItem::new(label("processes.window.close"), invoke(WindowAction::Close)),
    ]
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        FrontendAction, MenuItem, MenuLayout, ROW, Submenu, constrain_menu_layout,
        desktop_shell_member, menu_needs_scroll, menu_origin, menu_origin_in, replacement_submenu,
        same_item_sequence, submenu_key, submenu_origin, submenu_origin_in, tidy, window_submenu,
        window_target,
    };
    use argus_core::app_windows::{ProcessWindow, WindowState};
    use gpui_kit::{point, px, size};

    fn item(label: &str) -> MenuItem {
        MenuItem::new(label, FrontendAction::CloseOverlay)
    }

    #[test]
    fn suspend_and_resume_name_only_their_target_members() {
        use super::Desktop;
        use argus_core::ProcessRow;
        use serde_json::json;
        let running = ProcessRow {
            pid: 1,
            name: "Running.exe".into(),
            ..Default::default()
        };
        let paused = ProcessRow {
            pid: 2,
            name: "Paused.exe".into(),
            suspended: true,
            ..Default::default()
        };
        let frozen = ProcessRow {
            pid: 3,
            name: "Frozen.exe".into(),
            frozen: true,
            ..Default::default()
        };
        let members = [&running, &paused, &frozen];
        let base =
            json!({"name": "Running.exe, Paused.exe, Frozen.exe", "members": members, "picked": 3});
        let actions = Desktop::batch_items(&members, &base, true, false);
        let mut checked = 0;
        for action in actions {
            if let FrontendAction::Dialog(kind, args) = action.action
                && kind == "suspend"
            {
                let target = if args["on"] == true {
                    &running
                } else {
                    &paused
                };
                assert_eq!(args["members"], json!([target]));
                assert_eq!(args["name"], json!(target.name));
                checked += 1;
            }
        }
        assert_eq!(checked, 2);
    }

    #[test]
    fn priority_pages_keep_each_action_and_the_entire_selection() {
        use super::Desktop;
        use argus_core::{
            ProcessRow,
            actions::{IoPriority, MemoryPriority},
        };
        use serde_json::json;

        let row = |pid, base_priority, memory_priority| ProcessRow {
            pid,
            base_priority,
            memory_priority,
            io_priority: Some(IoPriority::Low),
            ..Default::default()
        };
        let a = row(1, 8, Some(MemoryPriority::Medium));
        let b = row(2, 13, None);
        let members = [&a, &b];
        let base = json!({"members":members,"picked":2});
        for ready in [true, false] {
            let menu = Desktop::batch_items(&members, &base, ready, true);
            let panel = menu.iter().find(|item| item.tabbed).unwrap();
            assert_eq!(panel.disabled, !ready);
            assert_eq!(panel.children.len(), 4);
            for (tab, (kind, count)) in panel.children.iter().zip([
                ("priority", 6),
                ("ioPriority", 3),
                ("memoryPriority", 5),
                ("cpuSets", 3),
            ]) {
                assert_eq!(tab.children.len(), count);
                for choice in &tab.children {
                    let FrontendAction::Dialog(action, args) = &choice.action else {
                        panic!()
                    };
                    assert_eq!(action, kind);
                    assert_eq!(args["members"], base["members"]);
                    assert_eq!(args["picked"], 2);
                    assert_eq!(
                        choice.checked,
                        kind == "ioPriority" && args["priority"] == "low"
                    );
                }
            }
        }
    }

    #[test]
    fn the_core_submenu_follows_the_cpu_and_checks_what_members_share() {
        use super::{Desktop, hybrid_cpu};
        use argus_core::ProcessRow;
        use argus_core::actions::CpuSets;
        use serde_json::json;
        let mut cpu = argus_core::hardware::CpuInfo::default();
        assert!(!hybrid_cpu(&cpu));
        cpu.performance_cores = 8;
        assert!(hybrid_cpu(&cpu));

        let row = |pid, sets| ProcessRow {
            pid,
            name: "Game.exe".into(),
            cpu_sets: sets,
            ..Default::default()
        };
        let core_menu = |members: &[&ProcessRow], hybrid| {
            let base = json!({"name": "Game.exe", "members": members});
            Desktop::batch_items(members, &base, true, hybrid)
                .into_iter()
                .flat_map(|item| item.children)
                .find(|item| {
                    item.children.iter().any(|child| {
                        matches!(&child.action, FrontendAction::Dialog(kind, _) if kind == "cpuSets")
                    })
                })
        };
        let checked = |menu: &MenuItem| {
            menu.children
                .iter()
                .filter(|child| child.checked)
                .map(|child| match &child.action {
                    FrontendAction::Dialog(_, args) => {
                        args["priority"].as_str().unwrap().to_owned()
                    }
                    _ => "custom".to_owned(),
                })
                .collect::<Vec<_>>()
        };
        let performance = row(1, Some(CpuSets::Performance));
        // Not offered without a choice of cores, whatever the process reads.
        assert!(core_menu(&[&performance], false).is_none());
        // A process whose sets can't be read is offered them, unchecked.
        assert!(checked(&core_menu(&[&row(2, None)], true).unwrap()).is_empty());
        let both = core_menu(&[&performance, &row(3, Some(CpuSets::Performance))], true).unwrap();
        assert_eq!(checked(&both), ["performance"]);
        let mixed = core_menu(&[&performance, &row(4, Some(CpuSets::All))], true).unwrap();
        assert!(checked(&mixed).is_empty());
        // A set chosen elsewhere is shown, checked, and can't be chosen here.
        let custom = core_menu(&[&row(5, Some(CpuSets::Custom))], true).unwrap();
        assert_eq!(checked(&custom), ["custom"]);
        assert!(custom.children.last().unwrap().disabled);
    }

    fn device_visibility_item(label: &str, key: &str, hidden: bool) -> MenuItem {
        MenuItem::new(
            label,
            FrontendAction::SetDeviceHidden(serde_json::json!({"key":key,"hidden":hidden})),
        )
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
    fn submenu_keys_follow_the_side_it_was_placed_on() {
        // On the right: Right goes in, Left goes back.
        assert_eq!(submenu_key("left", false), "left");
        assert_eq!(submenu_key("right", false), "right");
        // On the left: the other way round.
        assert_eq!(submenu_key("right", true), "left");
        assert_eq!(submenu_key("left", true), "right");
        assert_eq!(submenu_key("enter", true), "enter");
    }

    #[test]
    fn right_to_left_menus_open_to_the_left_unless_only_the_right_has_room() {
        let viewport = size(px(800.), px(600.));
        let menu = size(px(220.), px(300.));
        // Left of the pointer.
        assert_eq!(
            menu_origin_in(point(px(500.), px(100.)), menu, viewport, true),
            point(px(280.), px(100.))
        );
        // No room on the left: right of the pointer.
        assert_eq!(
            menu_origin_in(point(px(100.), px(100.)), menu, viewport, true),
            point(px(100.), px(100.))
        );
        let menu_size = size(px(220.), px(300.));
        let sub = size(px(220.), px(190.));
        // Over the owner's left edge by 4 px.
        assert_eq!(
            submenu_origin_in(
                point(px(500.), px(100.)),
                menu_size,
                74.,
                sub,
                viewport,
                true
            ),
            point(px(289.), px(169.))
        );
        // No room on the left: on the right, as left to right.
        assert_eq!(
            submenu_origin_in(
                point(px(100.), px(100.)),
                menu_size,
                74.,
                sub,
                viewport,
                true
            ),
            point(px(311.), px(169.))
        );
    }

    #[test]
    fn wide_submenus_leave_the_parent_visible_in_a_narrow_window() {
        let viewport = size(px(427.), px(320.));
        let menu_size = size(px(230.), px(304.));
        let sub = size(px(246.), px(227.));
        for rtl in [false, true] {
            let open =
                |x| submenu_origin_in(point(px(x), px(8.)), menu_size, 80., sub, viewport, rtl);
            assert!(open(8.).x > px(150.));
            assert_eq!(open(189.).x, px(8.));
        }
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
    fn scrollable_menu_constrains_width_and_height_and_keeps_all_rows() {
        let mut layout = MenuLayout {
            size: size(px(240.), px(10. + ROW * 8.)),
            tops: (0..8).map(|index| 5. + ROW * index as f32).collect(),
            needs_scrollbar: false,
            limited_width: false,
        };
        constrain_menu_layout(&mut layout, size(px(206.), px(208.)), true);
        assert_eq!(layout.size, size(px(190.), px(192.)));
        assert!(layout.needs_scrollbar);
        assert!(layout.limited_width);
        assert_eq!(layout.tops.len(), 8);
        assert!(layout.tops[7] > f32::from(layout.size.height));
    }

    #[test]
    fn left_opening_menu_uses_its_entry_scale_unless_its_width_is_clamped() {
        let mut layout = MenuLayout {
            size: size(px(250.), px(130.)),
            tops: Vec::new(),
            needs_scrollbar: false,
            limited_width: false,
        };
        let viewport = size(px(500.), px(400.));
        let pointer = point(px(450.), px(80.));
        assert_eq!(
            menu_origin(pointer, layout.opening_size(super::ENTER_SCALE), viewport).x,
            px(210.)
        );
        assert_eq!(
            menu_origin(pointer, layout.opening_size(1.), viewport).x,
            px(200.)
        );

        let viewport = size(px(206.), px(312.));
        constrain_menu_layout(&mut layout, viewport, false);
        assert_eq!(layout.opening_size(super::ENTER_SCALE).width, px(190.));
        assert_eq!(
            menu_origin(
                point(px(200.), px(80.)),
                layout.opening_size(super::ENTER_SCALE),
                viewport
            )
            .x,
            px(10.)
        );
    }

    #[test]
    fn short_menu_truncates_long_rows_without_vertical_scrolling() {
        let mut layout = MenuLayout {
            size: size(px(240.), px(130.)),
            tops: (0..4).map(|index| 5. + ROW * index as f32).collect(),
            needs_scrollbar: false,
            limited_width: false,
        };
        constrain_menu_layout(&mut layout, size(px(206.), px(312.)), false);
        assert_eq!(layout.size, size(px(190.), px(130.)));
        assert!(!layout.needs_scrollbar);
        assert!(layout.limited_width);
    }

    #[test]
    fn scrollable_menu_keeps_its_height_when_the_viewport_fits() {
        let mut layout = MenuLayout {
            size: size(px(240.), px(10. + ROW * 4.)),
            tops: (0..4).map(|index| 5. + ROW * index as f32).collect(),
            needs_scrollbar: false,
            limited_width: false,
        };
        constrain_menu_layout(&mut layout, size(px(1080.), px(312.)), true);
        assert_eq!(layout.size, size(px(240.), px(130.)));
        assert!(!layout.needs_scrollbar);
        assert!(!layout.limited_width);
    }

    #[test]
    fn ordinary_menu_scrolls_only_when_it_exceeds_the_available_height() {
        let layout = MenuLayout {
            size: size(px(240.), px(320.)),
            tops: Vec::new(),
            needs_scrollbar: false,
            limited_width: false,
        };
        assert!(menu_needs_scroll(&layout, size(px(309.), px(312.))));
        assert!(!menu_needs_scroll(&layout, size(px(309.), px(336.))));
    }

    #[test]
    fn retained_submenu_stays_under_the_pointer_when_the_picker_flips() {
        let viewport = size(px(600.), px(430.));
        let anchor = point(px(32.), px(154.));
        let child_size = size(px(220.), px(160.));
        let beside_owner = |height, owner_top| {
            let parent_size = size(px(220.), px(height));
            let parent = menu_origin(anchor, parent_size, viewport);
            submenu_origin(parent, parent_size, owner_top, child_size, viewport)
        };
        let above = beside_owner(289., 164.);
        let below = beside_owner(259., 134.);
        assert_eq!(above.y, px(167.));
        assert_eq!(below.y, px(262.));

        let mut submenu = Submenu::new(6);
        assert_eq!(submenu.place(above, px(0.), child_size, viewport), above);
        submenu.retain_for_owner(5);
        assert_eq!(submenu.place(below, px(0.), child_size, viewport), above);
        submenu.retain_for_owner(6);
        assert_eq!(submenu.place(above, px(0.), child_size, viewport), above);
        assert_eq!(
            Submenu::new(5).place(below, px(0.), child_size, viewport),
            below
        );
    }

    #[test]
    fn retained_submenu_uses_its_last_position_after_parent_scrolling() {
        let mut submenu = Submenu::new(6);
        let viewport = size(px(600.), px(430.));
        let child_size = size(px(220.), px(160.));
        let opened = point(px(220.), px(180.));
        let scrolled = point(px(220.), px(120.));
        assert_eq!(submenu.place(opened, px(0.), child_size, viewport), opened);
        assert_eq!(
            submenu.place(scrolled, px(-60.), child_size, viewport),
            scrolled
        );
        submenu.retain_for_owner(5);
        let shifted = point(px(200.), px(150.));
        assert_eq!(
            submenu.place(shifted, px(-30.), child_size, viewport),
            scrolled
        );
        assert_eq!(
            submenu.place(shifted, px(-40.), child_size, viewport),
            point(px(220.), px(110.))
        );
        assert_eq!(
            submenu.place(shifted, px(-200.), child_size, viewport).y,
            px(8.)
        );
    }

    #[test]
    fn picker_refresh_tracks_the_open_device_submenu_after_rows_shift() {
        let old_items = vec![
            MenuItem::new("CPU", FrontendAction::Device("cpu".into())),
            item("Shown devices").submenu(vec![
                device_visibility_item("CPU", "cpu-key", false),
                device_visibility_item("Memory", "memory-key", true),
            ]),
            item("Disk order").submenu(vec![item("Number")]),
        ];
        let new_items = vec![
            MenuItem::new("CPU", FrontendAction::Device("cpu".into())),
            MenuItem::new("Memory", FrontendAction::Device("memory".into())),
            item("Shown devices").submenu(vec![
                device_visibility_item("CPU", "cpu-key", false),
                device_visibility_item("Memory", "memory-key", false),
            ]),
            item("Disk order").submenu(vec![item("Number")]),
        ];
        assert_eq!(
            replacement_submenu(&old_items, &new_items, 1),
            Some((2, true))
        );
        assert!(!same_item_sequence(&old_items, &new_items));
    }

    #[test]
    fn picker_refresh_closes_the_open_submenu_when_device_membership_changes() {
        let old_items = vec![item("Shown devices").submenu(vec![
            device_visibility_item("CPU", "cpu-key", false),
            device_visibility_item("Memory", "memory-key", true),
        ])];
        let new_items = vec![item("Shown devices").submenu(vec![
            device_visibility_item("CPU", "cpu-key", false),
            device_visibility_item("GPU", "gpu-key", true),
        ])];
        assert_eq!(
            replacement_submenu(&old_items, &new_items, 0),
            Some((0, false))
        );
    }

    #[test]
    fn picker_refresh_detects_device_replacement_with_the_same_row_count() {
        let old_items = vec![MenuItem::new(
            "Network",
            FrontendAction::Device("nic:1".into()),
        )];
        let new_items = vec![MenuItem::new(
            "Network",
            FrontendAction::Device("nic:2".into()),
        )];
        assert!(!same_item_sequence(&old_items, &new_items));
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
    fn every_window_item_names_the_window_the_menu_showed() {
        use crate::app_command::UiCommand;
        let shown = ProcessWindow {
            handle: 0x0004_0a2e,
            state: WindowState::Normal,
        };
        let mut named = 0;
        for item in window_submenu(300, 50, "Editor", shown).children {
            if item.separator {
                continue;
            }
            let FrontendAction::Invoke(UiCommand::ControlProcessWindow {
                pid,
                create_time,
                window,
                ..
            }) = item.action
            else {
                panic!("a window item invokes a window action");
            };
            assert_eq!((pid, create_time, window), (300, 50, shown.handle));
            named += 1;
        }
        assert_eq!(named, 5);
    }

    #[test]
    fn window_submenu_disables_the_item_matching_current_placement() {
        let disabled = |state| {
            window_submenu(300, 50, "Editor", ProcessWindow { handle: 1, state })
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
