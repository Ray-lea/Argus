//! The cleanup panel shown inside the expanded cleanup check: whitelisted
//! categories with checkboxes, a confirmation step, and the result of the
//! last cleanup. A fixture only plays back its injected scan and result; no
//! real file is ever deleted in fixture mode.
use super::*;
use argus_core::cleanup::{CleanupCategory, CleanupRisk};
use argus_core::tr;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct CleanupState {
    pub selected: HashSet<String>,
    pub seeded: bool,
    pub confirm_open: bool,
    pub show_result: bool,
    pub busy: bool,
}

impl CleanupState {
    /// Selects the categories that have something to clean the first time a
    /// scan is shown.
    fn seed(&mut self, categories: &[CleanupCategory]) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        self.selected = categories
            .iter()
            .filter(|category| category.bytes > 0)
            .map(|category| category.id.clone())
            .collect();
    }
}

fn format_bytes(bytes: u64) -> String {
    argus_view_logic::units::ByteUnit::current().size(bytes as f64)
}

fn checkbox(checked: bool, palette: &Palette) -> AnyElement {
    div()
        .w(px(12.))
        .h(px(12.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(if checked {
            palette.accent
        } else {
            palette.stroke
        })
        .when(checked, |mark| {
            mark.child(icon("CheckIcon", palette.accent).size(px(10.)))
        })
        .into_any_element()
}

impl Desktop {
    /// Asks for a fresh cleanup scan.
    pub(super) fn request_cleanup_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(
            crate::app_command::AppCommand::ScanCleanup,
            Some(Answer::CleanupScan),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// The cleanup panel shown under the expanded cleanup check.
    pub(super) fn cleanup_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let is_fixture = self.options.fixture.is_some();
        if self.hardware.cleanup.busy && !self.awaits(&Answer::CleanupResult) {
            self.hardware.cleanup.busy = false;
        }
        let categories = self.held.cleanup_scan.get().cloned();
        if let Some(list) = categories.as_deref() {
            self.hardware.cleanup.seed(list);
        }
        let header = div()
            .text_size(theme::font(10.5))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(p.muted)
            .child(label("hardware.cleanup.title"));
        let Some(categories) = categories else {
            return div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .mt(px(4.))
                .pl(px(24.))
                .child(header)
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(label("hardware.cleanup.hint")),
                )
                .child(
                    self.btn_small(
                        "hardware-cleanup-scan",
                        label("hardware.cleanup.scan"),
                        Some("RefreshIcon"),
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-cleanup-scan",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request_cleanup_scan(window, cx);
                        cx.notify();
                    })),
                )
                .into_any_element();
        };

        let mut total_bytes = 0u64;
        let mut selected_count = 0usize;
        let mut rows: Vec<AnyElement> = Vec::new();
        for category in &categories {
            let id = category.id.clone();
            let checked = self.hardware.cleanup.selected.contains(&id);
            if checked {
                total_bytes = total_bytes.saturating_add(category.bytes);
                selected_count += 1;
            }
            let anchor_key = SharedString::from(format!("hardware-cleanup-row-{}", category.id));
            let mut row = div()
                .id(SharedString::from(format!(
                    "hardware-cleanup-row-{}",
                    category.id
                )))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .hover(|style| style.bg(p.hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if !this.hardware.cleanup.selected.remove(&id) {
                            this.hardware.cleanup.selected.insert(id.clone());
                        }
                        cx.notify();
                    }),
                )
                .child(checkbox(checked, &p))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::font(11.))
                        .text_color(p.ink)
                        .child(label(&category.title_key)),
                )
                .when(category.risk == CleanupRisk::Medium, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(10.))
                            .text_color(p.io)
                            .child(label("hardware.cleanup.riskMedium")),
                    )
                })
                .when(category.needs_admin, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(10.))
                            .text_color(p.faint)
                            .child(label("hardware.cleanup.needsAdmin")),
                    )
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme::font(10.5))
                        .text_color(p.muted)
                        .font_features(theme::tabular())
                        .child(format_bytes(category.bytes)),
                );
            if is_test {
                row = row.child(crate::frontend::layout::anchor_probe(
                    anchor_key,
                    anchors.clone(),
                ));
            }
            rows.push(row.into_any_element());
        }

        let has_items = categories.iter().any(|category| category.bytes > 0);
        let mut actions = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                self.btn_small(
                    "hardware-cleanup-rescan",
                    label("hardware.cleanup.rescan"),
                    Some("RefreshIcon"),
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-cleanup-rescan",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !is_fixture {
                        this.request_cleanup_scan(window, cx);
                    }
                    cx.notify();
                })),
            );
        if selected_count > 0 {
            actions = actions.child(
                self.btn_small(
                    "hardware-cleanup-apply",
                    label("hardware.cleanup.apply"),
                    Some("CheckIcon"),
                    Tone::Accent,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-cleanup-apply",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.cleanup.confirm_open = true;
                    cx.notify();
                })),
            );
        }

        let confirm = self.hardware.cleanup.confirm_open.then(|| {
            let confirm_text = tr!(
                "hardware.cleanup.confirmText",
                count = selected_count,
                size = format_bytes(total_bytes)
            );
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(p.io.opacity(0.6))
                .bg(p.tip)
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.ink)
                        .child(confirm_text),
                )
                .child(
                    div()
                        .text_size(theme::font(10.))
                        .text_color(p.faint)
                        .child(label("hardware.cleanup.warning")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            self.btn_small(
                                "hardware-cleanup-confirm",
                                label("hardware.cleanup.confirm"),
                                Some("CheckIcon"),
                                Tone::Accent,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-cleanup-confirm",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    let ids: Vec<String> =
                                        this.hardware.cleanup.selected.iter().cloned().collect();
                                    this.hardware.cleanup.confirm_open = false;
                                    this.hardware.cleanup.show_result = true;
                                    if this.options.fixture.is_some() {
                                        this.hardware.cleanup.busy = false;
                                    } else {
                                        this.hardware.cleanup.busy = true;
                                        this.request(
                                            crate::app_command::AppCommand::ApplyCleanup {
                                                categories: ids,
                                            },
                                            Some(Answer::CleanupResult),
                                            crate::app_command::RequestMeta::default(),
                                            window,
                                            cx,
                                        );
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            self.btn_small(
                                "hardware-cleanup-cancel",
                                label("hardware.cleanup.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-cleanup-cancel",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hardware.cleanup.confirm_open = false;
                                cx.notify();
                            })),
                        ),
                )
                .into_any_element()
        });

        let result = (self.hardware.cleanup.show_result && !self.hardware.cleanup.busy)
            .then(|| {
                self.held
                    .cleanup_result
                    .get()
                    .map(|result| {
                        tr!(
                            "hardware.cleanup.result",
                            freed = format_bytes(result.freed_bytes),
                            removed = result.removed_count,
                            skipped = result.skipped_count
                        )
                    })
                    .map(|text| {
                        div()
                            .text_size(theme::font(10.5))
                            .text_color(p.network)
                            .child(text)
                            .into_any_element()
                    })
            })
            .flatten();

        let busy = self.hardware.cleanup.busy.then(|| {
            div()
                .text_size(theme::font(10.5))
                .text_color(p.faint)
                .child(label("hardware.cleanup.busy"))
                .into_any_element()
        });

        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .mt(px(4.))
            .pl(px(24.))
            .child(header)
            .child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.cleanup.hint")),
            )
            .when(!has_items, |panel| {
                panel.child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(label("hardware.cleanup.empty")),
                )
            })
            .child(div().flex().flex_col().gap(px(1.)).children(rows))
            .child(actions)
            .when_some(confirm, |panel, confirm| panel.child(confirm))
            .when_some(busy, |panel, busy| panel.child(busy))
            .when_some(result, |panel, result| panel.child(result))
            .into_any_element()
    }
}
