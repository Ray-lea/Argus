//! The installed-apps panel shown inside the expanded apps check: a search
//! field, the list of installed programs with their uninstallers, and a
//! confirmation step before launching an app's own uninstaller. A fixture
//! only plays back its injected list; it never launches anything.
use super::*;
use argus_core::tr;
use argus_view_logic::units::ByteUnit;

#[derive(Default)]
pub(super) struct AppsState {
    pub query: String,
    pub confirm: Option<String>,
    pub launched: Option<String>,
}

fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return "—".to_owned();
    }
    ByteUnit::current().size(bytes as f64)
}

impl Desktop {
    /// The installed-apps panel shown under the expanded apps check.
    pub(super) fn apps_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let search_input = self.inline_input("hardwareAppSearch", "", |_, _, _| {}, window, cx);
        let query = search_input.read(cx).value().trim().to_lowercase();
        self.hardware.apps.query = query.clone();
        let apps = self.held.installed_apps.get().cloned();

        let header = div().flex().flex_row().items_center().gap(px(6.)).child(
            div()
                .text_size(theme::font(10.5))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(p.muted)
                .child(label("hardware.apps.title")),
        );
        let search = div()
            .w(px(220.))
            .when(is_test, |field| {
                field.child(crate::frontend::layout::anchor_probe(
                    "hardware-app-search",
                    anchors.clone(),
                ))
            })
            .child(self.text_field(
                &search_input,
                widgets::input(&search_input),
                widgets::Field::Boxed,
                label("hardware.apps.search").into(),
                true,
                window,
                cx,
            ));

        let mut panel = div()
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
                    .child(label("hardware.apps.hint")),
            )
            .child(search);

        let Some(apps) = apps else {
            return panel.into_any_element();
        };

        let filtered: Vec<&argus_core::apps::InstalledApp> = apps
            .iter()
            .filter(|app| {
                query.is_empty()
                    || app.name.to_lowercase().contains(&query)
                    || app.publisher.to_lowercase().contains(&query)
                    || app.version.to_lowercase().contains(&query)
            })
            .collect();
        panel = panel.child(
            div()
                .text_size(theme::font(10.))
                .text_color(p.faint)
                .child(tr!("hardware.apps.count", count = filtered.len())),
        );
        if filtered.is_empty() {
            panel = panel.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.apps.empty")),
            );
            return panel.into_any_element();
        }

        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, app) in filtered.iter().take(24).enumerate() {
            let id = app.id.clone();
            let has_uninstaller = !app.uninstall_string.trim().is_empty()
                || !app.quiet_uninstall_string.trim().is_empty();
            let meta = [app.publisher.as_str(), app.version.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut row = div()
                .id(SharedString::from(format!("hardware-app-row-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .hover(|style| style.bg(p.hover))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(theme::font(11.))
                                .text_color(p.ink)
                                .child(app.name.clone()),
                        )
                        .when(!meta.is_empty(), |cell| {
                            cell.child(
                                div()
                                    .truncate()
                                    .text_size(theme::font(10.))
                                    .text_color(p.faint)
                                    .child(meta),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme::font(10.5))
                        .text_color(p.muted)
                        .font_features(theme::tabular())
                        .child(format_size(app.size_bytes)),
                );
            if is_test {
                row = row.child(crate::frontend::layout::anchor_probe(
                    SharedString::from(format!("hardware-app-row-{index}")),
                    anchors.clone(),
                ));
            }
            if has_uninstaller {
                row = row.child(
                    self.btn_small(
                        "hardware-app-uninstall",
                        label("hardware.apps.uninstall"),
                        Some("TrashIcon"),
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            SharedString::from(format!("hardware-app-uninstall-{index}")),
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hardware.apps.confirm = Some(id.clone());
                        this.hardware.apps.launched = None;
                        cx.notify();
                    })),
                );
            }
            rows.push(row.into_any_element());
        }
        panel = panel.child(
            div()
                .id("hardware-apps-list")
                .flex()
                .flex_col()
                .gap(px(1.))
                .max_h(px(220.))
                .overflow_y_scroll()
                .children(rows),
        );

        let confirm_app = self.hardware.apps.confirm.as_deref().and_then(|id| {
            filtered
                .iter()
                .find(|app| app.id == id)
                .map(|app| (*app).clone())
        });
        if let Some(app) = confirm_app {
            let id = app.id.clone();
            let name = app.name.clone();
            let confirm = div()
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
                        .child(tr!("hardware.apps.confirm", name = app.name.clone())),
                )
                .child(
                    div()
                        .text_size(theme::font(10.))
                        .text_color(p.faint)
                        .child(label("hardware.apps.warning")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            self.btn_small(
                                "hardware-app-confirm",
                                label("hardware.apps.uninstall"),
                                Some("CheckIcon"),
                                Tone::Accent,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-app-confirm",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.hardware.apps.confirm = None;
                                    if this.options.fixture.is_some() {
                                        this.hardware.apps.launched = Some(name.clone());
                                    } else {
                                        this.request(
                                            crate::app_command::AppCommand::UninstallApp {
                                                id: id.clone(),
                                            },
                                            None,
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
                                "hardware-app-cancel",
                                label("hardware.apps.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-app-cancel",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hardware.apps.confirm = None;
                                cx.notify();
                            })),
                        ),
                )
                .into_any_element();
            panel = panel.child(confirm);
        }

        if let Some(name) = self.hardware.apps.launched.clone() {
            panel = panel.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.network)
                    .child(tr!("hardware.apps.launched", name = name)),
            );
        }
        panel.into_any_element()
    }
}
