//! The table's view: the frame around the component's table, the region the
//! desktop draws it in, and the selection the table mirrors.
use super::*;
use gpui_kit::gpui::{KeyBinding, NoAction};

/// The key context of the desktop's lists, around the component's table.
const LIST_CONTEXT: &str = "DesktopList";

/// Leaves the keys that move through a list to `Desktop::key_down`. A click
/// gives the component's table the keyboard, and its own bindings would then
/// take these keys first. They know no category headings, and the row they
/// select reaches the desktop as a click, which folds a heading, after the
/// desktop has put its own selection back, which undoes the move. The
/// component's other tables keep them. Bound after the component's own, which
/// they outrank.
pub(in crate::frontend) fn bind_keys(cx: &mut App) {
    let context = format!("{LIST_CONTEXT} > DataTable");
    cx.bind_keys(
        [
            "up", "down", "left", "right", "home", "end", "pageup", "pagedown",
        ]
        .map(|key| KeyBinding::new(key, NoAction, Some(&context))),
    );
}

pub(in crate::frontend) struct TableFrame {
    state: Entity<TableState<NativeTable>>,
}
impl Render for TableFrame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Columns on their way to a new width take a step each frame. Not
        // while a header is dragged: the table's widths are the drag's then,
        // and nothing steps, so no frames are asked for. The drag draws the
        // window again as the pointer moves and once more when it ends, which
        // takes the glides up again.
        let now = Instant::now();
        // Who draws this frame's rows (`body`), settled before the table
        // counts them. A new theme draws the table without configuring its
        // columns: the cells' styles follow it here, before anything of this
        // frame shows a cell (the held headings below among them).
        let own_rows = self.state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.cell_values.prepare(cx);
            delegate.own_rows = delegate.draws_rows(now, window);
            // The count the list lays its rows out for this frame (`paging`).
            delegate.laid_rows = delegate.rows.len();
            if !delegate.own_rows {
                // The component's rows do not stretch (`body`).
                delegate.stretch.set(px(0.));
            }
            delegate.own_rows && !delegate.rows.is_empty()
        });
        let gliding = self.state.update(cx, |state, cx| {
            if cx.has_active_drag() {
                // A list's last column follows a dragged edge as it moves.
                if NativeTable::follow_list_drag(state, window.scale_factor()) {
                    state.refresh(cx);
                }
                return false;
            }
            let (changed, gliding) = state.delegate_mut().glide_widths(now);
            if changed {
                state.refresh(cx);
                cx.notify();
            }
            gliding
        });
        if gliding {
            window.request_animation_frame();
        }
        // The process list's held headings (`groups`): planned before the
        // table renders, from where it is scrolled, over the list below the
        // header. The rows Argus draws come with their own (`body`).
        let groups = self.state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            if own_rows || delegate.page != Page::Processes {
                return None;
            }
            delegate.plan_groups(window, cx);
            delegate.group_overlay(process_list_top(window), window, cx)
        });
        // Process headers carry a total above the label; the other tables use the
        // 34 px header cell. Both sit in a 4 px padded header row.
        let state = self.state.read(cx);
        let rows = state.vertical_scroll_handle.0.borrow().base_handle.clone();
        let table = self.state.entity_id();
        let dark = cx.theme().mode == ThemeMode::Dark;
        let processes = state.delegate().page == Page::Processes;
        let has_rows = !state.delegate().rows.is_empty();
        let columns = state.horizontal_scroll_handle.as_ref().clone();
        let crossing = processes
            && state.delegate().owner.upgrade().is_some_and(|owner| {
                let charts = &owner.read(cx).charts;
                charts.pane_fade.crossing(&charts.live_motions)
            });
        div()
            .key_context(LIST_CONTEXT)
            .relative()
            .size_full()
            // Keep the bottom rail clear of both row renderers, the group
            // marks and the vertical scrollbar as columns change width.
            .pb(px(scrollbar::SIZE))
            .child(scrollbar::wheel_glide(
                has_rows.then_some(&rows),
                &columns,
                table,
            ))
            .child(
                DataTable::new(&self.state)
                    .small()
                    .header_row_height(if processes {
                        process_header_band()
                    } else {
                        px(34.) + theme::text_growth(12., 1.4)
                    })
                    .bordered(false)
                    .fixed_cols_border(false)
                    .stripe(false)
                    // The interface's scrollbars are drawn below.
                    .scrollbar_visible(false, false),
            )
            // The component's table takes the wheel all over itself for its
            // rows, which keeps it from an ancestor's scrolling; with the
            // rows Argus draws it has none to do that for.
            .when(own_rows, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(px(scrollbar::SIZE))
                        .child(gpui_kit::base::ScrollableMask::new(Axis::Vertical, &rows)),
                )
            })
            .children(groups)
            // The process page draws the list's bar itself (`Desktop::table_scrollbar`).
            .when(has_rows && !processes && !own_rows, |d| {
                d.child(scrollbar::scrollbar("table-scrollbar", &rows, dark).view(table))
            })
            // While the details pane fades, the process page draws this bar as
            // well (`Desktop::table_columns_scrollbars`).
            .when(!crossing, |d| {
                d.child(scrollbar::table_columns(&columns, dark, table))
            })
    }
}
/// Shows the desktop's selection in the table without the side effects of a
/// click: no select event back to the desktop (which would toggle it off) and no
/// scroll to the row, which would pull the list back whenever rows reorder.
fn mirror_selection(
    state: &mut TableState<NativeTable>,
    index: usize,
    cx: &mut Context<TableState<NativeTable>>,
) {
    state.delegate_mut().echo.push_back(index);
    state.set_selected_row(index, cx);
}
/// The pointer is off the list (`Desktop::leave_watch`): if the desktop still
/// counts it there, it no longer does.
fn pointer_gone(owner: &WeakEntity<Desktop>, window: &mut Window, cx: &mut App) {
    let Some(desktop) = owner.upgrade() else {
        return;
    };
    if !desktop.read(cx).table_chrome.pointer_in_table {
        return;
    }
    desktop.update(cx, |this, cx| this.pointer_left_table(window, cx));
    window.request_view_redraw(desktop.entity_id());
}
impl Desktop {
    /// Lays the current page's table out for its rows and the column widths.
    pub(super) fn configure_table(&mut self, cx: &mut Context<Self>) {
        // Apply data before rendering. Updating TableState from table_view
        // invalidates its parent during paint and rebuilds Desktop twice per sample.
        if let Some(table) = &self.table_chrome.table {
            let rows = self.process.rows.clone();
            let page = self.nav.page;
            let sources = self
                .snapshot
                .as_deref()
                .map(columns::Sources::of)
                .unwrap_or_default();
            // The header of the column the list is ordered by shows the direction.
            let (sorted_by, descending) = self.sort_report();
            let sort = (sorted_by.unwrap_or_default(), descending);
            let column_preferences = columns::Preferences::load(&self.prefs);
            let totals = self.process_column_totals(&column_preferences);
            let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
            let scope = (self.process.view.as_str(), self.process.query.as_str());
            let measured = self
                .process
                .width_rows
                .as_ref()
                .map(|built| built.rows.clone());
            let leaks = self.process.leaks.clone();
            let marks = name_marks::Shown::load(&self.prefs);
            let entries = self.list_entries(page);
            let list_widths = self.list_widths(page);
            let selected = self
                .process
                .selected
                .get(&page)
                .and_then(|key| rows.iter().position(|row| &row.key == key));
            let picked = self.picked_indices();
            table.update(cx, |state, cx| {
                let available = state.delegate().available;
                let auto_pane = state.delegate().auto_pane;
                if available <= px(0.) {
                    return;
                }
                if *state.delegate().picked != picked {
                    state.delegate_mut().picked = Rc::new(picked);
                }
                if state.delegate_mut().configure(
                    page,
                    rows,
                    sources,
                    TableLayout {
                        available,
                        auto_pane,
                        columns: &column_preferences,
                        totals,
                        bits,
                        scope,
                        measured,
                        leaks: &leaks,
                        marks,
                        entries,
                        list_widths,
                        eased: false,
                    },
                    sort,
                    cx,
                ) {
                    state.refresh(cx);
                }
                if selected != state.selected_row() {
                    if let Some(index) = selected {
                        mirror_selection(state, index, cx);
                    } else {
                        state.clear_selection(cx);
                    }
                }
                cx.notify();
            });
        }
        if let Some(frame) = &self.table_chrome.table_frame {
            frame.update(cx, |_, cx| cx.notify());
        }
    }
    /// The list's vertical scrollbar for a page that draws it beside the table:
    /// the process page, which draws it at both edges the list has while its
    /// details pane fades.
    pub(in crate::frontend) fn table_scrollbar(&self, cx: &App) -> Option<scrollbar::Scrollbar> {
        // The distribution view draws no rows, so it has nothing to scroll.
        if self.process.rows.is_empty() || self.shows_treemap() {
            return None;
        }
        let table = self.table_chrome.table.as_ref()?;
        let state = table.read(cx);
        let rows = state.vertical_scroll_handle.0.borrow().base_handle.clone();
        Some(
            scrollbar::scrollbar("table-scrollbar", &rows, self.nav.palette.dark)
                .stretch(bounce::Stretch::By(state.delegate().stretch.clone()))
                .view(table.entity_id()),
        )
    }
    /// The bars that scroll the process list's columns while its details pane,
    /// `pane` wide, fades over it: the list's own, and the one it has beside
    /// the pane. Each fades with the edge it belongs to.
    pub(in crate::frontend) fn table_columns_scrollbars(
        &self,
        pane: Pixels,
        cx: &App,
    ) -> Option<[scrollbar::Scrollbar; 2]> {
        let table = self.table_chrome.table.as_ref()?;
        let state = table.read(cx);
        let handle = state.horizontal_scroll_handle.as_ref();
        // The first column does not scroll.
        let content = (1..state.delegate().columns.len())
            .filter_map(|column| state.col_width(column))
            .fold(px(0.), |sum, width| sum + width);
        let bar = || scrollbar::table_columns(handle, self.nav.palette.dark, table.entity_id());
        Some([
            bar(),
            bar()
                .named("table-columns-scrollbar-beside")
                .shorter(pane, content),
        ])
    }
    /// The process list's groups beside its scrollbar (`groups::Rail`), for
    /// the page to draw under the bar, where it draws the bar.
    pub(in crate::frontend) fn table_group_rail(&self) -> Option<AnyElement> {
        if self.process.rows.is_empty() || self.shows_treemap() {
            return None;
        }
        let table = self.table_chrome.table.as_ref()?;
        Some(groups::Rail::new(table).into_any_element())
    }
    /// Scrolls the list to the row `key` as `strategy` says, once the table
    /// shows the selection. Resolve the key after any pending row reorder.
    pub(in crate::frontend) fn bring_into_view(
        &mut self,
        key: String,
        strategy: ScrollStrategy,
        glide: bool,
        cx: &mut Context<Self>,
    ) {
        self.table_chrome.reveal = Some((key, strategy, glide));
        cx.notify();
    }
    /// Whether the selected row shows whole in the list, scrolled as it is
    /// (`inspectLayout`). Measured as the list measures it when asked to
    /// scroll to a row: its rows are laid out to the device pixel, so at a
    /// fractional scale they are not `ROW_HEIGHT` apart exactly.
    pub(in crate::frontend) fn selected_row_in_view(&self, cx: &App) -> Option<bool> {
        let index = self
            .process
            .selected
            .get(&self.nav.page)
            .and_then(|key| self.process.rows.iter().position(|row| &row.key == key))?;
        let table = self.table_chrome.table.as_ref()?.read(cx);
        let scroll = table.vertical_scroll_handle.0.borrow();
        let size = scroll.last_item_size?;
        let rows = table.delegate().laid_rows;
        if rows == 0 {
            return None;
        }
        let height = size.contents.height / rows as f32;
        let top = height * index as f32;
        let scrolled = -scroll.base_handle.offset().y;
        // Half a pixel either way for the sums' rounding.
        let slack = px(0.5);
        Some(top + slack >= scrolled && top + height <= scrolled + size.item.height + slack)
    }
    /// Where the list draws the row at `index`, scrolled as it is: where a
    /// test presses on it, and a key opens its menu. Rows are laid out to the
    /// device pixel, as `selected_row_in_view` measures them too.
    pub(in crate::frontend) fn row_bounds(&self, index: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let table = self.table_chrome.table.as_ref()?.read(cx);
        let list = table.delegate().list.clone()?;
        let viewport = list.bounds();
        let laid_out = table.vertical_scroll_handle.0.borrow().last_item_size;
        // A sample can change the row count between layout and a click.
        let laid_rows = table.delegate().laid_rows;
        (index < self.process.rows.len()).then(|| {
            let height = laid_out
                .filter(|_| laid_rows != 0)
                .map_or(px(ROW_HEIGHT), |size| {
                    size.contents.height / laid_rows as f32
                });
            let top = viewport.top() + list.offset().y + height * index as f32;
            Bounds::new(
                point(viewport.left(), top),
                size(viewport.size.width, height),
            )
        })
    }
    /// `row_bounds` once the list has scrolled just enough to show the row
    /// whole (`bring_into_view` with `ScrollStrategy::Nearest`).
    pub(in crate::frontend) fn revealed_row_bounds(
        &self,
        index: usize,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        let mut row = self.row_bounds(index, cx)?;
        let table = self.table_chrome.table.as_ref()?.read(cx);
        let list = table.delegate().list.as_ref()?.bounds();
        row.origin.y = row
            .top()
            .min(list.bottom() - row.size.height)
            .max(list.top());
        Some(row)
    }
    pub(in crate::frontend) fn table_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.shows_treemap() {
            return self.treemap_view(window, cx);
        }
        if self.table_chrome.table.is_none() {
            let owner = cx.entity().downgrade();
            let tips = self.table_chrome.tips.clone();
            let table = cx.new(|cx| {
                let mut state = TableState::new(NativeTable::new(owner, tips), window, cx)
                    .col_selectable(false)
                    .sortable(false)
                    // Process headers are dragged by the table itself (`HeaderDrag`).
                    .col_movable(false);
                let list = state.vertical_scroll_handle.0.borrow().base_handle.clone();
                let horizontal = state.horizontal_scroll_handle.as_ref().clone();
                // A wheel glide draws only the table frame (the nearest cached
                // view around the rows) in each frame; the regions and the
                // desktop around it replay. What reads the offsets outside
                // the frame asks for its own frames (`scrollbar::Scrollbar`).
                list.isolate_glides();
                horizontal.isolate_glides();
                state.delegate_mut().vertical = Some(state.vertical_scroll_handle.clone());
                state.delegate_mut().list = Some(list);
                state.delegate_mut().horizontal = Some(horizontal);
                state
            });
            if self.nav.page == Page::Startup {
                self.subscriptions.push(cx.on_focus_out(
                    &table.read(cx).focus_handle(cx),
                    window,
                    |this, _, _, cx| {
                        this.leave_startup_keyboard(cx);
                    },
                ));
            }
            self.subscriptions.push(cx.subscribe_in(
                &table,
                window,
                |this, source, event, window, cx| match event {
                    TableEvent::MoveColumn(_, to) => {
                        let state = source.read(cx);
                        if state.delegate().page != Page::Processes {
                            return;
                        }
                        let fields = &state.delegate().fields;
                        let Some(moved) = fields.get(*to) else {
                            return;
                        };
                        let mut preferences = columns::Preferences::load(&this.prefs);
                        if preferences
                            .move_before(moved.key, fields.get(to + 1).map(|field| field.key))
                        {
                            this.set_process_columns(preferences, cx);
                        }
                    }
                    TableEvent::ColumnWidthsChanged(widths) => {
                        // A list column let go after a drag keeps its width.
                        let dragged = source.update(cx, |state, _| {
                            let delegate = state.delegate_mut();
                            let key = delegate.list_dragged.take()?;
                            let index = delegate.fields.iter().position(|f| f.key == key)?;
                            Some((delegate.page, key, f32::from(*widths.get(index)?)))
                        });
                        if let Some((page, key, width)) = dragged {
                            let mut saved = this.list_widths(page);
                            saved.insert(
                                key.into(),
                                width.round().clamp(MIN_COLUMN_WIDTH, MAX_LIST_WIDTH),
                            );
                            this.prefs.set(&list_widths_preference(page), saved);
                            cx.notify();
                            return;
                        }
                        let source = source.read(cx);
                        let delegate = source.delegate();
                        // Not a drag: a double-click just fitted a column.
                        if delegate.page != Page::Processes || delegate.edge_fitted.is_some() {
                            return;
                        }
                        let mut preferences = columns::Preferences::load(&this.prefs);
                        for ((field, column), width) in
                            delegate.fields.iter().zip(&delegate.columns).zip(widths)
                        {
                            let width = f32::from(*width).clamp(48., 1200.);
                            if !preferences.auto_width {
                                preferences.widths.insert(field.key.into(), width);
                            } else if crate::frontend::state::measurement_changed(
                                column.width,
                                px(width),
                                window.scale_factor(),
                            ) {
                                // Only the column dragged: the others keep
                                // following their contents.
                                preferences.overrides.insert(field.key.into(), width);
                            }
                        }
                        this.prefs.set(columns::PREFERENCE, preferences);
                        cx.notify();
                    }
                    TableEvent::SelectRow(index) => {
                        // The events come in the order the desktop showed the
                        // rows; one that is not the next shown ends the wait.
                        let echo = this.table_chrome.table.as_ref().is_some_and(|table| {
                            table.update(cx, |state, _| {
                                let echo = &mut state.delegate_mut().echo;
                                let next = echo.pop_front() == Some(*index);
                                if !next {
                                    echo.clear();
                                }
                                next
                            })
                        });
                        if echo {
                            return;
                        }
                        if this.nav.page == Page::Startup && window.last_input_was_keyboard() {
                            source.read(cx).focus_handle(cx).focus(window, cx);
                        }
                        let click =
                            source.update(cx, |state, _| state.delegate_mut().row_click.take());
                        if let Some(row) = this.process.rows.get(*index).cloned() {
                            // Ctrl or Shift with the click picks process rows
                            // together (`picks`).
                            let m = window.modifiers();
                            let pick = (this.nav.page == Page::Processes && !m.alt && !m.platform)
                                .then(|| {
                                    if m.shift {
                                        Some(picks::Pick::Range(row.key.clone(), m.control))
                                    } else if m.control {
                                        Some(picks::Pick::Toggle(row.key.clone()))
                                    } else {
                                        None
                                    }
                                })
                                .flatten();
                            if row.section.is_some() {
                                this.act(FrontendAction::Fold(row.key.clone()), window, cx);
                                this.sync_table_selection(cx);
                            } else if let Some(pick) = pick {
                                this.act(FrontendAction::Pick(pick), window, cx);
                                this.sync_table_selection(cx);
                            } else if let Some((clicked, event, pressed)) = click
                                && clicked == *index
                                && this.process.selected.get(&this.nav.page) == Some(&row.key)
                                && (this.nav.page != Page::Processes || !this.picking())
                            {
                                this.click_selected(&row, &event, pressed, window, cx);
                            } else {
                                this.act(FrontendAction::Select(row.key.clone()), window, cx);
                            }
                        }
                    }
                    TableEvent::DoubleClickedRow(index) => {
                        if let Some(row) = this.process.rows.get(*index) {
                            let row = row.clone();
                            if this.nav.page == Page::Processes {
                                // A heading already folded on this press (`SelectRow`).
                                if row.expandable && row.section.is_none() {
                                    this.act(FrontendAction::Fold(row.key.clone()), window, cx);
                                }
                            } else {
                                this.activate_row(&row, window, cx);
                            }
                        }
                    }
                    TableEvent::RightClickedRow(Some(index)) => {
                        this.open_row_menu(*index, window, cx);
                    }
                    TableEvent::ClearSelection => {
                        // A selection the current filter or folding hides stays
                        // selected; only clearing a visible row deselects it.
                        if this
                            .process
                            .selected
                            .get(&this.nav.page)
                            .is_some_and(|key| this.process.rows.iter().any(|row| &row.key == key))
                        {
                            this.process.selected.remove(&this.nav.page);
                            if this.nav.page == Page::Processes {
                                this.end_picks(None);
                            }
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ));
            let body = cx.new(|_| body::TableBody::new(table.downgrade()));
            table.update(cx, |state, _| state.delegate_mut().body = Some(body));
            self.table_chrome.table = Some(table);
            let state = self
                .table_chrome
                .table
                .as_ref()
                .expect("table created")
                .clone();
            self.table_chrome.table_frame = Some(cx.new(|_| TableFrame { state }));
            self.table_chrome.tables.insert(
                self.nav.page,
                (
                    self.table_chrome.table.as_ref().unwrap().clone(),
                    self.table_chrome.table_frame.as_ref().unwrap().clone(),
                ),
            );
        }
        let table = self
            .table_chrome
            .table
            .as_ref()
            .expect("table initialized")
            .clone();
        let rows = self.process.rows.clone();
        let page = self.nav.page;
        let sources = self
            .snapshot
            .as_deref()
            .map(columns::Sources::of)
            .unwrap_or_default();
        // The header of the column the list is ordered by shows the direction.
        let (sorted_by, descending) = self.sort_report();
        let sort = (sorted_by.unwrap_or_default(), descending);
        let column_preferences = columns::Preferences::load(&self.prefs);
        let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
        let scope = (self.process.view.as_str(), self.process.query.as_str());
        let measured = self
            .process
            .width_rows
            .as_ref()
            .map(|built| built.rows.clone());
        let leaks = self.process.leaks.clone();
        let list_widths = self.list_widths(page);
        // With the automatic pane closed, also measure how much room the
        // list would have on the next selection.
        let auto_pane = if page == Page::Processes
            && self.process.details_mode == DetailsMode::Auto
            && !self.charts.pane_fade.placed()
        {
            px(self.details_display_width(window))
        } else {
            px(0.)
        };
        let available = window.viewport_size().width
            - px(24.)
            - px(
                // Until it has faded out: the columns stay where they are
                // beside it.
                if self.nav.page == Page::Processes && self.charts.pane_fade.placed() {
                    self.details_display_width(window)
                } else {
                    0.
                },
            )
            - px(if self.navigation_at_top(window) {
                0.
            } else {
                self.visible_side_nav_width(window)
            });
        let selected = self
            .process
            .selected
            .get(&page)
            .and_then(|key| rows.iter().position(|r| &r.key == key));
        let picked = self.picked_indices();
        let reveal = self
            .table_chrome
            .reveal
            .take()
            .and_then(|(key, strategy, glide)| {
                Some((rows.iter().position(|r| r.key == key)?, strategy, glide))
            });
        // Whether the table is laid out anew. The column totals read every
        // process and only that uses them: a frame that scrolls the list or
        // moves a highlight leaves them alone.
        let stale = {
            let state = table.read(cx);
            let delegate = state.delegate();
            !Arc::ptr_eq(&delegate.rows, &rows)
                || delegate.available != available
                || delegate.auto_pane != auto_pane
                || (page == Page::Processes && delegate.process_columns != column_preferences)
                || delegate.list_widths != list_widths
                || delegate.font_size != theme::font(12.)
                || delegate.font_epoch != theme::font_epoch()
                || delegate.bits != bits
                || delegate.language != argus_core::i18n::revision()
                || delegate.byte_unit != ByteUnit::current()
        };
        let totals = if stale {
            self.process_column_totals(&column_preferences)
        } else {
            HashMap::new()
        };
        let entries = self.list_entries(page);
        let eased = page == Page::Processes && self.charts.pane_fade.gave_way();
        let changed = table.update(cx, |state, cx| {
            let mut changed = false;
            // A column dragged to a width is drawn at it already: a glide to
            // the saved width starts there, not where the drag began.
            if !cx.has_active_drag() {
                for index in 0..state.delegate().columns.len() {
                    if let Some(width) = state.col_width(index) {
                        state.delegate_mut().columns[index].width = width;
                    }
                }
            }
            if stale {
                if state.delegate_mut().configure(
                    page,
                    rows,
                    sources,
                    TableLayout {
                        available,
                        auto_pane,
                        columns: &column_preferences,
                        totals,
                        bits,
                        scope,
                        measured,
                        leaks: &leaks,
                        marks: name_marks::Shown::load(&self.prefs),
                        entries,
                        list_widths,
                        eased,
                    },
                    sort,
                    cx,
                ) {
                    state.refresh(cx);
                }
                changed = true;
            }
            if selected != state.selected_row() {
                changed = true;
                if let Some(index) = selected {
                    mirror_selection(state, index, cx);
                } else {
                    state.clear_selection(cx);
                }
            }
            if let Some((index, strategy, glide)) = reveal {
                changed = true;
                let (rows, laid) = (state.delegate().rows.len(), state.delegate().laid_rows);
                if !(glide
                    && paging::glide_to_row(
                        &state.vertical_scroll_handle,
                        index,
                        rows,
                        laid,
                        strategy,
                    ))
                {
                    state.vertical_scroll_handle.scroll_to_item(index, strategy);
                }
            }
            if *state.delegate().picked != picked {
                changed = true;
                state.delegate_mut().picked = Rc::new(picked);
            }
            if changed {
                cx.notify();
            }
            changed
        });
        if changed && let Some(frame) = &self.table_chrome.table_frame {
            frame.update(cx, |_, cx| cx.notify());
        }
        let tips = self.table_chrome.tips.clone();
        div()
            .id("table-region")
            .size_full()
            // A row under the pointer takes its fill in place: the list does
            // not render for the pointer moving over it. What a row shows for
            // the pointer otherwise asks for its own render (`tips`).
            .hover_fills_in_place()
            .when(self.process.details_hold.is_some(), |table| {
                table
                    .capture_any_mouse_down(cx.listener(|this, event, _, cx| {
                        this.details_second_press(event, cx);
                    }))
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.details_pointer_moved(event.position, cx);
                    }))
                    .on_scroll(cx.listener(|this, _, _, cx| this.release_details(cx)))
            })
            .on_hover(cx.listener(|this, hovered, window, cx| {
                if *hovered {
                    this.table_chrome.pointer_in_table = true;
                    if this.nav.page == Page::Startup {
                        this.schedule_startup_order(Duration::ZERO, cx);
                    }
                } else if this.overlay.popup.is_some() || this.overlay.modal.is_some() {
                    // A menu or dialog opened over the pointer ends the hover
                    // without the pointer leaving the list: the rows stay held
                    // under it and after it closes. Where the pointer goes
                    // meanwhile, `leave_watch` follows.
                    this.table_chrome.tips.dismiss(window, cx);
                } else {
                    this.pointer_left_table(window, cx);
                }
                // Outside the list, only the status bar says the order is
                // held: the desktop draws its own tree again. Rows put back
                // in order told the list themselves (`install_rows`).
                window.request_view_redraw(cx.entity_id());
            }))
            // Cell hints follow the pointer here, one listener for the table.
            .on_mouse_move(move |event, window, cx| tips.moved(event, window, cx))
            .child(self.table_touch(cx))
            .child(
                self.table_chrome
                    .table_frame
                    .as_ref()
                    .expect("table frame")
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(self.leave_watch(cx))
            .into_any_element()
    }
    /// Sees the pointer leave the list where the list's hover cannot: once a
    /// menu or dialog has covered the pointer, the hover has ended already,
    /// and the pointer can then move off the list, or out of the window,
    /// with nothing said.
    pub(in crate::frontend) fn leave_watch(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.entity().downgrade();
        let startup = self.nav.page == Page::Startup;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                // The part of the list on screen: the details pane covers the
                // rest while it slides open (`shift::clipped`).
                let shown = bounds.intersect(&window.content_mask().bounds);
                if startup {
                    let down = owner.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && shown.contains(&event.position) {
                            let _ = down.update(cx, |this, cx| this.startup_press(true, cx));
                        }
                    });
                    let up = owner.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = up.update(cx, |this, cx| this.startup_press(false, cx));
                        }
                    });
                }
                let moved = owner.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && !shown.contains(&event.position) {
                        pointer_gone(&moved, window, cx);
                    }
                });
                let exited = owner.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        pointer_gone(&exited, window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
    /// Puts the table's own selection back on the selected row (or none), after
    /// a click the desktop did not turn into a selection.
    pub(in crate::frontend) fn sync_table_selection(&self, cx: &mut Context<Self>) {
        let selected = self
            .process
            .selected
            .get(&self.nav.page)
            .and_then(|key| self.process.rows.iter().position(|row| &row.key == key));
        if let Some(table) = &self.table_chrome.table {
            table.update(cx, |state, cx| {
                match selected {
                    Some(index) => mirror_selection(state, index, cx),
                    None => state.clear_selection(cx),
                }
                state.set_right_clicked_row(None, cx);
            });
        }
    }
    /// The column a right press on a row was over, once: the menu it opens
    /// takes it.
    pub(in crate::frontend) fn take_context_column(&self, cx: &mut App) -> Option<&'static str> {
        self.table_chrome
            .table
            .as_ref()?
            .update(cx, |state, _| state.delegate_mut().context_column.take())
    }
    /// The column whose header is at `at`, among those the header drew last
    /// (`header_bounds`).
    pub(in crate::frontend) fn header_column_at(&self, at: Point<Pixels>) -> Option<String> {
        self.table_chrome
            .header_bounds
            .borrow()
            .iter()
            .find(|(_, bounds)| bounds.contains(&at))
            .map(|(key, _)| key.clone())
    }
    /// Whether the process list shows `key` as one of its columns now.
    pub(in crate::frontend) fn shows_process_column(&self, key: &str, cx: &App) -> bool {
        self.table_chrome.table.as_ref().is_some_and(|table| {
            let delegate = table.read(cx).delegate();
            delegate.page == Page::Processes && delegate.fields.iter().any(|field| field.key == key)
        })
    }
    /// What an empty table says, and the label of the button that clears its filter.
    pub(in crate::frontend) fn empty_message(&self) -> (String, Option<String>) {
        let query = self.process.query.trim();
        if self.featured_none_running() {
            return (
                label("processes.featured.none"),
                Some(label("processes.featured.showAll")),
            );
        }
        if matches!(self.nav.page, Page::Processes | Page::Network)
            && self.prefs.get(visibility::preference(self.nav.page), false)
        {
            return (
                label("processes.visibility.empty"),
                Some(label("processes.visibility.clear")),
            );
        }
        match self.nav.page {
            Page::Processes => (
                tr!("processes.noMatch", query = query),
                Some(label("shell.search.clear")),
            ),
            Page::Services
                if self
                    .net_lists
                    .services
                    .as_deref()
                    .is_none_or(|s| s.is_empty()) =>
            {
                (label("services.loading"), None)
            }
            Page::Services => (
                label("services.noMatch"),
                Some(label("services.clearFilter")),
            ),
            Page::Startup if self.net_lists.startup.is_none() => (label("startup.loading"), None),
            Page::Startup => (label("startup.noMatch"), None),
            Page::Network if self.net_lists.connections.is_none() => {
                (label("connections.loading"), None)
            }
            Page::Network => (
                if !query.is_empty() && query.bytes().all(|b| b.is_ascii_digit()) {
                    tr!("connections.noMatchPort", port = query)
                } else {
                    label("connections.noMatch")
                },
                Some(label("connections.clearFilter")),
            ),
            _ => (String::new(), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LIST_CONTEXT, bind_keys};
    use gpui_kit::gpui::{KeyContext, Keystroke};
    use gpui_test::TestAppContext;

    #[test]
    fn the_desktops_lists_leave_moving_keys_to_the_desktop() {
        TestAppContext::single().update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
            let keymap = cx.key_bindings();
            let context = |name| KeyContext::parse(name).unwrap();
            let bound = |key: &'static str, contexts: &[KeyContext]| {
                let key = Keystroke::parse(key).unwrap();
                !keymap
                    .borrow()
                    .bindings_for_input(&[key], contexts)
                    .0
                    .is_empty()
            };
            for key in [
                "up", "down", "left", "right", "home", "end", "pageup", "pagedown",
            ] {
                assert!(
                    !bound(key, &[context(LIST_CONTEXT), context("DataTable")]),
                    "{key}"
                );
                // The process inspector's table keeps the component's keys.
                assert!(bound(key, &[context("DataTable")]), "{key}");
            }
        });
    }
}
