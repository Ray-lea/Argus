//! GitHub-style field and value autocomplete popover anchored beneath the
//! titlebar search box (`toolbar-search`).

use argus_view_logic::search_filter::{
    CompletionItem, CompletionKind, CompletionSet, SearchScope, apply_completion, completions,
};

use super::*;

/// Interactive state for the titlebar search suggestion menu.
pub(in crate::frontend) struct SearchSuggestState {
    /// Highlighted row index in the current [`CompletionSet`].
    pub selected: usize,
    /// Whether the user explicitly moved selection with arrow keys in the
    /// current list (so Enter on an empty box applies the highlighted item).
    pub navigated: bool,
    /// Set when the user presses Esc while the box has text; cleared on edit,
    /// re-focus, or page switch.
    pub dismissed: bool,
    /// Set by `intercept_keystrokes` so the follow-up `KeyDownEvent` is ignored.
    pub swallowed_key: bool,
    /// Scroll state of the suggestion list so arrow keys keep the selection visible.
    pub scroll: ScrollHandle,
    /// Last `(page, query, cursor)` seen, so selection resets when candidates change.
    last_context: (Option<Page>, String, usize),
}

impl Default for SearchSuggestState {
    fn default() -> Self {
        Self {
            selected: 0,
            navigated: false,
            dismissed: false,
            swallowed_key: false,
            scroll: ScrollHandle::new(),
            last_context: (None, String::new(), 0),
        }
    }
}

impl SearchSuggestState {
    pub fn reset(&mut self) {
        self.selected = 0;
        self.navigated = false;
        self.dismissed = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub fn sync_context(&mut self, page: Page, text: &str, cursor: usize) -> bool {
        let changed = self.last_context.0 != Some(page)
            || self.last_context.1 != text
            || self.last_context.2 != cursor;
        if changed {
            let text_or_page_changed =
                self.last_context.0 != Some(page) || self.last_context.1 != text;
            self.last_context = (Some(page), text.to_owned(), cursor);
            self.selected = 0;
            self.navigated = false;
            self.scroll.set_offset(point(px(0.), px(0.)));
            if text_or_page_changed {
                self.dismissed = false;
            }
        }
        changed
    }

    fn reveal(&self, index: usize) {
        self.scroll.scroll_to_item(index);
    }
}

impl Desktop {
    /// Active signed-in session user names for `user:` value suggestions on the
    /// Processes page.
    fn search_suggest_users(&self) -> Vec<String> {
        if self.nav.page != Page::Processes {
            return Vec::new();
        }
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let mut users = Vec::new();
        for session in &snapshot.sessions {
            let name = session.user.trim();
            if !name.is_empty()
                && !users
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(name))
            {
                users.push(name.to_owned());
            }
        }
        users
    }

    /// Computes the active completion set for the titlebar search box when it
    /// is focused and no modal/menu/select overlay is open.
    pub(in crate::frontend) fn active_search_completions(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<CompletionSet> {
        if !self.has_search()
            || self.overlay.modal.is_some()
            || self.overlay.popup.is_some()
            || self.overlay.select.is_some()
            || self.process.search_suggest.dismissed
            || self.process.composing.is_some()
        {
            return None;
        }
        let input = self.process.search.read(cx);
        if !input.focus_handle(cx).is_focused(window) {
            return None;
        }
        let scope = SearchScope::for_page(self.nav.page)?;
        let value = input.value();
        let cursor = input.cursor();
        let users = self.search_suggest_users();
        completions(scope, value.as_ref(), cursor, &users)
    }

    /// Intercepts arrow keys, Tab, Enter, and Esc before GPUI keybindings
    /// (`FocusNext`, `Input::Enter`, `Input::MoveUp/Down`) while suggestions
    /// are visible. Returns `true` when the keystroke was consumed.
    pub(in crate::frontend) fn intercept_search_suggest_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = &keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let Some(set) = self.active_search_completions(window, cx) else {
            return false;
        };
        if set.items.is_empty() {
            return false;
        }
        let key = keystroke.key.as_str();
        let count = set.items.len();
        let current = self.process.search_suggest.selected.min(count - 1);
        match key {
            "down" => {
                let next = (current + 1) % count;
                self.process.search_suggest.selected = next;
                self.process.search_suggest.navigated = true;
                self.process.search_suggest.reveal(next);
                self.process.search_suggest.swallowed_key = true;
                cx.notify();
                true
            }
            "up" => {
                let next = if current == 0 { count - 1 } else { current - 1 };
                self.process.search_suggest.selected = next;
                self.process.search_suggest.navigated = true;
                self.process.search_suggest.reveal(next);
                self.process.search_suggest.swallowed_key = true;
                cx.notify();
                true
            }
            "tab" => {
                let item = set.items[current].clone();
                self.apply_search_completion(set.replace, &item, window, cx);
                self.process.search_suggest.swallowed_key = true;
                true
            }
            "enter" => {
                let active_token_non_empty = !set.replace.is_empty();
                let should_apply = self.process.search_suggest.navigated
                    || active_token_non_empty
                    || matches!(set.kind, CompletionKind::Values { .. });
                if should_apply {
                    let item = set.items[current].clone();
                    self.apply_search_completion(set.replace, &item, window, cx);
                    self.process.search_suggest.swallowed_key = true;
                    true
                } else {
                    self.process.search_suggest.dismissed = true;
                    false
                }
            }
            "escape" => {
                self.process.search_suggest.dismissed = true;
                if !self.process.query.is_empty() {
                    // Close only the suggestion menu when the user has text in
                    // the box; pressing Esc a second time clears the query.
                    self.process.search_suggest.swallowed_key = true;
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Inserts `item` into the titlebar search box, positions the cursor after
    /// the inserted text, and updates the filtered list immediately.
    pub(in crate::frontend) fn apply_search_completion(
        &mut self,
        replace: std::ops::Range<usize>,
        item: &CompletionItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.process.search.read(cx).value().to_string();
        let (next, new_cursor) = apply_completion(&current, replace, item);
        self.process.search.update(cx, |state, cx| {
            state.set_value(next.clone(), window, cx);
            state.set_selections(vec![(new_cursor..new_cursor, false)], cx);
            state.focus(window, cx);
        });
        self.process.query = next.clone();
        self.process
            .search_suggest
            .sync_context(self.nav.page, &next, new_cursor);
        self.process.search_suggest.dismissed = false;
        self.rebuild_rows(false, cx);
        cx.notify();
    }

    /// Syncs suggestion state when the search input's value or cursor moves.
    pub(in crate::frontend) fn note_search_input_observed(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_search() {
            return;
        }
        let input = self.process.search.read(cx);
        if !input.focus_handle(cx).is_focused(window) {
            return;
        }
        let value = input.value();
        let cursor = input.cursor();
        if self
            .process
            .search_suggest
            .sync_context(self.nav.page, value.as_ref(), cursor)
        {
            cx.notify();
        }
    }

    /// Floating field/value suggestion dropdown under `toolbar-search`.
    pub(in crate::frontend) fn search_suggest_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let set = self.active_search_completions(window, cx)?;
        let bounds = self.nav.toolbar_regions.borrow()[1];
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return None;
        }
        let p = self.nav.palette;
        let viewport = window.viewport_size();
        let width = bounds
            .size
            .width
            .max(px(320.))
            .min((viewport.width - px(16.)).max(px(220.)));
        let max_left = (viewport.width - width - px(8.)).max(px(8.));
        let left = bounds.origin.x.clamp(px(8.), max_left);
        let top = bounds.bottom() + px(4.);
        let available_height = (viewport.height - top - px(12.)).max(px(120.));
        let list_max_height = (available_height - px(62.)).clamp(px(84.), px(268.));

        let selected = self
            .process
            .search_suggest
            .selected
            .min(set.items.len().saturating_sub(1));
        let heading: SharedString = match set.kind {
            CompletionKind::Fields => label("shell.search.suggest.fields").into(),
            CompletionKind::Values { field } => {
                tr!("shell.search.suggest.values", field = field).into()
            }
        };
        let hint: SharedString = label("shell.search.suggest.hint").into();
        let mono = theme::mono_font();
        let replace = set.replace.clone();

        let mut rows = Vec::with_capacity(set.items.len());
        for (idx, item) in set.items.iter().enumerate() {
            let active = idx == selected;
            let desc: Option<SharedString> = item
                .label_key
                .map(|key| label(key).into())
                .or_else(|| item.label_literal.clone().map(Into::into));
            let row_bg = if active {
                p.accent.opacity(0.14)
            } else {
                gpui_kit::gpui::transparent_black()
            };
            let hover_bg = if active {
                p.accent.opacity(0.18)
            } else {
                p.hover
            };
            let badge_color = if active { p.accent } else { p.ink };
            let badge_bg = if active {
                p.accent.opacity(0.14)
            } else {
                p.control_face
            };
            let item_clone = item.clone();
            let replace_clone = replace.clone();
            let row = div()
                .id(("search-suggest-item", idx))
                .w_full()
                .min_h(px(28.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(5.))
                .bg(row_bg)
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_search_completion(
                            replace_clone.clone(),
                            &item_clone,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(badge_bg)
                        .font_family(mono.clone())
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_size(theme::font(12.))
                        .text_color(badge_color)
                        .child(item.display.clone()),
                )
                .when_some(desc, |d, desc| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .text_right()
                            .child(desc),
                    )
                });
            rows.push(row);
        }

        // Background + border only (no drop shadow on dropdowns per design rules).
        let panel = div()
            .id("search-suggest-popover")
            .absolute()
            .left_at(left)
            .top(top)
            .w(width)
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(10.))
                    .pt(px(7.))
                    .pb(px(4.))
                    .text_size(theme::font(11.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.muted)
                    .child(heading),
            )
            .child(
                div()
                    .id("search-suggest-list")
                    .max_h(list_max_height)
                    .overflow_y_scroll()
                    .track_scroll(&self.process.search_suggest.scroll)
                    .px(px(4.))
                    .pb(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            )
            .child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(hint),
            );

        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .child(charts::layered(panel)),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1)
            .into_any_element(),
        )
    }
}
