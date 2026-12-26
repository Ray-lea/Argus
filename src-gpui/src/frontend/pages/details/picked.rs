//! The details pane while process rows are picked together (`picks`): how
//! many there are, each of them, and what they use together.
use super::*;

/// The size of a picked row's icon in the pane's list.
const ROW_ICON: f32 = 16.;

impl Desktop {
    /// The pane's content for the rows picked together, and its action bar.
    pub(super) fn details_picks(
        &self,
        rows: &[&Row],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let p = self.nav.palette;
        // Borrowed: the pane draws again with every sample. What acts on the
        // rows or copies them takes them when it is chosen.
        let members = picks::picked_members(rows);
        let picked = Picked {
            process: members.first().copied(),
            members: members.clone(),
            group: true,
        };
        let tile = div()
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(p.accent.opacity(0.12))
            .child(icon("LayersIcon", p.accent).size(px(18.)));
        let controls = div()
            .flex()
            .gap(px(2.))
            .child(self.details_icon_button(
                "copy-picked-details",
                "CopyIcon",
                label("details.copy.action"),
                FrontendAction::CopyPicked(true),
                px(14.),
                cx,
            ))
            .child(self.details_icon_button(
                "deselect-picked",
                "DismissIcon",
                label("details.deselect"),
                FrontendAction::Select(String::new()),
                px(14.),
                cx,
            ));
        let head = self.details_head(
            tile.into_any_element(),
            tr!("processes.selection.count", count = rows.len()),
            Some(
                div()
                    .mt(px(2.))
                    .text_color(p.muted)
                    .child(tr!("details.group.count", count = members.len())),
            ),
            controls.into_any_element(),
        );
        // What they use together, as an app group's pane leads with; there
        // is no history of the selection to draw under the figures.
        let sum = |col: columns::ProcessColumn| {
            members
                .iter()
                .filter_map(|member| col.process_metric(member))
                .reduce(|a, b| a + b)
        };
        let stat = |title: String, value: String| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(8.))
                .border_1()
                .border_color(p.stroke)
                .rounded(px(6.))
                .bg(p.chart_surface)
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(title),
                )
                .child(
                    div()
                        .font_family(theme::display_font())
                        .text_size(theme::font(18.))
                        .font_features(tabular())
                        .child(value),
                )
        };
        let figures = div()
            .mt(px(16.))
            .flex()
            .gap(px(8.))
            .child(stat(
                label("common.resource.cpu"),
                sum(columns::ProcessColumn::Cpu)
                    .map(|v| format!("{}%", theme::cpu(v)))
                    .unwrap_or_else(|| label("format.missing")),
            ))
            .child(stat(
                label("common.resource.memory"),
                sum(columns::ProcessColumn::Mem)
                    .map(theme::memory)
                    .unwrap_or_else(|| label("format.missing")),
            ));
        // Only what the rows add up to is shown, nothing asked for a row's key.
        let sheet = self.details_sheet("", &picked, None);
        let names = self.fact_name_width(
            sheet
                .resources
                .iter()
                .chain(&sheet.totals)
                .map(|fact| fact.label.as_str()),
            window,
            cx,
        );
        let body = div()
            .flex()
            .flex_col()
            .child(head)
            .child(figures)
            .child(self.details_section_title(tr!("processes.selection.items", count = rows.len())))
            .child(self.details_picked_rows(rows, window.scale_factor(), cx))
            .child(self.details_section_title(label("details.section.resources")))
            .child(self.details_fact_rows(sheet.resources, names, cx))
            .child(self.details_section_title(label("details.section.totals")))
            .child(self.details_fact_rows(sheet.totals, names, cx))
            .into_any_element();
        let actions =
            self.details_actions(&picked, FrontendAction::SelectedDialog("end"), None, cx);
        (body, actions)
    }

    /// The picked rows, busiest first: each one's icon, name and what it
    /// uses; a click selects that row alone.
    fn details_picked_rows(&self, rows: &[&Row], scale: f32, cx: &Context<Self>) -> AnyElement {
        const MAX_SHOWN: usize = 50;
        let p = self.nav.palette;
        let sum = |row: &Row, col: columns::ProcessColumn| row.metric(col);
        let cmp = |a: &&Row, b: &&Row| {
            let cpu = |row: &Row| sum(row, columns::ProcessColumn::Cpu).unwrap_or(0.);
            let memory = |row: &Row| sum(row, columns::ProcessColumn::Mem).unwrap_or(0.);
            cpu(b)
                .total_cmp(&cpu(a))
                .then_with(|| memory(b).total_cmp(&memory(a)))
                .then_with(|| a.key.cmp(&b.key))
        };
        let total = rows.len();
        let mut sorted = rows.to_vec();
        if sorted.len() > MAX_SHOWN {
            sorted.select_nth_unstable_by(MAX_SHOWN, cmp);
            sorted.truncate(MAX_SHOWN);
        }
        sorted.sort_by(cmp);
        let tip = label("processes.selection.only");
        let mut list = div().flex().flex_col().gap(px(2.)).font_features(tabular());
        for row in sorted {
            let key = row.key.clone();
            let tip = tip.clone();
            let primary = row.primary_process();
            let picture = self.row_picture(row, ROW_ICON * scale);
            let glyph = picture
                .id
                .and_then(|id| self.process_image(id))
                .map(|image| img(image).size(px(ROW_ICON)).into_any_element())
                .unwrap_or_else(|| {
                    icon(
                        picture.glyph.unwrap_or(
                            if primary.is_none_or(|proc| proc.path.is_none()) {
                                "KernelIcon"
                            } else {
                                "AppIcon"
                            },
                        ),
                        p.muted,
                    )
                    .size(px(ROW_ICON))
                    .into_any_element()
                });
            list = list.child(
                Button::new(SharedString::from(format!("picked-row-{}", row.key)))
                    .w_full()
                    .justify_start()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .line_height(relative(1.4))
                    .hover(move |style| style.bg(p.hover))
                    .accessibility_label(format!("{} · {tip}", row.title))
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(div().size(px(ROW_ICON)).flex_shrink_0().child(glyph))
                    .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                    .child(
                        div()
                            .w(px(56.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_color(p.muted)
                            .child(
                                sum(row, columns::ProcessColumn::Cpu)
                                    .map(|v| format!("{}%", theme::cpu(v)))
                                    .unwrap_or_else(|| label("format.missing")),
                            ),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_color(p.muted)
                            .child(
                                sum(row, columns::ProcessColumn::Mem)
                                    .map(theme::memory)
                                    .unwrap_or_else(|| label("format.missing")),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::Select(key.clone()), window, cx)
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            );
        }
        if total > MAX_SHOWN {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(theme::counted(
                        "history.table.rest",
                        (total - MAX_SHOWN) as u64,
                        &[],
                    )),
            );
        }
        list.into_any_element()
    }
}
