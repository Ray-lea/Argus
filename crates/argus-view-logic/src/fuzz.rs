//! Fuzz targets of the interface's logic: saved preferences, typed text, and
//! layouts and formats given any reading.
use argus_core::Snapshot;
use argus_core::actions::CoreLimits;
use argus_core::hardware::{
    BatteryStats, CpuInfo, CpuThread, DiskStats, GpuStats, L3Cache, NicStats,
};
use argus_core::monitors::{DeskColumns, DesktopMonitor, Reading, TaskbarMonitor, Thresholds};
use argus_fuzz::{Fuzz, Source};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

struct Memory(BTreeMap<String, Value>);
impl crate::prefs::PreferenceStore for Memory {
    fn load(&self) -> std::io::Result<BTreeMap<String, Value>> {
        Ok(self.0.clone())
    }
    fn apply(&self, _: Vec<(String, Option<Value>)>) -> std::io::Result<()> {
        Ok(())
    }
}

/// What an edited, damaged or future preference file holds.
#[test]
fn fuzz_view_preferences() {
    let columns: Vec<&str> = [
        "name", "cpu", "memory", "disk", "network", "gpu", "pid", "user",
    ]
    .into();
    let seeds = [
        json!({"migrations": 0, "overviewTipsExpanded": false, "historyRange": "1h",
            "columns": {"selected": columns, "order": columns, "widths": {"name": 240.0, "cpu": 80}}}),
        json!({"migrations": 2, "columns": {"selected": ["name", "name"], "order": ["pid", "name"], "widths": {}}}),
        json!({"columns": ["cpu", "gpu"], "migrations": 99}),
    ];
    Fuzz::new("view-preferences", seeds.map(|s| s.to_string()))
        .json()
        .words(&[
            "selected",
            "order",
            "widths",
            "name",
            "cpu",
            "1e308",
            "-1",
            "null",
            "migrations",
        ])
        .run(|input| {
            let Ok(values) = serde_json::from_slice::<BTreeMap<String, Value>>(input) else {
                return;
            };
            let parsed: Vec<Value> = values.values().cloned().collect();
            let mut prefs = crate::prefs::Prefs::with_store(Arc::new(Memory(values)));
            prefs.migrate();
            black_box(crate::visibility::Rules::load(&prefs));
            let loaded = crate::columns::Preferences::load(&prefs);
            for value in parsed.iter().chain([&json!(null)]) {
                let mut columns = crate::columns::Preferences::parse(value);
                columns.set_selected("gpu", true);
                columns.set_selected("name", false);
                columns.move_before("cpu", Some("name"));
                columns.move_before("gpu", None);
                let selected = columns.ordered_selected().len();
                assert!(selected <= 512, "{selected} columns");
                for key in columns.ordered_selected() {
                    if let Some(width) = columns.set_width(key) {
                        assert!(width.is_finite() && width >= 0., "{key} {width}");
                    }
                }
                let _ = crate::model::TypeGrouping::parse(value);
                let _ = crate::model::UserGrouping::parse(value);
            }
            black_box(loaded.needs_extra_counters());
        });
}

/// What is typed into a search box, a number field or the processor picker.
#[test]
fn fuzz_view_text() {
    use crate::regional::{NumberFormat, digits_with, group, numeric_with, parse_decimal};
    let styles = [
        NumberFormat::default(),
        NumberFormat {
            decimal: ",".into(),
            separator: "\u{202f}".into(),
            groups: vec![3, 2, 0],
        },
        NumberFormat {
            decimal: "·".into(),
            separator: String::new(),
            groups: vec![],
        },
        NumberFormat {
            decimal: ".".into(),
            separator: "'".into(),
            groups: vec![9, 9],
        },
        NumberFormat {
            decimal: ".".into(),
            separator: ",".into(),
            groups: vec![0, 3],
        },
    ];
    let layout = processors(&mut Source::new(&[2, 0, 16, 0, 1, 1, 64, 0]));
    Fuzz::new(
        "view-text",
        [
            "0-3, 8,10-12",
            "1 234,5",
            "-1,234,567.891",
            "browser user:contoso pid:4",
            "#1F9D55",
            "disk.temperature@S1",
            "e\u{301}é ﬁ İ ß",
            "18446744073709551615",
            "０１２．５",
        ],
    )
    .words(&[
        "-",
        ",",
        "0",
        "18446744073709551616",
        "４",
        "：",
        "\u{301}",
        "\u{202e}",
        "ß",
        "İ",
        "@",
        "é",
    ])
    .run(|input| {
        let text = String::from_utf8_lossy(input).into_owned();
        for count in [0, 1, 16, 64, 1024] {
            if let Ok(numbers) = crate::cores::parse_ranges(&text, count) {
                assert!(numbers.iter().all(|n| *n < count));
                assert_eq!(
                    crate::cores::parse_ranges(&crate::cores::ranges(&numbers), count).ok(),
                    Some(numbers)
                );
            }
        }
        if let Some(layout) = &layout {
            let mut picker = crate::cores::Picker::new(layout.clone(), None);
            let _ = picker.set_text(&text);
            picker.invert();
            black_box((picker.text(), picker.change()));
        }
        for style in &styles {
            black_box(group(&text, &style.separator, &style.groups));
            black_box(digits_with(&text, style));
            black_box(numeric_with(text.clone(), style));
        }
        if let Some(value) = parse_decimal(&text) {
            assert!(value.is_finite());
            for digits in [0, 1, 3] {
                black_box(crate::regional::decimal_with(value, digits, &styles[1]));
            }
        }
        let folded = crate::search_fold::fold(&text);
        crate::search_fold::contains(&folded, &text);
        let query = crate::search_fold::Query::parse(&text);
        for hay in ["browser.exe", "", &text] {
            black_box((
                query.finds(&crate::search_fold::fold(hay)),
                query.finds_text(hay),
            ));
        }
        black_box((query.finds_pid(u32::MAX), query.finds_number(u64::MAX)));
        crate::search_fold::pid_starts_with(1234, &text);
        let tokens = crate::section_search::parse_query(&text);
        crate::section_search::card_matches(&tokens, &text, std::slice::from_ref(&text));
        crate::type_ahead::initial(&text);
        crate::rules::program_name(&text);
        crate::report_text::one_line(&text);
        crate::monitor_projection::pieces(&text);
        crate::monitor_projection::gpu_name(&text);
        crate::monitor_projection::absent_name(&text);
        let _ = crate::visibility::normalize(&text);
        if let Some(reading) = Reading::parse(&text) {
            assert_eq!(Reading::parse(&reading.text()), Some(reading));
        }
        argus_core::monitors::parse_hex_color(&text);
        argus_core::monitors::normalize_hex_color(&text);
        argus_core::monitors::taskbar_name(&text);
        argus_core::monitors::font_family(&text);
        crate::model::split_scope(&text);
        crate::columns::matching("process", &text);
    });
}

fn processors(s: &mut Source) -> Option<crate::cores::Layout> {
    let mut cpu = CpuInfo::default();
    let groups = 1 + s.below(4) as u16;
    let cores = s.below(300) as u32;
    for core in 0..cores {
        for _ in 0..1 + s.below(3) {
            let number = cpu.threads.len();
            let kind = s.u8() % 4;
            cpu.threads.push(CpuThread {
                group: if s.u8() == 0 {
                    s.u32() as u16
                } else {
                    (number / 64) as u16 % groups
                },
                processor: if s.u8() == 0 {
                    s.u8()
                } else {
                    (number % 64) as u8
                },
                core: if s.u8() == 0 { s.u32() } else { core },
                efficient: kind > 1,
                low_power: kind == 3,
                l3: s.option(|s| {
                    if s.u8() == 0 {
                        s.u32() as u16
                    } else {
                        s.u8() as u16 % 4
                    }
                }),
            });
        }
    }
    cpu.l3_caches = s.list(6, |s| L3Cache {
        bytes: s.u64(),
        ccd: s.bool(),
    });
    crate::cores::Layout::of(&cpu)
}

/// Any processor the system may report, and any limits a process may have.
#[test]
fn fuzz_view_processors() {
    use crate::cores::{Picker, Step};
    Fuzz::values("view-processors").run(|input| {
        let mut s = Source::new(input);
        let limits = s.option(|s| CoreLimits {
            sets: processor_set(s),
            affinity: processor_set(s),
        });
        let Some(layout) = processors(&mut s) else {
            return;
        };
        black_box((
            layout.shelves(),
            layout.menu_presets(),
            layout.presets(),
            layout.groups(),
        ));
        for step in [
            Step::Back,
            Step::Forward,
            Step::Up,
            Step::Down,
            Step::First,
            Step::Last,
        ] {
            for core in 0..layout.cores.len() {
                assert!(layout.step(core, step) < layout.cores.len());
            }
        }
        if let Some(limits) = &limits {
            black_box(layout.effective(limits));
        }
        let mut picker = Picker::new(layout.clone(), limits);
        for preset in layout.presets() {
            picker.apply_preset(&preset);
            assert!(picker.is_preset(&preset) || picker.numbers().is_empty() || picker.single());
        }
        picker.set_single(true);
        picker.invert();
        for block in 0..layout.blocks.len() {
            picker.toggle_block(block);
            black_box(picker.block_extent(block));
        }
        for core in 0..layout.cores.len().min(8) {
            picker.paint_core(core, s.bool());
        }
        black_box((
            picker.text(),
            picker.change(),
            picker.counts(),
            picker.other_limit(),
        ));
        picker.reset();
    });
}

fn processor_set(s: &mut Source) -> argus_core::actions::Processors {
    serde_json::from_value(json!(s.list(3, |s| json!([s.u8() % 5, s.u64()])))).unwrap_or_default()
}

/// Sizes, windows and scales, extreme ones included.
#[test]
fn fuzz_view_layout() {
    use crate::history_series as history;
    Fuzz::values("view-layout").run(|input| {
        let mut s = Source::new(input);
        match s.u8() % 6 {
            0 => {
                let items = s.list(300, |s| crate::treemap::Item {
                    key: s.u8().to_string(),
                    weight: s.f64(),
                });
                let placed = crate::treemap::squarify(&items, *s.pick(&[0., 0.0005, 0.01, 1.]));
                // Weights are bytes and percent, far from where a sum overflows.
                if items
                    .iter()
                    .all(|item| !item.weight.is_finite() || item.weight < 1e300)
                {
                    // Rounding may move an edge, by far less than a pixel; in a
                    // strip too thin to see, by more.
                    let seen = placed.iter().map(|placed| placed.rect);
                    for rect in seen.filter(|rect| rect.w.min(rect.h) > 1e-6) {
                        let sides = [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h];
                        assert!(
                            sides.iter().all(|v| (-1e-4..=1. + 1e-4).contains(v)),
                            "{rect:?}"
                        );
                    }
                    assert!(placed.iter().map(|p| p.rect.area()).sum::<f64>() < 1. + 1e-6);
                }
            }
            1 => {
                let wide = s.list(40, Source::bool);
                let width = s.f32();
                let mut look = argus_core::monitors::DesktopMonitor::default();
                for gap in argus_core::monitors::Gap::ALL {
                    look.gaps.set(gap, s.bool().then(|| s.below(256) as u8));
                }
                let spaces = &crate::desk_spacing::Spaces::of(&look);
                let (columns, rows) = crate::desk_blocks::tile_rows(width, spaces, &wide);
                for row in &rows {
                    assert_eq!(row.iter().map(|(_, span)| span).sum::<usize>(), columns);
                }
                black_box(crate::desk_blocks::dragged_width(width, spaces));
                let widths = [DeskColumns::Full, DeskColumns::Brief, DeskColumns::Double];
                let widths = widths.map(|form| (form, s.f32()));
                crate::desk_blocks::dragged_columns(width, widths, widths[s.below(3)].0);
            }
            2 => {
                use crate::disk_health_sheet as sheet;
                // A handful of attribute groups, side by side in a window.
                let rows = s.list(8, |s| s.below(60));
                let tables = s.below(6);
                black_box((sheet::balance(&rows, tables), sheet::arrange(&rows, tables)));
                black_box(sheet::band_rows(s.below(500), tables));
                let cells = s.list(6, Source::f32);
                black_box(sheet::Sheet::fit(s.f32(), s.f32(), &cells, s.below(6)));
                black_box((sheet::time_of_day(s.u64()), sheet::sector(s.u64())));
                // The last day a date can hold.
                black_box(sheet::time_of_day(
                    253_402_300_799_000 - u64::from(s.u32()) % 90_000_000,
                ));
                black_box((
                    sheet::grouped(s.u64()),
                    sheet::raw_number(s.u64(), s.bool()),
                ));
            }
            3 => {
                // Any window the history page can be asked for.
                let day = 86_400_000i64;
                let from = s.i64() % (3_000_000 * day);
                let span = s
                    .i64()
                    .rem_euclid(1 + *s.pick(&[60_000, day, 400 * day, 40_000 * day]));
                let width = s.f32();
                history::bucket_for(span, width);
                history::min_span(span);
                let step = history::tick_step(span, width);
                let ticks = history::ticks(from, from + span, step);
                assert!(
                    ticks.iter().all(|t| (from..=from + span).contains(t)),
                    "{ticks:?}"
                );
                let shift = s.i64() % day;
                crate::regional::ticks_with_offset(s.i64(), s.i64(), s.i64(), |_| shift);
            }
            4 => {
                let (value, range) = (s.f64(), s.f64());
                for percent in [false, true] {
                    let top = history::nice_top(value, percent);
                    assert!(
                        top > 0. || !value.is_finite() || value.abs() < 1e-300,
                        "{value} {top}"
                    );
                }
                assert!((3..=5).contains(&history::rows_for(range)));
                history::zoom_between((s.f64(), s.f64()), (s.f64(), s.f64()), s.f64());
                for scale in [
                    crate::rate_scale::RateScale::Disk,
                    crate::rate_scale::RateScale::Network(s.bool()),
                ] {
                    let top = crate::rate_scale::ceiling(value, scale);
                    black_box(crate::rate_scale::label(top, scale.bits()));
                    black_box(crate::rate_scale::label(range, scale.bits()));
                }
                black_box(crate::units::link_speed(value));
                black_box((
                    crate::regional::count(value),
                    crate::regional::seconds(s.u64()),
                ));
                crate::columns::power_level(value);
                crate::columns::power_label(value);
                let values = s.list(60, |s| s.option(Source::f64));
                use crate::monitor_projection::{Scale, scaled, span};
                for scale in [
                    Scale::Percent,
                    Scale::Of(range),
                    Scale::Peak(range),
                    Scale::Span,
                ] {
                    if let Some(bounds) = span(&values, scale) {
                        black_box(scaled(&values, bounds));
                    }
                }
            }
            _ => {
                use crate::model::{CoreGrid, core_grid_columns, core_overview_grid};
                let grid = CoreGrid {
                    count: s.below(2000),
                    width: s.f32(),
                    height: s.f32(),
                    caption_width: s.f32(),
                    short_caption_width: s.f32(),
                    plot_width: s.f32(),
                    plot_height: s.f32(),
                    header_height: s.near(60.),
                    gap: s.near(24.),
                };
                black_box(core_grid_columns(&grid, s.below(80)));
                black_box(core_overview_grid(&grid));
            }
        }
    });
}

/// The points of a history answer: as a damaged day's queries return them.
#[test]
fn fuzz_view_points() {
    use crate::history_series::{Part, Points};
    fn answer(s: &mut Source) -> argus_core::history::HistorySeries {
        let near = 1_790_000_000_000i64;
        let mut at = near;
        let mut out = argus_core::history::HistorySeries {
            bucket: *s.pick(&[0, 1000, 5000, 60_000, -1]),
            settled: near + i64::from(s.u8()) * 1000,
            ..Default::default()
        };
        for _ in 0..s.below(60) {
            at += *s.pick(&[1000, 1000, 5000, 60_000, 0, 3_600_000]);
            out.ts.push(at);
            out.span.push(*s.pick(&[1000, 5000, 60_000, 0, 3_600_000]));
            if s.u8() > 8 {
                out.frame.push(at);
                out.peak.push(at);
                out.sample.push(s.bool());
            }
        }
        let n = out.ts.len();
        for key in ["cpu", "memUsed"] {
            let mut list = || {
                (0..n + s.below(3))
                    .map(|_| s.option(Source::f64))
                    .collect::<Vec<_>>()
            };
            let column = argus_core::history::Column {
                mean: list(),
                low: list(),
                high: list(),
            };
            out.series.insert(key.into(), column);
        }
        out.gaps = s.list(6, |s| {
            let from = near + i64::from(s.u8()) * 10_000;
            argus_core::history::Gap {
                from,
                to: from + i64::from(s.u8()) * 1000,
                reason: s.pick(&["sleep", "off", "?"]),
            }
        });
        out
    }
    Fuzz::values("view-points").run(|input| {
        let mut s = Source::new(input);
        let near = 1_790_000_000_000i64;
        let keys = || vec!["cpu".to_owned(), "memUsed".to_owned()];
        let (from, to) = (near, near + 3_600_000);
        let make = |s: &mut Source| Points::from_series(answer(s), from, to, 1000, near, keys());
        let mut points = make(&mut s);
        let newer = make(&mut s);
        black_box(points.spliced(&newer));
        points.merge(newer);
        let end = near + i64::from(s.u32() >> 8);
        black_box(points.until(end).ts.len());
        for part in [Part::Mean, Part::Low, Part::High] {
            black_box(points.line("cpu", part, end, |v| v));
            points.highest("cpu", part, from, end, to);
            points.lowest("memUsed", part, end, from, to);
        }
        black_box(points.band("cpu", "memUsed", end));
        for at in [from, end, to, s.i64()] {
            points.gap_at(at);
            if let Some(i) = points.index_at(at) {
                black_box((
                    points.x_time(i, end),
                    points.joins(i),
                    points.single(i),
                    points.aggregated(i),
                ));
            }
        }
        black_box(points.shown_gaps().len());
        points.trim(end);
        black_box((points.newest(), points.is_empty()));
    });
}

struct Plain;
impl crate::taskbar_layout::Fonts for Plain {
    fn width(&self, text: &str, size: i32, _: bool) -> i32 {
        text.chars().count() as i32 * size * 6 / 10
    }
    fn cap(&self, size: i32) -> f32 {
        size as f32 * 0.7
    }
}

/// A snapshot with any readings through both monitors: the values, the
/// taskbar's two layouts and the desktop blocks.
#[test]
fn fuzz_view_monitors() {
    use crate::monitor_projection as projection;
    use crate::taskbar_layout::{Look, lay_out_column, lay_out_within};
    let mut snapshot = Snapshot {
        seq: 7,
        timestamp: 1_790_000_000_000,
        ..Default::default()
    };
    snapshot.system.cpu = 42.;
    snapshot.system.mem_total = 32 << 30;
    snapshot.system.mem_used = 12 << 30;
    let hardware = &mut snapshot.hardware;
    hardware.gpus = vec![GpuStats::default(), GpuStats::default()];
    hardware.disks = vec![DiskStats::default(); 2];
    hardware.nics = vec![NicStats::default()];
    hardware.batteries = vec![BatteryStats::default()];
    let metrics: Vec<Value> = [
        "cpu",
        "memory",
        "gpu",
        "disk",
        "network",
        "cpuTemperature",
        "gpuTemperature",
        "diskTemperature",
        "battery",
        "batteryPower",
        "boardFan",
        "cpuPower",
        "gpuMemory",
    ]
    .map(Value::from)
    .into();
    let seed = json!({
        "snapshot": snapshot,
        "taskbar": TaskbarMonitor::default(),
        "desktop": DesktopMonitor::default(),
        "thresholds": Thresholds::default(),
        "metrics": metrics,
        "size": [48, 1.25, 900],
    });
    let mut wide = seed.clone();
    wide["taskbar"]["metrics"] = json!(metrics);
    wide["desktop"]["metrics"] = json!(metrics);
    wide["size"] = json!([62, 1.0, 3000]);
    Fuzz::new("view-monitors", [seed.to_string(), wide.to_string()])
        .json()
        .words(&[
            "1e308",
            "-1e308",
            "1e-320",
            "-1",
            "18446744073709551615",
            "null",
            "true",
        ])
        .longest(256 << 10)
        .run(|input| {
            let Ok(value) = serde_json::from_slice::<Value>(input) else {
                return;
            };
            let part = |name: &str| value.get(name).cloned().unwrap_or_default();
            let snapshot: Snapshot = serde_json::from_value(part("snapshot")).unwrap_or_default();
            let mut desktop: DesktopMonitor =
                serde_json::from_value(part("desktop")).unwrap_or_default();
            let taskbar: TaskbarMonitor =
                serde_json::from_value(part("taskbar")).unwrap_or_default();
            let thresholds: Thresholds =
                serde_json::from_value(part("thresholds")).unwrap_or_default();
            let thresholds = thresholds.sanitized();
            desktop.sanitize();
            let size = part("size");
            // What Windows gives: a bar's thickness, a display's scale, the room.
            let height = size[0].as_i64().unwrap_or(48).clamp(0, 2000) as i32;
            let scale = size[1].as_f64().unwrap_or(1.).clamp(1., 5.) as f32;
            let room = size[2].as_i64().unwrap_or(900).clamp(-100, 20_000) as i32;
            let mut timeline = crate::model::Timeline::new();
            timeline.push(&snapshot, 1.);
            timeline.push(&snapshot, 1.);
            let typed: Vec<Reading> = part("metrics")
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| Reading::parse(m.as_str()?))
                .collect();
            let arranged = [&taskbar.metrics, &desktop.metrics, &typed].map(|metrics| {
                projection::arrange(Some(&snapshot), &taskbar.order, metrics.clone())
            });
            let by_hand = [taskbar.readings(), desktop.readings()];
            for readings in arranged.into_iter().chain(by_hand) {
                let mut gauges = projection::gauges(
                    Some(&snapshot),
                    &readings,
                    input.len() & 1 == 0,
                    &thresholds,
                );
                let mut recent = Default::default();
                projection::write_values(
                    &mut gauges,
                    &taskbar.format.sanitized(),
                    &mut recent,
                    Some(snapshot.seq),
                );
                projection::settle(&mut Default::default(), &mut gauges, Instant::now());
                projection::caption(&mut gauges, &desktop.groups);
                black_box(projection::usual_names(&gauges, &taskbar));
                let groups = projection::taskbar_shown(&gauges, Some(&timeline), &taskbar);
                let look = Look::from(&taskbar);
                let laid = lay_out_within(&groups, height, scale, look, &Plain, None, room);
                assert!(laid.width >= 0 && laid.width < 1 << 20, "{}", laid.width);
                lay_out_column(&groups, height, scale, look, &Plain, None, room);
                black_box(crate::desk_blocks::blocks(
                    &gauges,
                    Some(&timeline),
                    &desktop,
                ));
                projection::grouped(&gauges, &desktop.groups);
            }
            for key in ["cpu", "gpu", "disk", "network"] {
                for percent in [false, true] {
                    black_box((key, percent));
                }
            }
            black_box(crate::model::tree_parents(&snapshot.processes));
        });
}
