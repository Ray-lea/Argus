//! Only inspection data adapts here. The same DataTable as the main lists owns
//! virtual rows, headers, column resizing, keyboard selection and accessibility.
use super::*;
use argus_core::inspector::{Entry, Report};
use argus_view_logic::inspector::{HandleFilter, cells};
use gpui_kit::component::{
    Sizable,
    table::{Column, DataTable, TableDelegate, TableState},
};
mod filters;

pub(in crate::frontend) struct InspectionTable {
    kind: Kind,
    report: Option<Arc<Report>>,
    filter: HandleFilter,
    types: Vec<String>,
    visible: Option<Vec<usize>>,
    columns: Vec<Column>,
    width: f32,
    font: Pixels,
    language: argus_core::i18n::Revision,
    horizontal: Option<ScrollHandle>,
}

impl InspectionTable {
    fn filter_rows(&mut self) {
        let entries = self.report.as_ref().map_or(&[][..], |r| &r.entries[..]);
        if self.kind == Kind::Handles {
            self.types = self.filter.types(entries);
            self.visible = self.filter.indices(entries);
        } else {
            self.types.clear();
            self.visible = None;
        }
    }

    fn entry(&self, row: usize) -> Option<&Entry> {
        let row = match &self.visible {
            Some(indices) => *indices.get(row)?,
            None => row,
        };
        self.report.as_ref()?.entries.get(row)
    }

    fn value(&self, row: usize, col: usize) -> String {
        let Some(entry) = self.entry(row) else {
            return String::new();
        };
        let raw = cells(entry).get(col).cloned().unwrap_or_default();
        // Format counts regionally; preserve hexadecimal addresses and NT codes.
        if matches!(
            (entry, col),
            (Entry::Module { .. }, 1) | (Entry::Thread { .. }, 5 | 6)
        ) {
            raw.parse::<f64>().map(theme::count).unwrap_or(raw)
        } else {
            raw
        }
    }
    fn numeric(&self, col: usize) -> bool {
        match self.kind {
            Kind::Handles => matches!(col, 0 | 3),
            Kind::Files => col > 0,
            Kind::Modules => col < 2,
            Kind::Threads => true,
        }
    }
}

impl TableDelegate for InspectionTable {
    // DataTable places virtual cell roots in physical coordinates. Match the
    // main list's mirror lane so RTL headers and cells stay in the same columns.
    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let lane = self.horizontal.as_ref().map(|handle| {
            let bounds = handle.bounds();
            Bounds::new(
                bounds.origin + point(px(12.), px(0.)),
                size(bounds.size.width - px(12.), bounds.size.height),
            )
        });
        div()
            .id(("inspection-row", row))
            .relative()
            .when_some(lane, |row, lane| {
                row.child(
                    canvas(
                        move |_, window, _| window.mirror_roots_in(Some(lane)),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_0(),
                )
            })
    }
    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().w(px(12.)).h_full().flex_shrink_0().child(
            canvas(|_, window, _| window.mirror_roots_in(None), |_, _, _, _| {})
                .absolute()
                .size_0(),
        )
    }
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.visible.as_ref().map_or_else(
            || self.report.as_ref().map_or(0, |r| r.entries.len()),
            Vec::len,
        )
    }
    fn column(&self, col: usize, _: &App) -> Column {
        self.columns[col].clone()
    }
    fn render_th(
        &mut self,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .px(px(10.))
            .flex()
            .items_center()
            .text_size(theme::font(12.))
            .text_color(Palette::current(cx).muted)
            .when(self.numeric(col), |d| d.justify_end())
            .child(div().truncate().child(self.columns[col].name.clone()))
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let text = self.value(row, col);
        let hint = text.clone();
        div()
            .id(("inspection-cell", row * self.columns.len() + col))
            .size_full()
            .px(px(10.))
            .flex()
            .items_center()
            .text_size(theme::font(13.))
            .text_color(Palette::current(cx).ink)
            .font_features(theme::tabular())
            .when(self.numeric(col), |d| d.justify_end())
            .child(div().min_w_0().truncate().child(text))
            .tooltip(move |window, cx| {
                widgets::wrapping_tooltip(hint.clone().into(), px(600.), window, cx)
            })
    }
    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        Some(self.value(row, col).into())
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(Palette::current(cx).muted)
            .child(label(if self.report.is_none() {
                "details.inspector.loading"
            } else if self.visible.is_some()
                && self.report.as_ref().is_some_and(|r| !r.entries.is_empty())
            {
                "details.inspector.noMatches"
            } else {
                "common.none"
            }))
    }
}

impl Desktop {
    pub(super) fn copy_inspection(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(report) = self.held.inspector.as_ref() else {
            return;
        };
        let Some(table) = self.overlay.inspector_table.as_ref() else {
            return;
        };
        let data = table.read(cx).delegate();
        if !data
            .report
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, report))
        {
            return;
        }
        let headers = headings(report.request.kind)
            .iter()
            .map(|key| label(key))
            .collect::<Vec<_>>();
        let text = if all {
            export_text(report, &headers)
        } else {
            argus_view_logic::inspector::export_rows(report, &headers, data.visible.as_deref())
        };
        self.copy_text(text, label("details.inspector.title"), cx);
    }

    /// Fixture diagnostics for asynchronous ownership and row-selection tests.
    pub(in crate::frontend) fn inspector_test_state(&self, cx: &App) -> Value {
        if self.options.fixture.is_none() {
            return Value::Null;
        }
        let Some(modal) = self
            .overlay
            .modal
            .iter()
            .chain(&self.overlay.below)
            .find(|modal| modal.kind == ModalKind::Inspector)
        else {
            return Value::Null;
        };
        let kind: Kind = serde_json::from_value(modal.args["tab"].clone()).unwrap_or_default();
        let table = self
            .overlay
            .inspector_table
            .as_ref()
            .map(|table| table.read(cx));
        json!({
            "opening": modal.id,
            "rows": self.held.inspector.as_ref().filter(|report| report.request.kind == kind).map(|report| {
                // A covered dialog may not have rendered the new report yet.
                table.as_ref().map(|t| t.delegate())
                    .filter(|d| d.report.as_ref().is_some_and(|r| Arc::ptr_eq(r, report)))
                    .map_or(report.entries.len(), |d| d.rows_count(cx))
            }),
            "selectedRow": table.as_ref().and_then(|table| table.selected_row()),
            "columnWidths": table.as_ref().map(|table| (0..headings(kind).len()).filter_map(|col| table.col_width(col).map(f32::from)).collect::<Vec<_>>()),
        })
    }

    pub(super) fn inspection_table(
        &mut self,
        kind: Kind,
        report: Option<Arc<Report>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, usize) {
        let p = self.nav.palette;
        // Match the modal's width and account for body padding and table rails.
        let width = (f32::from(window.bounds().size.width) - 80.).clamp(240., 916.);
        let font = theme::font(13.);
        let language = argus_core::i18n::revision();
        let table = self
            .overlay
            .inspector_table
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut state = TableState::new(
                        InspectionTable {
                            kind,
                            report: None,
                            filter: HandleFilter::default(),
                            types: Vec::new(),
                            visible: None,
                            columns: Vec::new(),
                            width: 0.,
                            font: px(0.),
                            language,
                            horizontal: None,
                        },
                        window,
                        cx,
                    )
                    .col_selectable(false)
                    .sortable(false)
                    .col_movable(false);
                    state.delegate_mut().horizontal =
                        Some(state.horizontal_scroll_handle.as_ref().clone());
                    state
                })
            })
            .clone();
        table.update(cx, |state, cx| {
            let data = state.delegate_mut();
            let same_report = match (&data.report, &report) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            let reset_selection = data.kind != kind || !same_report;
            let rebuild_columns = data.kind != kind
                || data.width != width
                || data.font != font
                || data.language != language
                || data.columns.is_empty();
            if reset_selection {
                data.kind = kind;
                data.report = report;
                data.filter_rows();
            }
            if rebuild_columns {
                let scale = f32::from(font) / 13.;
                let widths: &[f32] = match kind {
                    Kind::Handles => &[84., 150., 0., 112.],
                    Kind::Files => &[0., 90., 112.],
                    Kind::Modules => &[160., 112., 0.],
                    Kind::Threads => &[80., 160., 80., 85., 120., 145., 130.],
                };
                let fixed: f32 = widths.iter().sum::<f32>() * scale;
                data.columns = headings(kind)
                    .iter()
                    .zip(widths)
                    .map(|(key, size)| {
                        let header =
                            f32::from(theme::text_width(&label(key), theme::font(12.), window, cx))
                                + 32.;
                        let sized = if *size == 0. {
                            (width - fixed - 12.).max(220. * scale)
                        } else {
                            size * scale
                        };
                        Column::new(*key, label(key))
                            .width(px(sized.max(header)))
                            .resizable(true)
                    })
                    .collect();
                data.width = width;
                data.font = font;
                data.language = language;
                state.refresh(cx);
            } else if !same_report {
                // DataTable keeps dragged widths in its column groups. A row
                // refresh only changes data; refreshing columns resets them.
                cx.notify();
            }
            if reset_selection {
                state.clear_selection(cx);
            }
        });
        let state = table.read(cx);
        let vertical = state.vertical_scroll_handle.0.borrow().base_handle.clone();
        let horizontal = state.horizontal_scroll_handle.as_ref().clone();
        let id = table.entity_id();
        let count = state.delegate().rows_count(cx);
        let controls = (kind == Kind::Handles).then(|| {
            (
                state.delegate().filter.clone(),
                state.delegate().types.clone(),
            )
        });
        let grid = div()
            .relative()
            .w_full()
            .h(px(330.) + theme::text_growth(13., 1.4) * 10.)
            .pb(px(scrollbar::SIZE))
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .child(scrollbar::wheel_glide(&vertical, &horizontal, id))
            .child(
                DataTable::new(&table)
                    .small()
                    .header_row_height(px(34.) + theme::text_growth(12., 1.4))
                    .bordered(false)
                    .fixed_cols_border(false)
                    .stripe(false)
                    .scrollbar_visible(false, false),
            )
            .child(scrollbar::scrollbar("inspection-vertical", &vertical, p.dark).view(id))
            .child(
                scrollbar::scrollbar("inspection-horizontal", &horizontal, p.dark)
                    .horizontal()
                    .view(id),
            )
            .into_any_element();
        let element = if let Some((filter, types)) = controls {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(self.inspector_filters(filter, types, cx))
                .child(grid)
                .into_any_element()
        } else {
            grid
        };
        (element, count)
    }
}
