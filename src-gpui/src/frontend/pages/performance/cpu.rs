//! CPU performance view, core filter menu, overall/logical chart transitions, and core grid.
use super::super::super::*;
use super::{MAIN_MIN, cpu_motion, fmt_cache, ghz, kernel_fade, missing};
use crate::frontend::plain::{PlainStyled as _, plain, plain_text};
use argus_view_logic::sensor_gap::SensorGap;
use charts::{ChartHeight, Line, Look, MetricFormat, Scale};

/// Whether the CPU graphs draw kernel time under the usage curves.
pub(in crate::frontend) const KERNEL_TIME: &str = "cpuKernelTime";
/// Allow captions above the logical processor graphs wherever they fit.
pub(super) const CORE_CAPTIONS: &str = "cpuCoreCaptions";
/// The kernel time of one logical processor: a fainter line in the
/// processor's colour (the cards are too small for dashes), over an area
/// that deepens the usage curve's own.
const CORE_KERNEL_LINE: f32 = 0.6;
const CORE_KERNEL_FILL: f32 = 0.4;
/// The logical processors' grid holds many graphs: where the figures and
/// specs would leave it less than this, it takes up to this much of what
/// shows of the view (all of it, in a short window) rather than shrink its
/// cards to slivers, and they move below it (the page scrolls to them).
/// About the height of the native task manager's grid in a small window.
const CORE_GRID_COMFORT: f32 = 300.;

/// How the logical processors' cards draw their captions: the row laid out
/// above the chart frame (none while hidden); whether the caption and the
/// frequency are drawn at all (also while they fade out).
#[derive(Clone, Copy)]
pub(super) struct CardCaption {
    pub(super) row: Pixels,
    pub(super) shown: bool,
    pub(super) detail: bool,
}

/// A logical processor's core type on a hybrid CPU, as `hardware.cpu.threads`
/// tell it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend::pages::performance) enum CoreKind {
    Performance,
    Efficient,
    /// Intel's LP E-cores: efficiency cores outside the shared L3 cache.
    LowPower,
}

impl CoreKind {
    pub(in crate::frontend::pages::performance) fn of(
        thread: Option<&argus_core::hardware::CpuThread>,
    ) -> Self {
        match thread {
            Some(thread) if thread.low_power => Self::LowPower,
            Some(thread) if thread.efficient => Self::Efficient,
            _ => Self::Performance,
        }
    }

    /// The core types of `cpu` in the order they are named; none unless it is
    /// hybrid.
    pub(super) fn present(cpu: &argus_core::hardware::CpuInfo) -> Vec<Self> {
        let kinds = [Self::Performance, Self::Efficient, Self::LowPower]
            .into_iter()
            .filter(|kind| kind.cores(cpu) > 0)
            .collect::<Vec<_>>();
        if kinds.first() == Some(&Self::Performance) && kinds.len() > 1 {
            kinds
        } else {
            Vec::new()
        }
    }

    /// How many of `cpu`'s cores are of this type.
    fn cores(self, cpu: &argus_core::hardware::CpuInfo) -> u64 {
        u64::from(match self {
            Self::Performance => cpu.performance_cores,
            Self::Efficient => cpu.efficiency_cores,
            Self::LowPower => cpu.low_power_cores,
        })
    }

    /// Its part of the catalog keys, and its value of the `coreFilter` preference.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Performance => "p",
            Self::Efficient => "e",
            Self::LowPower => "lp",
        }
    }

    /// The letters on its processors' cards.
    fn badge(self) -> &'static str {
        match self {
            Self::Performance => "P",
            Self::Efficient => "E",
            Self::LowPower => "LP",
        }
    }

    fn color(self, p: Palette) -> Hsla {
        match self {
            Self::Performance => p.cpu,
            Self::Efficient => p.cpu_e,
            Self::LowPower => p.cpu_lp,
        }
    }
}

pub(in crate::frontend) use model::cpu_temperature;

/// The CPU's one power figure and the label naming its source: the package,
/// or the cores where the package has no reading.
pub(in crate::frontend) fn cpu_power(
    power: &argus_core::hardware::CpuPower,
) -> Option<(f64, &'static str)> {
    power
        .package
        .map(|watts| (f64::from(watts), "performance.cpu.packagePower"))
        .or_else(|| {
            power
                .cores
                .map(|watts| (f64::from(watts), "performance.cpu.corePower"))
        })
}

pub(in crate::frontend::pages::performance) fn has_die_temperature(
    hw: &argus_core::hardware::Hardware,
) -> bool {
    hw.cpu_sensors.as_ref().is_some_and(|sensors| {
        sensors.package_celsius.is_some() || !sensors.core_temperatures.is_empty()
    })
}

impl Desktop {
    /// The overall graph draws its dashed line and legend in six steps.
    pub(super) fn overall_kernel_layer(
        &self,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        let level = gpui_kit::base::motion::transition(
            "cpu-kernel-layer",
            if shown { 1f32 } else { 0. },
            theme::transition().ease(|progress| progress),
            window,
            cx,
        );
        (level.clamp(0., 1.) * 6.).round() / 6.
    }

    /// The core type the processors' grid shows: `all` or one of `kinds`.
    /// A type this CPU lacks (a preference from other hardware) shows all.
    pub(super) fn core_filter(&self, kinds: &[CoreKind]) -> String {
        let filter: String = self.prefs.get("coreFilter", "all".into());
        if kinds.iter().any(|kind| kind.key() == filter) {
            filter
        } else {
            "all".into()
        }
    }

    /// The CPU graphs' menu: the view, core type, captions and kernel time layer.
    pub(in crate::frontend) fn cpu_graph_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.effective_cpu_mode();
        // The views that draw the logical processors' cards: the core type and
        // the captions go with them.
        let grid = matches!(mode, CpuMode::Logical | CpuMode::NumaLogical);
        // The NUMA views group processors Windows places in NUMA nodes: no
        // choice of another machine's hardware would show anything.
        let numa = self.numa_available();
        let mut items = CpuMode::ALL
            .iter()
            .copied()
            .filter(|choice| match choice {
                CpuMode::Numa | CpuMode::NumaLogical => numa,
                _ => true,
            })
            .map(|choice| {
                MenuItem::new(
                    label(&format!("performance.cpu.view.{choice}")),
                    FrontendAction::CpuMode(choice),
                )
                .checked(mode == choice)
            })
            .collect::<Vec<_>>();
        let kinds = self
            .snapshot
            .as_deref()
            .map(|snap| CoreKind::present(&snap.hardware.cpu))
            .unwrap_or_default();
        if grid && !kinds.is_empty() {
            let filter = self.core_filter(&kinds);
            items.push(MenuItem::separator());
            items.extend(
                std::iter::once("all")
                    .chain(kinds.iter().map(|kind| kind.key()))
                    .map(|choice| {
                        MenuItem::new(
                            label(&format!("performance.cpu.filter.{choice}")),
                            FrontendAction::Preference("coreFilter".into(), json!(choice)),
                        )
                        .checked(choice == filter)
                    }),
            );
        }
        items.push(MenuItem::separator());
        if grid {
            let shown = self.prefs.get(CORE_CAPTIONS, true);
            items.push(
                MenuItem::new(
                    label("performance.cpu.showCoreMetrics"),
                    FrontendAction::Preference(CORE_CAPTIONS.into(), json!(!shown)),
                )
                .checked(shown),
            );
        }
        let shown = self.prefs.get(KERNEL_TIME, true);
        items.push(
            MenuItem::new(
                label("performance.cpu.showKernelTime"),
                FrontendAction::Preference(KERNEL_TIME.into(), json!(!shown)),
            )
            .checked(shown),
        );
        self.open_popup(items, window, cx);
    }

    /// The CPU view on show. A NUMA view needs the processors of more than one
    /// NUMA node: without them (another machine's preference, or Windows
    /// reporting one node) the overall graph shows, as a hybrid core type
    /// this CPU lacks shows every core.
    pub(super) fn effective_cpu_mode(&self) -> CpuMode {
        let mode = self.perf.cpu_mode;
        match mode {
            CpuMode::Numa | CpuMode::NumaLogical if !self.numa_available() => CpuMode::Overall,
            _ => mode,
        }
    }

    /// Whether the processor's logical processors lie in more than one NUMA
    /// node, as Windows reports them.
    pub(super) fn numa_available(&self) -> bool {
        self.snapshot
            .as_deref()
            .is_some_and(|snap| argus_view_logic::numa::is_numa(&snap.hardware.cpu))
    }

    pub(super) fn cpu_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return Vec::new();
        };
        let hw = &snapshot.hardware;
        let sys = &snapshot.system;
        let cpu = &hw.cpu;
        let pages = self.segments(
            "cpu-page",
            DevicePage::ALL
                .iter()
                .map(|&page| {
                    (
                        label(&format!("performance.cpu.page.{page}")),
                        None,
                        FrontendAction::CpuPage(page),
                        self.perf.cpu_page == page,
                    )
                })
                .collect(),
            cx,
        );
        let mut out = vec![self.perf_head(
            label("common.resource.cpu"),
            Some(cpu.name.clone()),
            Some(pages),
        )];
        if self.perf.cpu_page == DevicePage::Details {
            out.push(self.cpu_details(hw, window, cx));
            return out;
        }
        // The view and the core type are chosen in the graphs' menu
        // (`cpu_graph_menu`).
        let kinds = CoreKind::present(cpu);
        let hybrid = !kinds.is_empty();
        let filter = self.core_filter(&kinds);
        let mode = self.effective_cpu_mode();
        // The views that draw the logical processors' cards.
        let grid = matches!(mode, CpuMode::Logical | CpuMode::NumaLogical);
        out.push(self.cpu_graphs(mode, hybrid, &filter, window, cx));
        // Live figures.
        let mut stats = vec![
            self.stat(
                label("performance.cpu.utilization"),
                format!("{}", f64::from(sys.cpu).round()),
                Some("%".into()),
                None,
            ),
            self.stat(
                label("performance.cpu.speed"),
                hw.cpu_mhz
                    .map(f64::from)
                    .filter(|mhz| *mhz > 0.)
                    .map(|mhz| crate::regional::number!("{:.2}", mhz / 1000.))
                    .unwrap_or_else(missing),
                Some("GHz".into()),
                None,
            ),
        ];
        if hybrid {
            for kind in &kinds {
                let title = match kind {
                    CoreKind::Performance => "performance.cpu.pCoreSpeed",
                    CoreKind::Efficient => "performance.cpu.eCoreSpeed",
                    CoreKind::LowPower => "performance.cpu.lpCoreSpeed",
                };
                let clocks = cpu
                    .threads
                    .iter()
                    .enumerate()
                    .filter(|(_, thread)| CoreKind::of(Some(thread)) == *kind)
                    .filter_map(|(i, _)| hw.core_mhz.get(i).copied().map(f64::from))
                    .filter(|mhz| *mhz > 0.)
                    .collect::<Vec<_>>();
                if !clocks.is_empty() {
                    stats.push(self.stat(
                        label(title),
                        crate::regional::number!(
                            "{:.2}",
                            clocks.iter().sum::<f64>() / clocks.len() as f64 / 1000.
                        ),
                        Some("GHz".into()),
                        None,
                    ));
                }
            }
        }
        match (cpu_temperature(hw), self.missing_sensor_gap()) {
            (Some(celsius), _) => stats.push(self.stat(
                label("common.resource.temperature"),
                format!("{}", celsius.round()),
                Some("°C".into()),
                None,
            )),
            // Why there is none, rather than no tile: a missing tile read
            // as Argus not knowing processors' temperatures at all (#448).
            (None, Some(gap)) => stats.push(self.sensor_stat(gap, cx)),
            // The sensors are starting.
            (None, None) => {}
        }
        // One power figure, its source named on hover. Graphics power belongs
        // to the GPU view, where its source is named.
        if let Some((watts, source)) = cpu_power(&hw.power) {
            let stat = self.stat(
                label("performance.cpu.power"),
                units::watts(watts),
                Some("W".into()),
                None,
            );
            stats.push(self.hinted("cpu-stat-power", Some(label(source)), stat));
        }
        for (value, title) in [
            (sys.process_count, "performance.cpu.processes"),
            (sys.thread_count, "performance.cpu.threads"),
            (sys.handle_count, "performance.cpu.handles"),
        ] {
            stats.push(self.stat(label(title), theme::count(f64::from(value)), None, None));
        }
        stats.push(self.stat_element(
            label("performance.cpu.uptime"),
            self.uptime_value(sys.uptime_ms as f64),
            None,
        ));
        // Specs.
        let base_source = match cpu.base_source {
            Some("cpuid") => Some(label("performance.cpu.baseSourceCpuid")),
            None => None,
            _ => Some(label("performance.cpu.baseSourceWindows")),
        };
        let base = f64::from(cpu.base_mhz);
        let base_value = div()
            .id("cpu-base-speed")
            .child(if base > 0. { ghz(base) } else { missing() })
            .when_some(base_source, |d, source| {
                d.tooltip(move |window, cx| widgets::tooltip(source.clone(), window, cx))
            })
            .into_any_element();
        let plain = |value: String| div().child(value).into_any_element();
        let count = |kind: CoreKind| kind.cores(cpu);
        let cores = match (
            hybrid,
            count(CoreKind::Efficient) > 0,
            count(CoreKind::LowPower) > 0,
        ) {
            (false, ..) => cpu.cores.to_string(),
            (true, true, true) => tr!(
                "performance.cpu.coresHybridLp",
                cores = cpu.cores,
                performance = count(CoreKind::Performance),
                efficiency = count(CoreKind::Efficient),
                lowPower = count(CoreKind::LowPower)
            ),
            (true, false, true) => tr!(
                "performance.cpu.coresHybridLpOnly",
                cores = cpu.cores,
                performance = count(CoreKind::Performance),
                lowPower = count(CoreKind::LowPower)
            ),
            (true, ..) => tr!(
                "performance.cpu.coresHybrid",
                cores = cpu.cores,
                performance = count(CoreKind::Performance),
                efficiency = count(CoreKind::Efficient)
            ),
        };
        let mut specs = vec![
            (label("performance.cpu.baseSpeed"), base_value),
            (
                label("performance.cpu.sockets"),
                plain(cpu.sockets.to_string()),
            ),
            (label("performance.cpu.cores"), plain(cores)),
            (
                label("performance.cpu.logicalProcessors"),
                plain(cpu.logical.to_string()),
            ),
            (
                label("performance.cpu.virtualization"),
                plain(label(if cpu.virtualization {
                    "common.enabled"
                } else {
                    "performance.cpu.notEnabled"
                })),
            ),
            (
                tr!("performance.cpu.cache", level = 1),
                plain(fmt_cache(cpu.l1 as f64)),
            ),
            (
                tr!("performance.cpu.cache", level = 2),
                plain(fmt_cache(cpu.l2 as f64)),
            ),
            (
                tr!("performance.cpu.cache", level = 3),
                plain(fmt_cache(cpu.l3 as f64)),
            ),
        ];
        if let Some(metric) = self.charts.sensor_layout.current().and_then(|sensors| {
            sensors
                .metrics
                .iter()
                .find(|m| m.kind == argus_core::hardware::CpuMetricKind::ThermalLimitCelsius)
        }) {
            let limit = metric
                .value
                .map(f64::from)
                .filter(|v| *v > 0.)
                .map(|v| format!("{} °C", v.round()))
                .unwrap_or_else(missing);
            specs.push((
                label("performance.cpu.metrics.thermalLimitCelsius"),
                plain(limit),
            ));
        }
        out.push(self.perf_stats(stats, specs, true, window));
        // Not under the processors' grid: the bar's height would come out of
        // the grid's, which keeps `CORE_GRID_COMFORT` and makes the view
        // scroll instead (by some 60 px in a 1240 × 800 window). The
        // temperature figure still says why and leads to the setting
        // (`sensor_stat`).
        if !grid {
            out.extend(self.cpu_sensor_bar(cx).map(|bar| {
                div()
                    .mt(px(18.))
                    .max_w(px(720.))
                    .child(bar)
                    .into_any_element()
            }));
        }
        out
    }

    /// The temperature tile while the kernel sensors give none: why, quiet,
    /// with an info mark; the reason on hover, and a click opens the setting
    /// that helps, where one does.
    fn sensor_stat(&self, gap: SensorGap, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let value = div()
            .flex()
            .items_baseline()
            .gap(px(4.))
            // Keeps the figures' line, so that the tile is as tall as theirs.
            .child(div().w(px(0.)).child("\u{200b}"))
            .child(
                div()
                    .text_size(theme::font(15.))
                    .text_color(p.muted)
                    .child(label(gap.word())),
            )
            .child(icon("InfoIcon", p.faint).size(px(13.)))
            .into_any_element();
        let stat = self.stat_element(label("common.resource.temperature"), value, None);
        let stat = self.hinted("cpu-stat-temperature", Some(gap.reason()), stat);
        if gap.remedy().is_none() {
            return stat;
        }
        div()
            .id("cpu-stat-temperature-go")
            .min_w_0()
            .cursor_pointer()
            .on_click(
                cx.listener(move |this, _, window, cx| this.go_to_sensors(Some(gap), window, cx)),
            )
            .child(stat)
            .into_any_element()
    }

    /// The CPU chart area: the overall graph, the logical processors' grid, or
    /// the processors grouped by NUMA node. Another graph cross-fades in from a
    /// slight zoom (`cpu_motion`): the outgoing one stays drawn over it where
    /// it was, fading out quickly. The area is laid out once in its new
    /// arrangement; the zoom and fades are live transforms, so their frames
    /// replay the page's paint rather than render it, and the chart layer draws
    /// the curves inside them. The NUMA views show at once: they are neither of
    /// the two graphs the switch fades between.
    fn cpu_graphs(
        &self,
        mode: CpuMode,
        hybrid: bool,
        filter: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let animate = !cx.reduce_motion();
        let shown = self.prefs.get(KERNEL_TIME, true);
        let motions = self.charts.live_motions.clone();
        let logical = mode == CpuMode::Logical;
        // Whether the area draws the logical processors' cards, whose kernel
        // time layer follows the setting in both grid views.
        let grid = matches!(mode, CpuMode::Logical | CpuMode::NumaLogical);
        // Whether the area shows one of the two graphs a view switch fades
        // between.
        let chart = matches!(mode, CpuMode::Overall | CpuMode::Logical);
        let fade = window.use_keyed_state("cpu-core-kernel-fade", cx, |_, _| {
            kernel_fade::Fade::new(shown, &motions)
        });
        let done = self.render_page_later(cx);
        let kernel = fade.update(cx, |fade, _| {
            fade.update(shown, grid && animate, &motions, done)
        });
        let switch = window.use_keyed_state("cpu-view-switch", cx, |_, _| {
            cpu_motion::ViewSwitch::default()
        });
        let cores = window.use_keyed_state("cpu-core-motion", cx, |_, _| {
            cpu_motion::CoreMotion::default()
        });
        if !chart {
            switch.update(cx, |switch, _| switch.hide(&motions));
            cores.update(cx, |cores, _| cores.reset(&motions));
        }
        let drawn = {
            let cores = cores.read(cx);
            (cores.drawn(&motions), cores.drawn_caption(&motions))
        };
        let done = self.render_page_later(cx);
        let leaving = chart
            .then(|| {
                switch.update(cx, |switch, _| {
                    switch.update(logical, animate, &motions, || drawn, done)
                })
            })
            .flatten();
        let (area, ghost, ghost_cards, ghost_caption) = {
            let switch = switch.read(cx);
            (
                switch.area.clone(),
                switch.ghost.clone(),
                switch.cards.clone(),
                switch.caption,
            )
        };
        let lives = |transform: &LiveTransform| charts::Live {
            transform: transform.clone(),
            anchor: Rc::new(Cell::new(Point::default())),
        };
        let incoming = leaving.map(|_| lives(&area));
        let graphs = {
            let _lives = incoming.as_ref().map(|live| {
                crate::frontend::state::ChartLivesGuard::push(&self.charts.lives, live.clone())
            });
            match mode {
                CpuMode::Logical => {
                    let (graphs, placed) =
                        self.core_grid(hybrid, filter, &kernel, &cores, window, cx);
                    // A grid shown for the first time places its cards once it knows
                    // its size, a frame later: the switch begins when they are drawn.
                    if placed {
                        let done = self.render_page_later(cx);
                        switch.update(cx, |switch, _| switch.ready(&motions, done));
                    } else {
                        switch.update(cx, |switch, _| switch.wait());
                    }
                    graphs
                }
                CpuMode::Overall => {
                    cores.update(cx, |cores, _| cores.reset(&motions));
                    self.cpu_overall_chart(self.overall_kernel_layer(shown, window, cx), cx)
                }
                CpuMode::Numa | CpuMode::NumaLogical => {
                    self.numa_graphs(mode, hybrid, filter, &kernel, window, cx)
                }
            }
        };
        let graphs = div()
            .w_full()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(graphs);
        let graphs = match incoming {
            Some(live) => super::super::super::shift::live(
                graphs,
                live.transform,
                super::super::super::shift::Anchor::Center,
                live.anchor,
            )
            .into_any_element(),
            None => graphs.into_any_element(),
        };
        let leaving = leaving.map(|was_logical| {
            let live = lives(&ghost);
            let graphs = {
                let _lives =
                    crate::frontend::state::ChartLivesGuard::push(&self.charts.lives, live.clone());
                if was_logical {
                    let cards = ghost_cards
                        .iter()
                        .map(|(index, card)| (*index, *card, None))
                        .collect::<Vec<_>>();
                    let caption = CardCaption {
                        row: ghost_caption.height,
                        shown: ghost_caption.height > px(0.),
                        detail: ghost_caption.detail > 0.5,
                    };
                    self.core_layout(
                        hybrid,
                        &kernel,
                        &cards,
                        caption,
                        None,
                        None,
                        px(0.),
                        false,
                        cx,
                    )
                } else {
                    self.cpu_overall_chart(f32::from(shown), cx)
                }
            };
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .child(super::super::super::shift::live(
                    div().size_full().flex().flex_col().child(graphs),
                    live.transform,
                    super::super::super::shift::Anchor::TopLeft,
                    live.anchor,
                ))
        });
        div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.cpu_graph_menu(window, cx);
                }),
            )
            .child(graphs)
            .children(leaving)
            // Where tests reach the graphs.
            .when(self.options.test, |graphs| {
                let anchors = self.nav.anchors.clone();
                graphs.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors.borrow_mut().insert("cpu-graphs".into(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element()
    }

    /// The overall graph at the current opacity of its kernel time layer.
    fn cpu_overall_chart(&self, kernel: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let mut lines = vec![Line::new("system.cpu", p.cpu).label(label("performance.cpu.total"))];
        if kernel > 0. {
            lines.push(
                Line::new("system.cpuKernel", p.cpu.opacity(kernel))
                    .dashed()
                    .fill(0.18)
                    .label(label("performance.cpu.kernel"))
                    .layer(),
            );
        }
        self.chart_view(
            "cpu-overall-plot",
            &lines,
            Some(Scale::Fixed(100.)),
            ChartHeight::Fill,
            Look::boxed(label("performance.cpu.utilizationChart"))
                .top("100%")
                .format(MetricFormat::RoundPercent)
                .min_height(px(MAIN_MIN))
                // The legend keeps its place whether the layer shows, so
                // the graph keeps its height.
                .legend(vec![
                    (label("performance.cpu.total"), false),
                    (label("performance.cpu.kernelTime"), true),
                ])
                .legend_fade(1, kernel),
            cx,
        )
    }

    /// The logical processors' grid: rows stretch to the height the view leaves it,
    /// and the column count follows the area. Another core type or another
    /// size of the grid rearranges the cards (`cpu_motion`): they are laid out
    /// where they go, and drawn moving there with live transforms. Also
    /// returns whether it placed its cards (not before it knows its size).
    fn core_grid(
        &self,
        hybrid: bool,
        filter: &str,
        kernel: &kernel_fade::Layer,
        cores: &Entity<cpu_motion::CoreMotion>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return (div().into_any_element(), false);
        };
        let hw = &snapshot.hardware;
        let sys = &snapshot.system;
        let cpu = &hw.cpu;
        let core_values = &sys.cores;
        let threads = &cpu.threads;
        let visible = (0..core_values.len())
            .filter(|index| filter == "all" || CoreKind::of(threads.get(*index)).key() == filter)
            .collect::<Vec<_>>();
        let gap = theme::dimension("coreGap");
        let show_captions = self.prefs.get(CORE_CAPTIONS, true);
        let (caption_width, short_caption_width) = if show_captions {
            self.core_caption_widths(hybrid, &visible, window, cx)
        } else {
            (px(0.), px(0.))
        };
        let header = theme::dimension("coreHeaderHeight");
        // The room the grid has in this display before the view scrolls, and
        // how much of the view shows below its top (less the legend); until
        // they are known, as they last were.
        let here_state = window.use_keyed_state("cpu-core-grid-size", cx, |_, _| None);
        let here: Option<(Size<Pixels>, Pixels)> = *here_state.read(cx);
        let (measured, shows) = here.unwrap_or_else(|| self.perf.core_grid_size.get());
        let available = if measured.width > px(0.) {
            measured.width
        } else {
            px(self.detail_width(window))
        };
        // Where the figures and specs leave it less, the grid takes up to a
        // comfortable height of what shows of the view, and they move below.
        let floor = shows.min(px(CORE_GRID_COMFORT)).max(px(MAIN_MIN));
        let room_height = measured.height.max(floor);
        let legend = if hybrid {
            px(6.) + theme::font(12.) * 1.4
        } else {
            px(0.)
        };
        let layout_key = (visible.len(), show_captions);
        let column_state = window.use_keyed_state("cpu-core-columns", cx, |_, _| (layout_key, 0));
        let (previous_key, previous_columns) = *column_state.read(cx);
        let grid = model::CoreGrid {
            count: visible.len(),
            width: f32::from(available),
            height: f32::from(room_height),
            caption_width: f32::from(caption_width),
            short_caption_width: f32::from(short_caption_width),
            plot_width: f32::from(theme::dimension("corePlotMinWidth")),
            plot_height: f32::from(theme::dimension("corePlotMinHeight")),
            header_height: if show_captions { f32::from(header) } else { 0. },
            gap: f32::from(gap),
        };
        let chosen = model::core_grid_columns(
            &grid,
            if previous_key == layout_key {
                previous_columns
            } else {
                0
            },
        );
        let columns = chosen.columns;
        self.perf.core_columns.set(columns);
        self.perf.core_caption.set(chosen.caption);
        let rows = chosen.rows;
        let row_min = px(chosen.row_min);
        let arrangement = cpu_motion::Grid {
            columns,
            rows,
            gap,
            min_height: row_min,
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
        let area = size(available, room_height);
        let grid_size = self.perf.core_grid_size.clone();
        // Startup can measure the hidden window before its restored size (#890).
        // Only a layout that fits the visible grid can seed resize hysteresis.
        let first_layout = previous_columns == 0 && !visible.is_empty();
        let owner = cx.entity().downgrade();
        let measuring = cores.clone();
        let scroll = self.perf.device_scroll.clone();
        let measure = canvas(
            move |bounds, window, cx| {
                // The view scrolls only where the grid's rows reach their least
                // height: the room it has is its height less what the view
                // overflows by (GPUI has measured the overflow before laying
                // out the content). Whole pixels while it overflows, so that
                // other arrangements, sized differently, find the same room.
                let overflow = scroll.max_offset().y;
                let room = if overflow > px(0.) {
                    size(
                        bounds.size.width,
                        (bounds.size.height - overflow).max(px(0.)).floor(),
                    )
                } else {
                    bounds.size
                };
                // From the grid's top, with the view not scrolled, to the
                // view's bottom, less the legend under the grid.
                let top = bounds.origin.y - scroll.offset().y;
                let room = (
                    room,
                    (scroll.bounds().bottom() - top - legend)
                        .max(px(0.))
                        .floor(),
                );
                let scale = window.scale_factor();
                grid_size.set(room);
                let previous = here_state.read(cx).as_ref().copied();
                if previous.is_none_or(|prev| {
                    crate::frontend::state::size_changed(prev.0, room.0, scale)
                        || crate::frontend::state::measurement_changed(prev.1, room.1, scale)
                }) {
                    here_state.update(cx, |size, _| *size = Some(room));
                }
                if crate::frontend::state::size_changed(room.0, measured, scale)
                    || crate::frontend::state::measurement_changed(room.1, shows, scale)
                {
                    // Laid out at a size it does not have: again at its own.
                    if first_layout && !bounds.is_empty() {
                        window.defer_presentation_until_layout();
                    }
                    let owner = owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                } else if layout_key.0 > 0
                    && !bounds.is_empty()
                    && window.is_visible()
                    && !window.is_layout_only()
                {
                    if (previous_key, previous_columns) != (layout_key, columns) {
                        column_state.update(cx, |state, _| *state = (layout_key, columns));
                    }
                    if first_layout {
                        // Later changes can animate from this arrangement.
                        measuring.update(cx, |cores, _| cores.measured());
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
        .into_any_element();
        // Never laid out before: the cards wait one frame for the real size
        // rather than appearing in a guessed arrangement.
        let place = here.is_some() || measured.height > px(0.);
        let targets = visible
            .iter()
            .enumerate()
            .filter(|_| place)
            .map(|(ordinal, index)| (*index, arrangement.bounds(ordinal, area)))
            .collect::<Vec<_>>();
        let animate = !cx.reduce_motion();
        let enter_scale = theme::design()["layout"]["coreEnterScale"]
            .as_f64()
            .expect("core enter scale") as f32;
        let motions = self.charts.live_motions.clone();
        let done = self.render_page_later(cx);
        let moving = cores.update(cx, |cores, _| {
            cores.update(
                filter,
                &targets,
                arrangement,
                area,
                previous_columns != 0,
                animate,
                header,
                enter_scale,
                &motions,
                done,
            )
        });
        // The cards of the arrangement take their places in its fractions, so
        // that they follow the grid in the frame it changes size; cards going
        // stay where they were.
        let target_ordinals: HashMap<usize, usize> = targets
            .iter()
            .enumerate()
            .map(|(ordinal, (target, _))| (*target, ordinal))
            .collect();
        let slot = |index: usize| {
            target_ordinals
                .get(&index)
                .map(|&ordinal| cpu_motion::Slot {
                    grid: arrangement,
                    ordinal,
                })
        };
        let cards = match &moving {
            Some(moving) => moving
                .cards
                .iter()
                .map(|card| {
                    (
                        card.index,
                        cpu_motion::Card {
                            bounds: card.layout(),
                            presence: 1.,
                        },
                        card.stays().then(|| slot(card.index)).flatten(),
                    )
                })
                .collect(),
            None => targets
                .iter()
                .map(|(index, bounds)| {
                    (
                        *index,
                        cpu_motion::Card {
                            bounds: *bounds,
                            presence: 1.,
                        },
                        slot(*index),
                    )
                })
                .collect::<Vec<_>>(),
        };
        // Captions that fade out are drawn until they have gone.
        let laid = arrangement.caption;
        let caption = CardCaption {
            row: laid.height,
            shown: moving
                .as_ref()
                .map_or(laid.height > px(0.), |moving| moving.shows_caption()),
            detail: moving
                .as_ref()
                .map_or(laid.detail > 0., |moving| moving.shows_detail()),
        };
        let grid = self.core_layout(
            hybrid,
            kernel,
            &cards,
            caption,
            moving.as_deref(),
            Some(measure),
            ((row_min + gap) * rows as f32 - gap).max(floor),
            true,
            cx,
        );
        (grid, place)
    }

    /// The narrowest a processor's card goes with its caption (type badge,
    /// number, frequency and load, as `core_card` draws them) on one line,
    /// and with the caption short of the frequency, at the widest these take
    /// for the `visible` processors.
    pub(super) fn core_caption_widths(
        &self,
        hybrid: bool,
        visible: &[usize],
        window: &Window,
        cx: &App,
    ) -> (Pixels, Pixels) {
        let measure = |text: &str, size: f32, weight: FontWeight| {
            window
                .text_system()
                .layout_line(
                    text,
                    theme::font(size),
                    &[theme::text_run(text, weight, cx)],
                    None,
                )
                .width
        };
        // Equal-width digits: the widest number has the most of them.
        let number = visible.iter().max().copied().unwrap_or(0).to_string();
        let mut name = measure(&number, 12., FontWeight::MEDIUM);
        if hybrid {
            let badge = self
                .snapshot
                .as_deref()
                .map(|snap| CoreKind::present(&snap.hardware.cpu))
                .unwrap_or_default()
                .into_iter()
                .map(|kind| (measure(kind.badge(), 10., FontWeight::BOLD) + px(6.)).max(px(15.)))
                .max()
                .unwrap_or(px(15.));
            name += badge + px(6.);
        }
        let frequency = px(6. + 2.) + measure(&ghz(9990.), 11., FontWeight::NORMAL);
        let load = measure("100", 13., FontWeight::SEMIBOLD)
            + px(1.)
            + measure("%", 10.5, FontWeight::NORMAL);
        // The caption's gap (`gap_2`) and side padding; a pixel against rounding.
        let short = name + window.rem_size() * 0.5 + load + px(2. + 1.);
        ((short + frequency).ceil(), short.ceil())
    }

    /// The grid holding `cards`, with the legend below. While the cards
    /// rearrange (`moving`), each is drawn inside its live transforms;
    /// `interactive` cards carry their tooltips (not those of a grid fading out).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn core_layout(
        &self,
        hybrid: bool,
        kernel: &kernel_fade::Layer,
        cards: &[(usize, cpu_motion::Card, Option<cpu_motion::Slot>)],
        caption: CardCaption,
        moving: Option<&cpu_motion::Rearrangement>,
        measure: Option<AnyElement>,
        min_height: Pixels,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut grid = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h(min_height)
            .children(measure);
        let moving_lives: HashMap<usize, &cpu_motion::CardLives> = moving
            .map(|moving| {
                moving
                    .cards
                    .iter()
                    .map(|card| (card.index, &card.lives))
                    .collect()
            })
            .unwrap_or_default();
        for (index, card, slot) in cards {
            let lives = moving_lives.get(index).map(|lives| (*lives).clone());
            grid = grid.child(self.core_card(
                *index,
                *card,
                *slot,
                lives,
                caption,
                hybrid,
                kernel,
                interactive,
                cx,
            ));
        }
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(grid)
            .when(hybrid, |d| {
                let kinds = self
                    .snapshot
                    .as_deref()
                    .map(|snap| CoreKind::present(&snap.hardware.cpu))
                    .unwrap_or_default();
                d.child(
                    self.legend(
                        kinds
                            .into_iter()
                            .map(|kind| {
                                (
                                    label(&format!("performance.cpu.coreKind.{}", kind.key())),
                                    kind.color(p),
                                    false,
                                )
                            })
                            .collect(),
                    ),
                )
            })
            .into_any_element()
    }

    /// A logical processor's card at `card`'s bounds, drawn faded and shrunk
    /// toward its centre by its presence (a grid fading out keeps the cards as
    /// they were drawn). A card that `lives` move is drawn inside them: the
    /// card zooms and fades, its caption's two ends follow the card's top
    /// corners and its chart frame stretches to the card, its curve with it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn core_card(
        &self,
        index: usize,
        card: cpu_motion::Card,
        slot: Option<cpu_motion::Slot>,
        lives: Option<cpu_motion::CardLives>,
        caption: CardCaption,
        hybrid: bool,
        kernel: &kernel_fade::Layer,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::super::super::shift::{Anchor, live};
        let p = self.nav.palette;
        let hw = self.snapshot.as_deref().map(|snap| &snap.hardware);
        let threads = hw.map(|hw| hw.cpu.threads.as_slice()).unwrap_or(&[]);
        let value = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.system.cores.get(index).copied().flatten())
            .map(f64::from);
        let header = theme::dimension("coreHeaderHeight");
        let enter_scale = theme::design()["layout"]["coreEnterScale"]
            .as_f64()
            .expect("core enter scale") as f32;
        let bounds = card.bounds;
        let key = format!("system.cores.{index}");
        let kind = if hybrid {
            CoreKind::of(threads.get(index))
        } else {
            CoreKind::Performance
        };
        let color = kind.color(p);
        let anchored = |transform: &LiveTransform| charts::Live {
            transform: transform.clone(),
            anchor: Rc::new(Cell::new(Point::default())),
        };
        // A card drawn part way in or out (a grid fading out keeps it so).
        let presence = (card.presence < 1.).then(|| {
            LiveTransform::new(LiveTransformValue::zoom(
                enter_scale + (1. - enter_scale) * card.presence,
                card.presence,
            ))
        });
        let whole = lives
            .as_ref()
            .map(|lives| anchored(&lives.card))
            .or_else(|| presence.as_ref().map(anchored));
        let frame = lives.as_ref().map(|lives| anchored(&lives.frame));
        let pushed = whole
            .iter()
            .chain(frame.iter())
            .cloned()
            .collect::<Vec<_>>();
        let chart = {
            let _lives =
                crate::frontend::state::ChartLivesGuard::extend(&self.charts.lives, &pushed);
            let mut lines = vec![Line::new(key, color)];
            if kernel.visible {
                lines.push(
                    Line::new(
                        format!("system.coreKernel.{index}"),
                        color.opacity(CORE_KERNEL_LINE),
                    )
                    .fill(CORE_KERNEL_FILL)
                    .layer(),
                );
            }
            self.chart_view(
                &format!("cpu-{index}"),
                &lines,
                Some(Scale::Fixed(100.)),
                ChartHeight::Fill,
                Look {
                    frame: true,
                    layer_opacity: kernel.opacity.clone(),
                    min_height: Some(px(1.)),
                    ..Look::default()
                },
                cx,
            )
        };
        let chart = match frame {
            Some(frame) => {
                live(chart, frame.transform, Anchor::TopLeft, frame.anchor).into_any_element()
            }
            None => chart,
        };
        let mhz = hw
            .and_then(|hw| hw.core_mhz.get(index).copied())
            .map(f64::from)
            .unwrap_or(0.);
        let name = plain()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .when(hybrid, |d| {
                d.child(
                    plain()
                        .flex_none()
                        .min_w(px(15.))
                        .px(px(3.))
                        .rounded(px(4.))
                        .bg(color.opacity(0.16))
                        .text_color(color.blend(p.ink.opacity(0.3)))
                        .text_size(theme::font(10.))
                        .font_weight(FontWeight::BOLD)
                        .line_height(px(15.))
                        .text_center()
                        .child(plain_text(kind.badge())),
                )
            })
            .child(
                plain_text(index.to_string())
                    .text_size(theme::font(12.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .when(mhz > 0. && caption.detail, |d| {
                let frequency = plain_text(ghz(mhz))
                    .ml(px(2.))
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(11.))
                    .text_color(p.muted);
                d.child(match &lives {
                    Some(lives) => live(
                        frequency,
                        lives.detail.clone(),
                        Anchor::TopLeft,
                        Rc::new(Cell::new(Point::default())),
                    )
                    .into_any_element(),
                    None => frequency.into_any_element(),
                })
            });
        let load = plain()
            .flex_none()
            .flex()
            .items_baseline()
            .text_size(theme::font(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .map(|d| match value {
                Some(load) => d.child(plain_text(format!("{}", load.round()))).child(
                    plain_text("%")
                        .ml(px(1.))
                        .text_size(theme::font(10.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.muted),
                ),
                None => d.child(plain_text(missing())),
            });
        let (name, load) = match &lives {
            Some(lives) => (
                live(
                    name,
                    lives.left.clone(),
                    Anchor::TopLeft,
                    Rc::new(Cell::new(Point::default())),
                )
                .into_any_element(),
                live(
                    left_to_right(load),
                    lives.right.clone(),
                    Anchor::TopLeft,
                    Rc::new(Cell::new(Point::default())),
                )
                .into_any_element(),
            ),
            None => (
                name.into_any_element(),
                left_to_right(load).into_any_element(),
            ),
        };
        let head = plain()
            .h(header)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px(px(1.))
            .pb(px(3.))
            .whitespace_nowrap()
            .child(name)
            .child(load);
        // A caption fading out over a frame laid out without it stands
        // above the frame as drawn, out of the card's flow.
        let head = caption.shown.then(|| {
            if caption.row > px(0.) {
                head.into_any_element()
            } else {
                head.absolute_top().into_any_element()
            }
        });
        let cell = div()
            .absolute()
            .map(|d| match slot {
                Some(slot) => {
                    let (left, right, top, bottom) = slot.insets();
                    d.left(left).right(right).top(top).bottom(bottom)
                }
                None => d
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height),
            })
            // A card gliding from a larger size draws its frame past its bounds.
            .when(lives.is_none(), |d| d.overflow_hidden())
            .flex()
            .flex_col()
            .children(head)
            .child(chart);
        let cell = if interactive {
            // Twenty and more cards draw their captions with every sample: the
            // boxes are plain (nothing in them listens), and the tooltip text
            // is written only while it shows (`CoreHint`). What this card
            // shows now is kept for a tooltip that stays open over it.
            self.perf
                .card_captions
                .borrow_mut()
                .insert(index, caption_kind(caption));
            core_tooltip(cell.id(("core-cell", index)), index, cx.weak_entity()).into_any_element()
        } else {
            cell.into_any_element()
        };
        let cell = match whole {
            Some(whole) => {
                live(cell, whole.transform, Anchor::Center, whole.anchor).into_any_element()
            }
            None => cell,
        };
        match slot {
            Some(slot) => {
                let (left, top, width, height) = slot.fractions();
                plain()
                    .absolute_at(relative(left), relative(top))
                    .w(relative(width))
                    .h(relative(height))
                    .child(cell)
                    .into_any_element()
            }
            None => cell,
        }
    }
}

/// What a logical processor's tooltip tells, written while it shows: its
/// name and core, what its caption leaves out, its temperature and its
/// kernel time, by the sample and the grid the page shows.
struct CoreTip {
    snapshot: Option<Arc<argus_core::Snapshot>>,
    index: usize,
    /// What the card's caption shows now, as the grid drew it in its latest
    /// frame; the tooltip tells what it leaves out. Each card has its own:
    /// another view (a NUMA node's grid, say) may caption the same processor
    /// differently.
    caption: model::CoreCaption,
    /// The kernel time layer is shown.
    kernel: bool,
}

impl CoreTip {
    /// Whether `other` tells the same: of the same sample and grid.
    fn same(&self, other: &Self) -> bool {
        let sample = match (&self.snapshot, &other.snapshot) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (one, other) => one.is_none() && other.is_none(),
        };
        sample
            && (self.index, self.caption, self.kernel) == (other.index, other.caption, other.kernel)
    }

    fn text(&self) -> String {
        let index = self.index;
        let snapshot = self.snapshot.as_deref();
        let cpu = snapshot.map(|snap| &snap.hardware.cpu);
        let thread = cpu.and_then(|cpu| cpu.threads.get(index));
        let core = thread
            .map(|t| t.core.to_string())
            .unwrap_or_else(|| "?".into());
        // The type its card shows, by this sample's topology.
        let hybrid = cpu.is_some_and(|cpu| !CoreKind::present(cpu).is_empty());
        let mut tip = match (hybrid, CoreKind::of(thread)) {
            (false, _) => tr!("performance.cpu.coreTip", index = index, core = core),
            (_, CoreKind::Performance) => {
                tr!("performance.cpu.coreTipP", index = index, core = core)
            }
            (_, CoreKind::Efficient) => {
                tr!("performance.cpu.coreTipE", index = index, core = core)
            }
            (_, CoreKind::LowPower) => {
                tr!("performance.cpu.coreTipLp", index = index, core = core)
            }
        };
        // The last reading of the processor, as a map built from them would hold.
        let celsius = thread.and_then(|t| {
            snapshot?
                .hardware
                .cpu_sensors
                .as_ref()?
                .core_temperatures
                .iter()
                .rev()
                .find(|core| (core.group, core.processor) == (t.group, t.processor))
                .map(|core| f64::from(core.celsius))
        });
        if let Some(celsius) = celsius {
            tip.push_str(&format!(
                "\n{}: {} °C",
                label("common.resource.temperature"),
                celsius.round()
            ));
        }
        if self.kernel
            && let Some(share) = snapshot
                .and_then(|snap| snap.system.core_kernel.get(index).copied().flatten())
                .map(f64::from)
        {
            tip.push_str(&format!(
                "\n{}: {}%",
                label("performance.cpu.kernelTime"),
                share.round()
            ));
        }
        // What the caption leaves out, the tooltip tells, below the
        // processor's name.
        let mut left_out = String::new();
        if self.caption == model::CoreCaption::Hidden
            && let Some(load) = snapshot
                .and_then(|snap| snap.system.cores.get(index).copied().flatten())
                .map(f64::from)
        {
            left_out.push_str(&format!(
                "\n{}: {}%",
                label("performance.cpu.utilization"),
                load.round()
            ));
        }
        let mhz = snapshot
            .and_then(|snap| snap.hardware.core_mhz.get(index).copied())
            .map(f64::from)
            .unwrap_or(0.);
        if mhz > 0. && self.caption != model::CoreCaption::Full {
            left_out.push_str(&format!(
                "\n{}: {}",
                label("performance.cpu.speed"),
                ghz(mhz)
            ));
        }
        tip.insert_str(tip.find('\n').unwrap_or(tip.len()), &left_out);
        tip
    }
}

/// What a card's caption shows as its tooltip reads it: the tooltip tells what
/// its own card's caption leaves out, which another view's grid may not.
fn caption_kind(caption: CardCaption) -> model::CoreCaption {
    if !caption.shown {
        model::CoreCaption::Hidden
    } else if caption.detail {
        model::CoreCaption::Full
    } else {
        model::CoreCaption::Short
    }
}

/// Where the tooltip of a processor's card reads what it tells.
trait CoreSource: Clone + 'static {
    /// Processor `index`'s tooltip by what the page shows now; none once the
    /// page has gone.
    fn read(&self, index: usize, cx: &App) -> Option<CoreTip>;

    /// Hears of each hint built over it (the tests find them so).
    #[cfg(test)]
    fn built(&self, _: &AnyView) {}
}

impl CoreSource for WeakEntity<Desktop> {
    fn read(&self, index: usize, cx: &App) -> Option<CoreTip> {
        let desktop = self.upgrade()?;
        let desktop = desktop.read(cx);
        Some(CoreTip {
            snapshot: desktop.snapshot.clone(),
            index,
            // What the card shows now, as each grid drew it at its latest
            // frame: an open tooltip outlives a caption that hides.
            caption: live_caption(
                &desktop.perf.card_captions.borrow(),
                desktop.perf.core_caption.get(),
                index,
            ),
            kernel: desktop.prefs.get(KERNEL_TIME, true),
        })
    }
}

/// What the tooltip of processor `index` reads of its caption: what the card
/// shows in the grid's latest frame, or the grid's own caption for a card that
/// frame did not draw.
fn live_caption(
    cards: &HashMap<usize, model::CoreCaption>,
    grid: model::CoreCaption,
    index: usize,
) -> model::CoreCaption {
    cards.get(&index).copied().unwrap_or(grid)
}

/// `cell`, processor `index`'s card, with its tooltip (`CoreHint`), which
/// reads from `source` once it shows.
fn core_tooltip(cell: Stateful<Div>, index: usize, source: impl CoreSource) -> Stateful<Div> {
    cell.tooltip(move |_, cx| CoreHint::view(index, source.clone(), cx))
}

/// A logical processor's tooltip as it shows. GPUI builds a tooltip once, when
/// it appears, and draws the view it got with every frame of the window; this
/// page draws a frame with every sample. The hint reads the page each time it
/// is drawn, so that while the pointer rests on the card its readings follow
/// the samples, and what it tells of the caption follows the grid; it writes
/// its text again only when the sample or the grid changed, and builds the
/// hint again only when the text did.
struct CoreHint<S> {
    index: usize,
    source: S,
    /// What the text was written from, the text and the hint drawing it.
    shown: Option<(CoreTip, String, AnyView)>,
}

impl<S: CoreSource> CoreHint<S> {
    fn view(index: usize, source: S, cx: &mut App) -> AnyView {
        let hint = cx.new(|_| Self {
            index,
            source,
            shown: None,
        });
        #[cfg(test)]
        hint.read(cx).source.built(&hint.clone().into());
        hint.into()
    }

    #[cfg(test)]
    fn shown(&self) -> Option<(String, EntityId)> {
        (self.shown.as_ref()).map(|(_, text, view)| (text.clone(), view.entity_id()))
    }
}

impl<S: CoreSource> Render for CoreHint<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.source.read(self.index, cx);
        // Frames between samples (the curves move on) draw the hint as it
        // is, as do those after the page has gone.
        if let Some((from, _, view)) = &self.shown
            && now.as_ref().is_none_or(|now| now.same(from))
        {
            return view.clone().into_any_element();
        }
        let Some(now) = now else {
            return div().into_any_element();
        };
        let text = now.text();
        let view = match self.shown.take() {
            Some((_, shown, view)) if shown == text => view,
            _ => widgets::tooltip(text.clone(), window, cx),
        };
        self.shown = Some((now, text, view.clone()));
        view.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CardCaption, CoreHint, CoreSource, CoreTip, caption_kind, core_tooltip, live_caption,
        model::CoreCaption,
    };
    use gpui_test::{
        AnyView, App, AppContext as _, Context, EntityId, InteractiveElement as _, IntoElement,
        Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, WindowHandle, div, point, px,
    };
    use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};

    fn with_load(load: f32) -> Arc<argus_core::Snapshot> {
        let mut snapshot = argus_core::Snapshot::default();
        snapshot.system.cores = vec![Some(load)];
        Arc::new(snapshot)
    }

    /// A hybrid CPU's sample, its first processor an efficiency core.
    fn efficient(load: f32) -> Arc<argus_core::Snapshot> {
        let mut snapshot = argus_core::Snapshot::default();
        snapshot.system.cores = vec![Some(load)];
        let mut cpu = argus_core::hardware::CpuInfo::default();
        (cpu.performance_cores, cpu.efficiency_cores) = (1, 1);
        cpu.threads = vec![argus_core::hardware::CpuThread {
            efficient: true,
            ..Default::default()
        }];
        snapshot.hardware.cpu = Arc::new(cpu);
        Arc::new(snapshot)
    }

    /// What the page shows, as a test sets it, and the hints built over it.
    #[derive(Clone)]
    struct Page {
        shows: Rc<RefCell<(Arc<argus_core::Snapshot>, CoreCaption)>>,
        hints: Rc<RefCell<Vec<AnyView>>>,
    }

    impl Page {
        fn new(sample: Arc<argus_core::Snapshot>, caption: CoreCaption) -> Self {
            Self {
                shows: Rc::new(RefCell::new((sample, caption))),
                hints: Rc::default(),
            }
        }

        fn show(&self, sample: Arc<argus_core::Snapshot>, caption: CoreCaption) {
            *self.shows.borrow_mut() = (sample, caption);
        }

        /// The first processor's tooltip by what the page shows.
        fn tip(&self) -> CoreTip {
            let (sample, caption) = self.shows.borrow().clone();
            CoreTip {
                snapshot: Some(sample),
                index: 0,
                caption,
                kernel: false,
            }
        }
    }

    impl CoreSource for Page {
        // What the page shows now: an open tooltip follows the caption as the
        // grid last drew it, not what it showed when the tooltip appeared.
        fn read(&self, index: usize, _: &App) -> Option<CoreTip> {
            Some(CoreTip {
                index,
                ..self.tip()
            })
        }

        fn built(&self, hint: &AnyView) {
            self.hints.borrow_mut().push(hint.clone());
        }
    }

    /// The first processor's card, its tooltip bound as `core_card` binds it.
    struct Card(Page);

    impl Render for Card {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cell = div().id(("core-cell", 0usize)).w(px(120.)).h(px(90.));
            div()
                .size_full()
                .child(core_tooltip(cell, 0, self.0.clone()))
        }
    }

    fn draw(cx: &mut TestAppContext, window: WindowHandle<Card>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    /// The card in a window, the pointer resting on it until its tooltip shows.
    fn rest_on(cx: &mut TestAppContext, page: &Page) -> WindowHandle<Card> {
        cx.update(gpui_kit::init);
        let window = cx.add_window({
            let page = page.clone();
            |_, _| Card(page)
        });
        draw(cx, window);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.simulate_mouse_move(point(px(30.), px(30.)), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        draw(cx, window);
        window
    }

    /// The text of the tooltip shown and the hint drawing it.
    fn drawn(cx: &mut TestAppContext, page: &Page) -> (String, EntityId) {
        let hint = {
            let hints = page.hints.borrow();
            assert_eq!(hints.len(), 1, "one tooltip while the pointer rests");
            hints[0].clone()
        };
        let Ok(hint) = hint.downcast::<CoreHint<Page>>() else {
            panic!("a core card's tooltip is a core hint");
        };
        cx.read(|cx| hint.read(cx).shown())
            .expect("the hint is drawn")
    }

    #[test]
    fn a_core_tooltip_follows_the_samples_while_the_pointer_rests() {
        let mut cx = TestAppContext::single();
        // The captions are hidden: the tooltip tells the load.
        let page = Page::new(with_load(12.), CoreCaption::Hidden);
        let window = rest_on(&mut cx, &page);
        let (first, hint) = drawn(&mut cx, &page);
        assert_eq!(first, page.tip().text());

        // Frames between samples draw the same hint, as does a sample that
        // tells the same.
        draw(&mut cx, window);
        assert_eq!(drawn(&mut cx, &page), (first.clone(), hint));
        page.show(with_load(12.), CoreCaption::Hidden);
        draw(&mut cx, window);
        assert_eq!(drawn(&mut cx, &page), (first.clone(), hint));

        // The next sample draws the window again; the pointer rests.
        page.show(with_load(87.), CoreCaption::Hidden);
        draw(&mut cx, window);
        let next = page.tip().text();
        assert_ne!(first, next);
        assert_eq!(drawn(&mut cx, &page).0, next);
    }

    #[test]
    fn a_core_tooltip_follows_the_grid_while_the_pointer_rests() {
        let mut cx = TestAppContext::single();
        let sample = with_load(23.);
        let page = Page::new(sample.clone(), CoreCaption::Short);
        let window = rest_on(&mut cx, &page);
        let short = drawn(&mut cx, &page).0;
        assert_eq!(short, page.tip().text());

        // The grid lays its cards out without captions (more processors, a
        // smaller window) while the tooltip stays open: it reads the caption
        // the grid shows now, and tells the load the cards no longer show.
        page.show(sample.clone(), CoreCaption::Hidden);
        draw(&mut cx, window);
        let hidden = drawn(&mut cx, &page).0;
        assert_eq!(hidden, page.tip().text());
        assert_eq!(hidden.lines().count(), short.lines().count() + 1);
        assert_eq!(
            page.hints.borrow().len(),
            1,
            "the open tooltip is read again, not built again"
        );

        // The captions come back: the tooltip leaves the load to them.
        page.show(sample, CoreCaption::Short);
        draw(&mut cx, window);
        assert_eq!(drawn(&mut cx, &page).0, short);

        // The processor's type is the one this sample's topology gives.
        page.show(efficient(23.), CoreCaption::Short);
        draw(&mut cx, window);
        let typed = drawn(&mut cx, &page).0;
        assert_eq!(typed, page.tip().text());
        assert_ne!(typed.lines().next(), short.lines().next());
    }

    #[test]
    fn an_open_tooltip_reads_the_caption_the_card_shows_now() {
        // The card shows a short caption when its tooltip appears...
        assert_eq!(
            caption_kind(CardCaption {
                row: px(22.),
                shown: true,
                detail: false,
            }),
            CoreCaption::Short
        );
        let mut cards = HashMap::from([(7usize, CoreCaption::Short)]);
        assert_eq!(
            live_caption(&cards, CoreCaption::Full, 7),
            CoreCaption::Short
        );

        // ...and a hidden one once the grid has laid its cards out again with
        // no room for captions: the tooltip follows the card, not the caption
        // it was built with. The grid's own caption is left as it was.
        assert_eq!(
            caption_kind(CardCaption {
                row: px(0.),
                shown: false,
                detail: false,
            }),
            CoreCaption::Hidden
        );
        cards.insert(7, CoreCaption::Hidden);
        assert_eq!(
            live_caption(&cards, CoreCaption::Full, 7),
            CoreCaption::Hidden
        );
        // A card the latest frame did not draw (its node's section gone) reads
        // the grid's caption.
        assert_eq!(
            live_caption(&cards, CoreCaption::Full, 8),
            CoreCaption::Full
        );
    }
}
