//! The family of the taskbar monitor's text, chosen in its editor: the
//! installed families in place of the settings, beside the stage on which
//! the one chosen shows at once.
use super::*;
use crate::frontend::pages::FontTarget;
use crate::frontend::theme::Chosen;
use crate::frontend::widgets::ButtonExt;

const SEARCH: &str = "editorFontSearch";
/// How wide the list gets.
const WIDEST: f32 = 560.;

/// The list of families, while it takes the place of the settings.
#[derive(Default)]
pub(super) struct Chooser {
    pub open: bool,
    scroll: UniformListScrollHandle,
}

impl Chooser {
    pub fn close(&mut self) {
        self.open = false;
    }
}

impl Desktop {
    /// The row of the family in use: a button to the list of them, and one
    /// back to the default.
    pub(super) fn bar_font_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let target = FontTarget::Taskbar;
        let title = label("components.taskbar.font.title");
        let chosen = self.chosen_font(target);
        let (shown, face) = match &chosen {
            Chosen::Applied(name) => (self.shown_family(name), name.clone()),
            _ => {
                let default = target.default_family();
                (
                    tr!("settings.appearance.fontDefault", name = default),
                    default,
                )
            }
        };
        let unused = match &chosen {
            Chosen::Missing(name) => Some(tr!("settings.appearance.fontMissing", name = name)),
            Chosen::Unsuitable(name) => {
                Some(tr!("components.taskbar.font.unsuitable", name = name))
            }
            Chosen::Default | Chosen::Applied(_) => None,
        };
        let choose = self
            .btn("setting-taskbarFont-choose", "", None, Tone::Plain)
            .relative()
            .pl(px(11.))
            .pr(px(10.))
            .gap(px(10.))
            .accessibility_label(format!("{title}: {shown}"))
            .child(
                div()
                    .min_w_0()
                    .max_w(px(180.))
                    // Clipped to its line when cut short: a line as tall as
                    // the family's descenders.
                    .line_height(relative(1.5))
                    .truncate()
                    .font_family(face)
                    .child(shown),
            )
            .child(icon("ChevronRight", p.muted).size(px(12.)))
            .children(self.editor_anchor("taskbarFont-choose"))
            .on_click(cx.listener(|this, _, window, cx| this.open_fonts(window, cx)))
            .into_any_element();
        let tip = label("settings.appearance.reset");
        let reset = self
            .btn_small(
                "setting-taskbarFont-reset",
                "",
                Some("ResetIcon"),
                Tone::Ghost,
            )
            .relative()
            .flex_none()
            // A family saved but missing can be let go of too.
            .inert_dimmed(chosen == Chosen::Default)
            .accessibility_label(format!("{title}: {tip}"))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .children(self.editor_anchor("taskbarFont-reset"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.save_font(FontTarget::Taskbar, None, window, cx);
            }))
            .into_any_element();
        self.editor_row(title, unused, vec![choose, reset])
    }

    fn open_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.font_search(window, cx);
        search.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.editor.fonts = Chooser {
            open: true,
            scroll: UniformListScrollHandle::new(),
        };
        self.read_fonts(window, cx);
        self.notify_editor(cx);
    }

    /// The box that narrows the list, made once while the editor is open.
    fn font_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = self.editor.inputs.get(SEARCH) {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.editor
            .subscriptions
            .push(cx.subscribe_in(&input, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.editor
                        .fonts
                        .scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    this.notify_editor(cx);
                }
            }));
        self.editor.inputs.insert(SEARCH, input.clone());
        input
    }

    /// Uses the family `delta` rows from the one in use, which stays in
    /// view; the first where that is not listed.
    fn step_bar_font(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.font_query(cx);
        let Some(rows) = self
            .font_rows(FontTarget::Taskbar, &query)
            .filter(|rows| !rows.is_empty())
        else {
            return;
        };
        let used = self.saved_font(FontTarget::Taskbar);
        let next = rows
            .iter()
            .position(|row| row.name.as_deref() == used.as_deref())
            .map_or(0, |at| {
                (at as isize + delta).clamp(0, rows.len() as isize - 1) as usize
            });
        self.editor
            .fonts
            .scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        self.use_bar_font(rows[next].name.clone(), window, cx);
    }

    fn font_query(&self, cx: &App) -> String {
        self.editor
            .inputs
            .get(SEARCH)
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Sets the monitor's text in `name`, or in the default family.
    fn use_bar_font(
        &mut self,
        name: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.map(String::from);
        if name != self.saved_font(FontTarget::Taskbar) {
            self.save_font(FontTarget::Taskbar, name, window, cx);
        }
        self.notify_editor(cx);
    }

    /// The families, in place of the settings: a click or an arrow key uses
    /// one at once.
    pub(super) fn font_chooser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let search = self.font_search(window, cx);
        let query = search.read(cx).value().to_string();
        let rows = self.font_rows(FontTarget::Taskbar, &query);
        if rows.is_none() {
            self.read_fonts(window, cx);
        }
        let used = self.saved_font(FontTarget::Taskbar).map(SharedString::from);
        let list = match rows {
            None => self
                .font_list_note(label("settings.fonts.loading"))
                .into_any_element(),
            Some(rows) if rows.is_empty() => self
                .font_list_note(label("settings.fonts.noMatch"))
                .into_any_element(),
            Some(rows) => self.font_list(
                rows,
                used.clone(),
                self.editor.fonts.scroll.clone(),
                Rc::new(|this: &mut Desktop, name, _, window, cx| {
                    this.use_bar_font(name, window, cx);
                }),
                window,
                cx,
            ),
        };
        let notes = self.font_notes(FontTarget::Taskbar, used.as_deref(), window, cx);
        let back = label("components.editor.back");
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(
                self.btn_small("editor-fonts-back", "", Some("ChevronLeft"), Tone::Ghost)
                    .relative()
                    .accessibility_label(back.clone())
                    .tooltip(move |window, cx| widgets::tooltip(back.clone(), window, cx))
                    .children(self.editor_anchor("editor-fonts-back"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor.fonts.close();
                        this.notify_editor(cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("components.taskbar.font.title")),
            );
        let field = self.text_field(
            &search,
            widgets::input(&search).cleanable(true),
            label("settings.fonts.search").into(),
            true,
            window,
            cx,
        );
        div()
            .size_full()
            .max_w(px(WIDEST + 2. * AROUND))
            .px(px(AROUND))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            // The search box keeps the focus: the arrow keys go through the
            // list from there.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    "pageup" => -8,
                    "pagedown" => 8,
                    "escape" => {
                        this.editor.fonts.close();
                        this.notify_editor(cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                this.step_bar_font(delta, window, cx);
                cx.stop_propagation();
            }))
            .child(head)
            .child(div().flex_none().child(field))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(7.))
                    .bg(p.layer)
                    .overflow_hidden()
                    .child(list),
            )
            .children(notes)
            .into_any_element()
    }
}
