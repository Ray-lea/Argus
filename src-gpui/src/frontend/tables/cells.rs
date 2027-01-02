//! What a table cell shows: values, marks and the name column's icon and
//! detail, and the hints the row under the pointer reports.
use super::*;
use crate::frontend::plain::{Plain, PlainStyled as _, Prepainted, plain, plain_text};

struct SavedNameLayouts {
    title: SharedString,
    detail: SharedString,
    title_layout: cell_text::CachedTextLayout,
    detail_layout: cell_text::CachedTextLayout,
}

/// A name's data-dependent marks, shared by every frame of the same row list.
/// Page-specific visibility remains in `name_cell`. App heading counts follow
/// the rows' language. These facts contain no process-image handles.
pub(super) struct NameFacts {
    pub key: String,
    pub title: SharedString,
    pub detail: SharedString,
    pub title_layout: cell_text::CachedTextLayout,
    pub detail_layout: cell_text::CachedTextLayout,
    /// Members in efficiency mode, including those hidden by a folded group.
    pub efficiency_count: usize,
    /// Every member is suspended. An empty list preserves `Iterator::all`.
    pub all_suspended: bool,
    /// The representative process dims the name independently of the group tag.
    pub suspended: bool,
    /// Kernel fallback icon eligibility; used only on the processes page.
    pub kernel: bool,
    /// A WebView host icon takes precedence over the executable's icon.
    pub icon_id: Option<u32>,
    /// Group membership, and its already formatted count badge.
    pub members: usize,
    pub member_count: SharedString,
    /// Category count, with its unit for app headings.
    pub entry_count: SharedString,
    /// The startup item's missing-target badge.
    pub startup_missing: bool,
    /// The leak alert the row carries (`LeakAnnotations::row_kind`).
    pub leak: Option<crate::frontend::leaks::LeakKind>,
    /// Members carrying each mark after the name, whether shown or not
    /// (`CellValues::shown_marks` picks those drawn).
    pub marks: name_marks::Counts,
}

impl NameFacts {
    fn of(
        row: &Row,
        leaks: &crate::frontend::leaks::LeakAnnotations,
        owners: Option<&HashMap<u32, crate::frontend::lists::Owner>>,
        saved: Option<(String, SavedNameLayouts)>,
    ) -> Self {
        let mut efficiency_count = 0usize;
        let mut all_suspended = true;
        let mut proc_count = 0usize;
        for member in row.members() {
            proc_count += 1;
            efficiency_count += usize::from(member.efficiency);
            all_suspended &= member.suspended;
        }
        let marks = name_marks::Counts::of_row(row);
        let members = match &row.kind {
            model::RowKind::ConnectionGroup { count, .. } => *count,
            _ => proc_count,
        };
        let app_counts = row.app_section_counts();
        let primary = row.primary_process();
        let startup = row.startup_info();
        let (key, title, detail, title_layout, detail_layout) = match saved {
            Some((prev_key, prev)) => {
                let key = if prev_key == row.key {
                    prev_key
                } else {
                    row.key.clone()
                };
                let (title, title_layout) = if prev.title.as_ref() == row.title.as_str() {
                    (prev.title, prev.title_layout)
                } else {
                    (row.title.clone().into(), Default::default())
                };
                let (detail, detail_layout) = if prev.detail.as_ref() == row.detail.as_str() {
                    (prev.detail, prev.detail_layout)
                } else {
                    let detail = if row.detail.is_empty() {
                        SharedString::new_static("")
                    } else {
                        row.detail.clone().into()
                    };
                    (detail, Default::default())
                };
                (key, title, detail, title_layout, detail_layout)
            }
            None => (
                row.key.clone(),
                row.title.clone().into(),
                if row.detail.is_empty() {
                    SharedString::new_static("")
                } else {
                    row.detail.clone().into()
                },
                Default::default(),
                Default::default(),
            ),
        };
        Self {
            key,
            title,
            detail,
            title_layout,
            detail_layout,
            efficiency_count,
            // A window row has no process to be suspended.
            all_suspended: all_suspended && row.window().is_none(),
            suspended: primary.is_some_and(|p| p.suspended),
            kernel: primary.is_some_and(|p| !p.counters_pending && p.path.is_none())
                && proc_count <= 1,
            icon_id: row_icon_id(row, owners),
            members,
            member_count: match members {
                _ if app_counts.is_some() => totals::processes(members).into(),
                0 => SharedString::new_static("0"),
                1 => SharedString::new_static("1"),
                _ => members.to_string().into(),
            },
            entry_count: match row.entry_count() {
                Some(c) if app_counts.is_some() => totals::entries(c).into(),
                None => SharedString::new_static("null"),
                Some(0) => SharedString::new_static("0"),
                Some(c) => c.to_string().into(),
            },
            startup_missing: startup.is_some_and(|s| !s.exists && s.path.is_some()),
            leak: leaks.row_kind(row),
            marks,
        }
    }
}

/// Everything that can change the cell palette, the font overrides or the
/// way figures are written. The first four fields match `Palette::current`'s
/// dependency key.
#[derive(PartialEq)]
struct StyleKey {
    mode: ThemeMode,
    accent: Hsla,
    foreground: Hsla,
    background: Hsla,
    font_size: Pixels,
    small_font: Pixels,
    font_family: SharedString,
    mono_font: SharedString,
    language: argus_core::i18n::Revision,
    byte_unit: ByteUnit,
}

impl StyleKey {
    fn current(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            mode: theme.mode,
            accent: theme.colors.primary,
            foreground: theme.colors.foreground,
            background: theme.colors.background,
            font_size: theme.font_size,
            small_font: theme::font(12.),
            font_family: theme.font_family.clone(),
            mono_font: theme::mono_font(),
            language: argus_core::i18n::revision(),
            byte_unit: ByteUnit::current(),
        }
    }
}

struct CellStyle {
    key: StyleKey,
    palette: Palette,
}

/// Where a lazily requested hint belongs. The hint text and target ID are
/// created only for the row under the pointer, never stored in the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HintArea {
    None,
    Text,
    Whole,
    SectionMemory,
}

/// Unset colors and font families inherit from the cell's box. The
/// shape pool shares each line across scroll frames and snapshots.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CellSpec {
    pub text: SharedString,
    color: Option<Hsla>,
    background: Option<Hsla>,
    font_family: Option<SharedString>,
    font_size: Pixels,
    truncate: bool,
    end: bool,
    hint_area: HintArea,
}

impl CellSpec {
    fn of(
        row: &Row,
        field: &Field,
        bits: bool,
        processes: bool,
        style: &CellStyle,
        leaks: &crate::frontend::leaks::LeakAnnotations,
    ) -> Self {
        let p = &style.palette;
        let value = display::cell_value(row, field, bits);
        let col = processes
            .then(|| columns::ProcessColumn::from_key(field.key))
            .flatten();
        let reading = match field.kind {
            CellKind::Percent
            | CellKind::Rate
            | CellKind::NetworkRate
            | CellKind::EventRate
            | CellKind::Power
            | CellKind::Memory => col.and_then(|c| row.metric(c)),
            _ => None,
        };
        // Keep idle readings quiet even in the column the list is sorted by.
        let idle = reading.is_some_and(|v| match field.kind {
            _ if let Some(scale) = field.scale => scale.convert(v).is_some_and(|n| n < 0.05),
            CellKind::Percent => v < 0.05,
            CellKind::Rate | CellKind::NetworkRate | CellKind::EventRate => v < 1.,
            CellKind::Power => columns::power_level(v) == 0,
            _ => false,
        });
        let delayed =
            col.is_some_and(|c| row.native_pending(c)) && row.members().any(|member| member.stale);
        let color = if value.is_none() || idle || delayed {
            Some(p.faint)
        } else if row.section.is_some() {
            row.expanded.then_some(p.muted)
        } else {
            field.secondary().then_some(p.muted)
        };
        let mut spec = Self {
            text: value.unwrap_or_else(|| label("format.missing")).into(),
            color,
            background: None,
            font_family: None,
            font_size: style.key.font_size,
            truncate: false,
            end: field.end,
            hint_area: HintArea::None,
        };
        if row.section.is_some() {
            spec.font_size = style.key.small_font;
            if processes && field.key == "mem" {
                spec.hint_area = HintArea::SectionMemory;
            }
            return spec;
        }
        match field.kind {
            CellKind::Name
            | CellKind::Enabled
            | CellKind::ServiceState
            | CellKind::ProcessType
            | CellKind::ConnectionState
            | CellKind::Protocol => return spec,
            CellKind::Mono | CellKind::Port => {
                spec.font_family = Some(style.key.mono_font.clone());
                spec.font_size = style.key.small_font;
                spec.truncate = true;
                spec.hint_area = HintArea::Text;
            }
            CellKind::Text
            | CellKind::ServicePid
            | CellKind::StartupLocation
            | CellKind::StartupUser
            | CellKind::StartupTrigger
            | CellKind::ProcessText
            | CellKind::Pid
            | CellKind::Identifier => {
                spec.truncate = true;
                spec.hint_area = HintArea::Text;
            }
            // What nothing limits stays quiet, so that the limited stand out.
            CellKind::Cores => {
                if spec.color.is_none() && row.core_limits().is_some_and(|limits| limits.is_free())
                {
                    spec.color = Some(p.muted);
                }
                spec.truncate = true;
                spec.hint_area = HintArea::Text;
            }
            CellKind::StartType => {
                // A start type pending a restart shows as what it will be.
                if spec.color.is_none()
                    && row
                        .service_info()
                        .and_then(|s| s.pending_start_type.or(s.start_type))
                        == Some("disabled")
                {
                    spec.color = Some(p.io);
                }
            }
            _ => {
                spec.hint_area = HintArea::Whole;
                // The count a handle leak alert is about, in its amber.
                if processes
                    && field.key == "handles"
                    && row.members().any(|m| {
                        leaks.process_kind(m) == Some(argus_core::leaks::LeakKind::Handles)
                    })
                {
                    spec.color = Some(p.io);
                }
                if processes
                    && matches!(
                        field.kind,
                        CellKind::Percent
                            | CellKind::Memory
                            | CellKind::Rate
                            | CellKind::NetworkRate
                            | CellKind::Power
                    )
                {
                    spec.background =
                        reading.map(|value| p.heat.opacity(theme::heat_alpha(field.key, value)));
                }
            }
        }
        spec
    }

    fn cell(&self, pool: cell_text::ShapePoolHandle) -> cell_text::CellText {
        let mut cell =
            cell_text::cell_text(self.text.clone(), self.font_size, px(CELL_PADDING), pool)
                .end(self.end);
        if let Some(color) = self.color {
            cell = cell.color(color);
        }
        if let Some(background) = self.background {
            cell = cell.background(background);
        }
        if let Some(family) = &self.font_family {
            cell = cell.font_family(family.clone());
        }
        if self.truncate {
            cell = cell.truncate();
        }
        cell
    }
}

struct ColumnCells {
    key: &'static str,
    cells: Vec<(u64, Option<CellSpec>)>,
}

/// Display values shared by drawing and automatic widths. Row identity owns
/// the name facts; units, page, locale and style also invalidate cell specs.
/// Indexed by column slot and row index with generation stamps so snapshots
/// invalidate in O(1) while reusing shaped text across frames and snapshots.
pub(super) struct CellValues {
    source: std::sync::Weak<Vec<Row>>,
    pub(super) leaks: Arc<crate::frontend::leaks::LeakAnnotations>,
    /// The marks after process names that the settings show; the name facts
    /// count every mark, so changing this keeps them.
    pub(super) shown_marks: name_marks::Shown,
    page: Page,
    bits: bool,
    style: Option<CellStyle>,
    pub(super) style_epoch: u64,
    value_gen: u64,
    name_gen: u64,
    row_count: usize,
    columns: Vec<ColumnCells>,
    names: Vec<(u64, Option<NameFacts>)>,
    prev_names_by_key: HashMap<String, SavedNameLayouts>,
    pub(super) shape_pool: cell_text::ShapePoolHandle,
}

impl Default for CellValues {
    fn default() -> Self {
        Self {
            source: std::sync::Weak::new(),
            leaks: Arc::default(),
            shown_marks: name_marks::Shown::default(),
            page: Page::default(),
            bits: false,
            style: None,
            style_epoch: 1,
            value_gen: 1,
            name_gen: 1,
            row_count: 0,
            columns: Vec::new(),
            names: Vec::new(),
            prev_names_by_key: HashMap::new(),
            shape_pool: cell_text::ShapePoolHandle::default(),
        }
    }
}

impl CellValues {
    fn bump_gen(stamp: &mut u64) {
        *stamp = stamp.wrapping_add(1);
        if *stamp == 0 {
            *stamp = 1;
        }
    }

    pub(super) fn clear_values(&mut self) {
        Self::bump_gen(&mut self.value_gen);
        let cap_limit = self.row_count.saturating_mul(2).max(64);
        for column in &mut self.columns {
            if column.cells.len() > self.row_count {
                column.cells.truncate(self.row_count);
            }
            if column.cells.capacity() > cap_limit {
                column.cells.shrink_to(self.row_count);
            }
        }
    }

    /// Releases cached cell specs, shaped lines, and name facts back to the allocator.
    pub(super) fn release(&mut self) {
        self.source = std::sync::Weak::new();
        self.row_count = 0;
        Self::bump_gen(&mut self.value_gen);
        Self::bump_gen(&mut self.name_gen);
        self.columns.clear();
        self.columns.shrink_to_fit();
        self.names.clear();
        self.names.shrink_to_fit();
        self.prev_names_by_key.clear();
        self.prev_names_by_key.shrink_to_fit();
        self.shape_pool.release();
    }

    pub(super) fn configure(
        &mut self,
        rows: &Arc<Vec<Row>>,
        page: Page,
        bits: bool,
        leaks: &Arc<crate::frontend::leaks::LeakAnnotations>,
        shown_marks: name_marks::Shown,
        cx: &App,
    ) {
        self.shown_marks = shown_marks;
        if !std::ptr::eq(self.source.as_ptr(), Arc::as_ptr(rows))
            || !Arc::ptr_eq(&self.leaks, leaks)
        {
            self.row_count = rows.len();
            self.clear_values();
            let old_name_gen = self.name_gen;
            self.prev_names_by_key.clear();
            for (idx, (slot_gen, slot)) in self.names.iter_mut().enumerate() {
                if *slot_gen == old_name_gen {
                    let stationary = rows
                        .get(idx)
                        .is_some_and(|row| slot.as_ref().is_some_and(|facts| facts.key == row.key));
                    if stationary {
                        // Stationary row keeps its `NameFacts` in place at `idx` so
                        // `prepare_name` reuses its `String`, `SharedString`s, and
                        // `CachedTextLayout`s without touching `prev_names_by_key`.
                        *slot_gen = 0;
                    } else if let Some(facts) = slot.take() {
                        self.prev_names_by_key.insert(
                            facts.key,
                            SavedNameLayouts {
                                title: facts.title,
                                detail: facts.detail,
                                title_layout: facts.title_layout,
                                detail_layout: facts.detail_layout,
                            },
                        );
                    }
                } else {
                    *slot = None;
                }
            }
            let prev_cap_limit = self.prev_names_by_key.len().saturating_mul(2).max(64);
            if self.prev_names_by_key.capacity() > prev_cap_limit {
                self.prev_names_by_key
                    .shrink_to(self.prev_names_by_key.len().max(32));
            }
            Self::bump_gen(&mut self.name_gen);
            if self.names.len() > self.row_count {
                self.names.truncate(self.row_count);
            }
            let cap_limit = self.row_count.saturating_mul(2).max(64);
            if self.names.capacity() > cap_limit {
                self.names.shrink_to(self.row_count);
            }
            self.source = Arc::downgrade(rows);
            self.leaks = Arc::clone(leaks);
        }
        if self.page != page || self.bits != bits {
            if self.page != page {
                self.columns.clear();
                self.prev_names_by_key.clear();
                self.page = page;
            } else {
                self.clear_values();
            }
            self.bits = bits;
        }
        self.prepare(cx);
    }

    /// Called before width measurement and once before either body renders.
    pub(super) fn prepare(&mut self, cx: &App) {
        let key = StyleKey::current(cx);
        if self.style.as_ref().is_none_or(|style| style.key != key) {
            self.clear_values();
            self.style_epoch = self.style_epoch.wrapping_add(1);
            self.shape_pool.clear();
            self.style = Some(CellStyle {
                key,
                palette: Palette::current(cx),
            });
        }
    }

    fn style(&self) -> &CellStyle {
        self.style
            .as_ref()
            .expect("cell styles prepared before rows")
    }

    pub(super) fn get(&mut self, index: usize, row: &Row, field: &Field) -> &CellSpec {
        self.slot_mut(None, index, row, field)
    }

    pub(super) fn get_column(
        &mut self,
        column: usize,
        index: usize,
        row: &Row,
        field: &Field,
    ) -> &CellSpec {
        self.slot_mut(Some(column), index, row, field)
    }

    fn slot_mut(
        &mut self,
        column_hint: Option<usize>,
        index: usize,
        row: &Row,
        field: &Field,
    ) -> &CellSpec {
        let col_idx = column_hint
            .and_then(|hint| hint.checked_sub(1))
            .filter(|&slot| {
                self.columns
                    .get(slot)
                    .is_some_and(|col| col.key == field.key)
            })
            .or_else(|| self.columns.iter().position(|col| col.key == field.key))
            .unwrap_or_else(|| {
                self.columns.push(ColumnCells {
                    key: field.key,
                    cells: Vec::new(),
                });
                self.columns.len() - 1
            });
        let style = self
            .style
            .as_ref()
            .expect("cell styles prepared before rows");
        let leaks = &self.leaks;
        let bits = self.bits;
        let processes = self.page == Page::Processes;
        let stamp = self.value_gen;
        let column = &mut self.columns[col_idx];
        if index >= column.cells.len() {
            column.cells.resize_with(index + 1, || (0, None));
        }
        let slot = &mut column.cells[index];
        if slot.0 != stamp || slot.1.is_none() {
            *slot = (
                stamp,
                Some(CellSpec::of(row, field, bits, processes, style, leaks)),
            );
        }
        slot.1.as_ref().expect("cell spec initialized")
    }

    /// Initialize after the row list is installed, once even for large groups.
    fn prepare_name(
        &mut self,
        index: usize,
        row: &Row,
        owners: Option<&HashMap<u32, crate::frontend::lists::Owner>>,
    ) -> &NameFacts {
        if index >= self.names.len() {
            self.names.resize_with(index + 1, || (0, None));
        }
        let stamp = self.name_gen;
        let leaks = &self.leaks;
        let slot = &mut self.names[index];
        if slot.0 != stamp || slot.1.is_none() {
            let saved = slot
                .1
                .take()
                .filter(|facts| facts.key == row.key)
                .map(|facts| {
                    (
                        facts.key,
                        SavedNameLayouts {
                            title: facts.title,
                            detail: facts.detail,
                            title_layout: facts.title_layout,
                            detail_layout: facts.detail_layout,
                        },
                    )
                })
                .or_else(|| {
                    if self.prev_names_by_key.is_empty() {
                        None
                    } else {
                        self.prev_names_by_key.remove_entry(&row.key)
                    }
                });
            *slot = (stamp, Some(NameFacts::of(row, leaks, owners, saved)));
        }
        slot.1.as_ref().expect("name facts initialized")
    }

    #[cfg(test)]
    fn value_count(&self) -> usize {
        let stamp = self.value_gen;
        self.columns
            .iter()
            .map(|col| {
                col.cells
                    .iter()
                    .filter(|(slot_gen, spec)| *slot_gen == stamp && spec.is_some())
                    .count()
            })
            .sum()
    }

    #[cfg(test)]
    fn name_count(&self) -> usize {
        let stamp = self.name_gen;
        self.names
            .iter()
            .filter(|(slot_gen, facts)| *slot_gen == stamp && facts.is_some())
            .count()
    }
}

/// What a cell shows: one line of text, which a row that draws its own cells
/// places and paints itself (`body`), or elements.
pub(super) enum Content {
    Text(cell_text::CellText),
    Element(AnyElement),
}

impl Desktop {
    pub(in crate::frontend) fn retained_cells(
        &self,
        cx: &App,
    ) -> [argus_core::diagnostics::memory::Estimate; 2] {
        use argus_core::diagnostics::memory::Estimate;
        let mut cells = Estimate::default();
        let mut shapes = Estimate::default();
        for (table, _) in self.table_chrome.tables.values() {
            let values = &table.read(cx).delegate().cell_values;
            cells += Estimate::vector(&values.names);
            cells.bytes += Estimate::vector(&values.columns).bytes
                + Estimate::map(&values.prev_names_by_key).bytes;
            for column in &values.columns {
                cells += Estimate::vector(&column.cells);
            }
            shapes += values.shape_pool.retained();
        }
        [cells, shapes]
    }

    pub(in crate::frontend) fn table_memory(&self, cx: &App) -> serde_json::Value {
        let tables = &self.table_chrome.tables;
        let (mut active, mut active_slots, mut warm, mut warm_slots) = (0, 0, 0, 0);
        let (mut cell_slots, mut name_slots) = (0, 0);
        let mut shapes = std::collections::HashSet::new();
        let mut shaped_bytes = 0;
        for (table, _) in tables.values() {
            let values = &table.read(cx).delegate().cell_values;
            let [a, w] = values.shape_pool.generation_sizes();
            shaped_bytes += values.shape_pool.run_buffer_bytes(&mut shapes);
            active += a.0;
            active_slots += a.1;
            warm += w.0;
            warm_slots += w.1;
            cell_slots += values
                .columns
                .iter()
                .map(|column| column.cells.capacity())
                .sum::<usize>();
            name_slots += values.names.capacity();
        }
        serde_json::json!({
            "tables":tables.len(), "shapeActiveEntries":active, "shapeActiveCapacity":active_slots,
            "shapeWarmEntries":warm, "shapeWarmCapacity":warm_slots, "uniqueLineLayouts":shapes.len(),
            "shapeRunAndGlyphCapacityBytes":shaped_bytes, "cellSlots":cell_slots, "nameSlots":name_slots,
            "cellAndNameCapacityBytes":cell_slots * size_of::<(u64, Option<CellSpec>)>()
                + name_slots * size_of::<(u64, Option<NameFacts>)>()
        })
    }
}

impl NativeTable {
    pub(super) fn td_content(
        &mut self,
        row_index: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> AnyElement {
        match self.cell(row_index, column, window, cx) {
            Content::Text(text) => text.into_any_element(),
            Content::Element(element) => element,
        }
    }

    pub(super) fn cell(
        &mut self,
        row_index: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Content {
        let row = &self.rows[row_index];
        let field = &self.fields[column];
        // A cell that shows one line of text is one element (`cell_text`).
        let marked = matches!(
            field.kind,
            CellKind::Enabled
                | CellKind::ServiceState
                | CellKind::ProcessType
                | CellKind::ConnectionState
                | CellKind::Protocol
        ) || (field.kind == CellKind::Cores
            && self.fits_strips(field.key)
            && row.core_limits().is_some_and(|limits| !limits.is_free()));
        if column > 0 && (row.section.is_some() || !marked) {
            let pool = self.cell_values.shape_pool.clone();
            let spec = self.cell_values.get_column(column, row_index, row, field);
            let cell = spec.cell(pool);
            let hint_area = spec.hint_area;
            return Content::Text(self.text_cell(row_index, row, field, cell, hint_area, cx));
        }
        let owner = self.owner.clone();
        let mut element = self.content_box(field.end);
        if column == 0 {
            let width = self.columns.first().map_or(self.available, |col| col.width);
            return Content::Element(
                self.name_cell(row_index, element, width, window, cx)
                    .into_any_element(),
            );
        }
        let spec = self.cell_values.get(row_index, row, field);
        let (value, color) = (spec.text.clone(), spec.color);
        let p = &self.cell_values.style().palette;
        let faint = p.faint;
        let dot = |color: Hsla| {
            plain()
                .size(px(7.))
                .rounded_full()
                .flex_shrink_0()
                .bg(color)
        };
        // The interface's `title` on this cell, for the row under the pointer.
        let hint = self
            .is_near(row_index)
            .then(|| self.cell_hint(row, field, cx))
            .flatten();
        match field.kind {
            CellKind::Enabled => {
                let Some(item) = row.startup_info() else {
                    return Content::Element(element.into_any_element());
                };
                let enabled = item.enabled;
                let blocked = item.blocked.is_some();
                let id = item.id.clone();
                let item_name = item.name.clone();
                // The component keeps its thumb spring and focus handle under this ID.
                let switch = gpui_kit::component::switch::Switch::new((
                    ElementId::from("startup-toggle"),
                    id.clone(),
                ))
                .checked(enabled)
                .disabled(blocked)
                .small()
                .accessibility_label(if enabled {
                    tr!("startup.toggle.disable", name = &item_name)
                } else {
                    tr!("startup.toggle.enable", name = &item_name)
                })
                .on_click(move |_, window, cx| {
                    // A switch press is not also a row click (which deselects
                    // the current row) or a double-click activation.
                    cx.stop_propagation();
                    let owner = owner.clone();
                    let id = id.clone();
                    let item_name = item_name.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.act(
                                FrontendAction::Invoke(
                                    crate::app_command::UiCommand::SetStartupEnabled {
                                        id,
                                        name: Some(item_name),
                                        enabled: !enabled,
                                    },
                                ),
                                window,
                                cx,
                            )
                        });
                    });
                });
                let state = plain().child(value);
                element = match hint {
                    // A blocked switch says why over itself and its state (`.switch-cell`).
                    Some(hint) => element.child(
                        self.hinted(
                            plain().flex().items_center().gap_2().min_w_0(),
                            row,
                            field.key,
                            hint,
                        )
                        .child(switch)
                        .child(state),
                    ),
                    None => element.gap_2().child(switch).child(state),
                };
            }
            CellKind::ServiceState => {
                let state = row.service_info().map_or("", |s| s.state);
                element = element
                    .gap(px(7.))
                    .child(dot(if state == "running" {
                        p.network
                    } else if state.ends_with("Pending") {
                        p.io
                    } else {
                        faint
                    }))
                    .child(value);
            }
            // In the colour of the heading the list sorted by name files the
            // row under; a window has no type.
            CellKind::ProcessType => {
                let tone = row
                    .column_text(columns::ProcessColumn::Type)
                    .map(|kind| match kind {
                        "apps" => p.group_apps,
                        "windows" => p.group_windows,
                        _ => p.group_background,
                    });
                if let Some(tone) = tone {
                    element = element.gap(px(7.)).child(dot(tone)).child(value);
                }
            }
            // A program's heading has no state of its own.
            CellKind::ConnectionState if row.expandable => {}
            CellKind::ConnectionState => {
                let state = row.connection_info().and_then(|c| c.state).unwrap_or("");
                element = element.gap(px(7.)).child(dot(match state {
                    "established" => p.network,
                    "listen" => p.cpu,
                    _ => faint,
                }));
                if !value.is_empty() {
                    element = element.child(value);
                }
            }
            CellKind::Protocol => {
                let ipv6 = row.connection_info().is_some_and(|c| c.ipv6);
                element = element
                    .gap(px(6.))
                    .child(value)
                    .when(ipv6, |d| d.child(tag("v6", p.stroke_strong, p.muted)));
            }
            // The strips line up at the start, the text after them.
            CellKind::Cores => {
                let strip = cores::of_row(row).map(|(layout, limits)| {
                    cores::cell_strip(&layout, &layout.effective(limits), *p, window)
                });
                let text = plain().min_w_0().truncate();
                let text = match color {
                    Some(color) => text.text_color(color),
                    None => text,
                };
                let mut content = plain()
                    .flex()
                    .items_center()
                    .gap(px(cores::CELL_STRIP_GAP))
                    .min_w_0();
                if let Some(strip) = strip {
                    content = content.child(strip);
                }
                element = element.child(self.hint_text(
                    content.child(text.child(value)),
                    row,
                    field.key,
                    hint,
                ));
            }
            // Every other kind is text (`text_cell`).
            _ => element = element.child(value),
        }
        Content::Element(element.into_any_element())
    }
}
/// The mark under an app's icon (`Row::app_mark`), as the taskbar marks a
/// running app: a short line in the colour of the Apps heading, faint for a
/// packaged app Windows has suspended. It sits within the 30 px row, 2 px
/// below the 16 px icon.
fn app_mark_line(mark: model::AppMark, tone: Hsla) -> Plain {
    // Centred, so the same in a right-to-left interface. 6.4 px rounds to an
    // even number of device pixels at 100, 125, 150, 175 and 200 % (6, 8,
    // 10, 12, 12), as the icon is, so it stays centred under the icon.
    plain()
        .absolute_at(px(4.8), px(18.))
        .w(px(6.4))
        .h(px(2.))
        .rounded(px(1.))
        .bg(match mark {
            model::AppMark::Windows => tone,
            model::AppMark::Suspended => tone.opacity(0.45),
        })
}

/// What the mark under an app's icon stands for, under the pointer.
fn app_mark_hint(row: &Row, mark: model::AppMark) -> String {
    match (mark, row.app_window_count()) {
        (model::AppMark::Suspended, _) => label("processes.appMark.suspended"),
        // Its window is gone before the windows were read again.
        (model::AppMark::Windows, 0) => label("processes.type.apps"),
        (model::AppMark::Windows, count) => tr!("processes.appMark.windows", count = count),
    }
}

/// The icon a row shows: a WebView's host application's, else its own.
pub(in crate::frontend) fn row_icon_id(
    row: &Row,
    owners: Option<&HashMap<u32, crate::frontend::lists::Owner>>,
) -> Option<u32> {
    match &row.kind {
        model::RowKind::Process { .. } | model::RowKind::ProcessGroup { .. } => row
            .primary_process()
            .and_then(|p| p.web_view.as_ref().and_then(|w| w.host_icon).or(p.icon)),
        // A window shows its app's icon.
        model::RowKind::Window { .. } => row.window().and_then(|(_, p)| p.icon),
        model::RowKind::Startup(item) => item.icon,
        model::RowKind::Connection(conn) => (conn.pid != 0)
            .then(|| owners.and_then(|o| o.get(&conn.pid)).and_then(|o| o.icon))
            .flatten(),
        model::RowKind::ConnectionGroup { icon, .. } => *icon,
        model::RowKind::Service(_) => None,
    }
}
/// A small outlined label, with the shared tag style.
fn tag(text: impl Into<SharedString>, border: Hsla, color: Hsla) -> Plain {
    plain()
        .flex_shrink_0()
        .px(px(6.))
        .border_1()
        .border_color(border)
        .rounded_full()
        .text_size(theme::font(11.))
        .line_height(px(16.))
        .text_color(color)
        .child(text.into())
}

/// What a program is, after its name (`name_marks`): a quiet filled chip,
/// set apart from the outlined tags of its states and alerts. As high as a
/// tag (18 px), without its border.
fn mark_chip(text: impl Into<SharedString>, p: &Palette) -> Plain {
    plain()
        .flex_shrink_0()
        .px(px(5.))
        .rounded(px(4.))
        .bg(p.hover_strong)
        .text_size(theme::font(11.))
        .line_height(px(18.))
        .text_color(p.muted)
        .child(text.into())
}

/// The 32-bit chip's hint: a group's says how many of its processes.
fn x86_hint(group: bool, count: usize) -> String {
    if group {
        tr!("processes.marks.x86Count", count = count)
    } else {
        label("processes.marks.x86Hint")
    }
}

/// The administrator shield's hint, as `x86_hint`.
fn elevated_hint(group: bool, count: usize) -> String {
    if group {
        tr!("processes.marks.elevatedCount", count = count)
    } else {
        label("processes.marks.elevated")
    }
}

/// The hint of the tag for a signature that does not verify: why, or in a
/// group how many of its processes run such a program.
fn invalid_hint(row: &Row, count: usize) -> String {
    if row.member_count() > 1 {
        return tr!("processes.marks.invalidCount", count = count);
    }
    row.members()
        .filter_map(|process| process.signature.as_deref())
        .find_map(|signature| argus_view_logic::signatures::reason(signature.state))
        .map_or_else(
            || label("processes.marks.invalidHint"),
            |reason| tr!("processes.marks.invalidReason", reason = reason),
        )
}

/// The unsigned chip's hint, as `x86_hint`.
fn unsigned_hint(group: bool, count: usize) -> String {
    if group {
        tr!("processes.marks.unsignedCount", count = count)
    } else {
        label("processes.marks.unsignedHint")
    }
}

/// The "not responding" tag's hint: for how long, and in a group whose
/// process, or how many of them and the longest wait.
fn hung_hint(row: &Row, marks: name_marks::Counts) -> String {
    let span = units::duration_label(marks.hung_ms as i64);
    if row.member_count() <= 1 {
        tr!("processes.marks.hungFor", span = span)
    } else if marks.hung == 1
        && let Some((process, _)) = name_marks::longest_hung(row)
    {
        tr!(
            "processes.marks.hungMember",
            name = &*process.name,
            span = span
        )
    } else {
        tr!("processes.marks.hungCount", count = marks.hung, span = span)
    }
}

impl NativeTable {
    /// The box of a cell that is not one line of text: the cell's padding and
    /// text, its marks in a row. Plain boxes: nothing in a cell listens but
    /// its switch and its fold control, which are elements of their own.
    fn content_box(&self, end: bool) -> Plain {
        plain()
            .text_size(self.cell_values.style().key.font_size)
            .line_height(theme::line_height())
            .size_full()
            .px(px(CELL_PADDING))
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .when(end, |d| d.justify_end())
    }

    /// Whether the column `key` has room for the strips of its cores beside
    /// their names. The width it takes by itself does; one set by hand may
    /// not.
    fn fits_strips(&self, key: &str) -> bool {
        let needed = cores::CELL_WITH_STRIP + 2. * CELL_PADDING;
        self.process_columns.set_width(key).is_none_or(|width| {
            let natural = self.auto_widths.natural.get(key);
            width >= natural.map_or(needed, |natural| natural.full.min(needed))
        })
    }

    /// The name cell of a row Argus draws (`body`), laid out on its own:
    /// the component's box around a cell (`render_cell`) and the cell's own
    /// box are the same size and clip alike, so they are one box here, the
    /// column's width across the row.
    pub(super) fn name_root(
        &mut self,
        row_index: usize,
        size: Size<Pixels>,
        window: &Window,
        cx: &mut Context<TableState<Self>>,
    ) -> AnyElement {
        let element = self
            .content_box(false)
            .w(size.width)
            .h(size.height)
            .flex_shrink_0()
            .relative();
        self.name_cell(row_index, element, size.width, window, cx)
            .into_any_element()
    }

    /// Add the current hint to an already styled cell, only under the pointer.
    fn text_cell(
        &self,
        row_index: usize,
        row: &Row,
        field: &Field,
        cell: cell_text::CellText,
        area: HintArea,
        cx: &App,
    ) -> cell_text::CellText {
        if !self.is_near(row_index) || area == HintArea::None {
            return cell;
        }
        let hint = match area {
            HintArea::SectionMemory => Some(label("processes.memoryScope.section")),
            _ => self.cell_hint(row, field, cx),
        };
        match hint {
            Some(hint) => cell.hint(
                &self.tips,
                tips::id((&self.page, &row.key, field.key)),
                hint,
                matches!(area, HintArea::Whole | HintArea::SectionMemory),
            ),
            None => cell,
        }
    }
    /// Whether the row reports its hinted parts in this render (`tips`).
    pub(super) fn is_near(&self, row_index: usize) -> bool {
        self.near == Some(row_index)
    }
    /// `element` as the part `part` of `row`, hinted by `hint`: it reports
    /// where it was laid out as it prepaints, within its clip, as the child
    /// `Tips::target` adds would.
    pub(super) fn hinted<E: Prepainted>(
        &self,
        element: E,
        row: &Row,
        part: &str,
        hint: String,
    ) -> E {
        let tips = self.tips.clone();
        let id = tips::id((&self.page, &row.key, part));
        element.on_prepainted(move |bounds, window, cx| {
            tips.report(id, bounds, hint.into(), window, cx)
        })
    }
    pub(super) fn hint_text<E: Prepainted>(
        &self,
        element: E,
        row: &Row,
        part: &str,
        hint: Option<String>,
    ) -> E {
        match hint {
            Some(hint) => self.hinted(element, row, part, hint),
            None => element,
        }
    }
    /// The hover hint for a cell other than the first, if any.
    pub(super) fn cell_hint(&self, row: &Row, field: &Field, cx: &App) -> Option<String> {
        // A window has no figures to explain.
        if row.window().is_some() {
            return None;
        }
        let col = columns::ProcessColumn::from_key(field.key);
        // A text column (the sampled priority levels) has its value as text.
        let present = col.is_some_and(|c| row.metric(c).is_some())
            || (field.kind == CellKind::ProcessText
                && col.is_some_and(|c| row.column_text(c).is_some()))
            || (field.kind == CellKind::Cores && row.core_limits().is_some());
        if self.page == Page::Processes
            && col.is_some_and(|c| row.native_pending(c))
            && !present
            && row.members().any(|p| p.counters_pending)
        {
            return Some(label("processes.countersPending"));
        }
        if self.page == Page::Processes && col.is_some_and(|c| row.native_pending(c)) && present {
            return Some(label("processes.refreshPending"));
        }
        match (self.page, field.key) {
            // Why a process has no disk reading. Working it out reads every
            // process, so once a sample, as the interface's memo.
            (Page::Processes, key)
                if columns::disk(key) && col.is_none_or(|c| row.metric(c).is_none()) =>
            {
                let owner = self.owner.upgrade()?;
                let app = owner.read(cx);
                let requests = columns::disk_requests(key);
                let mut cached = self.disk_hint.borrow_mut();
                let memo = &mut cached[usize::from(requests)];
                if memo
                    .as_ref()
                    .is_none_or(|(sample, _)| *sample != app.sequence)
                {
                    *memo = Some((app.sequence, app.missing_disk_hint(requests)));
                }
                memo.as_ref().map(|(_, hint)| hint.clone())
            }
            // Keep the underlying reading available in percentage mode.
            (Page::Processes, "disk" | "diskRead" | "diskWrite") if field.scale.is_some() => {
                Some(theme::bytes(row.metric(col?)?, true))
            }
            (Page::Processes, "netReceived" | "netSent") if field.scale.is_some() => {
                Some(theme::network(row.metric(col?)?, self.bits))
            }
            (Page::Processes, "mem") if field.scale.is_some() => {
                Some(theme::memory(row.metric(col?)?))
            }
            // Keep the full class name available when a manual width truncates it;
            // custom values instead explain where they sit between the classes.
            (Page::Processes, "basePriority") if col.is_some_and(|c| row.metric(c).is_some()) => {
                let first = row.primary_process()?;
                super::base_priority_hint(first).or_else(|| super::base_priority(first))
            }
            // Which means keeps it there, and every number where the cell
            // only counts them.
            (Page::Processes, "cores") => {
                let (layout, limits) = cores::of_row(row)?;
                cores::limits_hint(&layout, limits)
            }
            // The busiest engine, which the figure is the share of.
            (Page::Processes, "gpu") => row.gpu_usage().engine.clone().filter(|e| !e.is_empty()),
            (Page::Processes, "npu") => row.gpu_usage().npu.as_deref()?.engine.clone(),
            // Why the count is in amber.
            (Page::Processes, "handles") => {
                let owner = self.owner.upgrade()?;
                let app = owner.read(cx);
                if row.members().any(|m| {
                    app.process.leaks.process_kind(m) == Some(argus_core::leaks::LeakKind::Handles)
                }) {
                    app.row_leak(row)
                        .filter(|leak| leak.kind == argus_core::leaks::LeakKind::Handles)
                        .map(crate::frontend::leaks::describe)
                } else {
                    None
                }
            }
            // Traffic within this computer is not in the network figure, so
            // the hint gives it where there is some.
            (Page::Processes, "net" | "netLoopback") => {
                let owner = self.owner.upgrade()?;
                let bits = owner
                    .read(cx)
                    .prefs
                    .get::<String>("netUnit", "bytes".into())
                    == "bits";
                let loopback = row
                    .metric(columns::ProcessColumn::NetLoopback)
                    .map(|total| {
                        let rate = |of: fn(&argus_core::ProcessRow) -> Option<u64>| {
                            let sum = row.members().filter_map(of).map(|v| v as f64).sum();
                            charts::net_rate(sum, bits)
                        };
                        let hint = tr!(
                            "processes.netLoopbackRates",
                            sent = rate(|p| p.net_loopback_sent),
                            received = rate(|p| p.net_loopback_received)
                        );
                        (total, hint)
                    });
                if field.key == "netLoopback" {
                    return loopback.map(|(_, hint)| hint).or_else(|| {
                        // An older service counts it as network traffic.
                        row.members()
                            .all(|p| p.net_loopback_sent.is_none())
                            .then(|| label("processes.netLoopbackUnavailable"))
                    });
                }
                let rate = |col| charts::net_rate(row.metric(col).unwrap_or(0.), bits);
                let network = tr!(
                    "processes.netRates",
                    sent = rate(columns::ProcessColumn::NetSent),
                    received = rate(columns::ProcessColumn::NetReceived)
                );
                Some(match loopback {
                    Some((total, hint)) if total > 0. => format!("{network}\n{hint}"),
                    _ => network,
                })
            }
            // The process a running service lives in.
            (Page::Services, "pid") => {
                let pid = row.service_info()?.pid;
                if pid == 0 {
                    return None;
                }
                let owner = self.owner.upgrade()?;
                let app = owner.read(cx);
                let name = &app.process(pid)?.name;
                (!name.is_empty()).then(|| name.to_string())
            }
            (Page::Services, "description") => row
                .service_info()?
                .description
                .as_deref()
                .filter(|hint| !hint.is_empty())
                .map(str::to_owned),
            (Page::Startup, "command") => {
                let cmd = &row.startup_info()?.command;
                (!cmd.is_empty()).then(|| cmd.clone())
            }
            // What the cell shows, localized levels included.
            (Page::Processes, _) if field.kind == CellKind::ProcessText => col
                .and_then(|c| row.column_text(c))
                .map(|value| columns::shown(field.key, value).into_owned()),
            (Page::Startup, "enabled") => row.startup_info()?.blocked.map(|reason| match reason {
                "managed" => label("startup.managed"),
                _ => label(&format!("startup.blocked.{reason}")),
            }),
            _ => None,
        }
    }
    /// The `title` of the first cell's name: the whole name and what it runs.
    pub(super) fn name_hint(&self, row: &Row, cx: &App) -> Option<String> {
        let hint = match self.page {
            Page::Processes => {
                let p = row.primary_process()?;
                let detail = p.path.as_deref().unwrap_or(&p.name);
                let hint = if row.member_count() == 1
                    && let Some(units) = p
                        .subprocess
                        .as_deref()
                        .map(|s| s.work_units.as_slice())
                        .filter(|u| u.len() > 1)
                {
                    const MAX_TIP_UNITS: usize = 8;
                    let mut lines: Vec<String> = units
                        .iter()
                        .take(MAX_TIP_UNITS)
                        .map(|u| u.title.as_ref().to_owned())
                        .collect();
                    if units.len() > MAX_TIP_UNITS {
                        lines.push(format!("+{}", units.len() - MAX_TIP_UNITS));
                    }
                    lines.push(detail.to_owned());
                    lines.join("\n")
                } else {
                    format!("{}\n{}", row.title, detail)
                };
                match self.name_marks_line(row) {
                    Some(marks) => format!("{hint}\n{marks}"),
                    None => hint,
                }
            }
            Page::Services => row.title.clone(),
            Page::Startup => {
                let item = row.startup_info()?;
                [item.name.as_str(), item.entry.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            // The executable of the connection's process.
            Page::Network => {
                let pid = row.connection_info()?.pid;
                let owner = self.owner.upgrade()?;
                let app = owner.read(cx);
                app.process(pid)?.path.as_deref()?.to_owned()
            }
            _ => return None,
        };
        (!hint.is_empty()).then_some(hint)
    }
    /// The marks after a process's name (`name_cell`) as one line of its
    /// name's hint, where those a narrow column cuts off can still be read.
    fn name_marks_line(&self, row: &Row) -> Option<String> {
        let group = row.member_count() > 1;
        let mut parts = Vec::new();
        let marks = name_marks::Counts::of_row(row).shown(self.cell_values.shown_marks);
        if marks.hung > 0 {
            parts.push(hung_hint(row, marks));
        }
        if marks.invalid > 0 {
            parts.push(invalid_hint(row, marks.invalid));
        }
        if let Some(kind) = self.cell_values.leaks.row_kind(row) {
            parts.push(crate::frontend::leaks::tag_label(kind));
        }
        let efficient = row.members().filter(|p| p.efficiency).count();
        if efficient > 0 {
            parts.push(if group {
                tr!("processes.efficiencyCount", count = efficient)
            } else {
                label("common.efficiencyMode")
            });
        }
        if row.window().is_none() && row.members().all(|p| p.suspended) {
            parts.push(label("processes.suspended"));
        }
        if marks.elevated > 0 {
            parts.push(elevated_hint(group, marks.elevated));
        }
        if marks.x86 > 0 {
            parts.push(x86_hint(group, marks.x86));
        }
        if marks.unsigned > 0 {
            parts.push(unsigned_hint(group, marks.unsigned));
        }
        (!parts.is_empty()).then(|| parts.join(&label("common.listSeparator")))
    }
    /// Stable row facts for either element-based or directly drawn names.
    pub(super) fn name_facts(&mut self, row_index: usize, cx: &App) -> &NameFacts {
        let owners = if self.page == Page::Network {
            self.owner.upgrade()
        } else {
            None
        };
        let app = owners.as_ref().map(|o| o.read(cx));
        let owner_map = app.as_ref().map(|a| &*a.net_lists.owners);
        self.cell_values
            .prepare_name(row_index, &self.rows[row_index], owner_map)
    }
    /// The first cell: fold control, icon, name and the marks that follow it.
    pub(super) fn name_cell(
        &mut self,
        row_index: usize,
        element: Plain,
        width: Pixels,
        window: &Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Plain {
        self.name_facts(row_index, cx);
        let row = &self.rows[row_index];
        let facts = self.cell_values.names[row_index]
            .1
            .as_ref()
            .expect("name facts prepared");
        let style_epoch = self.cell_values.style_epoch;
        let p = &self.cell_values.style().palette;
        let owner = self.owner.clone();
        let owner_entity = self.owner.upgrade();
        let app = owner_entity.as_ref().map(|entity| entity.read(cx));
        let near = self.is_near(row_index);
        let fold = |expanded: bool, key: String, owner: WeakEntity<Desktop>| {
            let hover = p.hover;
            let ink = p.ink;
            Button::new(("fold", row_index))
                .size(px(18.))
                .flex_shrink_0()
                .rounded(px(3.))
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(hover).text_color(ink))
                .child(
                    icon("ChevronRight", p.muted)
                        .size(px(12.))
                        .when(expanded, |i| {
                            // Down from either side: the chevron points left
                            // in a right-to-left interface.
                            let quarter = if gpui_kit::gpui::is_right_to_left_interface() {
                                -std::f32::consts::FRAC_PI_2
                            } else {
                                std::f32::consts::FRAC_PI_2
                            };
                            i.rotate(gpui_kit::gpui::radians(quarter))
                        }),
                )
                // Its press never reaches the row: the row's double-click does
                // not fold again, and every click folds, whatever its count.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    let owner = owner.clone();
                    let key = key.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.act(FrontendAction::Fold(key), window, cx)
                        });
                    });
                })
        };
        // Rows of a user's group stand in from its heading.
        let inset = if row.nested { USER_INSET } else { 0. };
        let tone = self
            .group_view
            .tone(row_index)
            .map_or(p.accent, |tone| tone.color(p));
        if let Some(user) = row.user {
            let locked = app.is_some_and(|desktop| desktop.process.searching());
            return element
                .pl(px(6.))
                .gap_2()
                .child(div().when(locked, |d| d.opacity(0.4)).child(fold(
                    row.expanded,
                    row.key.clone(),
                    owner,
                )))
                // The user's mark in the group's colour.
                .child(
                    plain()
                        .size(px(20.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(tone.opacity(groups::COUNT_TINT))
                        .child(
                            icon(
                                if user.system {
                                    "ComputerIcon"
                                } else {
                                    "UserIcon"
                                },
                                tone,
                            )
                            .size(px(12.)),
                        ),
                )
                .child(
                    cell_text::cached_inline_text(
                        facts.title.clone(),
                        style_epoch,
                        facts.title_layout.clone(),
                    )
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink),
                )
                // How many processes, and whether the user is disconnected.
                .child(
                    cell_text::cached_inline_text(
                        facts.detail.clone(),
                        style_epoch,
                        facts.detail_layout.clone(),
                    )
                    .flex_shrink_0()
                    .text_size(theme::font(12.))
                    .text_color(p.muted),
                );
        }
        if row.section.is_some() {
            let locked = app.is_some_and(|desktop| desktop.process.searching());
            let mut heading = element
                .pl(px(6. + inset))
                .gap_2()
                .child(div().when(locked, |d| d.opacity(0.4)).child(fold(
                    row.expanded,
                    row.key.clone(),
                    owner,
                )))
                .child(
                    plain()
                        .size(px(8.))
                        .flex_shrink_0()
                        .rounded(px(2.))
                        .bg(tone),
                )
                .child(
                    cell_text::cached_inline_text(
                        facts.title.clone(),
                        style_epoch,
                        facts.title_layout.clone(),
                    )
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink),
                );
            let badge = plain()
                .flex_shrink_0()
                .min_w(px(22.))
                .px(px(7.))
                .rounded_full()
                .bg(tone.opacity(groups::COUNT_TINT))
                .text_color(tone.blend(p.ink.opacity(0.22)))
                .text_size(theme::font(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(18.))
                .flex()
                .justify_center();
            let line = plain().flex_1().min_w_0().h(px(1.));
            if let Some(counts) = row.app_section_counts() {
                let widths = *self.group_view.app_widths.get_or_insert_with(|| {
                    self.auto_widths.app_heading_widths(
                        &self.group_view.groups,
                        &self.rows,
                        window.text_system(),
                        cx,
                    )
                });
                let available = f32::from(width) - inset;
                if available >= widths.full {
                    heading = heading.child(
                        plain()
                            .flex_shrink_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(facts.entry_count.clone()),
                    );
                } else if near
                    || self.list.as_ref().is_some_and(|list| {
                        self.group_view.covers(list, self.stretch.get(), window)
                    })
                {
                    heading = self.hinted(
                        heading,
                        row,
                        "app-counts",
                        format!(
                            "{} · {} · {}",
                            facts.title, facts.entry_count, facts.member_count
                        ),
                    );
                }
                // Tighten the gaps first, then drop the unit before clipping the name.
                let count = if available < widths.compact - 16. {
                    SharedString::from(theme::count(counts.processes as f64))
                } else {
                    facts.member_count.clone()
                };
                if available < widths.compact {
                    heading = heading.gap(px(4.));
                }
                return heading
                    .child(line.bg(tone.opacity(0.26)))
                    .child(badge.child(count));
            }
            return heading
                .child(badge.child(facts.entry_count.clone()))
                .child(line.ml_1().bg(gpui_kit::gpui::linear_gradient(
                    90.,
                    gpui_kit::gpui::linear_color_stop(tone.opacity(0.35), 0.),
                    gpui_kit::gpui::linear_color_stop(tone.opacity(0.), 1.),
                )));
        }
        let processes = self.page == Page::Processes;
        // Connections gathered under their programs fold as process groups do.
        let grouped = self.page == Page::Network
            && app.is_some_and(|desktop| desktop.net_lists.connection_view == ConnectionView::Apps);
        let mut element = element.gap_2();
        if processes || grouped {
            let visual_depth = row.depth.min(super::widths::MAX_VISUAL_TREE_DEPTH);
            element = element.pl(px(6. + inset + visual_depth as f32 * 20.));
            element = if row.expandable {
                // The button carries the margin itself: a wrapper for it would
                // be one more node in every row, laid out on every frame.
                element.child(fold(row.expanded, row.key.clone(), owner).mr(px(-4.)))
            } else {
                element.child(plain().w(px(14.)).flex_shrink_0())
            };
        }
        if self.page != Page::Services {
            let picture = app.and_then(|desktop| {
                let pixels = 16. * window.scale_factor();
                if processes {
                    return Some(desktop.row_picture(row, pixels));
                }
                let (pid, aggregate) = match &row.kind {
                    model::RowKind::Connection(c) => (c.pid, false),
                    model::RowKind::ConnectionGroup {
                        pid,
                        icon_pid: Some(owner),
                        ..
                    } => (*owner, pid.is_none()),
                    _ => return None,
                };
                let owner = desktop.net_lists.owners.get(&pid).filter(|_| pid != 0)?;
                Some(desktop.source_picture(&owner.source, pixels, aggregate))
            });
            let image = picture
                .map_or(facts.icon_id, |pic| pic.id)
                .and_then(|id| app.and_then(|desktop| desktop.process_image(id)));
            let kernel = processes && facts.kernel;
            let fallback = picture.and_then(|pic| pic.glyph).unwrap_or(if kernel {
                "KernelIcon"
            } else {
                "AppIcon"
            });
            let mark = if processes { row.app_mark() } else { None };
            // An image is the flex item itself, where the box around the
            // fallback icon gives that icon its place; an app's icon shares
            // that box with its mark.
            element = element.child(match (image, mark) {
                (Some(image), None) => img(image).size_4().flex_shrink_0().into_any_element(),
                (image, mark) => {
                    let shown = match image {
                        Some(image) => img(image).size_4().into_any_element(),
                        None => icon(fallback, p.glyph).into_any_element(),
                    };
                    let mut icon_box = plain().relative().size_4().flex_shrink_0().child(shown);
                    if let Some(mark) = mark {
                        icon_box = icon_box.child(app_mark_line(mark, p.group_apps));
                        if near {
                            icon_box = self.hint_text(
                                icon_box,
                                row,
                                "app",
                                Some(app_mark_hint(row, mark)),
                            );
                        }
                    }
                    icon_box.into_any_element()
                }
            });
        }
        let group = (processes || grouped) && facts.members > 1;
        let name = cell_text::cached_inline_text(
            facts.title.clone(),
            style_epoch,
            facts.title_layout.clone(),
        )
        .min_w_0()
        .flex_shrink(1.)
        .truncate()
        .when(group, |d| d.font_weight(theme::LABEL_WEIGHT))
        .when(processes && facts.suspended, |d| d.text_color(p.muted));
        // The name and the marks after it carry their own `title`s.
        element = element.child(if near {
            self.hint_text(name, row, "name", self.name_hint(row, cx))
        } else {
            name
        });
        let hint = |element: Plain, part: &str, hint: Option<String>| {
            if near {
                self.hint_text(element, row, part, hint)
            } else {
                element
            }
        };
        if group {
            element = element.child(
                plain()
                    .flex_shrink_0()
                    .min_w(px(20.))
                    .px(px(6.))
                    .rounded_full()
                    .bg(p.hover)
                    .text_color(p.muted)
                    .text_size(theme::font(11.))
                    .line_height(px(17.))
                    .flex()
                    .justify_center()
                    .child(facts.member_count.clone()),
            );
        }
        if let Some(note) = &row.note {
            let badge = plain()
                .flex()
                .flex_shrink(1.)
                .items_center()
                .gap_1()
                .min_w(px(40.))
                .h(px(20.))
                .ml(px(-2.))
                .pl(px(5.))
                .pr(px(7.))
                .rounded(px(4.))
                .bg(p.accent.opacity(0.11))
                .text_color(p.accent.blend(p.ink.opacity(0.28)))
                .text_size(theme::font(12.))
                .child(
                    icon("NoteIcon", p.accent.blend(p.ink.opacity(0.28)))
                        .size(px(12.))
                        .flex_shrink_0(),
                )
                .child(plain_text(note.clone()).min_w_0().truncate());
            element = element.child(hint(badge, "note", near.then(|| note.clone())));
        }
        // The image name gives way first in a narrow column, cut short with
        // an ellipsis before the name is; it does not fill the column, so the
        // marks after it stay beside the text however wide the column is.
        if processes
            && !facts.detail.is_empty()
            && !(app.is_some_and(|a| a.prefs.get("hideProcessExe", false))
                && row
                    .members()
                    .next()
                    .is_some_and(|p| p.name.as_ref() == row.detail.as_str()))
        {
            element = element.child(
                cell_text::cached_inline_text(
                    facts.detail.clone(),
                    style_epoch,
                    facts.detail_layout.clone(),
                )
                .flex_shrink(1000.)
                .min_w_0()
                .truncate()
                .text_color(p.muted),
            );
        }
        // Alerts first (not responding, a broken signature, a leak), then
        // states (efficiency mode, suspended), then what the program is
        // (administrator, 32-bit, unsigned): a mark never shrinks, so a
        // narrow column cuts the least pressing from the end.
        if processes {
            let marks = facts.marks.shown(self.cell_values.shown_marks);
            // A window that stopped responding: in amber like a leak, for how
            // long under the pointer.
            if marks.hung > 0 {
                let mark = tag(label("processes.marks.hung"), p.io.opacity(0.55), p.io);
                element = element.child(hint(mark, "hung", near.then(|| hung_hint(row, marks))));
            }
            // A signature that does not verify, and why under the pointer.
            if marks.invalid > 0 {
                let mark = tag(label("processes.marks.invalid"), p.io.opacity(0.55), p.io);
                let why = near.then(|| invalid_hint(row, marks.invalid));
                element = element.child(hint(mark, "invalid", why));
            }
            // A leak alert: the kind in amber, what it rests on under the pointer.
            if let Some(kind) = facts.leak {
                let mark = tag(
                    crate::frontend::leaks::tag_label(kind),
                    p.io.opacity(0.55),
                    p.io,
                );
                let why = near
                    .then(|| {
                        let owner = self.owner.upgrade()?;
                        let app = owner.read(cx);
                        app.row_leak(row).map(crate::frontend::leaks::describe)
                    })
                    .flatten();
                element = element.child(hint(mark, "leak", why));
            }
            let efficient = facts.efficiency_count;
            if efficient > 0 {
                let leaf = icon("LeafIcon", p.muted).size(px(12.)).flex_shrink_0();
                element = if near {
                    element.child(hint(
                        plain().flex().flex_shrink_0().child(leaf),
                        "efficiency",
                        Some(if group {
                            tr!("processes.efficiencyCount", count = efficient)
                        } else {
                            label("common.efficiencyMode")
                        }),
                    ))
                } else {
                    element.child(leaf)
                };
            }
            if facts.all_suspended {
                element =
                    element.child(tag(label("processes.suspended"), p.stroke_strong, p.muted));
            }
            if marks.elevated > 0 {
                let shield = icon("ShieldIcon", p.muted).size(px(12.)).flex_shrink_0();
                element = if near {
                    element.child(hint(
                        plain().flex().flex_shrink_0().child(shield),
                        "elevated",
                        Some(elevated_hint(group, marks.elevated)),
                    ))
                } else {
                    element.child(shield)
                };
            }
            if marks.x86 > 0 {
                let chip = mark_chip(label("processes.marks.x86"), p);
                element =
                    element.child(hint(chip, "x86", near.then(|| x86_hint(group, marks.x86))));
            }
            if marks.unsigned > 0 {
                let chip = mark_chip(label("processes.marks.unsigned"), p);
                let why = near.then(|| unsigned_hint(group, marks.unsigned));
                element = element.child(hint(chip, "unsigned", why));
            }
        }
        if self.page == Page::Startup && facts.startup_missing {
            let missing = tag(label("startup.missing.label"), p.io.opacity(0.55), p.io);
            element = element.child(hint(
                missing,
                "missing",
                near.then(|| label("startup.missing.title")),
            ));
        }
        if row.pinned {
            let pin = icon("PinIcon", p.muted).flex_shrink_0();
            // The other lists' names fill their column, and the pin marks the
            // end of it; a process name's column fits it, the pin follows.
            if !processes {
                element = element.child(plain().flex_1());
            }
            element = if near {
                element.child(hint(
                    plain().flex().flex_shrink_0().child(pin),
                    "pin",
                    Some(label("common.marks.pinned")),
                ))
            } else {
                element.child(pin)
            };
        }
        element
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CellKind, CellSpec, CellValues, Field, HintArea, NameFacts, Page, Row, Track, display_cell,
    };
    use crate::frontend::leaks::LeakAnnotations;
    use argus_core::{
        ProcessBirthMs, ProcessRow, Snapshot, WebViewInfo, services::ServiceInfo,
        startup::StartupItem,
    };
    use argus_view_logic::name_marks::Shown;
    use gpui_kit::component::{Theme, ThemeMode};
    use gpui_kit::{px, rgb};
    use gpui_test::TestAppContext;
    use std::sync::Arc;

    fn field(key: &'static str, kind: CellKind) -> Field {
        Field {
            key,
            kind,
            scale: None,
            label: String::new(),
            track: Track::Fixed(100.),
            end: true,
        }
    }

    #[test]
    fn cached_cells_survive_frames_and_follow_rows_units_and_pages() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::default());
            let snap = Arc::new(Snapshot {
                processes: vec![
                    ProcessRow {
                        pid: 42,
                        create_time: ProcessBirthMs(1),
                        net_received: 2048,
                        net_sent: 1024,
                        ..Default::default()
                    },
                    ProcessRow::default(),
                ],
                ..Default::default()
            });
            let rows = Arc::new(vec![Row::process(
                &snap,
                0,
                "42:1".into(),
                String::new(),
                String::new(),
            )]);
            let leaks = Arc::new(LeakAnnotations::default());
            let field = field("net", CellKind::NetworkRate);
            let mut cache = CellValues::default();
            cache.configure(&rows, Page::Processes, false, &leaks, Shown::default(), cx);
            let original = cache.get(0, &rows[0], &field).clone();
            cache.prepare_name(0, &rows[0], None);
            cache.configure(
                &rows.clone(),
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            assert_eq!(cache.value_count(), 1);
            assert_eq!(cache.name_count(), 1);
            // A hit must not consult the supplied row, even for tone or heat.
            let empty = Row::process(&snap, 1, "0:0".into(), String::new(), String::new());
            assert_eq!(cache.get(0, &empty, &field), &original);
            let pool = cache.shape_pool.clone();
            let _ = cache.get_column(1, 0, &empty, &field).cell(pool);
            assert_eq!(cache.get_column(1, 0, &empty, &field), &original);

            cache.configure(&rows, Page::Processes, true, &leaks, Shown::default(), cx);
            assert_eq!(cache.value_count(), 0);
            assert_eq!(cache.name_count(), 1);
            assert_eq!(
                cache.get(0, &rows[0], &field).text,
                display_cell(&rows[0], &field, true)
            );

            cache.configure(&rows, Page::Network, true, &leaks, Shown::default(), cx);
            assert_eq!(cache.value_count(), 0);
            assert!(cache.get(0, &rows[0], &field).background.is_none());
            assert!(original.background.is_some());

            // A new allocation at the same row index/key replaces every fact.
            let replacement = Arc::new(vec![empty]);
            cache.configure(
                &replacement,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            assert_eq!(cache.value_count(), 0);
            assert_eq!(cache.name_count(), 0);
            assert_ne!(cache.get(0, &replacement[0], &field), &original);

            // Large row sets shrink back down when replaced by small lists or released.
            let large_snap = Arc::new(Snapshot {
                processes: (0..256)
                    .map(|pid| ProcessRow {
                        pid,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            });
            let large_rows = Arc::new(
                (0..256)
                    .map(|idx| {
                        Row::process(
                            &large_snap,
                            idx,
                            format!("{idx}:0"),
                            String::new(),
                            String::new(),
                        )
                    })
                    .collect::<Vec<_>>(),
            );
            cache.configure(
                &large_rows,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            cache.get_column(1, 255, &large_rows[255], &field);
            cache.prepare_name(255, &large_rows[255], None);
            assert!(cache.names.capacity() >= 256);
            cache.configure(
                &replacement,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            assert!(cache.names.capacity() < 256);
            cache.release();
            assert_eq!(cache.columns.capacity(), 0);
            assert_eq!(cache.names.capacity(), 0);
        });
    }

    #[test]
    fn header_preparation_invalidates_styles_without_configuring_rows() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::default());
            let snap = Arc::new(Snapshot {
                processes: vec![ProcessRow {
                    pid: 42,
                    cpu: 15.0,
                    ..Default::default()
                }],
                ..Default::default()
            });
            let rows = Arc::new(vec![Row::process(
                &snap,
                0,
                "42:0".into(),
                String::new(),
                String::new(),
            )]);
            let leaks = Arc::new(LeakAnnotations::default());
            let field = field("cpu", CellKind::Percent);
            let mut cache = CellValues::default();
            cache.configure(&rows, Page::Processes, false, &leaks, Shown::default(), cx);
            cache.prepare_name(0, &rows[0], None);
            for change in 0..7 {
                cache.get(0, &rows[0], &field);
                cache.prepare(cx);
                assert_eq!(cache.value_count(), 1);
                match change {
                    0 => Theme::global_mut(cx).colors.primary = rgb(0x765432).into(),
                    1 => Theme::global_mut(cx).mode = ThemeMode::Dark,
                    2 => Theme::global_mut(cx).font_size = px(20.),
                    3 => Theme::global_mut(cx).font_family = "test-family".into(),
                    4 => Theme::global_mut(cx).colors.foreground = rgb(0xabcdef).into(),
                    // Simulate cached metadata from another font scale/locale
                    // without changing process-wide locale or font settings.
                    5 => cache.style.as_mut().unwrap().key.small_font = px(99.),
                    _ => {
                        // Never the revision of the texts shown.
                        cache.style.as_mut().unwrap().key.language = Default::default();
                    }
                }
                cache.prepare(cx);
                assert_eq!(cache.value_count(), 0);
                assert_eq!(cache.name_count(), 1);
                assert_eq!(cache.style().key.font_size, Theme::global(cx).font_size);
            }
        });
    }

    #[test]
    fn display_specs_keep_idle_pending_heading_and_text_styles() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::default());
            let mut cache = CellValues::default();
            cache.prepare(cx);
            let style = cache.style();
            let leaks = LeakAnnotations::default();
            let cpu = field("cpu", CellKind::Percent);
            for (reading, dim) in [(0f32, true), (0.049, true), (0.05, false), (19., false)] {
                for stale in [false, true] {
                    let snap = Arc::new(Snapshot {
                        processes: vec![ProcessRow {
                            cpu: reading,
                            stale,
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                    let row = Row::process(&snap, 0, "0:0".into(), String::new(), String::new());
                    let spec = CellSpec::of(&row, &cpu, false, true, style, &leaks);
                    assert_eq!(spec.color, (dim || stale).then_some(style.palette.faint));
                    assert!(spec.background.is_some());
                    assert!(spec.end && !spec.truncate);
                    assert_eq!(spec.hint_area, HintArea::Whole);
                    assert_eq!(spec.text, display_cell(&row, &cpu, false));
                }
            }
            let heading_snap = Arc::new(Snapshot {
                processes: vec![ProcessRow {
                    private_ws: 4096,
                    ..Default::default()
                }],
                ..Default::default()
            });
            let mut heading = Row::section(&heading_snap, vec![0], "apps", String::new());
            let memory = field("mem", CellKind::Memory);
            for expanded in [false, true] {
                heading.expanded = expanded;
                let spec = CellSpec::of(&heading, &memory, false, true, style, &leaks);
                assert_eq!(spec.color, expanded.then_some(style.palette.muted));
                for field in [
                    &cpu,
                    &field("diskRead", CellKind::Rate),
                    &field("net", CellKind::NetworkRate),
                ] {
                    let idle_or_missing = CellSpec::of(&heading, field, false, true, style, &leaks);
                    assert_eq!(idle_or_missing.color, Some(style.palette.faint));
                }
                assert_eq!(spec.font_size, style.key.small_font);
                assert!(spec.background.is_none());
                assert_eq!(spec.hint_area, HintArea::SectionMemory);
            }
            let snap = Arc::new(Snapshot {
                processes: vec![ProcessRow {
                    pid: 42,
                    disk_read: Some(0),
                    disk_write: None,
                    path: Some("Contoso.exe".into()),
                    ..Default::default()
                }],
                ..Default::default()
            });
            let row = Row::process(&snap, 0, "42:0".into(), String::new(), String::new());
            let spec =
                |key, kind| CellSpec::of(&row, &field(key, kind), false, true, style, &leaks);
            assert_eq!(spec("pid", CellKind::Pid).color, None);
            assert_eq!(
                spec("path", CellKind::ProcessText).color,
                Some(style.palette.muted)
            );
            let idle = spec("diskRead", CellKind::Rate);
            let missing = spec("diskWrite", CellKind::Rate);
            assert_eq!(idle.color, Some(style.palette.faint));
            assert_eq!(missing.color, Some(style.palette.faint));
            assert!(idle.background.is_some() && missing.background.is_none());
        });
    }

    #[test]
    fn list_fields_keep_identity_and_state_readable_next_to_descriptions() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::default());
            let mut cache = CellValues::default();
            cache.prepare(cx);
            let style = cache.style();
            let leaks = LeakAnnotations::default();
            let spec = |row: &Row, page, key: &str| {
                let fields = super::fields(page, Default::default(), 1024.);
                let column = fields.iter().find(|column| column.key == key).unwrap();
                CellSpec::of(row, column, false, false, style, &leaks)
            };
            let conn = Row::connection(
                Arc::new(argus_core::connections::Connection {
                    pid: 42,
                    local_address: "192.0.2.10".into(),
                    local_port: 50123,
                    remote_address: Some("203.0.113.1".into()),
                    remote_port: Some(443),
                    ..Default::default()
                }),
                "item".into(),
                String::new(),
            );
            for key in ["localAddress", "localPort", "remoteAddress", "remotePort"] {
                let endpoint = spec(&conn, Page::Network, key);
                assert_eq!(endpoint.font_family.as_ref(), Some(&style.key.mono_font));
                assert!(endpoint.truncate && !endpoint.text.is_empty());
                assert_eq!(endpoint.color, None);
                assert_eq!(endpoint.hint_area, HintArea::Text);
            }
            assert_eq!(spec(&conn, Page::Network, "pid").color, None);
            let item = Row::startup(
                Arc::new(StartupItem {
                    enabled: false,
                    location: "userTask",
                    triggers: vec!["logon"],
                    command: "Contoso.exe".into(),
                    publisher: Some("Contoso".into()),
                    ..Default::default()
                }),
                "item".into(),
                String::new(),
            );
            for key in ["publisher", "enabled", "location", "user", "trigger"] {
                assert_eq!(spec(&item, Page::Startup, key).color, None);
            }
            let command = spec(&item, Page::Startup, "command");
            assert_eq!(command.font_family.as_ref(), Some(&style.key.mono_font));
            assert_eq!(command.color, Some(style.palette.muted));
            let manual = Row::service(
                Arc::new(ServiceInfo {
                    name: "Contoso".into(),
                    pid: 42,
                    start_type: Some("manual"),
                    description: Some("Contoso".into()),
                    ..Default::default()
                }),
                "svc".into(),
                String::new(),
            );
            for key in ["name", "pid", "startType"] {
                assert_eq!(spec(&manual, Page::Services, key).color, None);
            }
            assert_eq!(
                spec(&manual, Page::Services, "description").color,
                Some(style.palette.muted)
            );
            let svc = Row::service(
                Arc::new(ServiceInfo {
                    start_type: Some("disabled"),
                    ..Default::default()
                }),
                "svc".into(),
                String::new(),
            );
            let start = CellSpec::of(
                &svc,
                &field("startType", CellKind::StartType),
                false,
                false,
                style,
                &leaks,
            );
            assert_eq!(start.color, Some(style.palette.io));
            assert_eq!(start.hint_area, HintArea::None);
        });
    }

    #[test]
    fn name_facts_preserve_representative_group_and_startup_distinctions() {
        let leaks = LeakAnnotations::default();
        let group_snap = Arc::new(Snapshot {
            processes: vec![
                ProcessRow {
                    icon: Some(7),
                    web_view: Some(Arc::new(WebViewInfo {
                        host_icon: Some(11),
                        ..Default::default()
                    })),
                    suspended: true,
                    ..Default::default()
                },
                ProcessRow {
                    efficiency: true,
                    suspended: false,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let row = Row::process_group(
            &group_snap,
            vec![0, 1],
            crate::frontend::model::GroupKind::App,
            "g:app".into(),
            String::new(),
            String::new(),
        );
        let facts = NameFacts::of(&row, &leaks, None, None);
        assert_eq!(facts.icon_id, Some(11));
        assert_eq!(facts.efficiency_count, 1);
        assert!(facts.suspended && !facts.all_suspended && !facts.kernel);
        assert_eq!(facts.members, 2);
        assert_eq!(facts.member_count, "2");

        let mut p_only = group_snap.processes[0].clone();
        p_only.web_view = None;
        let single_snap = Arc::new(Snapshot {
            processes: vec![p_only],
            ..Default::default()
        });
        let single = Row::process(&single_snap, 0, "0:0".into(), String::new(), String::new());
        assert_eq!(NameFacts::of(&single, &leaks, None, None).icon_id, Some(7));
        assert!(NameFacts::of(&single, &leaks, None, None).kernel);
        assert!(NameFacts::of(&single, &leaks, None, None).all_suspended);

        let mut pending = single_snap.processes[0].clone();
        pending.counters_pending = true;
        let pending_snap = Arc::new(Snapshot {
            processes: vec![pending],
            ..Default::default()
        });
        let pending_row =
            Row::process(&pending_snap, 0, "0:0".into(), String::new(), String::new());
        assert!(!NameFacts::of(&pending_row, &leaks, None, None).kernel);

        let item = Row::startup(
            Arc::new(StartupItem {
                path: Some("missing.exe".into()),
                exists: false,
                enabled: false,
                ..Default::default()
            }),
            "item".into(),
            String::new(),
        );
        let facts = NameFacts::of(&item, &leaks, None, None);
        assert!(facts.startup_missing && facts.all_suspended);
        assert_eq!(facts.entry_count, "null");
    }

    #[test]
    fn stationary_and_reordered_rows_reuse_name_strings_without_rebuilding_hashmap() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::default());
            let leaks = Arc::new(LeakAnnotations::default());
            let snap_a = Arc::new(Snapshot {
                processes: vec![
                    ProcessRow {
                        pid: 10,
                        create_time: ProcessBirthMs(1),
                        efficiency: false,
                        ..Default::default()
                    },
                    ProcessRow {
                        pid: 20,
                        create_time: ProcessBirthMs(2),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            });
            let title_0 = "Contoso Diagnostic Host Service Process";
            let title_1 = "Contoso Telemetry Aggregation Worker";
            let detail_0 = "C:\\Program Files\\Contoso\\AlphaServiceHost.exe";
            let detail_1 = "C:\\Program Files\\Contoso\\BetaTelemetryWorker.exe";
            let rows_a = Arc::new(vec![
                Row::process(&snap_a, 0, "10:1".into(), title_0.into(), detail_0.into()),
                Row::process(&snap_a, 1, "20:2".into(), title_1.into(), detail_1.into()),
            ]);
            let mut cache = CellValues::default();
            cache.configure(
                &rows_a,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            let (title_ptr_0, detail_ptr_0, layout_0) = {
                let f = cache.prepare_name(0, &rows_a[0], None);
                (f.title.as_ptr(), f.detail.as_ptr(), f.title_layout.clone())
            };
            let (title_ptr_1, layout_1) = {
                let f = cache.prepare_name(1, &rows_a[1], None);
                (f.title.as_ptr(), f.title_layout.clone())
            };

            // Next stationary sample at identical indices: `prev_names_by_key` stays
            // empty while `SharedString` allocations and layouts are reused in place,
            // and scalar facts (`efficiency_count`) refresh from the new snapshot.
            let snap_b = Arc::new(Snapshot {
                processes: vec![
                    ProcessRow {
                        pid: 10,
                        create_time: ProcessBirthMs(1),
                        efficiency: true,
                        ..Default::default()
                    },
                    ProcessRow {
                        pid: 20,
                        create_time: ProcessBirthMs(2),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            });
            let rows_b = Arc::new(vec![
                Row::process(&snap_b, 0, "10:1".into(), title_0.into(), detail_0.into()),
                Row::process(&snap_b, 1, "20:2".into(), title_1.into(), detail_1.into()),
            ]);
            cache.configure(
                &rows_b,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            assert!(cache.prev_names_by_key.is_empty());
            let refreshed = cache.prepare_name(0, &rows_b[0], None);
            assert_eq!(refreshed.title.as_ptr(), title_ptr_0);
            assert_eq!(refreshed.detail.as_ptr(), detail_ptr_0);
            assert!(refreshed.title_layout.ptr_eq(&layout_0));
            assert_eq!(refreshed.efficiency_count, 1);
            let _ = cache.prepare_name(1, &rows_b[1], None);

            // Reordered rows fall back to `prev_names_by_key` and still reuse allocations.
            let rows_swapped = Arc::new(vec![
                Row::process(&snap_b, 1, "20:2".into(), title_1.into(), detail_1.into()),
                Row::process(&snap_b, 0, "10:1".into(), title_0.into(), detail_0.into()),
            ]);
            cache.configure(
                &rows_swapped,
                Page::Processes,
                false,
                &leaks,
                Shown::default(),
                cx,
            );
            assert_eq!(cache.prev_names_by_key.len(), 2);
            let swapped_0 = cache.prepare_name(0, &rows_swapped[0], None);
            assert_eq!(swapped_0.title.as_ptr(), title_ptr_1);
            assert!(swapped_0.title_layout.ptr_eq(&layout_1));
            let swapped_1 = cache.prepare_name(1, &rows_swapped[1], None);
            assert_eq!(swapped_1.title.as_ptr(), title_ptr_0);
            assert!(swapped_1.title_layout.ptr_eq(&layout_0));
            assert!(cache.prev_names_by_key.is_empty());
        });
    }
}
