//! The component table's delegate (`NativeTable`): the state behind a table,
//! its header and its cells as the component lays them out.
use super::*;

pub(in crate::frontend) struct NativeTable {
    pub(super) owner: WeakEntity<Desktop>,
    pub(super) page: Page,
    pub(super) rows: Arc<Vec<Row>>,
    pub(super) fields: Vec<Field>,
    pub(super) columns: Vec<Column>,
    pub(super) available: Pixels,
    pub(super) auto_pane: Pixels,
    pub(super) process_columns: columns::Preferences,
    pub(super) font_size: Pixels,
    /// The families in use when the widths were measured (`theme::font_epoch`).
    pub(super) font_epoch: u32,
    pub(super) language: argus_core::i18n::Revision,
    pub(super) byte_unit: ByteUnit,
    pub(super) bits: bool,
    pub(super) scope: (String, String),
    pub(super) totals: HashMap<String, totals::Total>,
    pub(super) auto_widths: widths::AutoWidths,
    /// The process list the automatic widths measure (`WidthRows`); the
    /// rows shown stand in until there is one.
    pub(super) measured: Arc<Vec<WidthRow>>,
    /// Fixed column widths of the other tables for the current language and
    /// text size, by page and column (`fit_fixed`).
    pub(super) fitted: HashMap<(Page, &'static str), f32>,
    /// How a service or startup list's columns share the room before any
    /// is dragged to a width (`widths::fill`), and the widths they were
    /// dragged to (`fills`).
    pub(super) list_shares: Vec<widths::Share>,
    pub(super) list_widths: BTreeMap<String, f32>,
    /// The list column whose edge is being dragged; its width is kept once
    /// it is let go.
    pub(super) list_dragged: Option<&'static str>,
    pub(super) cell_values: widths::CellValues,
    pub(super) horizontal: Option<ScrollHandle>,
    /// Rows the desktop selected itself, in order; the table's select event
    /// for each is ignored. Several can wait: rows picked with the keyboard
    /// are shown at once, each before the table reports the one before.
    pub(super) echo: std::collections::VecDeque<usize>,
    /// The table emits SelectRow without the click count. Keep the click
    /// on the selected row until that event, for both row renderers.
    pub(super) row_click: Option<(usize, ClickEvent, Option<Instant>)>,
    pressed_at: Option<Instant>,
    /// Cell hints (`tips`): the row under the pointer reports its hinted
    /// parts, read from the list's scroll handle once this render lays out rows.
    pub(super) tips: tips::Tips,
    pub(super) list: Option<ScrollHandle>,
    /// The list's handle as the rows are scrolled to with (`body`).
    pub(super) vertical: Option<UniformListScrollHandle>,
    /// How far the rows are stretched past an end (`ScrollBounce`), which
    /// moves the list's bounds; the bar and the group rail leave it out.
    pub(super) stretch: Rc<Cell<Pixels>>,
    /// How many rows the list was last laid out with: a page key glides by
    /// that layout's rows (`paging`).
    pub(super) laid_rows: usize,
    /// The view that draws the rows Argus draws (`body::TableBody`).
    pub(super) body: Option<Entity<body::TableBody>>,
    /// Whether Argus draws this frame's rows (`body`), settled by the frame
    /// before the table renders; the component's table then has none.
    pub(super) own_rows: bool,
    /// The rows picked together with the selected one (`picks`), drawn
    /// selected as it is; the desktop keeps them in step with its picks.
    pub(super) picked: Rc<HashSet<usize>>,
    pub(super) near: Option<usize>,
    pub(super) near_due: bool,
    /// Why disk readings are missing, as of a sample: bytes, then requests.
    pub(super) disk_hint: RefCell<[Option<(u64, String)>; 2]>,
    /// A process header being dragged: its column follows the pointer while
    /// the others make room, gliding to their new places (`flip`).
    pub(super) header_drag: Option<HeaderDrag>,
    /// Columns gliding to new places after the dragged one passed them.
    pub(super) flips: flip::Flips,
    /// The header band, which clips gliding header cells.
    pub(super) header_band: Rc<Cell<Bounds<Pixels>>>,
    /// The column raised under the pointer, until it has glided into place.
    pub(super) lifted: Option<&'static str>,
    /// Process columns on their way to a new width (`TableFrame` steps them).
    pub(super) width_glides: HashMap<&'static str, WidthGlide>,
    /// The process column whose right edge is under the pointer, and since
    /// when (`header::track_edge`).
    pub(super) edge_hover: Option<usize>,
    pub(super) edge_since: Option<Instant>,
    /// A column just set back to its automatic width, and when (`header::restore_wash`).
    pub(super) restored: Option<(&'static str, Instant)>,
    /// The column whose edge is being dragged to another width.
    pub(super) resizing: Option<usize>,
    /// A process column a double-click on its edge just fitted, until the
    /// next single press (`fit_column`). The table drags no edge meanwhile,
    /// so the widths it reports then are its rounding of the fit, not a
    /// width to keep.
    pub(super) edge_fitted: Option<&'static str>,
    /// The process list's user and category groups (`groups`).
    pub(super) group_view: groups::GroupView,
    /// The column under the pointer when a row was last right-pressed,
    /// for the menu it opens (`Desktop::open_row_menu` takes it).
    pub(in crate::frontend) context_column: Option<&'static str>,
}
impl NativeTable {
    pub(super) fn selection_entering(&self, cx: &App) -> bool {
        self.page == Page::Processes
            && self.owner.upgrade().is_some_and(|owner| {
                let charts = &owner.read(cx).charts;
                charts.pane_fade.entering(&charts.live_motions)
            })
    }

    pub(super) fn new(owner: WeakEntity<Desktop>, tips: tips::Tips) -> Self {
        Self {
            owner,
            tips,
            row_click: None,
            pressed_at: None,
            list: None,
            vertical: None,
            stretch: Rc::default(),
            laid_rows: 0,
            body: None,
            own_rows: false,
            picked: Rc::default(),
            near: None,
            near_due: false,
            disk_hint: RefCell::default(),
            header_drag: None,
            flips: Default::default(),
            header_band: Rc::new(Cell::new(Bounds::default())),
            lifted: None,
            width_glides: HashMap::new(),
            edge_hover: None,
            edge_since: None,
            restored: None,
            resizing: None,
            edge_fitted: None,
            group_view: Default::default(),
            context_column: None,
            page: Page::default(),
            rows: Arc::new(vec![]),
            fields: vec![],
            columns: vec![],
            available: px(0.),
            auto_pane: px(0.),
            process_columns: columns::Preferences::default(),
            font_size: px(0.),
            font_epoch: 0,
            language: argus_core::i18n::revision(),
            byte_unit: ByteUnit::current(),
            bits: false,
            scope: (String::new(), String::new()),
            totals: HashMap::new(),
            auto_widths: Default::default(),
            measured: Arc::new(vec![]),
            fitted: HashMap::new(),
            list_shares: Vec::new(),
            list_widths: BTreeMap::new(),
            list_dragged: None,
            cell_values: Default::default(),
            horizontal: None,
            echo: Default::default(),
        }
    }
}
impl TableDelegate for NativeTable {
    /// A double-click on a process column's edge: with automatic widths on,
    /// a column dragged to a width follows its contents again; with them
    /// off, the column fits its contents. Either glides there (`configure`)
    /// rather than jumping, so the table is answered with the width the
    /// column has now. Answering at all makes the table ignore drags on that
    /// edge until the next single press: the double-click's second press
    /// starts one, and a slight move would set a dragged width again.
    fn fit_column(
        &mut self,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        // A list column dragged to a width follows its contents again.
        if fills(self.page) {
            let key = self.fields.get(col_ix)?.key;
            if self.list_widths.contains_key(key) {
                self.mark_restored(key);
                cx.notify();
            }
            self.edge_fitted = Some(key);
            let (owner, page) = (self.owner.clone(), self.page);
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |this, cx| this.restore_list_column(page, key, cx));
            });
            return self.columns.get(col_ix).map(|column| column.width);
        }
        if self.page != Page::Processes {
            return None;
        }
        let key = self.fields.get(col_ix)?.key;
        let width = if self.process_columns.auto_width {
            None
        } else {
            self.fit_width(key, cx)
        };
        if !self.process_columns.auto_width || self.process_columns.overrides.contains_key(key) {
            self.mark_restored(key);
            cx.notify();
        }
        // The table rounds the answer up to whole device pixels and reports
        // the widths when that changes the column: not a width to keep.
        self.edge_fitted = Some(key);
        let owner = self.owner.clone();
        window.defer(cx, move |_, cx| {
            let _ = owner.update(cx, |this, cx| this.fit_process_column(key, width, cx));
        });
        self.columns.get(col_ix).map(|column| column.width)
    }
    fn move_column(
        &mut self,
        from: usize,
        to: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        if self.page != Page::Processes
            || from == 0
            || to == 0
            || from >= self.fields.len()
            || to >= self.fields.len()
        {
            return;
        }
        let field = self.fields.remove(from);
        self.fields.insert(to, field);
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
    }
    fn columns_count(&self, _cx: &App) -> usize {
        self.columns.len()
    }
    /// None while Argus draws the rows: the component then shows the body
    /// in their place (`render_empty`).
    fn rows_count(&self, _cx: &App) -> usize {
        if self.own_rows { 0 } else { self.rows.len() }
    }
    /// Both renderers use the displayed text as the accessible cell name.
    fn cell_label(&self, row_ix: usize, col_ix: usize, _cx: &App) -> Option<SharedString> {
        let text = display_cell(self.rows.get(row_ix)?, self.fields.get(col_ix)?, self.bits);
        (!text.is_empty()).then(|| text.into())
    }
    /// The row as a screen reader reads it once selected (GitHub issue 713):
    /// its first cell, the name, then each other cell after its column's
    /// name, so that a figure is not read without what it measures. Cells
    /// with no reading are left out; read one by one, they say so.
    fn row_label(&self, row_ix: usize, _cx: &App) -> Option<SharedString> {
        let row = self.rows.get(row_ix)?;
        let missing = label("format.missing");
        let parts: Vec<String> = self
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                let text = display_cell(row, field, self.bits);
                (!text.is_empty() && text != missing).then(|| {
                    if index == 0 || field.label.is_empty() {
                        text
                    } else {
                        format!("{} {text}", field.label)
                    }
                })
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join(", ").into())
    }
    fn column(&self, index: usize, _cx: &App) -> Column {
        self.columns[index].clone()
    }
    fn perform_sort(
        &mut self,
        index: usize,
        sort: ColumnSort,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(key) = SortColumn::of(self.page, self.fields[index].key) else {
            return;
        };
        let owner = self.owner.clone();
        window.defer(cx, move |_, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.set_sort(Sort {
                    key,
                    descending: sort == ColumnSort::Descending,
                });
                this.rebuild_rows(false, cx);
                cx.notify();
            });
        });
    }
    fn render_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        // The rows render after the header, laid out where the list scrolled
        // to this frame: the first one settles which reports its hints. The
        // rows Argus draws do this themselves, in frames of their own too
        // (`body`).
        let own_body = self.own_rows && !self.rows.is_empty();
        if !own_body {
            self.near_due = self.tips.begin(window);
            self.near = None;
        }
        // The header cells drawn this frame note where they are as they lay
        // out (`render_th`). A column hidden since, scrolled out of view (the
        // table draws only the headers in view) or of another page leaves
        // no place behind, where a right press would find it instead of the
        // column shown there now.
        if let Some(owner) = self.owner.upgrade() {
            owner
                .read(cx)
                .table_chrome
                .header_bounds
                .borrow_mut()
                .clear();
        }
        // When a search filters the process list, tint the header with the
        // card's accent ring, rounded into the card's top corners (including
        // the right corner unless the list ends at the details pane).
        let filtered = (self.page == Page::Processes)
            .then(|| self.owner.upgrade())
            .flatten()
            .map(|owner| {
                let app = owner.read(cx);
                let charts = &app.charts;
                (
                    app.process.searching(),
                    charts.pane_fade.beside(&charts.live_motions),
                )
            });
        let p = Palette::current(cx);
        let now = Instant::now();
        // A drag released away from the header (no drop here) settles too.
        if self.header_drag.is_some() && !cx.has_active_drag() {
            self.settle_header_drag(!cx.reduce_motion(), now);
        }
        // Columns that have just come to rest: the frame settles again who
        // draws the rows, which it did a moment before (`body`).
        let settled = !self.own_rows && self.draws_rows(now, window);
        if self.header_drag.is_some()
            || self.flips.active(now)
            || self.restored.is_some()
            || settled
        {
            window.request_animation_frame();
        }
        let band = self.header_band.clone();
        let strip = self.lifted_strip(now, cx);
        // Column edges show where they can be dragged (`header::edge_probe`).
        let processes = self.page == Page::Processes;
        let edges = processes || fills(self.page);
        let guide = edges.then(|| self.restore_wash(now, cx)).flatten();
        let probe = edges.then(|| self.edge_probe(cx));
        // The process header band ends in its own separator row, so the 4 px
        // below the labels are inside it (see `render_th`): no bottom padding.
        // While filtering, the workspace draws the accent separator over that
        // row (`process_header_height`).
        div()
            .id("native-table-header")
            .relative()
            .on_prepaint(move |bounds, _, _| band.set(bounds))
            .children(strip)
            .children(guide)
            .children(probe)
            .on_drag_move(
                cx.listener(|state, event: &DragMoveEvent<HeaderPayload>, window, cx| {
                    Self::follow_header(state, event, window, cx)
                }),
            )
            .on_drop(cx.listener(|state, _: &HeaderPayload, _, cx| {
                let animate = !cx.reduce_motion();
                state
                    .delegate_mut()
                    .settle_header_drag(animate, Instant::now());
                cx.notify();
            }))
            .when(self.page == Page::Processes, |d| {
                let owner = self.owner.clone();
                d.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    cx.stop_propagation();
                    let owner = owner.clone();
                    let at = event.position;
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            // The column under the pointer, for its own items.
                            let column = this.header_column_at(at);
                            this.process_header_menu(column, None, window, cx)
                        });
                    });
                })
            })
            // The process columns' edges in the header are the rows' own:
            // the rows have no inset, so neither does the header (the line
            // on an edge and a dragged column's strip are drawn by them).
            .when(!processes, |d| d.px(px(ROW_INSET)))
            .pt(px(4.))
            .when(filtered.is_none(), |d| d.pb(px(4.)))
            .when_some(filtered.filter(|(on, _)| *on), |d, (_, details)| {
                d.bg(p.accent.opacity(0.08))
                    .rounded_tl(px(7.))
                    .when(!details, |d| d.rounded_tr(px(7.)))
            })
    }
    /// The space after the last column: the columns leave room for the
    /// header's insets and the scrollbar gutter (see `configure`), and with the
    /// library's 12 px default here the header would scroll sideways by 4 px
    /// even when the columns fit, showing a horizontal thumb.
    fn render_last_empty_col(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w(px(ROW_INSET * 2.))
            .h_full()
            .flex_shrink_0()
            // The row's mirrored cells end here (`render_tr`).
            .child(
                canvas(|_, window, _| window.mirror_roots_in(None), |_, _, _, _| {})
                    .absolute()
                    .size_0(),
            )
    }
    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        // The rows Argus draws, where the component has none of its own.
        if self.own_rows
            && !self.rows.is_empty()
            && let Some(body) = &self.body
        {
            return body::TableBody::element(body);
        }
        let p = Palette::current(cx);
        let owner = self.owner.clone();
        let (message, clear, anchors) = self
            .owner
            .upgrade()
            .map(|owner| {
                let app = owner.read(cx);
                let (message, clear) = app.empty_message();
                (message, clear, Some(app.nav.anchors.clone()))
            })
            .unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .text_color(p.muted)
            .child(message)
            .when_some(clear, |d, text| {
                d.child(
                    div()
                        .relative()
                        .child(
                            Button::new("table-clear-filter")
                                .px_3()
                                .h(px(32.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(p.stroke)
                                .bg(p.control)
                                .text_color(p.ink)
                                .hover(move |s| s.bg(p.hover))
                                .child(text)
                                .on_click(move |_, window, cx| {
                                    let owner = owner.clone();
                                    window.defer(cx, move |window, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            // The button does what its label says
                                            // (`empty_message`): "Show all processes"
                                            // leaves only the featured filter, and
                                            // "Clear search" keeps it.
                                            if this.featured_none_running() {
                                                this.set_featured_only(false, window, cx);
                                                return;
                                            }
                                            if matches!(
                                                this.nav.page,
                                                Page::Processes | Page::Network
                                            ) && this
                                                .prefs
                                                .get(visibility::preference(this.nav.page), false)
                                            {
                                                this.prefs.set(
                                                    visibility::preference(this.nav.page),
                                                    false,
                                                );
                                                // "Show all and clear filters".
                                                if this.nav.page == Page::Processes {
                                                    this.prefs.set(
                                                        argus_view_logic::featured::ONLY,
                                                        false,
                                                    );
                                                }
                                            }
                                            this.clear_search(window, cx);
                                            let page = this.nav.page;
                                            this.clear_filters(page, cx);
                                        });
                                    });
                                }),
                        )
                        // Tests press it there (`clickAnchor`).
                        .children(
                            anchors
                                .map(|anchors| layout::anchor_probe("table-clear-filter", anchors)),
                        ),
                )
            })
            .into_any_element()
    }
    fn render_th(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let field = &self.fields[index];
        let p = Palette::current(cx);
        let end = field.end;
        // Process headers: the interface's 4 px cell padding inside its 4 px
        // header padding below the label, which the header band leaves out.
        let processes = self.page == Page::Processes;
        let filter = self.header_filter(index, cx);
        // The table keeps its own inset at the right of a header's content
        // (`widths::HEADER_INSET`): a process header leaves out as much of its
        // padding, so its figures end where the cells' do. A filter button
        // takes the end of its header.
        let mut cell = div()
            .size_full()
            .pl(px(CELL_PADDING))
            .pr(px(if processes {
                CELL_PADDING - widths::HEADER_INSET
            } else if filter.is_some() {
                FILTER_BUTTON + 4.
            } else {
                CELL_PADDING
            }))
            .pt(px(4.))
            .pb(px(if processes { 8. } else { 4. }))
            .flex()
            .flex_col()
            .justify_end()
            .when(end, |d| d.items_end())
            .when(!end, |d| d.items_start());
        if self.page != Page::Processes {
            cell = cell.justify_center();
        }
        if self.page == Page::Processes
            && let Some(owner) = self.owner.upgrade()
        {
            let app = owner.read(cx);
            let total = self.totals.get(field.key).cloned().unwrap_or_default();
            // Leak alerts: a mark after the count, which lists them.
            let alerts = if field.key == "name" {
                app.leak_alerts().len()
            } else {
                0
            };
            let leak_mark = (alerts > 0).then(|| {
                let tip = theme::counted("processes.leak.mark", alerts as u64, &[]);
                let owner = self.owner.clone();
                let tint = p.io;
                div()
                    .id(leaks::MARK)
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(3.))
                    .h(px(18.))
                    .px(px(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(tint.opacity(0.45))
                    .bg(tint.opacity(0.1))
                    .text_color(tint)
                    .text_size(theme::font(11.))
                    .line_height(px(16.))
                    .font_family(cx.theme().font_family.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(move |s| s.bg(tint.opacity(0.18)))
                    .child(icon("WarningIcon", tint).size(px(11.)))
                    .child(theme::count(alerts as f64))
                    .child(layout::anchor_probe(leaks::MARK, app.nav.anchors.clone()))
                    // Its press never reaches the header, which would sort.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let owner = owner.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |this, cx| this.open_leak_menu(window, cx));
                        });
                    })
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            });
            let room = theme::font(15.) * FIGURES_ROOM;
            let entries = total.entries.as_ref().and_then(|entries| {
                let width = self.columns.get(index)?.width;
                let reserved = CELL_PADDING * 2.
                    + if app.process.searching() { 17. } else { 0. }
                    + if alerts > 0 { 56. } else { 0. };
                let needed = self
                    .auto_widths
                    .app_header_width(&total, window.text_system(), cx);
                (f32::from(width) >= needed + reserved).then(|| {
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(format!("· {entries}"))
                })
            });
            cell = cell.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(theme::font(15.))
                    .line_height(relative(1.25))
                    .font_family(theme::display_font())
                    .text_color(if total.missing { p.faint } else { p.ink })
                    .whitespace_nowrap()
                    .max_w_full()
                    .overflow_hidden()
                    .py(room)
                    .my(-room)
                    .when(field.key == "name" && app.process.searching(), |d| {
                        let tip = label("processes.filtered");
                        d.child(
                            div()
                                .id("filter-mark")
                                .flex()
                                .flex_shrink_0()
                                .child(icon("FilterIcon", p.accent).size(px(13.)))
                                .tooltip(move |window, cx| {
                                    widgets::tooltip(tip.clone(), window, cx)
                                }),
                        )
                    })
                    .child(raised_brackets(total.text, theme::font(15.)))
                    .children(entries)
                    .children(leak_mark),
            );
        }
        let owner = self.owner.clone();
        let key = field.key.to_owned();
        // The column a click orders the list by; none for a column the table
        // does not sort by.
        let sort_key = SortColumn::of(self.page, field.key);
        let page = self.page;
        let sort = owner
            .upgrade()
            .map(|owner| {
                let app = owner.read(cx);
                let order = app.sort_of(page);
                (
                    order.is_some_and(|order| Some(order.key) == sort_key),
                    order.is_some_and(|order| order.descending),
                    app.table_chrome.held_order,
                )
            })
            .unwrap_or_default();
        let label = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .min_w_0()
            .max_w_full()
            .text_size(theme::font(12.))
            .line_height(relative(1.4))
            .when(processes, |d| d.mt(px(1.)))
            .whitespace_nowrap()
            .text_color(if sort.0 { p.ink } else { p.muted })
            .when(sort.0, |d| d.font_weight(theme::LABEL_WEIGHT))
            .child(div().min_w_0().truncate().child(field.label.clone()))
            .when(sort.0 && !sort.2, |d| {
                d.child(
                    icon(if sort.1 { "ChevronDown" } else { "ChevronUp" }, p.ink)
                        .size(px(12.))
                        .flex_shrink_0(),
                )
            })
            .when(sort.0 && sort.2, |d| d.child(order_held_mark(p.accent)));
        let hover = p.hover;
        let press = p.press;
        let header_bounds = owner
            .upgrade()
            .map(|owner| owner.read(cx).table_chrome.header_bounds.clone());
        let measured_key = key.clone();
        // Unsortable columns keep a quiet header: no hover or press fill, and
        // clicking does nothing.
        let sortable = sort_key.is_some();
        // While a column edge is dragged, the headers it passes over stay
        // quiet: no hover fill and no description.
        let resizing = self.resizing.is_some();
        let button = Button::new(("column-sort", index))
            .size_full()
            .min_w_0()
            .rounded(px(4.))
            .bg(gpui_kit::gpui::transparent_black())
            .on_prepaint(move |bounds, _, _| {
                if let Some(headers) = &header_bounds {
                    headers.borrow_mut().insert(measured_key.clone(), bounds);
                }
            })
            .when(sortable && !resizing, |button| {
                button
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(press))
            })
            .disabled(!sortable)
            .accessibility_label(field.label.clone())
            .when(self.page == Page::Processes && !resizing, |button| {
                // The memory header's figure is whole-system usage, its rows
                // private working sets: the hint names both.
                let title = theme::label(&if field.scale.is_some()
                    && let Some(col) = columns::ProcessColumn::from_key(field.key)
                {
                    format!("processes.column.{}.alternateTitle", col.resource().key())
                } else if key == "mem" {
                    "processes.memoryScope.header".to_owned()
                } else {
                    format!("processes.column.{key}.title")
                });
                let app_total = self
                    .totals
                    .get(field.key)
                    .filter(|t| t.entries.is_some())
                    .map(|t| (self.owner.clone(), t.full_text()));
                // Wrapped like the cells' tips: some descriptions run to a few sentences.
                button.tooltip(move |window, cx| {
                    let text = match &app_total {
                        Some((owner, total)) => {
                            let counts = owner.upgrade().map_or_else(
                                || total.clone(),
                                |app| app.read(cx).with_hidden_processes(total.clone()),
                            );
                            format!("{counts}\n{title}")
                        }
                        None => title.clone(),
                    };
                    widgets::wrapping_tooltip(text.into(), px(420.), window, cx)
                })
            })
            .child(cell.child(label))
            .on_click(move |_, window, cx| {
                let Some(key) = sort_key else {
                    return;
                };
                let owner = owner.clone();
                window.defer(cx, move |window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.act(FrontendAction::Sort(key), window, cx)
                    });
                });
            });
        let header = self.header_cell(index, button, window, cx);
        match filter {
            Some(filter) => div()
                .relative()
                .size_full()
                .child(header)
                .child(filter)
                .into_any_element(),
            None => header,
        }
    }
    fn render_td(
        &mut self,
        row_index: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let content = self.td_content(row_index, column, window, cx);
        let key = self.fields.get(column).map(|field| field.key);
        // The row menu offers to copy the cell under the pointer. Rows Argus
        // draws note it themselves (`body`); here the cell does, before the
        // row's own right press opens the menu.
        div()
            .size_full()
            .min_w_0()
            .flex()
            .items_center()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |state, _: &MouseDownEvent, _, _| {
                    state.delegate_mut().context_column = key;
                }),
            )
            .child(self.gliding_cell(column, false, content))
    }
    fn render_tr(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        if std::mem::take(&mut self.near_due) {
            self.near = self.list.as_ref().and_then(|list| {
                self.tips
                    .row_under(list, ROW_HEIGHT, self.rows.len(), window)
                    // Under a held heading, the row is out of sight.
                    .filter(|_| !self.group_view.covers(list, self.stretch.get(), window))
            });
        }
        let p = Palette::current(cx);
        let tint = self
            .group_view
            .tone(index)
            .map(|tone| tone.color(&p).opacity(groups::HEADING_TINT));
        let row = &self.rows[index];
        let (selected, fresh, searching) = self
            .owner
            .upgrade()
            .map(|owner| {
                let app = owner.read(cx);
                (
                    app.process
                        .selected
                        .get(&self.page)
                        .is_some_and(|key| *key == row.key),
                    self.page == Page::Processes && app.is_fresh(row),
                    app.process.searching(),
                )
            })
            .unwrap_or_default();
        // Rows picked together show selected as the selected one does. Rows
        // Argus draws take the fill with the selection (`body::row`); the
        // component's own rows only fill the row it has selected.
        let picked = self.picked.contains(&index);
        let selected = selected || picked;
        let picked_fill = (picked && !self.own_rows).then(|| {
            let theme = cx.theme();
            if theme.list.active_highlight {
                theme.tokens.table_active
            } else {
                theme.tokens.accent
            }
        });
        // A heading cannot fold while a search shows every match; its row says so.
        let locked = (row.section.is_some() && searching && self.is_near(index))
            .then(|| label("processes.sectionSearching"));
        // Pinned rows lead the list; a line under the last one ends them.
        let last_pinned = row.pinned && self.rows.get(index + 1).is_some_and(|next| !next.pinned);
        // A double-click folds a group (the table reports the first, click
        // count 2). Another double-click right after it arrives as clicks 3 and
        // 4 within the system's double-click time and would be lost until that
        // time passed: every completed pair folds again. A category heading
        // folds on every press instead (its select event), as the interface's
        // `onClick`: no pair folds it again.
        let folds = matches!(self.page, Page::Processes | Page::Network);
        let refold = (folds && row.expandable && row.section.is_none()).then(|| {
            let owner = self.owner.clone();
            let key = row.key.clone();
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                let count = event.click_count();
                if count >= 4 && count.is_multiple_of(2) {
                    let owner = owner.clone();
                    let key = key.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.act(FrontendAction::Fold(key), window, cx)
                        });
                    });
                }
            }
        });
        // The component places this row's scrolled cells from the left of
        // their lane, which layout does not mirror: from here to the empty
        // column after them (`render_last_empty_col`), GPUI mirrors them.
        // The cells' lane is the scrolled columns' less the empty column
        // after them, which a mirrored row puts on the left.
        let mirror_lane = (!self.own_rows)
            .then(|| self.horizontal.as_ref().map(|handle| handle.bounds()))
            .flatten()
            .map(|lane| {
                let inset = px(ROW_INSET * 2.);
                Bounds::new(
                    lane.origin + point(inset, px(0.)),
                    size(lane.size.width - inset, lane.size.height),
                )
            });
        // A switch's keyed state also lives under the row's element namespace.
        let row_id = if self.page == Page::Startup {
            (ElementId::from("startup-row"), row.key.clone()).into()
        } else {
            ElementId::from(("native-row", index))
        };
        let tr = div()
            .id(row_id)
            .relative()
            .border_b_0()
            .rounded(px(4.))
            .when_some(mirror_lane, |d, lane| {
                d.child(
                    canvas(
                        move |_, window, _| window.mirror_roots_in(Some(lane)),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_0(),
                )
            });
        let tr = match locked {
            Some(hint) => self
                .tips
                .target(tr, tips::id((&self.page, &row.key, "row")), hint),
            None => tr,
        };
        let tr = if self.page == Page::Startup
            && let Some(owner) = self.owner.upgrade()
        {
            owner
                .read(cx)
                .table_chrome
                .startup_order
                .draw(tr, index, window, cx)
        } else {
            tr
        };
        tr.when_some(refold, |d, refold| d.on_click(refold))
            .when(self.page == Page::Processes && selected && !picked, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|state, _, _, _| {
                        state.delegate_mut().pressed_at = Some(Instant::now());
                    }),
                )
            })
            .when(selected && !picked, |d| {
                d.on_click(cx.listener(move |state, event: &ClickEvent, _, _| {
                    let delegate = state.delegate_mut();
                    delegate.row_click = Some((index, event.clone(), delegate.pressed_at.take()));
                }))
            })
            // A group's heading in its colour (`groups`).
            .when_some(tint, |d, tint| d.bg(tint))
            .when(fresh, |d| d.bg(p.network.opacity(0.15)))
            .when_some(picked_fill, |d, fill| d.bg(fill))
            .when(selected && self.selection_entering(cx), |d| {
                let Some(owner) = self.owner.upgrade() else {
                    return d;
                };
                let app = owner.read(cx);
                let fade = &app.charts.pane_fade;
                let pane = px(app.details_display_width(window));
                let previous = div().absolute().inset_0().rounded(px(4.));
                if self.own_rows {
                    // Keep the actual Mica and hover colour underneath. An
                    // opaque approximation darkens a hovered row on press.
                    let hover = cx.theme().tokens.table_hover;
                    let tint = div()
                        .absolute()
                        .inset_0()
                        .right(pane)
                        .rounded(px(4.))
                        .bg(cx.theme().tokens.table_active);
                    return d
                        .child(fade.draw_under(previous.hover(move |s| s.bg(hover))))
                        .child(fade.draw_pane(tint, &app.charts.live_motions));
                }
                // The component unconditionally paints the selected fill.
                // Cover that fill while it enters, including under the pane.
                let card = p.chart_surface;
                let hover = card.blend(*cx.theme().tokens.table_hover);
                let previous = previous.bg(card).hover(move |s| s.bg(hover));
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(pane)
                        .rounded_r(px(4.))
                        .bg(card),
                )
                .child(fade.draw_under(previous))
            })
            .when(selected, |d| d.child(widgets::selection_mark(p.accent)))
            .when(last_pinned, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .bottom(px(-1.))
                        .h(px(1.))
                        .bg(p.stroke_strong),
                )
            })
    }
    // Row menus open from the desktop (see `RightClickedRow`), where submenus can nest.
    fn context_menu(
        &mut self,
        _index: usize,
        menu: PopupMenu,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        menu
    }
}
/// The mark of rows held out of the order they sort by
/// (`Desktop::holds_order`): beside the heading of the sorted column, in the
/// accent and in the arrow's place, until they re-sort. Here and in the
/// history page's table.
pub(in crate::frontend) fn order_held_mark(accent: Hsla) -> impl IntoElement {
    let tip = theme::label("processes.orderHeld");
    div()
        .id("order-held-mark")
        .flex()
        .flex_shrink_0()
        .child(icon("PauseIcon", accent).size(px(12.)))
        .tooltip(move |window, cx| {
            widgets::wrapping_tooltip(tip.clone().into(), px(320.), window, cx)
        })
}
/// How far the brackets in a process header's figures are raised, in em.
/// The display font has no case-sensitive forms: its brackets reach below
/// the baseline as they do around lowercase text, and hang under the
/// figures and the Chinese text between them. Raised, they centre on both.
const BRACKET_RAISE: f32 = 0.08;
/// Room above and below a process header's figures, in em, inside the box
/// that cuts a long count short at its end: raised, the brackets' line
/// reaches above the 1.25 em line box (by two pixels at 100% scale), which
/// would cut them off too. Padding inside equal negative margins: nothing
/// moves.
const FIGURES_ROOM: f32 = 0.2;
/// `text` set in `size` with its brackets raised (`BRACKET_RAISE`).
fn raised_brackets(text: String, size: Pixels) -> AnyElement {
    if !text.contains(['(', ')']) {
        return text.into_any_element();
    }
    let mut row = div().flex();
    let mut start = 0;
    for (at, bracket) in text.match_indices(['(', ')']) {
        if start < at {
            row = row.child(text[start..at].to_owned());
        }
        row = row.child(
            div()
                .relative()
                .top(-size * BRACKET_RAISE)
                .child(bracket.to_owned()),
        );
        start = at + bracket.len();
    }
    if start < text.len() {
        row = row.child(text[start..].to_owned());
    }
    row.into_any_element()
}
