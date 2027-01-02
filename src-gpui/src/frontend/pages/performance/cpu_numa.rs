//! The NUMA views of the CPU performance page: the processor's logical
//! processors grouped by the NUMA nodes Windows places them in. Both views
//! show only the processors and their readings; no memory or other hardware
//! figure is attributed to a node here.
use argus_view_logic::numa::{self, Node};

use super::super::super::*;
use super::cpu::{self, CardCaption, CoreKind};
use super::{MAIN_MIN, cpu_motion, kernel_fade, missing};
use charts::{ChartHeight, Line, Look, MetricFormat, Scale};

/// Between the nodes' blocks.
const NODE_GAP: f32 = 10.;
/// The narrowest a node's block is worth drawing side by side with another.
const NODE_MIN_WIDTH: f32 = 260.;
/// A node's section of cards: its side padding, and its padding above and
/// below the heading and the grid.
const SECTION_PADDING_X: f32 = 12.;
const SECTION_PADDING_Y: f32 = 20.;
/// The heading's row above a section's grid (its text and the gap under it).
const SECTION_HEADING: f32 = 26.;
/// The least height a section's grid takes before the page scrolls.
const GRID_MIN_HEIGHT: f32 = 40.;

impl Desktop {
    /// The NUMA views' graphs: each node's curve (`CpuMode::Numa`) or its
    /// logical processors' cards (`CpuMode::NumaLogical`).
    pub(super) fn numa_graphs(
        &self,
        mode: CpuMode,
        hybrid: bool,
        filter: &str,
        kernel: &kernel_fade::Layer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return div().into_any_element();
        };
        let nodes = numa::nodes(&snapshot.hardware.cpu);
        // `effective_cpu_mode` shows these views only for a machine whose
        // processors lie in more than one node.
        if nodes.len() < 2 {
            return div().into_any_element();
        }
        match mode {
            CpuMode::NumaLogical => self.numa_logical(&nodes, hybrid, filter, kernel, window, cx),
            _ => self.numa_overall(&nodes, window, cx),
        }
    }

    /// The room the view has: its width and how much of the page shows below
    /// its top (the page scrolls where the blocks need more), and the element
    /// that measures them.
    fn numa_room(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Pixels, Pixels, AnyElement) {
        let state = window.use_keyed_state("cpu-numa-size", cx, |_, _| None);
        let here: Option<Size<Pixels>> = *state.read(cx);
        let (width, height) = here.map_or_else(
            || (px(self.detail_width(window)), px(MAIN_MIN) * 2.),
            |room| (room.width, room.height),
        );
        let scroll = self.perf.device_scroll.clone();
        let owner = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let viewport = scroll.bounds();
                let shows = if viewport.size.height > px(0.) {
                    let top = bounds.origin.y - scroll.offset().y;
                    (viewport.bottom() - top).max(px(0.)).floor()
                } else {
                    bounds.size.height
                };
                let room = size(bounds.size.width, shows);
                let previous = state.read(cx).as_ref().copied();
                if previous.is_none_or(|was| crate::frontend::state::size_changed(was, room, scale))
                {
                    state.update(cx, |size, _| *size = Some(room));
                    let owner = owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
        .into_any_element();
        (width, height, measure)
    }

    /// Each NUMA node as its own curve: the mean of that node's logical
    /// processors, with its kernel time under it, on the same 0–100 % scale as
    /// the overall graph. Nodes stand side by side where the width allows.
    fn numa_overall(
        &self,
        nodes: &[Node],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.as_deref() else {
            return div().into_any_element();
        };
        let cores = &snapshot.system.cores;
        let (width, _, measure) = self.numa_room(window, cx);
        let kernel = self.overall_kernel_layer(self.prefs.get(cpu::KERNEL_TIME, true), window, cx);
        let blocks = nodes.iter().map(|node| {
            let usage = numa::utilization(node, cores);
            let figure = usage
                .map(|value| format!("{}%", value.round()))
                .unwrap_or_else(missing);
            let mut lines = vec![
                Line::new(format!("derived.numaNode.{}.cpu", node.node), p.cpu)
                    .label(label("performance.cpu.total")),
            ];
            if kernel > 0. {
                lines.push(
                    Line::new(
                        format!("derived.numaNode.{}.kernel", node.node),
                        p.cpu.opacity(kernel),
                    )
                    .dashed()
                    .fill(0.18)
                    .label(label("performance.cpu.kernel"))
                    .layer(),
                );
            }
            div()
                .id(("numa-node", usize::from(node.node)))
                .min_w_0()
                .min_h(px(MAIN_MIN))
                .flex()
                .flex_col()
                .child(
                    self.chart_view(
                        &format!("numa-node-{}", node.node),
                        &lines,
                        Some(Scale::Fixed(100.)),
                        ChartHeight::Fill,
                        Look::boxed(tr!("performance.cpu.numaNode", node = node.node))
                            // Every node's curve tops out at 100 %: the corner
                            // shows what this node reads now.
                            .top(figure)
                            .format(MetricFormat::RoundPercent)
                            .min_height(px(MAIN_MIN))
                            .legend(vec![
                                (label("performance.cpu.total"), false),
                                (label("performance.cpu.kernelTime"), true),
                            ])
                            .legend_fade(1, kernel),
                        cx,
                    ),
                )
        });
        let fit = ((f32::from(width) + NODE_GAP) / (NODE_MIN_WIDTH + NODE_GAP))
            .floor()
            .max(1.) as usize;
        div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_1()
            .grid()
            .grid_cols(fit.min(nodes.len()).max(1) as u16)
            .gap(px(NODE_GAP))
            .children(blocks)
            .child(measure)
            .into_any_element()
    }

    /// Each NUMA node's logical processors as its own grid of cards, in a
    /// block headed by the node's name and utilization. The nodes stand side
    /// by side, so each node's grid is arranged for the processors it has and
    /// for the width and height its column leaves it; the page scrolls where
    /// the blocks need more height than the view shows.
    fn numa_logical(
        &self,
        nodes: &[Node],
        hybrid: bool,
        filter: &str,
        kernel: &kernel_fade::Layer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.as_deref() else {
            return div().into_any_element();
        };
        let cpu = &snapshot.hardware.cpu;
        let sys = &snapshot.system;
        let threads = &cpu.threads;
        let gap = theme::dimension("coreGap");
        let header = theme::dimension("coreHeaderHeight");
        let show_captions = self.prefs.get(cpu::CORE_CAPTIONS, true);
        // The processors of every node the core type filter leaves visible:
        // their widest caption decides how wide a card must be.
        let visible: Vec<usize> = nodes
            .iter()
            .flat_map(|node| node.threads.iter().copied())
            .filter(|&index| filter == "all" || CoreKind::of(threads.get(index)).key() == filter)
            .collect();
        let (caption_width, short_caption_width) = if show_captions {
            self.core_caption_widths(hybrid, &visible, window, cx)
        } else {
            (px(0.), px(0.))
        };
        let (width, height, measure) = self.numa_room(window, cx);
        let fit = ((f32::from(width) + NODE_GAP) / (NODE_MIN_WIDTH + NODE_GAP))
            .floor()
            .max(1.) as usize;
        let columns = fit.min(nodes.len()).max(1);
        let section_rows = nodes.len().div_ceil(columns);
        let section_width =
            (width - px(NODE_GAP) * (columns as f32 - 1.)).max(px(0.)) / columns as f32;
        // What a section's grid has inside its padding and border, and below
        // its heading: the room divided among the rows of sections.
        let grid_width = (section_width - px(SECTION_PADDING_X * 2. + 2.)).max(px(0.));
        let grid_room = ((height - px(NODE_GAP) * (section_rows as f32 - 1.))
            / section_rows as f32
            - px(SECTION_HEADING + SECTION_PADDING_Y + 2.))
        .max(px(GRID_MIN_HEIGHT));
        // The columns a node's grid last had, so a drag does not flip them
        // back and forth at a threshold.
        let columns_state =
            window.use_keyed_state("cpu-numa-columns", cx, |_, _| Vec::<usize>::new());
        let previous: Vec<usize> = columns_state.read(cx).clone();
        let mut chosen_columns = Vec::with_capacity(nodes.len());
        let sections = nodes
            .iter()
            .enumerate()
            .map(|(ordinal, node)| {
                let members: Vec<usize> = node
                    .threads
                    .iter()
                    .copied()
                    .filter(|&index| {
                        filter == "all" || CoreKind::of(threads.get(index)).key() == filter
                    })
                    .collect();
                let utilization = numa::utilization(node, &sys.cores);
                let grid = model::CoreGrid {
                    count: members.len(),
                    width: f32::from(grid_width),
                    height: f32::from(grid_room),
                    caption_width: f32::from(caption_width),
                    short_caption_width: f32::from(short_caption_width),
                    plot_width: f32::from(theme::dimension("corePlotMinWidth")),
                    plot_height: f32::from(theme::dimension("corePlotMinHeight")),
                    header_height: if show_captions { f32::from(header) } else { 0. },
                    gap: f32::from(gap),
                };
                let chosen =
                    model::core_grid_columns(&grid, previous.get(ordinal).copied().unwrap_or(0));
                chosen_columns.push(chosen.columns);
                let rows = chosen.rows.max(1);
                let arrangement = cpu_motion::Grid {
                    columns: chosen.columns,
                    rows,
                    gap,
                    min_height: px(chosen.row_min),
                    caption: cpu_motion::Caption {
                        height: if chosen.caption == model::CoreCaption::Hidden {
                            px(0.)
                        } else {
                            header
                        },
                        detail: if chosen.caption == model::CoreCaption::Full {
                            1.
                        } else {
                            0.
                        },
                    },
                };
                let grid_height = ((px(chosen.row_min) + gap) * rows as f32 - gap).max(px(0.));
                let area = size(grid_width, grid_height);
                let caption = CardCaption {
                    row: arrangement.caption.height,
                    shown: chosen.caption != model::CoreCaption::Hidden,
                    detail: chosen.caption == model::CoreCaption::Full,
                };
                let cards = members.iter().enumerate().map(|(place, &index)| {
                    self.core_card(
                        index,
                        cpu_motion::Card {
                            bounds: arrangement.bounds(place, area),
                            presence: 1.,
                        },
                        None,
                        None,
                        caption,
                        hybrid,
                        kernel,
                        true,
                        cx,
                    )
                });
                div()
                    .id(("numa-section", ordinal))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .px(px(SECTION_PADDING_X))
                    .pt(px(SECTION_PADDING_Y / 2.))
                    .pb(px(SECTION_PADDING_Y / 2.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .h(px(SECTION_HEADING - 8.))
                            .mb(px(8.))
                            .child(
                                div()
                                    .text_size(theme::font(13.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .child(tr!("performance.cpu.numaNode", node = node.node)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(6.))
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .text_size(theme::font(12.))
                                            .text_color(p.muted)
                                            .child(label("performance.cpu.utilization")),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::font(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(match utilization {
                                                Some(value) => format!("{}%", value.round()),
                                                None => missing(),
                                            }),
                                    ),
                            ),
                    )
                    .child(div().relative().w_full().h(grid_height).children(cards))
            })
            .collect::<Vec<_>>();
        if columns_state.read(cx) != &chosen_columns {
            columns_state.update(cx, |columns, _| *columns = chosen_columns);
        }
        div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_1()
            .grid()
            .grid_cols(columns as u16)
            .gap(px(NODE_GAP))
            .items_start()
            .children(sections)
            .child(measure)
            .into_any_element()
    }

    /// The NUMA nodes as tests see them (`inspectLayout.performance.numa`):
    /// each node's number, its logical processors and its utilization, and
    /// whether the NUMA views are offered at all.
    pub(super) fn numa_test_state(&self) -> Value {
        let nodes = self
            .snapshot
            .as_deref()
            .map(|snap| {
                numa::nodes(&snap.hardware.cpu)
                    .into_iter()
                    .map(|node| {
                        json!({
                            "node": node.node,
                            "processors": node.threads.len(),
                            "utilization": numa::utilization(&node, &snap.system.cores),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        json!({
            "available": nodes.len() > 1,
            "nodes": nodes,
        })
    }
}
