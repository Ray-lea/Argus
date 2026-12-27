//! The lanes' tooltip: the moment or bucket under the pointer, the lane's
//! readings there, and what made them, by what the reading is made of
//! (`TipList`): the processes busiest by the reading's share of each, the
//! programs with the most processes for the process count, or nothing.
use super::*;

/// The processes the lanes' tooltip lists; it keeps their rows while fewer
/// are known, so that it keeps its height.
const TIP_PROCESSES: usize = 5;
/// The lanes' tooltip: its width, fixed so that it keeps its size and place
/// as the pointer passes readings and process names of other lengths; how
/// far it sits from the pointer; and the room it keeps from the window's edges.
const TIP_WIDTH: f32 = 300.;
const TIP_GAP: f32 = 14.;
const TIP_MARGIN: f32 = 8.;

/// What a lane's tooltip lists under its readings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TipList {
    /// The processes busiest by the reading's share of each
    /// (`table::process_value`).
    Processes(&'static str),
    /// The programs with the most processes (the process count).
    Programs,
    /// Nothing: no reading of each process adds up to it (a battery's
    /// charge, a temperature).
    #[default]
    Nothing,
}

/// What the tooltip's list was answered with for its point.
#[derive(Clone)]
pub(super) enum TipAnswer {
    /// The frame of a moment.
    Frame(Rc<argus_core::history::HistoryFrame>),
    /// The range table over a bucket.
    Table(Rc<argus_core::history::HistoryTable>),
    /// No frame is recorded there.
    Nothing,
}

/// The sampling cadence a sample `span` after the one before it shows, to
/// the half second, so that a sampler waking a little early or late reads
/// as its cadence: 1 s, or a background one of 5 s.
fn cadence_ms(span: i64) -> u64 {
    ((span as f64 / 500.).round() as u64).max(1) * 500
}

/// What the tooltip calls one sample: a per-second reading, or one taken
/// every so many seconds (minimized or in the tray, say).
fn sample_kind(span: i64) -> String {
    match cadence_ms(span) {
        1000 => label("history.tip.second"),
        ms => tr!("history.tip.every", seconds = crate::regional::seconds(ms)),
    }
}

impl TipAnswer {
    /// The processes the tooltip lists, busiest by `key` first: the point's
    /// under the pointer, or while they are asked for, the last point's. The
    /// list keeps its rows as the pointer moves, rather than emptying for a
    /// moment at every point.
    ///
    /// For an adapter's lane (`adapter`), by each process's use of that
    /// adapter; where some of it was recorded without its adapter, by the
    /// use of any adapter instead, which the second value says.
    fn ranking(&self, key: &str, adapter: Option<&str>) -> (Vec<(String, f64)>, bool) {
        let (processes, seconds): (Vec<&dyn table::Recorded>, _) = match self {
            TipAnswer::Frame(frame) => (
                frame
                    .processes
                    .iter()
                    .map(|p| p as &dyn table::Recorded)
                    .collect(),
                None,
            ),
            // A range answer holds totals over the time recorded.
            TipAnswer::Table(table) => (
                table
                    .processes
                    .iter()
                    .map(|p| p as &dyn table::Recorded)
                    .collect(),
                Some(table.recorded as f64 / 1000.),
            ),
            TipAnswer::Nothing => (Vec::new(), None),
        };
        let by_adapter = adapter.filter(|id| {
            id.starts_with("npu.") || processes.iter().all(|process| process.gpu_on(id).is_some())
        });
        let mut by_name: Vec<(String, f64)> = Vec::new();
        for process in processes {
            let value = match by_adapter {
                Some(id) => process.gpu_on(id),
                None => table::process_value(process, key, seconds),
            };
            let Some(value) = value else {
                continue;
            };
            let name = process.name();
            match by_name
                .iter_mut()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                Some((_, sum)) => *sum += value,
                None => by_name.push((name.to_owned(), value)),
            }
        }
        by_name.retain(|(_, v)| *v > 0.);
        by_name.sort_by(|a, b| b.1.total_cmp(&a.1));
        by_name.truncate(TIP_PROCESSES);
        (by_name, adapter.is_some() && by_adapter.is_none())
    }
}

impl Desktop {
    /// Asks for the processes of the point under the pointer: its frame, or for
    /// a bucket the range table over it.
    pub(super) fn history_ask_tip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hover) = self.perf.history.hover else {
            return;
        };
        let Some(points) = self.perf.history.points.as_ref() else {
            return;
        };
        let Some(index) = points.index_at(hover.at) else {
            return;
        };
        let point = (points.ts[index], points.span[index]);
        let Some(reading) = self
            .perf
            .history
            .lanes
            .iter()
            .find(|l| l.id == hover.lane)
            .and_then(|lane| self.history_reading(&lane.reading))
        else {
            return;
        };
        let (list, trend) = (reading.tip, reading.trend);
        // Buckets use a range table, except when the list counts processes by program.
        let frame_of = point.1 <= FRAME || points.single(index) || list == TipList::Programs;
        let frame = points.frame[index];
        let Some(generation) = self.perf.history.request_tip(point, list) else {
            return;
        };
        if list == TipList::Nothing {
            return;
        }
        if self.options.fixture.is_some() {
            // A fixture holds one frame and one range table.
            let given = &self.held.history_given;
            let answer = if frame_of {
                match &given.frame {
                    Heard::NotYet => None,
                    Heard::Nothing => Some(TipAnswer::Nothing),
                    Heard::Told(frame) => Some(TipAnswer::Frame(frame.clone())),
                }
            } else {
                given
                    .table
                    .as_ref()
                    .map(|given| TipAnswer::Table(given.table.clone()))
            };
            self.perf.history.tip = answer.map(|answer| (point, answer));
            return;
        }
        if frame_of {
            let ts = if frame > 0 { frame } else { point.0 };
            self.request(
                crate::app_command::AppCommand::HistoryFrame { ts },
                Some(Answer::HistoryTip),
                crate::app_command::RequestMeta {
                    history_tip: Some(point),
                    generation: Some(generation),
                    ..Default::default()
                },
                window,
                cx,
            );
        } else {
            // Only the totals are used. A tooltip column such as gpuMem
            // need not be a supported trend key.
            self.request(
                crate::app_command::AppCommand::HistoryTable {
                    from: point.0,
                    to: point.0 + point.1,
                    trend: trend.to_owned(),
                    points: 0,
                },
                Some(Answer::HistoryTip),
                crate::app_command::RequestMeta {
                    history_tip: Some(point),
                    generation: Some(generation),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
    }

    /// The card by the pointer: when, the lane's readings then, or why nothing
    /// was recorded.
    pub(super) fn history_tip(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let hover = self.perf.history.hover?;
        if self.perf.history.drag.is_some() {
            return None;
        }
        let points = self.perf.history.points.as_ref()?;
        let lane = self
            .perf
            .history
            .lanes
            .iter()
            .find(|l| l.id == hover.lane)?;
        let mut rows: Vec<AnyElement> = Vec::new();
        let head = |time: String, kind: Option<String>| {
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(div().font_weight(theme::LABEL_WEIGHT).child(time))
                .when_some(kind, |d, kind| {
                    d.child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(kind),
                    )
                })
                .into_any_element()
        };
        let bits = self.history_bits();
        match points.index_at(hover.at) {
            None => {
                let gap = points.gap_at(hover.at);
                let offsets = self.history_offsets_differ();
                rows.push(head(
                    with_offset(moment_label(hover.at, false), hover.at, offsets),
                    None,
                ));
                rows.push(
                    div()
                        .text_color(p.muted)
                        .child(match gap {
                            Some(gap) => tr!("history.gap.tip", reason = label(gap.reason.key())),
                            None => label("history.noRecordAt"),
                        })
                        .into_any_element(),
                );
            }
            Some(index) => {
                let start = points.ts[index];
                let length = points.span[index];
                let (time, kind, split) = if points.single(index) {
                    let cadence = self.perf.history.run.is_none_or(|run| start != run.first);
                    (
                        moment_label(start, true),
                        cadence.then(|| sample_kind(length)),
                        false,
                    )
                } else if length <= FRAME && self.perf.history.source == Source::System {
                    (
                        moment_label(start, true),
                        Some(label(if length < FRAME {
                            "history.tip.second"
                        } else {
                            "history.tip.frame"
                        })),
                        false,
                    )
                } else {
                    let (time, split) = span_label(start, start + length, length < MINUTE);
                    (time, Some(label("history.tip.average")), split)
                };
                // A span across the change of the offset gives each end its
                // own (`span_label`); other times carry the start's while
                // the chart spans such a change.
                rows.push(head(
                    with_offset(time, start, self.history_offsets_differ() && !split),
                    kind,
                ));
                let primary = self.history_reading(&lane.reading);
                let overlay = lane
                    .overlay
                    .as_deref()
                    .and_then(|id| self.history_reading(id));
                for reading in [primary, overlay].into_iter().flatten() {
                    let value = reading
                        .value(points, index)
                        .map(|v| reading.format(v, bits))
                        .unwrap_or_else(|| label("format.missing"));
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(8.))
                                    .flex_shrink_0()
                                    .rounded(px(2.))
                                    .bg(reading.color),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(reading.long.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .font_features(theme::tabular())
                                    .child(value),
                            )
                            .into_any_element(),
                    );
                    if let (Some((a, b)), Some((na, nb))) =
                        (reading.part_values(points, index), &reading.parts)
                    {
                        rows.push(
                            div()
                                .pl(px(16.))
                                .truncate()
                                .text_size(theme::font(11.))
                                .text_color(p.faint)
                                .child(format!(
                                    "{na} {} · {nb} {}",
                                    reading.format(a, bits),
                                    reading.format(b, bits)
                                ))
                                .into_any_element(),
                        );
                    }
                    if points.aggregated(index)
                        && let Some(peak) = reading.peak_value(points, index)
                    {
                        rows.push(
                            div()
                                .pl(px(16.))
                                .truncate()
                                .text_size(theme::font(11.))
                                .text_color(p.faint)
                                .child(tr!(
                                    "history.metric.peak",
                                    value = reading.format(peak, bits)
                                ))
                                .into_any_element(),
                        );
                    }
                }
                // Under the readings, what made them: the processes busiest by
                // the lane's reading (the frame's, or the bucket's averages), or
                // for the process count the programs with the most processes.
                // The rows stay while fewer are known, and a long name ends in
                // an ellipsis. Readings no process adds to list nothing.
                let live = self.snapshot.as_ref().map_or(&[][..], |s| &s.processes);
                let icon_of = |name: &str| {
                    live.iter()
                        .find(|process| process.name.eq_ignore_ascii_case(name))
                };
                let list = || {
                    div()
                        .mt(px(3.))
                        .pt(px(6.))
                        .border_t_1()
                        .border_color(p.stroke)
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                };
                let entry = |name: &str, value: String| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.process_icon(icon_of(name), 16., cx))
                        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(p.muted)
                                .font_features(theme::tabular())
                                .child(value),
                        )
                };
                let blank = || {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(16.)).flex_shrink_0())
                        .child("\u{a0}")
                };
                match primary.map_or(TipList::Nothing, |reading| reading.tip) {
                    TipList::Processes(key) => {
                        let adapter = primary.and_then(|reading| reading.adapter.as_deref());
                        let (ranked, all_adapters) = self
                            .perf
                            .history
                            .tip
                            .as_ref()
                            .map(|(_, answer)| answer.ranking(key, adapter))
                            .unwrap_or_default();
                        let mut column = list();
                        let note = match key {
                            "gpuMem" => Some("history.tip.gpuMemoryPeaks"),
                            _ if all_adapters => Some("history.tip.allGpus"),
                            _ => None,
                        };
                        if let Some(note) = note {
                            column = column.child(
                                div()
                                    .w_full()
                                    .text_size(theme::font(11.))
                                    .text_color(p.faint)
                                    .child(label(note)),
                            );
                        }
                        for slot in 0..TIP_PROCESSES {
                            column = column.child(match ranked.get(slot) {
                                Some((name, value)) => {
                                    entry(name, table::format_process(key, *value, bits))
                                }
                                None => blank(),
                            });
                        }
                        // Older frames and recordings with process GPU data off
                        // have no memory breakdown.
                        if key != "gpuMem" || !ranked.is_empty() {
                            rows.push(column.into_any_element());
                        }
                    }
                    TipList::Programs => {
                        // The latest frame answered (`history_ask_tip`): kept
                        // while the one for this point is on its way, as the
                        // processes' ranking is, so the rows do not empty and
                        // fill again with every step of the pointer.
                        let answer = match &self.perf.history.tip {
                            Some((_, TipAnswer::Frame(frame))) => Some(frame),
                            _ => None,
                        };
                        let programs: Vec<(String, u64)> = answer
                            .map(|frame| {
                                frame
                                    .programs
                                    .iter()
                                    .map(|program| (program.name.clone(), u64::from(program.count)))
                                    .collect()
                            })
                            .unwrap_or_default();
                        // A frame recorded without the counts lists nothing.
                        if answer.is_none() || !programs.is_empty() {
                            let shown = programs.len().min(TIP_PROCESSES);
                            let mut column = list();
                            for slot in 0..TIP_PROCESSES {
                                column = column.child(match programs.get(slot) {
                                    Some((name, count)) if slot < shown => {
                                        entry(name, crate::regional::count(*count as f64))
                                    }
                                    _ => blank(),
                                });
                            }
                            // The other programs, and the processes they have:
                            // a row of its own, kept while not known, so the
                            // tooltip keeps its height.
                            let rest = answer.and_then(|frame| {
                                let distinct = u64::from(frame.program_count);
                                let total = frame
                                    .system
                                    .get("processes")
                                    .copied()
                                    .flatten()
                                    .filter(|processes| processes.is_finite())
                                    .unwrap_or(0.);
                                let listed: u64 = programs[..shown].iter().map(|(_, n)| n).sum();
                                (distinct > shown as u64).then(|| {
                                    (distinct - shown as u64, (total - listed as f64).max(0.))
                                })
                            });
                            column = column.child(match rest {
                                Some((others, processes)) => div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_color(p.muted)
                                    .child(div().size(px(16.)).flex_shrink_0())
                                    .child(div().flex_1().min_w_0().truncate().child(
                                        theme::counted("history.tip.otherPrograms", others, &[]),
                                    ))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_features(theme::tabular())
                                            .child(crate::regional::count(processes)),
                                    ),
                                None => blank(),
                            });
                            rows.push(column.into_any_element());
                        }
                    }
                    TipList::Nothing => {}
                }
            }
        }
        rows.push(
            div()
                .mt(px(3.))
                .pt(px(6.))
                .border_t_1()
                .border_color(p.stroke)
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .child(label("history.tip.hint"))
                .into_any_element(),
        );
        // Beside the pointer, on its left where the right has no room: at a
        // fixed width, it turns over at one place and keeps its size.
        let flip = hover.position.x + px(TIP_GAP + TIP_WIDTH)
            > window.viewport_size().width - px(TIP_MARGIN);
        Some(
            deferred(
                anchored()
                    .anchor(if flip {
                        gpui_kit::gpui::Anchor::TopRight
                    } else {
                        gpui_kit::gpui::Anchor::TopLeft
                    })
                    .position(point(
                        if flip {
                            hover.position.x - px(TIP_GAP)
                        } else {
                            hover.position.x + px(TIP_GAP)
                        },
                        hover.position.y + px(16.),
                    ))
                    .snap_to_window_with_margin(px(TIP_MARGIN))
                    .child(
                        div()
                            .w(px(TIP_WIDTH))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.stroke_strong)
                            .bg(widgets::solid(p.tip))
                            .text_size(theme::font(12.))
                            .line_height(relative(1.4))
                            .children(rows),
                    ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::readings::{Channel, catalogue, watch_catalogue};
    use super::{TipAnswer, TipList, cadence_ms, table};
    use crate::frontend::theme::Palette;
    use argus_core::history::{FrameProcess, HistoryFrame, HistoryTable, TableProcess};
    use std::rc::Rc;

    #[test]
    fn only_matching_process_metrics_get_a_tooltip_list() {
        crate::catalog::register();
        let channels = [
            "disk.0.read",
            "disk.0.write",
            "nic.1.receive",
            "nic.1.send",
            "gpu.2.util",
            "gpu.2.dedicated",
            "gpu.2.shared",
            "gpu.2.temp",
            "gpu.2.hotspot",
            "gpu.2.memoryTemp",
            "memoryTemp",
            "gpu.2.power",
            "gpu.2.clock",
            "gpu.2.fan",
        ]
        .map(|key| Channel {
            key: key.into(),
            ..Default::default()
        });
        let palette = Palette::default();
        let readings = catalogue(&channels, &palette, None);
        let reading = |id: &str| readings.iter().find(|r| r.id == id).unwrap();
        for (id, key) in [
            ("cpu", "cpu"),
            ("memUsed", "mem"),
            ("disk", "disk"),
            ("network", "net"),
            ("gpu", "gpu"),
            ("gpu.2.util", "gpu"),
        ] {
            assert_eq!(reading(id).tip, TipList::Processes(key), "{id}");
            assert_eq!(reading(id).process_curve(), Some(key), "{id}");
        }
        assert_eq!(reading("processes").tip, TipList::Programs);
        let memory = reading("gpu.2.dedicated");
        assert_eq!(memory.tip, TipList::Processes("gpuMem"));
        assert_eq!(memory.trend, "gpu");
        assert_eq!(memory.process_curve(), None);
        assert_eq!(memory.adapter, None);
        for (id, trend) in [
            ("memCompressed", "mem"),
            ("commitUsed", "mem"),
            ("memCached", "mem"),
            ("pagedPool", "mem"),
            ("nonpagedPool", "mem"),
            ("memoryTemp", "mem"),
            ("cpuKernel", "cpu"),
            ("cpuClock", "cpu"),
            ("cpuTemp", "cpu"),
            ("cpuVoltage", "cpu"),
            ("cpuPower", "cpu"),
            ("disk.0", "disk"),
            ("nic.1", "net"),
            ("gpu.2.shared", "gpu"),
            ("gpu.2.temp", "gpu"),
            ("gpu.2.hotspot", "gpu"),
            ("gpu.2.memoryTemp", "gpu"),
            ("gpu.2.power", "gpu"),
            ("gpu.2.clock", "gpu"),
            ("gpu.2.fan", "gpu"),
        ] {
            assert_eq!(reading(id).trend, trend, "{id}");
            assert_eq!(reading(id).tip, TipList::Nothing, "{id}");
        }
        for r in watch_catalogue(&palette) {
            assert_eq!(r.tip, TipList::Nothing, "{}", r.id);
        }
    }

    #[test]
    fn dedicated_memory_ranks_recorded_peaks_in_bytes_even_for_idle_apps() {
        crate::catalog::register();
        let process = |name: &str, gpu, gpu_mem| FrameProcess {
            name: name.into(),
            gpu,
            gpu_mem,
            ..Default::default()
        };
        let frame = TipAnswer::Frame(Rc::new(HistoryFrame {
            processes: vec![
                process("Busy", 80., Some(4096)),
                process("Idle", 0., Some(3072)),
                process("IDLE", 0., Some(2048)),
                process("Unknown", 90., None),
                process("Empty", 0., Some(0)),
            ],
            ..Default::default()
        }));
        let (ranked, fallback) = frame.ranking("gpuMem", None);
        assert!(!fallback);
        assert_eq!(ranked, [("Idle".into(), 5120.), ("Busy".into(), 4096.)]);
        assert_eq!(
            table::format_process("gpuMem", 5120., false),
            crate::frontend::theme::memory(5120.)
        );
        let range = TipAnswer::Table(Rc::new(HistoryTable {
            recorded: 60_000,
            processes: vec![TableProcess {
                name: "Idle".into(),
                gpu_mem: Some(8192),
                ..Default::default()
            }],
        }));
        assert_eq!(range.ranking("gpuMem", None).0, [("Idle".into(), 8192.)]);
    }

    #[test]
    fn a_sample_reads_as_its_cadence_however_early_or_late() {
        for (span, cadence) in [
            (1002, 1000),
            (1180, 1000),
            (520, 500),
            (100, 500),
            (4998, 5000),
            (5003, 5000),
            (10_004, 10_000),
            (30_010, 30_000),
        ] {
            assert_eq!(cadence_ms(span), cadence, "{span} ms");
        }
    }
}
