//! Featured processes (`argus_view_logic::featured`): a list of their own,
//! kept apart from the search box. The star in the process page's bar shows
//! only them, or every process again; the dialog under "More" adds and
//! removes entries one at a time, and a process's menu adds or removes that
//! process.
use super::dialogs::Modal;
use super::layout::anchor_probe;
use super::*;
use argus_view_logic::featured::{Featured, ONLY, PREFERENCE};
use gpui_kit::component::dialog::Dialog;
use widgets::{Field, Tone};

/// The star button's anchor; tests reach it there (`clickAnchor`).
pub(in crate::frontend) const FEATURED: &str = "toolbar-featured";
/// The dialog's text box for a new entry.
pub(in crate::frontend) const NEW_ENTRY: &str = "featuredName";

impl Desktop {
    pub(in crate::frontend) fn featured(&self) -> Featured {
        Featured::new(self.prefs.get::<Vec<String>>(PREFERENCE, Vec::new()))
    }

    /// Whether the process page shows only the featured processes.
    pub(in crate::frontend) fn featured_only(&self) -> bool {
        self.prefs.get(ONLY, false)
    }

    /// The filter the process list applies: the featured processes while
    /// the page shows only them.
    pub(in crate::frontend) fn featured_filter(&self) -> Option<Featured> {
        self.featured_only().then(|| self.featured())
    }

    /// Whether the process list is empty because no featured process runs:
    /// the filter is on, no search narrows the list, and the sample has no
    /// featured process at all (one the visibility rules hide would count).
    pub(in crate::frontend) fn featured_none_running(&self) -> bool {
        self.nav.page == Page::Processes
            && !self.process.searching()
            && self.featured_filter().is_some_and(|featured| {
                !self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.processes.iter().any(|p| featured.features(p)))
            })
    }

    fn save_featured(&mut self, featured: &Featured, cx: &mut Context<Self>) {
        self.prefs.set(PREFERENCE, featured.names());
        if self.featured_only() {
            // The last entry removed: an empty list would filter out every
            // process, so the page shows them all again.
            if featured.is_empty() {
                self.prefs.set(ONLY, false);
            }
            self.rebuild_rows(false, cx);
        }
        cx.notify();
    }

    /// Adds `names` to the featured processes, or with false removes them.
    /// Names to add go in together or, past the limit, not at all.
    pub(in crate::frontend) fn set_featured_names(
        &mut self,
        names: &[String],
        keep: bool,
        cx: &mut Context<Self>,
    ) {
        let mut featured = self.featured();
        if keep && !featured.fits(names) {
            return;
        }
        let mut changed = false;
        for name in names {
            changed |= if keep {
                featured.add(name)
            } else {
                featured.remove(name)
            };
        }
        if changed {
            self.save_featured(&featured, cx);
        }
    }

    pub(in crate::frontend) fn set_featured_only(
        &mut self,
        only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Nothing to show yet: the list comes first.
        if only && self.featured().is_empty() {
            self.open_dialog("featured", json!({}), window, cx);
            return;
        }
        self.prefs.set(ONLY, only);
        self.rebuild_rows(false, cx);
    }

    /// The star in the process page's bar: shows only the featured processes,
    /// or every process again; lit while it filters. A click while the list
    /// is empty opens the list's dialog instead; otherwise the dialog is under
    /// "More", as it is used far less often than the filter.
    pub(in crate::frontend) fn featured_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let active = self.featured_only();
        let title = label(if active {
            "processes.featured.showAll"
        } else {
            "processes.featured.showOnly"
        });
        let tip = format!("{title}\n{}", label("processes.featured.manageHint"));
        div()
            .relative()
            .flex_shrink_0()
            .child(
                self.tool_button(
                    FEATURED,
                    "",
                    Some(if active { "StarFilledIcon" } else { "StarIcon" }),
                    FrontendAction::FeaturedOnly(!active),
                    active,
                    cx,
                )
                .selected(active)
                .when(active, |b| {
                    b.bg(p.accent.opacity(0.14))
                        .border_color(p.accent.opacity(0.5))
                })
                .accessibility_label(title)
                .tooltip(move |window, cx| {
                    widgets::wrapping_tooltip(tip.clone().into(), px(320.), window, cx)
                }),
            )
            .child(anchor_probe(FEATURED, self.nav.anchors.clone()))
            .into_any_element()
    }

    /// A process row's menu item: add its program to the featured processes,
    /// or remove it. An app's row stands for every executable in it.
    pub(in crate::frontend) fn featured_menu_item(
        &self,
        members: &[&argus_core::ProcessRow],
    ) -> MenuItem {
        let featured = self.featured();
        let mut names: Vec<String> = Vec::new();
        for member in members {
            let name = member.name.as_ref();
            if !name.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                names.push(name.to_owned());
            }
        }
        // Removing takes the entries that name these executables exactly;
        // one that names a part of them stays, and so the item adds instead.
        let exact: Vec<String> = names
            .iter()
            .filter(|name| featured.has(name))
            .cloned()
            .collect();
        if exact.is_empty() {
            // An app's programs go in together, so all of them must fit.
            let full = !featured.fits(&names);
            MenuItem::new(
                label("processes.featured.addProcess"),
                FrontendAction::Feature(names, true),
            )
            .icon("StarIcon")
            .disabled(full)
        } else {
            MenuItem::new(
                label("processes.featured.removeProcess"),
                FrontendAction::Feature(exact, false),
            )
            .icon("StarFilledIcon")
        }
    }

    /// The dialog opens with an empty text box, focused.
    pub(in crate::frontend) fn featured_forms(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form(NEW_ENTRY, "", window, cx);
        if let Some(input) = self.overlay.forms.get(NEW_ENTRY).cloned() {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// Adds the text box's entries (Enter, or "Add"); `a|b` or a list pasted
    /// in adds each. An empty box closes the dialog, as Enter does in others.
    pub(in crate::frontend) fn add_featured_entry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.overlay.forms.get(NEW_ENTRY).cloned() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        let names = argus_view_logic::featured::entries(&text);
        if names.is_empty() {
            if text.trim().is_empty() {
                self.close_overlay(window, cx);
            }
            return;
        }
        let mut featured = self.featured();
        // The names go in together, or none of them when they do not fit:
        // the text box keeps them all for another try.
        let error = if !featured.fits(&names) {
            Some(label("processes.featured.full"))
        } else if names.iter().all(|name| featured.has(name)) {
            Some(label("processes.featured.duplicate"))
        } else {
            None
        };
        if error.is_none() {
            for name in &names {
                featured.add(name);
            }
            self.save_featured(&featured, cx);
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        if let Some(modal) = &mut self.overlay.modal {
            modal.error = error;
        }
        cx.notify();
    }

    /// The list's dialog, laid out as "Choose columns" is: the title and what
    /// an entry means, the box that adds entries, and the entries in a framed
    /// list that keeps its height and scrolls, each with how many of its
    /// processes run now and a button that removes it.
    pub(in crate::frontend) fn featured_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let featured = self.featured();
        let running = self
            .snapshot
            .as_ref()
            .map(|snapshot| featured.running(&snapshot.processes))
            .unwrap_or_default();
        let growth = f32::from(theme::text_growth(13., 1.));
        let list_height =
            (f32::from(window.viewport_size().height) - 320. - growth * 5.).clamp(160., 360.);

        let entry = self.overlay.forms.get(NEW_ENTRY).map(|input| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(self.text_field(
                    input,
                    widgets::input(input),
                    Field::Boxed,
                    label("processes.featured.entryHint").into(),
                    true,
                    window,
                    cx,
                )))
                .child(
                    self.btn(
                        "featured-add",
                        label("processes.featured.addEntry"),
                        Some("PlusIcon"),
                        Tone::Plain,
                    )
                    .min_w(px(96.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_featured_entry(window, cx);
                    })),
                )
        });

        let rows: Vec<AnyElement> = featured
            .names()
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let entry = name.clone();
                let count = running.get(index).copied().unwrap_or(0);
                let status = if count == 0 {
                    label("processes.featured.notRunning")
                } else {
                    tr!("processes.total", count = count)
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(40.))
                    .pl(px(14.))
                    .pr(px(6.))
                    .when(index > 0, |d| d.border_t_1().border_color(p.stroke))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(status),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .child(
                                self.btn_small(
                                    format!("featured-remove-{index}"),
                                    "",
                                    Some("TrashIcon"),
                                    Tone::Ghost,
                                )
                                .accessibility_label(tr!(
                                    "processes.featured.removeEntry",
                                    name = name.clone()
                                ))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.set_featured_names(
                                            std::slice::from_ref(&entry),
                                            false,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(anchor_probe(
                                format!("featured-remove-{index}"),
                                self.nav.anchors.clone(),
                            )),
                    )
                    .into_any_element()
            })
            .collect();
        let scroll = scrollbar::keyed_handle("featured-entries");
        let list = div()
            .relative()
            .h(px(list_height))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(4.))
            .bg(p.layer)
            .overflow_hidden()
            .map(|d| {
                if rows.is_empty() {
                    d.flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.muted)
                        .child(label("processes.featured.emptyList"))
                } else {
                    d.child(
                        div()
                            .id("featured-entries")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(div().flex().flex_col().children(rows)),
                    )
                    .child(scrollbar::scrollbar(
                        "featured-entries-scrollbar",
                        &scroll,
                        p.dark,
                    ))
                }
            });

        let body = div()
            .px(px(24.))
            .pt(px(22.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(self.dialog_title(modal.title.clone()))
                    .child(
                        div()
                            .text_color(p.muted)
                            .text_size(theme::font(13.))
                            .child(label("processes.featured.description")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(entry)
                    .when_some(modal.error.clone(), |d, error| {
                        d.child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.danger)
                                .child(error),
                        )
                    }),
            )
            .child(list);
        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer().child(
                    self.btn(
                        "featured-done",
                        label("processes.featured.done"),
                        None,
                        Tone::Accent,
                    )
                    .min_w(px(96.))
                    .track_focus(&self.primary_focus(id, cx))
                    .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))),
                ),
            ),
        )
    }
}
