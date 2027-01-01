//! The rules window's list of programs to make a rule for: those running, or
//! one named by typing.
use super::*;
use logic::Program;

const ROW: f32 = 44.;

/// A program as its row draws it.
struct Row {
    program: Program,
    description: String,
    image: Option<Arc<Image>>,
    glyph: Option<&'static str>,
}

impl Desktop {
    fn browse_rule(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        use crate::platform::file_picker::Pick;
        if self.options.fixture.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new();
        let (dialog, pick) = if folder {
            (dialog, Pick::Folder)
        } else {
            (dialog.add_filter("*.exe", &["exe"]), Pick::File)
        };
        let Some(picker) = self.start_picker(window, cx, "rule-path", dialog, pick) else {
            return;
        };
        let power = self.rules.power;
        cx.spawn(async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            drop(picker);
            let Some(path) = path.to_str() else { return };
            let mut rule = new_rule(path);
            rule.schedule.power = power;
            if folder {
                if !rule.name.ends_with('\\') {
                    rule.name.push('\\')
                }
                rule.schedule.recursive = true;
            }
            let _ = this.update(cx, |this, cx| this.add_rule(rule, cx));
        })
        .detach();
    }
    /// Shows the programs to choose from, with the text box ready to type in.
    pub(super) fn add_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_rule_cores(cx);
        self.rules.adding = true;
        self.rules.picked = None;
        if let Some(open) = &self.rules.open {
            let program = open.program.clone();
            program.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus_handle(cx).focus(window, cx);
            });
        }
        self.notify_rules(cx);
    }

    fn offered_programs(&self, cx: &App) -> Vec<Program> {
        let Some(open) = &self.rules.open else {
            return Vec::new();
        };
        let typed = open.program.read(cx).value().to_string();
        let processes = self.snapshot.as_deref().map(|s| s.processes.as_slice());
        logic::programs_for(
            processes.unwrap_or_default(),
            &self.held.settings.rules,
            &typed,
            self.rules.power,
        )
    }

    /// The program among `offered` that Enter takes: the one the arrow keys
    /// went to, or the first once something is typed.
    fn picked_program(&self, offered: &[Program], cx: &App) -> Option<usize> {
        let picked = self.rules.picked.as_ref();
        let picked = picked.and_then(|name| offered.iter().position(|one| one.name == *name));
        let typed = self.rules.open.as_ref()?.program.read(cx).value();
        picked.or_else(|| (!typed.trim().is_empty() && !offered.is_empty()).then_some(0))
    }

    /// Enter in the text box.
    pub(super) fn add_picked_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut offered = self.offered_programs(cx);
        if let Some(index) = self.picked_program(&offered, cx) {
            self.choose_program(offered.swap_remove(index), window, cx);
        }
    }

    /// The arrow keys move through the programs while the text box keeps the
    /// focus.
    fn step_programs(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = match event.keystroke.key.as_str() {
            "up" => -1,
            "down" => 1,
            "pageup" => -8,
            "pagedown" => 8,
            _ => return,
        };
        let offered = self.offered_programs(cx);
        let Some(last) = offered.len().checked_sub(1) else {
            return;
        };
        let to = match self.picked_program(&offered, cx) {
            Some(at) => at.saturating_add_signed(delta).min(last),
            None => 0,
        };
        self.rules.picked = Some(offered[to].name.clone());
        self.rules
            .programs_scroll
            .scroll_to_item(to, ScrollStrategy::Nearest);
        self.notify_rules(cx);
        cx.stop_propagation();
    }

    /// Makes a rule for `program`, or shows the one it has.
    fn choose_program(&mut self, program: Program, window: &mut Window, cx: &mut Context<Self>) {
        // One about to be saved may be removing the rule: what the program has
        // is told as the new one is sent.
        let in_flight = self.awaits(&Answer::Settings);
        let rules = &self.held.settings.rules;
        let ruled =
            settings_edit::rule_shown_now(rules, &program.name, self.rules.power, in_flight);
        let rule = match ruled.map(|rule| rule.id.clone()) {
            Some(id) => {
                self.show_rule(id.clone(), cx);
                id
            }
            None => {
                let mut rule = new_rule(program.name);
                rule.schedule.power = self.rules.power;
                let id = rule.id.clone();
                self.add_rule(rule, cx);
                id
            }
        };
        self.focus_for(&format!("rules-row-{rule}"), cx)
            .focus(window, cx);
    }

    pub(super) fn rule_programs(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let Some(open) = &self.rules.open else {
            return div().into_any_element();
        };
        let offered = self.offered_programs(cx);
        let picked = self.picked_program(&offered, cx);
        let rows: Vec<Row> = offered
            .into_iter()
            .map(|program| {
                let process = program
                    .process
                    .and_then(|index| self.snapshot.as_deref()?.processes.get(index));
                let described = process.and_then(|process| process.description.as_deref());
                let picture = process
                    .map(|p| self.process_picture(p, 20. * window.scale_factor()))
                    .unwrap_or_default();
                Row {
                    description: described.unwrap_or_default().to_owned(),
                    image: picture.id.and_then(|id| self.process_image(id)),
                    glyph: picture.glyph,
                    program,
                }
            })
            .collect();
        let nothing = rows.is_empty().then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .child(label("settings.rules.programs.none"))
        });
        let field = div()
            .relative()
            .child(self.text_field(
                &open.program,
                widgets::input(&open.program),
                label("settings.rules.programs.placeholder").into(),
                true,
                window,
                cx,
            ))
            .children(self.rules_anchor("program"));
        div()
            .capture_key_down(cx.listener(Self::step_programs))
            .size_full()
            .pr(px(24.))
            .pb(px(20.))
            .pl(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .child(
                        div()
                            .text_size(theme::font(20.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .line_height(rems(1.75))
                            .child(label("processes.menu.addRule")),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_color(p.muted)
                            .child(label("settings.rules.programs.hint")),
                    ),
            )
            .child(field)
            .child(
                div().flex().flex_wrap().gap(px(8.)).children(
                    [
                        ("rule-exe", "settings.rules.programs.browse", false),
                        ("rule-folder", "settings.rules.programs.folder", true),
                    ]
                    .map(|(id, key, folder)| {
                        self.btn(id, label(key), None, widgets::Tone::Plain)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browse_rule(folder, window, cx)
                            }))
                    }),
                ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .child(self.program_rows(rows, picked, window, cx))
                    .children(nothing),
            )
            .into_any_element()
    }

    /// The programs, as many rows as show at a time.
    fn program_rows(
        &self,
        rows: Vec<Row>,
        picked: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.nav.palette;
        let owner = cx.entity().downgrade();
        let scroll = self.rules.programs_scroll.clone();
        let base = scroll.0.borrow().base_handle.clone();
        let anchors = self.options.test.then(|| self.nav.anchors.clone());
        let count = rows.len();
        let list = uniform_list(
            "rules-programs",
            count,
            move |visible: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
                visible
                    .filter_map(|index| {
                        let row = rows.get(index)?;
                        let program = row.program.clone();
                        let owner = owner.clone();
                        let anchor = anchors.clone().map(|anchors| {
                            layout::anchor_probe(format!("rules-program-{index}"), anchors)
                        });
                        Some(
                            program_row(row, p)
                                .id(("rules-program", index))
                                .role(Role::ListItem)
                                .aria_label(row.program.name.clone())
                                .aria_selected(picked == Some(index))
                                .when(picked == Some(index), |line| {
                                    line.bg(p.accent.opacity(theme::SELECTED_TINT))
                                        .aria_active_descendant()
                                        .child(widgets::selection_mark(p.accent))
                                })
                                .when(picked != Some(index), |line| {
                                    line.hover(move |s| s.bg(p.hover))
                                })
                                .active(move |s| s.bg(p.press))
                                .children(anchor)
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    let program = program.clone();
                                    let _ = owner.update(cx, |this, cx| {
                                        this.choose_program(program, window, cx)
                                    });
                                }),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .size_full()
        .p(px(4.))
        .pr(px(scrollbar::SIZE))
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .track_scroll(&scroll);
        div().size_full().child(list).child(
            scrollbar::scrollbar("rules-programs-bar", &base, p.dark).view(window.current_view()),
        )
    }
}

/// A program: how many processes it has now, or that it is only a name; and
/// whether it has a rule.
fn program_row(row: &Row, p: Palette) -> Div {
    let Program {
        name,
        running,
        rule,
        ..
    } = &row.program;
    let image = match &row.image {
        Some(image) => img(image.clone())
            .size(px(20.))
            .flex_shrink_0()
            .into_any_element(),
        None => icon(
            row.glyph
                .unwrap_or(if *running == 0 { "PlusIcon" } else { "AppIcon" }),
            p.muted,
        )
        .size(px(20.))
        .flex_shrink_0()
        .into_any_element(),
    };
    let told = if *running == 0 {
        label("processes.featured.notRunning")
    } else {
        tr!("processes.total", count = *running)
    };
    div()
        .relative()
        .w_full()
        .h(px(ROW))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(5.))
        .child(image)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(name.clone()))
                .when(!row.description.is_empty(), |text| {
                    text.child(
                        div()
                            .truncate()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(row.description.clone()),
                    )
                }),
        )
        .when(rule.is_some(), |line| {
            line.child(
                div()
                    .flex_shrink_0()
                    .px(px(6.))
                    .rounded(px(4.))
                    .bg(p.hover_strong)
                    .text_size(theme::font(12.))
                    .child(label("settings.rules.programs.ruled")),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(told),
        )
}
