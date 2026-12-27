//! Virtual global results, with a new identity-checked report on navigation.
use super::*;
use argus_core::inspector::Entry;
use search::Hit;

fn values_for(hit: &Hit) -> [String; 5] {
    let (kind, name, value) = match &hit.entry {
        Entry::Handle {
            value,
            object_type,
            name,
            ..
        } => (
            object_type.clone().unwrap_or_default(),
            name.clone(),
            *value,
        ),
        Entry::Module { base, path, .. } => ("DLL".to_owned(), path.clone(), *base),
        Entry::File { value, path, .. } => ("File".to_owned(), path.clone(), *value),
        Entry::Thread { .. } => unreachable!("threads have no global search scope"),
    };
    [
        hit.process.to_string(),
        hit.request.pid.to_string(),
        kind,
        name.unwrap_or_default(),
        format!("0x{value:X}"),
    ]
}

fn line(
    values: [String; 5],
    highlight: Option<(&argus_view_logic::inspector::search::Filter, Palette)>,
    header: Option<WeakEntity<Desktop>>,
) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .w_full()
        .gap(px(10.))
        .px(px(10.))
        .h(px(32.) + theme::text_growth(13., 1.4));
    for (col, (value, width)) in values
        .into_iter()
        .zip([152., 64., 94., 0., 132.])
        .enumerate()
    {
        let cell = div().min_w_0().truncate().child(
            if let Some((filter, p)) = highlight.filter(|_| col >= 2) {
                marked(value, filter, p)
            } else {
                value.into_any_element()
            },
        );
        let cell = if width == 0. {
            cell.flex_1()
        } else {
            cell.w(px(width))
        };
        if let Some(owner) = header.clone() {
            row = row.child(cell.id(("inspect-sort", col)).cursor_pointer().on_click(
                move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        let s = &mut this.overlay.inspection_search;
                        if s.running.is_some() {
                            return;
                        }
                        let desc = s.sort == Some((col, false));
                        match col {
                            1 => s.hits.sort_by_key(|hit| hit.request.pid),
                            4 => s.hits.sort_by_key(|hit| match hit.entry {
                                Entry::File { value, .. } | Entry::Handle { value, .. } => value,
                                Entry::Module { base, .. } => base,
                                Entry::Thread { .. } => 0,
                            }),
                            _ => s
                                .hits
                                .sort_by_cached_key(|hit| values_for(hit)[col].to_lowercase()),
                        }
                        if desc {
                            s.hits.reverse();
                        }
                        s.sort = Some((col, desc));
                        s.selected = None;
                        s.scroll = UniformListScrollHandle::default();
                        window.refresh();
                        cx.notify();
                    });
                },
            ));
        } else {
            row = row.child(cell);
        }
    }
    row
}

impl Desktop {
    fn choose_hit(
        &mut self,
        index: usize,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = &mut self.overlay.inspection_search;
        let Some(hit) = search.hits.get(index) else {
            return;
        };
        if open {
            let request = hit.request;
            let entry = hit.entry.clone();
            let args = json!({"pid":request.pid,"createTime":request.create_time.0,"name":hit.process.as_ref(),"tab":request.kind});
            let fixture = self
                .options
                .fixture
                .as_ref()
                .and(self.held.inspector.clone());
            self.open_dialog("inspector", args, window, cx);
            if let Some(fixture) = fixture {
                self.held.inspector = Some(fixture);
            }
            self.overlay.inspection_search.locate = Some(entry);
        } else {
            search.selected = Some(index);
        }
        window.refresh();
        cx.notify();
    }

    pub(super) fn object_search_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let input = &self.overlay.forms["objectQuery"];
        let program = &self.overlay.forms["processQuery"];
        let process = label("connections.column.process");
        let search = &self.overlay.inspection_search;
        let running = search.running.is_some();
        let query = self.text_field(
            input,
            widgets::input(input).cleanable(true).readonly(running),
            label("details.inspector.find").into(),
            !running,
            window,
            cx,
        );
        let program = self.text_field(
            program,
            widgets::input(program).cleanable(true).readonly(running),
            format!("{process} / PID").into(),
            !running,
            window,
            cx,
        );
        let scope = self.select(
            "inspect-scope",
            label("details.inspector.type"),
            vec![
                label("connections.filter.all.label"),
                label("details.inspector.handles"),
                label("details.inspector.modules"),
                label("details.inspector.files"),
            ],
            Some(search.scope),
            running,
            |this, index, window, cx| {
                this.overlay.inspection_search.scope = index;
                this.overlay.inspection_search.invalidate();
                window.refresh();
                cx.notify();
            },
            cx,
        );
        let contains = label("details.inspector.contains");
        let exact = label("details.inspector.exact");
        let sensitive = label("details.inspector.sensitive");
        let mode = self.select(
            "inspect-mode",
            label("shell.search.short"),
            vec![
                contains.clone(),
                exact.clone(),
                format!("{contains} · {sensitive}"),
                format!("{exact} · {sensitive}"),
            ],
            Some(search.mode),
            running,
            |this, index, window, cx| {
                this.overlay.inspection_search.mode = index;
                this.overlay.inspection_search.invalidate();
                window.refresh();
                cx.notify();
            },
            cx,
        );
        let action = self
            .btn(
                "inspect-run",
                label(if running {
                    "common.cancel"
                } else {
                    "shell.search.short"
                }),
                if running { None } else { Some("SearchIcon") },
                Tone::Accent,
            )
            .inert_dimmed(!running && input.read(cx).value().trim().is_empty())
            .child(layout::anchor_probe(
                "inspect-run",
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                if running {
                    this.overlay.inspection_search.stop();
                    window.refresh();
                    cx.notify();
                } else {
                    this.start_object_search(window, cx);
                }
            }));
        let mut titles = [
            process,
            "PID".into(),
            label("details.inspector.type"),
            label("details.inspector.name"),
            format!(
                "{} / {}",
                label("details.inspector.value"),
                label("details.inspector.address")
            ),
        ];
        if let Some((column, descending)) = search.sort {
            titles[column].push_str(if descending { " ↓" } else { " ↑" });
        }
        let header = line(
            titles,
            None,
            (!running && !search.hits.is_empty()).then(|| cx.entity().downgrade()),
        )
        .text_color(p.muted)
        .text_size(theme::font(12.))
        .border_b_1()
        .border_color(p.stroke);
        let owner = cx.entity().downgrade();
        let id = modal.id;
        let count = search.hits.len();
        let scroll = search.scroll.clone();
        let base = scroll.0.borrow().base_handle.clone();
        let list = uniform_list(
            "inspect-results",
            count,
            move |range: std::ops::Range<usize>, _: &mut Window, cx: &mut App| {
                let Some(entity) = owner.upgrade() else {
                    return Vec::new();
                };
                let this = entity.read(cx);
                let search = &this.overlay.inspection_search;
                range
                    .filter_map(|i| {
                        let hit = search.hits.get(i)?;
                        let cells = values_for(hit);
                        let close =
                            argus_core::handle_close::Request::from_entry(hit.request, &hit.entry);
                        let menu_owner = owner.clone();
                        let hint = cells.join("   ");
                        let owner = owner.clone();
                        Some(
                            line(cells, Some((&search.applied, p)), None)
                                .id(("inspect-hit", i))
                                .relative()
                                .when_some(close, |row, request| {
                                    row.on_mouse_down(
                                        MouseButton::Right,
                                        move |event, window, cx| {
                                            cx.stop_propagation();
                                            let _ = menu_owner.update(cx, |this, cx| {
                                                if this
                                                    .overlay
                                                    .modal
                                                    .as_ref()
                                                    .is_some_and(|m| m.id == id)
                                                {
                                                    this.overlay.inspection_search.selected =
                                                        Some(i);
                                                    this.handle_menu(
                                                        request.clone(),
                                                        event.position,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            });
                                        },
                                    )
                                })
                                .text_size(theme::font(13.))
                                .when(search.selected == Some(i), |d| {
                                    d.bg(p.accent.opacity(theme::SELECTED_TINT))
                                        .child(widgets::selection_mark(p.accent))
                                })
                                .when(search.selected != Some(i), |d| {
                                    d.hover(move |s| s.bg(p.hover))
                                })
                                .tooltip(move |window, cx| {
                                    widgets::wrapping_tooltip(
                                        hint.clone().into(),
                                        px(600.),
                                        window,
                                        cx,
                                    )
                                })
                                .when(this.options.test, |row| {
                                    row.child(layout::anchor_probe(
                                        format!("inspect-hit-{i}"),
                                        this.nav.anchors.clone(),
                                    ))
                                })
                                .on_click(move |event: &ClickEvent, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if this.overlay.modal.as_ref().is_some_and(|m| m.id == id) {
                                            this.choose_hit(
                                                i,
                                                event.click_count() >= 2,
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .size_full()
        .pr(px(scrollbar::SIZE))
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .track_scroll(&scroll);
        let empty = if running {
            "details.inspector.loading"
        } else if search.stopped {
            "services.state.stopped"
        } else if search.ran {
            "details.inspector.noMatch"
        } else {
            "details.inspector.find"
        };
        let rows = div()
            .relative()
            .h(px(294.))
            .w_full()
            .overflow_hidden()
            .when(count > 0, |d| {
                d.child(list).child(
                    scrollbar::scrollbar("inspect-hits-scroll", &base, p.dark)
                        .view(window.current_view()),
                )
            })
            .when(count == 0, |d| {
                d.flex()
                    .justify_center()
                    .items_center()
                    .text_color(p.muted)
                    .child(label(empty))
            });
        let status = if search.ran {
            format!(
                "{}: {}  ·  {} / {}{}{}{}",
                label("details.inspector.entries"),
                theme::count(count as f64),
                search.done,
                search.total,
                if search.partial > 0 {
                    format!(
                        "  ·  {}: {}",
                        label("details.inspector.partial"),
                        search.partial
                    )
                } else {
                    String::new()
                },
                if search.denied > 0 {
                    format!(
                        "  ·  {}: {}",
                        label("details.inspector.denied"),
                        search.denied
                    )
                } else {
                    String::new()
                },
                if search.stopped {
                    format!("  ·  {}", label("services.state.stopped"))
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.dialog_title(label("details.inspector.find")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().min_w_0().child(query))
                    .child(action),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().min_w_0().child(program))
                    .child(div().w(px(160.)).child(scope))
                    .child(div().w(px(230.)).child(mode)),
            )
            .child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.stroke)
                    .child(header)
                    .child(rows),
            )
            .when(search.truncated, |d| {
                d.child(
                    div()
                        .text_color(p.muted)
                        .child(label("details.inspector.limit")),
                )
            })
            .child(
                div()
                    .text_color(p.muted)
                    .text_size(theme::font(12.))
                    .child(status),
            );
        dialog.child(self.dialog_body(id).child(content)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            "inspect-result-copy",
                            label("common.edit.copy"),
                            Some("CopyIcon"),
                            Tone::Plain,
                        )
                        .inert_dimmed(search.selected.is_none())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let s = &this.overlay.inspection_search;
                            if let Some(hit) = s.selected.and_then(|i| s.hits.get(i)) {
                                let text = values_for(hit)
                                    .map(|s| s.replace(['\n', '\r', '\t'], " "))
                                    .join("\t");
                                this.copy_text(text, label("details.inspector.find"), cx);
                            }
                        })),
                    )
                    .child(
                        self.btn(
                            "inspect-result-open",
                            label("details.inspector.title"),
                            None,
                            Tone::Plain,
                        )
                        .inert_dimmed(search.selected.is_none())
                        .child(layout::anchor_probe(
                            "inspect-result-open",
                            self.nav.anchors.clone(),
                        ))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(i) = this.overlay.inspection_search.selected {
                                this.choose_hit(i, true, window, cx);
                            }
                        })),
                    )
                    .child(
                        self.btn(
                            "inspect-search-close",
                            label("common.close"),
                            None,
                            Tone::Plain,
                        )
                        .track_focus(&self.primary_focus(id, cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    ),
            ),
        )
    }
}
