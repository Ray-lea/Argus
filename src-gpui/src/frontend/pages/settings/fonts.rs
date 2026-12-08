//! Font families: the interface's and the monospaced one's cards in Language
//! and appearance, the taskbar monitor's on the components page, and the
//! dialog that chooses a family (`ModalKind::Fonts`): the installed
//! families, searched, beside a sample of the one picked and what to expect
//! of it (characters it lacks, digits of unequal width).
//!
//! The list names each family in the interface's own face; only the picked
//! one is drawn in its face, so that scrolling past hundreds of families
//! loads none of them.
use super::*;
use crate::frontend::monitors::{MonitorPatch, taskbar_ground};
use crate::frontend::theme::Chosen;
use crate::frontend::widgets::{ButtonExt, Field, Tone};
use argus_view_logic::fonts::{self, Family, FontRole};
use gpui_kit::component::dialog::Dialog;
use std::cell::RefCell;

/// The list's rows, as high as a drop-down list's.
const ROW: f32 = 32.;
const LIST_WIDTH: f32 = 248.;
/// The list's height where the window has room; at least `MIN_LIST_HEIGHT`.
const LIST_HEIGHT: f32 = 320.;
const MIN_LIST_HEIGHT: f32 = 160.;
/// What the rest of the dialog takes of the window's height: title, search,
/// footer and margins.
const DIALOG_CHROME: f32 = 300.;
/// The dialog's width where the window has room (`Desktop::dialog`), what
/// it keeps from the window's edges, and the least width of the preview
/// beside the list: a narrower dialog puts the preview under the list.
const DIALOG_WIDTH: f32 = 640.;
const DIALOG_MARGIN: f32 = 16.;
const MIN_PREVIEW_WIDTH: f32 = 200.;

/// A row of the list: a family, or none for the theme's.
struct FontRow {
    name: Option<SharedString>,
    shown: SharedString,
}

/// The pick after a search: the first row when the rows no longer show the
/// one picked, else none (the pick stays).
fn followed_pick(rows: &[FontRow], picked: Option<&str>) -> Option<Option<SharedString>> {
    if rows.iter().any(|row| row.name.as_deref() == picked) {
        return None;
    }
    rows.first().map(|row| row.name.clone())
}

#[derive(Clone, Copy)]
enum FontChange {
    Query,
    Catalog,
}

impl FontChange {
    fn followed(
        self,
        args: &Value,
        rows: impl FnOnce(FontTarget, &str) -> Option<Rc<Vec<FontRow>>>,
    ) -> Option<Option<SharedString>> {
        let query = text(args, "query");
        if matches!(self, Self::Catalog) && query.trim().is_empty() {
            return None;
        }
        let rows = rows(FontTarget::of(args), query)?;
        followed_pick(&rows, args["picked"].as_str())
    }
}

/// What a family is chosen for: one of the theme's (the preferences
/// `fontFamily` and `monoFontFamily`), or the taskbar monitor's
/// (`TaskbarMonitor::font`), which the monitor draws itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FontTarget {
    Theme(FontRole),
    Taskbar,
}

impl FontTarget {
    /// The target's name in the dialog's arguments (`role`) and in control
    /// identifiers.
    const TASKBAR: &str = "taskbar";

    fn of(args: &Value) -> Self {
        match args["role"].as_str() {
            Some(Self::TASKBAR) => Self::Taskbar,
            name => Self::Theme(
                name.and_then(FontRole::named)
                    .unwrap_or(FontRole::Interface),
            ),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Theme(role) => role.as_str(),
            Self::Taskbar => Self::TASKBAR,
        }
    }

    /// The families offered: the taskbar shows readings and names, as the
    /// interface does.
    fn offers(self) -> FontRole {
        match self {
            Self::Theme(role) => role,
            Self::Taskbar => FontRole::Interface,
        }
    }

    /// The family in use while none is chosen.
    fn default_family(self) -> SharedString {
        match self {
            Self::Theme(role) => theme::theme_font(role),
            Self::Taskbar => crate::shell::taskbar_default_family().into(),
        }
    }

    /// The default family's name as the dialog shows it.
    fn default_shown(self) -> SharedString {
        theme::font_display(&self.default_family())
    }
}

std::thread_local! {
    /// What became of the taskbar monitor's family, by its name: looked up
    /// again when the name changes or the dialog reads the installed
    /// families again.
    static TASKBAR_CHOSEN: RefCell<Option<(String, Chosen)>> = const { RefCell::new(None) };
}

/// Whether the taskbar monitor's family `name` (empty for none) is in use,
/// as `theme::chosen_font` says of the theme's: the monitor sets its text in
/// the default while the system lacks it or it cannot show the readings.
fn taskbar_chosen(name: &str) -> Chosen {
    if name.is_empty() {
        return Chosen::Default;
    }
    TASKBAR_CHOSEN.with_borrow_mut(|known| {
        if let Some((known, chosen)) = known.as_ref()
            && known == name
        {
            return chosen.clone();
        }
        let shared = SharedString::from(name.to_owned());
        let chosen = match crate::system_fonts::family_usable(name) {
            Some(true) => Chosen::Applied(shared),
            Some(false) => Chosen::Unsuitable(shared),
            None => Chosen::Missing(shared),
        };
        *known = Some((name.to_owned(), chosen.clone()));
        chosen
    })
}

impl Desktop {
    /// The card of `role`'s family in Language and appearance.
    pub(super) fn font_setting(
        &self,
        role: FontRole,
        cx: &mut Context<Self>,
    ) -> super::super::section_rail::SectionCard {
        self.font_card(FontTarget::Theme(role), cx)
    }

    /// The card of the taskbar monitor's family on the components page.
    pub(in crate::frontend) fn taskbar_font_setting(
        &self,
        cx: &mut Context<Self>,
    ) -> super::super::section_rail::SectionCard {
        self.font_card(FontTarget::Taskbar, cx)
    }

    /// Whether the font dialog is open for the taskbar monitor.
    pub(in crate::frontend) fn choosing_taskbar_font(&self) -> bool {
        self.overlay.modal.as_ref().is_some_and(|modal| {
            modal.kind == dialogs::ModalKind::Fonts
                && FontTarget::of(&modal.args) == FontTarget::Taskbar
        })
    }

    /// The family saved for `target`, if one is.
    fn saved_font(&self, target: FontTarget) -> Option<String> {
        match target {
            FontTarget::Theme(role) => appearance::saved_family(&self.prefs, role),
            FontTarget::Taskbar => {
                argus_core::monitors::font_family(&self.held.settings.taskbar_monitor.font)
            }
        }
    }

    /// What became of the family saved for `target`.
    fn chosen_font(&self, target: FontTarget) -> Chosen {
        match target {
            FontTarget::Theme(role) => theme::chosen_font(role),
            FontTarget::Taskbar => taskbar_chosen(&self.saved_font(target).unwrap_or_default()),
        }
    }

    /// Saves `name` (`None` for the default) as `target`'s family.
    fn save_font(
        &mut self,
        target: FontTarget,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            FontTarget::Theme(role) => self.preference(role.key(), json!(name), window, cx),
            FontTarget::Taskbar => self.change_monitor(
                MonitorPatch::Taskbar(crate::settings::TaskbarMonitorPatch {
                    font: Some(name.unwrap_or_default()),
                    ..Default::default()
                }),
                window,
                cx,
            ),
        }
    }

    /// The card of `target`'s family: the family in use, on a button that
    /// opens the dialog, and a button back to the default. A family chosen
    /// that is not in use says why.
    fn font_card(
        &self,
        target: FontTarget,
        cx: &mut Context<Self>,
    ) -> super::super::section_rail::SectionCard {
        let p = self.nav.palette;
        let (key, title, desc, glyph) = match target {
            FontTarget::Theme(FontRole::Interface) => (
                FontRole::Interface.key(),
                "settings.appearance.familyTitle",
                "settings.appearance.familyDesc",
                "FontFamilyIcon",
            ),
            FontTarget::Theme(FontRole::Mono) => (
                FontRole::Mono.key(),
                "settings.appearance.monoTitle",
                "settings.appearance.monoDesc",
                "MonoFontIcon",
            ),
            FontTarget::Taskbar => (
                "taskbarFont",
                "components.taskbar.font.title",
                "components.taskbar.font.desc",
                "FontFamilyIcon",
            ),
        };
        let chosen = self.chosen_font(target);
        let (shown, face) = match &chosen {
            Chosen::Applied(name) => (self.shown_family(name), name.clone()),
            _ => {
                let default = target.default_family();
                (
                    tr!(
                        "settings.appearance.fontDefault",
                        name = target.default_shown()
                    ),
                    default,
                )
            }
        };
        let error = match &chosen {
            Chosen::Missing(name) => Some(tr!("settings.appearance.fontMissing", name = name)),
            Chosen::Unsuitable(name) => Some(match target {
                FontTarget::Theme(_) => tr!("settings.appearance.fontUnsuitable", name = name),
                FontTarget::Taskbar => tr!("components.taskbar.font.unsuitable", name = name),
            }),
            Chosen::Default | Chosen::Applied(_) => None,
        };
        // The family in use, in its own face, like a drop-down's choice.
        let choose = self
            .btn(format!("setting-{key}-choose"), "", None, Tone::Plain)
            .pl(px(11.))
            .pr(px(10.))
            .gap(px(10.))
            .accessibility_label(format!("{}: {shown}", label(title)))
            .child(
                div()
                    .min_w_0()
                    .max_w(px(240.))
                    // Clipped to its line when cut short: a line as tall as
                    // the family's descenders.
                    .line_height(relative(1.5))
                    .truncate()
                    .font_family(face)
                    .child(shown),
            )
            .child(icon("ChevronRight", p.muted).size(px(12.)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_dialog("fonts", json!({ "role": target.as_str() }), window, cx);
            }))
            .into_any_element();
        let reset = self
            .btn(
                format!("setting-{key}-reset"),
                label("settings.appearance.reset"),
                None,
                Tone::Plain,
            )
            // A family saved but missing can be let go of too.
            .inert(chosen == Chosen::Default)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.save_font(target, None, window, cx);
            }))
            .into_any_element();
        let title_text = label(title);
        let desc_text = label(desc);
        let element = self.setting(
            key,
            self.glyph(glyph),
            title_text.clone(),
            Some(desc_text.clone().into_any_element()),
            error,
            vec![choose, reset],
        );
        super::super::section_rail::SectionCard::new(element, [title_text, desc_text])
    }

    /// A family's name in the interface language, once the dialog has read
    /// the installed families; until then, as saved.
    fn shown_family(&self, name: &str) -> String {
        self.overlay
            .fonts
            .families
            .as_ref()
            .and_then(|(_, families)| fonts::listed(families, name))
            .map_or_else(|| name.to_owned(), |family| family.shown.clone())
    }

    /// Prepares the dialog's arguments (`role`, the `picked` family, the
    /// search `query`) and search box, and reads the installed families.
    pub(in crate::frontend) fn init_font_dialog(
        &mut self,
        args: &mut Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FontTarget::of(args);
        args["role"] = json!(target.as_str());
        args["picked"] = json!(self.saved_font(target));
        args["query"] = json!("");
        self.form(appearance::FONT_SEARCH, "", window, cx);
        let input = self.overlay.forms[appearance::FONT_SEARCH].clone();
        self.overlay.input_subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let query = input.read(cx).value().to_string();
                let Some(modal) = this
                    .overlay
                    .modal
                    .as_mut()
                    .filter(|modal| modal.kind == dialogs::ModalKind::Fonts)
                else {
                    return;
                };
                modal.args["query"] = json!(query);
                this.follow_font_query(FontChange::Query, cx);
                this.overlay
                    .fonts
                    .scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                window.refresh();
                cx.notify();
            },
        ));
        self.overlay.fonts.scroll = UniformListScrollHandle::new();
        self.read_fonts(window, cx);
    }

    fn follow_font_query(&mut self, change: FontChange, cx: &mut Context<Self>) {
        if let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.kind == dialogs::ModalKind::Fonts)
            && let Some(name) =
                change.followed(&modal.args, |target, query| self.font_rows(target, query))
        {
            self.pick_font(name, cx);
        }
    }

    /// Reads the installed families again, off the interface's thread: fonts
    /// may have been installed since the dialog last opened. The last list
    /// stays meanwhile.
    fn read_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.fonts.reading.is_some() {
            return;
        }
        let locale = argus_core::i18n::locale();
        self.overlay.fonts.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let families = cx
                .background_executor()
                .spawn(async move {
                    let mut families = crate::system_fonts::installed_families(locale);
                    fonts::sort(&mut families, argus_view_logic::collation::compare);
                    families
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.overlay.fonts.families = Some((locale, Rc::new(families)));
                this.overlay.fonts.reading = None;
                this.follow_font_query(FontChange::Catalog, cx);
                // The taskbar monitor's family may have been installed since.
                TASKBAR_CHOSEN.with_borrow_mut(|known| *known = None);
                cx.notify();
            });
        }));
    }

    /// The list the dialog shows: the default family first while nothing is
    /// searched for, then the families offered for the target.
    fn font_rows(&self, target: FontTarget, query: &str) -> Option<Rc<Vec<FontRow>>> {
        let locale = argus_core::i18n::locale();
        let (read_in, families) = self.overlay.fonts.families.as_ref()?;
        // Named in another language: read again (`read_fonts`) and wait.
        if *read_in != locale {
            return None;
        }
        let current = self.saved_font(target);
        let mut rows = Vec::new();
        if query.trim().is_empty() {
            rows.push(FontRow {
                name: None,
                shown: tr!(
                    "settings.appearance.fontDefault",
                    name = target.default_shown()
                )
                .into(),
            });
        }
        rows.extend(
            fonts::offered(families, target.offers(), current.as_deref(), query)
                .into_iter()
                .map(|family| FontRow {
                    name: Some(family.name.clone().into()),
                    shown: family.shown.clone().into(),
                }),
        );
        Some(Rc::new(rows))
    }

    /// The listed family picked in the open dialog, if it is one.
    fn picked_family(&self, picked: Option<&str>) -> Option<Family> {
        let (_, families) = self.overlay.fonts.families.as_ref()?;
        fonts::listed(families, picked?).cloned()
    }

    /// Picks the family of a row (`None` for the theme's).
    fn pick_font(&mut self, name: Option<SharedString>, cx: &mut Context<Self>) {
        if let Some(modal) = self
            .overlay
            .modal
            .as_mut()
            .filter(|modal| modal.kind == dialogs::ModalKind::Fonts)
        {
            modal.args["picked"] = json!(name.as_deref());
            cx.notify();
        }
    }

    /// Moves the pick `delta` rows up or down the list, keeping it in view.
    fn step_font(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.kind == dialogs::ModalKind::Fonts)
        else {
            return false;
        };
        let target = FontTarget::of(&modal.args);
        let picked = modal.args["picked"].as_str().map(str::to_owned);
        let query = modal.args["query"].as_str().unwrap_or_default().to_owned();
        let Some(rows) = self.font_rows(target, &query) else {
            return false;
        };
        if rows.is_empty() {
            return false;
        }
        let at = rows
            .iter()
            .position(|row| row.name.as_deref() == picked.as_deref());
        let next = match at {
            Some(at) => (at as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        self.overlay
            .fonts
            .scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        self.pick_font(rows[next].name.clone(), cx);
        true
    }

    /// Saves the family picked, if it changed, and closes the dialog.
    pub(in crate::frontend) fn apply_font_pick(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .clone()
            .filter(|modal| modal.kind == dialogs::ModalKind::Fonts)
        else {
            return;
        };
        let target = FontTarget::of(&modal.args);
        let picked = fonts::saved(&modal.args["picked"]);
        self.close_overlay(window, cx);
        if picked != self.saved_font(target) {
            self.save_font(target, picked, window, cx);
        }
    }

    pub(in crate::frontend) fn font_dialog(
        &mut self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let target = FontTarget::of(&modal.args);
        let query = modal.args["query"].as_str().unwrap_or_default();
        let picked = modal.args["picked"].as_str().map(SharedString::from);
        let rows = self.font_rows(target, query);
        if rows.is_none() {
            self.read_fonts(window, cx);
        }
        let list_height = (f32::from(window.viewport_size().height) - DIALOG_CHROME)
            .clamp(MIN_LIST_HEIGHT, LIST_HEIGHT);
        let search = self
            .overlay
            .forms
            .get(appearance::FONT_SEARCH)
            .map(|input| {
                self.text_field(
                    input,
                    widgets::input(input).cleanable(true),
                    Field::Boxed,
                    label("settings.fonts.search").into(),
                    true,
                    window,
                    cx,
                )
            });
        let list = match rows {
            None => self
                .font_list_note(label("settings.fonts.loading"))
                .into_any_element(),
            Some(rows) if rows.is_empty() => self
                .font_list_note(label("settings.fonts.noMatch"))
                .into_any_element(),
            Some(rows) => self.font_list(rows, picked.clone(), window, cx),
        };
        let width =
            (f32::from(window.viewport_size().width) - 2. * DIALOG_MARGIN).min(DIALOG_WIDTH);
        let stacked = width - 48. < LIST_WIDTH + 16. + MIN_PREVIEW_WIDTH;
        let preview = self.font_sample(target, picked.as_deref(), stacked, window, cx);
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .px(px(24.))
                        .pt(px(22.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        // The search box keeps the focus: the arrow keys move
                        // the pick through the list from there.
                        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            let delta = match event.keystroke.key.as_str() {
                                "up" => -1,
                                "down" => 1,
                                "pageup" => -8,
                                "pagedown" => 8,
                                _ => return,
                            };
                            if this.step_font(delta, cx) {
                                cx.stop_propagation();
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(self.dialog_title(modal.title.clone()))
                                .child(
                                    div().text_color(p.muted).text_size(theme::font(13.)).child(
                                        label(match target {
                                            FontTarget::Theme(FontRole::Interface) => {
                                                "settings.fonts.interfaceDesc"
                                            }
                                            FontTarget::Theme(FontRole::Mono) => {
                                                "settings.fonts.monoDesc"
                                            }
                                            FontTarget::Taskbar => "settings.fonts.taskbarDesc",
                                        }),
                                    ),
                                ),
                        )
                        .children(search)
                        .child(
                            div()
                                .flex()
                                .when(stacked, |d| d.flex_col())
                                .gap(px(16.))
                                .when(!stacked, |d| d.h(px(list_height)))
                                .child(
                                    div()
                                        .when(stacked, |d| d.h(px(list_height)))
                                        .when(!stacked, |d| {
                                            d.w(px(LIST_WIDTH)).flex_shrink_0().h_full()
                                        })
                                        .border_1()
                                        .border_color(p.stroke)
                                        .rounded(px(6.))
                                        .bg(p.layer)
                                        .overflow_hidden()
                                        .child(list),
                                )
                                .child(preview),
                        ),
                ),
            )
            // In the dialog's footer rather than after its body, which
            // scrolls under the title where the window is short; the buttons
            // one over the other where they do not fit side by side.
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .flex_wrap()
                        .child(
                            self.btn(
                                format!("modal-{id}-apply"),
                                label("settings.fonts.apply"),
                                None,
                                Tone::Accent,
                            )
                            .min_w(px(96.))
                            .track_focus(&self.primary_focus(id, cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply_font_pick(window, cx)),
                            ),
                        )
                        .child(
                            self.btn(
                                format!("modal-{id}-cancel"),
                                label("common.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                            ),
                        ),
                ),
            )
    }

    /// A line in place of the list: reading, or nothing found.
    fn font_list_note(&self, text: String) -> Div {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(12.))
            .text_size(theme::font(13.))
            .text_color(self.nav.palette.muted)
            .child(text)
    }

    /// The families, as many rows as show at a time: a click picks one, a
    /// double click applies it.
    fn font_list(
        &self,
        rows: Rc<Vec<FontRow>>,
        picked: Option<SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let owner = cx.entity().downgrade();
        let scroll = self.overlay.fonts.scroll.clone();
        let base = scroll.0.borrow().base_handle.clone();
        let count = rows.len();
        let list = uniform_list(
            "font-families",
            count,
            move |visible: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
                visible
                    .filter_map(|index| {
                        let row = rows.get(index)?;
                        let selected = row.name == picked;
                        let name = row.name.clone();
                        let owner = owner.clone();
                        Some(
                            div()
                                .id(("font-family", index))
                                .relative()
                                .w_full()
                                .h(px(ROW))
                                .px(px(12.))
                                .flex()
                                .items_center()
                                .rounded(px(4.))
                                .text_size(theme::font(13.))
                                .text_color(p.ink)
                                .when(selected, |d| {
                                    d.bg(p.hover).child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .top(px((ROW - 16.) / 2.))
                                            .w(px(3.))
                                            .h(px(16.))
                                            .rounded(px(2.))
                                            .bg(p.accent),
                                    )
                                })
                                .when(!selected, |d| d.hover(move |s| s.bg(p.hover)))
                                .active(move |s| s.bg(p.press))
                                .child(div().min_w_0().truncate().child(row.shown.clone()))
                                .on_click(move |event: &ClickEvent, window, cx| {
                                    let name = name.clone();
                                    let _ = owner.update(cx, |this, cx| {
                                        this.pick_font(name, cx);
                                        if event.click_count() >= 2 {
                                            this.apply_font_pick(window, cx);
                                        }
                                    });
                                }),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .size_full()
        .py(px(4.))
        .pl(px(4.))
        .pr(px(scrollbar::SIZE))
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .track_scroll(&scroll);
        div()
            .id("font-family-list")
            .relative()
            .size_full()
            .child(list)
            .child(
                scrollbar::scrollbar("font-family-scrollbar", &base, p.dark)
                    .view(window.current_view()),
            )
            .into_any_element()
    }

    /// The picked family's sample, in its face at the interface's sizes (on
    /// the taskbar as the monitor draws it, for the monitor's), and what to
    /// expect of it: beside the list as high as it, or under it (`stacked`)
    /// as high as its content.
    fn font_sample(
        &mut self,
        target: FontTarget,
        picked: Option<&str>,
        stacked: bool,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let p = self.nav.palette;
        let listed = self.picked_family(picked);
        let (face, shown): (SharedString, String) = match (&listed, picked) {
            (Some(family), _) => (family.name.clone().into(), family.shown.clone()),
            // A saved family that is not installed shows in the default face,
            // as the interface does.
            (None, Some(name)) => (target.default_family(), name.to_owned()),
            (None, None) => {
                let default = target.default_family();
                (default, target.default_shown().to_string())
            }
        };
        let mut notes = Vec::new();
        if listed.as_ref().is_some_and(|family| !family.covers) {
            notes.push(label("settings.fonts.lacksScript"));
        }
        match target {
            FontTarget::Theme(FontRole::Interface) | FontTarget::Taskbar => {
                if !tabular_digits(&face, window, cx) {
                    notes.push(label("settings.fonts.proportionalDigits"));
                }
            }
            FontTarget::Theme(FontRole::Mono) => {
                if listed.as_ref().is_some_and(|family| !family.monospaced) {
                    notes.push(label("settings.fonts.notMonospaced"));
                }
            }
        }
        let lines: Vec<AnyElement> = match target {
            FontTarget::Taskbar => self.taskbar_sample(picked, window).into_iter().collect(),
            FontTarget::Theme(FontRole::Interface) => vec![
                div()
                    .text_size(theme::font(15.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("settings.fonts.sampleTitle"))
                    .into_any_element(),
                div()
                    .text_size(theme::font(13.))
                    .child(label("settings.fonts.sample"))
                    .into_any_element(),
                div()
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(format!(
                        "0123456789 · {}% · {}",
                        theme::cpu(4.7),
                        theme::memory(1_610_612_736.)
                    ))
                    .into_any_element(),
            ],
            // Language-neutral samples: a command line and a connection,
            // between documentation addresses.
            FontTarget::Theme(FontRole::Mono) => vec![
                div()
                    .text_size(theme::font(12.))
                    .child(r"C:\Windows\System32\svchost.exe -k netsvcs -p")
                    .into_any_element(),
                div()
                    .text_size(theme::font(12.))
                    .child("192.0.2.10:443 → 198.51.100.7:51820")
                    .into_any_element(),
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child("0O 1lI| {}[]() 0123456789")
                    .into_any_element(),
            ],
        };
        // Scrolled as one block where the window is short: in the scrolling
        // box itself, a flex column would shrink the clipped title to nothing.
        let content = div()
            .flex_shrink_0()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .font_family(face.clone())
                    .text_size(theme::font(20.))
                    .text_color(p.ink)
                    .truncate()
                    .child(shown),
            )
            .child(
                div()
                    .font_family(face)
                    .text_color(p.ink)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(lines),
            )
            .children(notes.into_iter().map(|note| {
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(theme::font(12.) * 1.4)
                            .flex()
                            .items_center()
                            .child(icon("WarningIcon", p.muted).size(px(12.))),
                    )
                    .child(div().flex_1().min_w_0().child(note))
            }));
        div()
            .id("font-preview")
            .when(!stacked, |d| d.flex_1().h_full())
            .min_w_0()
            .overflow_y_scroll()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .child(content)
            .into_any_element()
    }

    /// The taskbar monitor's first readings with their text in `picked` (the
    /// default for none), on the taskbar's colour at the size it draws them;
    /// smaller only where the dialog is too narrow.
    fn taskbar_sample(&mut self, picked: Option<&str>, window: &mut Window) -> Option<AnyElement> {
        let image = self.font_preview(picked.unwrap_or_default(), window)?;
        let scale = window.scale_factor();
        let size = image.size(0);
        let width = u32::from(size.width) as f32 / scale;
        let height = u32::from(size.height) as f32 / scale;
        Some(
            div()
                .h(px(height + 16.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .bg(taskbar_ground(crate::shell::taskbar_light()))
                .child(div().min_w_0().w(px(width)).h(px(height)).child(
                    crate::frontend::pages::components::preview_image(image, None),
                ))
                .into_any_element(),
        )
    }
}

/// Whether the digits of `family`, with the tabular figures the interface
/// asks for, all have one width: changing readings then keep their place.
fn tabular_digits(family: &SharedString, window: &Window, cx: &App) -> bool {
    let size = theme::font(13.);
    let width = |digit: char| {
        let text: String = std::iter::repeat_n(digit, 8).collect();
        let mut run = theme::text_run(&text, FontWeight::NORMAL, cx);
        run.font.family = family.clone();
        f32::from(
            window
                .text_system()
                .layout_line(&text, size, &[run], None)
                .width,
        )
    };
    let first = width('0');
    "123456789"
        .chars()
        .all(|digit| (width(digit) - first).abs() < 0.05)
}

#[cfg(test)]
mod tests {
    use super::{FontRow, followed_pick};
    use gpui_kit::SharedString;

    fn rows(names: &[Option<&'static str>]) -> Vec<FontRow> {
        names
            .iter()
            .map(|name| FontRow {
                name: name.map(SharedString::new_static),
                shown: SharedString::new_static(name.unwrap_or("default")),
            })
            .collect()
    }

    #[test]
    fn a_search_that_hides_the_pick_picks_its_first_match() {
        let found = rows(&[Some("Georgia"), Some("Georgia Pro")]);
        assert_eq!(
            followed_pick(&found, Some("SimHei")),
            Some(Some(SharedString::new_static("Georgia")))
        );
        // The theme's row is not listed while searching.
        assert_eq!(
            followed_pick(&found, None),
            Some(Some(SharedString::new_static("Georgia")))
        );
        assert_eq!(followed_pick(&found, Some("Georgia Pro")), None);
        // Cleared: the theme's row is back, and with it the pick.
        let all = rows(&[None, Some("Arial"), Some("Georgia")]);
        assert_eq!(followed_pick(&all, None), None);
        assert_eq!(followed_pick(&[], Some("SimHei")), None);
    }

    #[test]
    fn loaded_fonts_follow_the_query_enter_will_apply() {
        use super::FontChange;
        use serde_json::json;
        let mut args = json!({"picked":"Old", "query":"geo"});
        assert_eq!(FontChange::Query.followed(&args, |_, _| None), None);
        let loaded = |_, query: &str| {
            assert_eq!(query, "geo");
            Some(std::rc::Rc::new(rows(&[Some("Georgia")])))
        };
        assert_eq!(
            FontChange::Catalog.followed(&args, loaded),
            Some(Some("Georgia".into()))
        );
        args["picked"] = json!("Georgia");
        assert_eq!(FontChange::Catalog.followed(&args, loaded), None);
        args["query"] = json!("");
        assert_eq!(
            FontChange::Catalog.followed(&args, |_, _| panic!("no active search")),
            None
        );
    }
}
