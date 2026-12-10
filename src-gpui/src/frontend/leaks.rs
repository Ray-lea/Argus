//! Leak alerts on the process page. The sampler reports processes that appear
//! to leak handles or processes (`argus_core::leaks`); here the interface
//! picks the findings to show, marks the processes they concern, lists them
//! under the header's mark and explains each in the details pane.
use super::layout::Side;
use super::*;
pub(in crate::frontend) use argus_core::leaks::LeakKind;
use argus_core::leaks::{Leak, LeakEvidence};
use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};
use std::collections::BTreeSet;
use widgets::{Handler, ToastKind, Tone};

/// Whether leaks are pointed out; on by default.
pub(super) const ALERTS: &str = "leakAlerts";
/// Programs whose findings are not shown: lowercase paths, or lowercase
/// names where the path is unknown.
pub(super) const IGNORED: &str = "leakIgnored";
/// Where the header's mark is recorded, for its menu.
pub(super) const MARK: &str = "leak-mark";
/// Kinds in the order a row with several shows them.
const KINDS: [LeakKind; 3] = [LeakKind::Handles, LeakKind::Children, LeakKind::Orphans];
const MAX_IGNORED: usize = 256;

/// Which findings are shown.
#[derive(Clone, Debug, Default)]
pub(super) struct Filter {
    pub enabled: bool,
    pub ignored: BTreeSet<String>,
}

/// Immutable side-table computed from `Snapshot::leaks` and `Filter`.
#[derive(Clone, Debug, Default)]
pub(super) struct LeakAnnotations {
    pub by_process: HashMap<(u32, ProcessBirthMs), LeakKind>,
    pub alerts: Vec<Leak>,
}

impl LeakAnnotations {
    pub(super) fn compute(snapshot: &Snapshot, filter: &Filter) -> Self {
        if !filter.enabled || snapshot.leaks.is_empty() {
            return Self::default();
        }
        let alerts: Vec<Leak> = if filter.ignored.is_empty() {
            snapshot.leaks.clone()
        } else {
            snapshot
                .leaks
                .iter()
                .filter(|leak| !filter.ignored.contains(&program(leak)))
                .cloned()
                .collect()
        };
        if alerts.is_empty() {
            return Self::default();
        }
        let mut by_process: HashMap<(u32, ProcessBirthMs), LeakKind> =
            HashMap::with_capacity(alerts.len());
        for kind in KINDS {
            for leak in alerts.iter().filter(|leak| leak.kind == kind) {
                if kind == LeakKind::Orphans {
                    for member in &leak.members {
                        by_process
                            .entry((member.pid, member.create_time))
                            .or_insert(kind);
                    }
                } else {
                    by_process
                        .entry((leak.pid, leak.create_time))
                        .or_insert(kind);
                }
            }
        }
        Self { by_process, alerts }
    }

    pub(super) fn process_kind(&self, p: &ProcessRow) -> Option<LeakKind> {
        self.by_process.get(&(p.pid, p.create_time)).copied()
    }

    /// The kind a row shows: the first of its processes' marks, in `KINDS` order.
    pub(super) fn row_kind(&self, row: &Row) -> Option<LeakKind> {
        self.members_kind(row.members())
    }

    pub(super) fn members_kind<'a>(
        &self,
        members: impl IntoIterator<Item = &'a ProcessRow>,
    ) -> Option<LeakKind> {
        let mut best: Option<usize> = None;
        for member in members {
            if let Some(kind) = self.process_kind(member)
                && let Some(pos) = KINDS.iter().position(|&k| k == kind)
            {
                best = Some(best.map_or(pos, |prev| prev.min(pos)));
            }
        }
        best.map(|pos| KINDS[pos])
    }
}

pub(super) fn kind_str(kind: LeakKind) -> &'static str {
    match kind {
        LeakKind::Handles => "handles",
        LeakKind::Children => "children",
        LeakKind::Orphans => "orphans",
    }
}

/// The key a finding is ignored by: its program.
pub(super) fn program(leak: &Leak) -> String {
    leak.path
        .as_deref()
        .filter(|path| !path.is_empty())
        .unwrap_or(&leak.name)
        .to_lowercase()
}

/// The tag a marked row carries.
pub(super) fn tag_label(kind: LeakKind) -> String {
    label(&format!("processes.leak.kind.{}", kind_str(kind)))
}

fn kind_icon(kind: LeakKind) -> &'static str {
    match kind {
        LeakKind::Handles => "HandleLeakIcon",
        LeakKind::Children => "ChildLeakIcon",
        LeakKind::Orphans => "OrphanIcon",
    }
}

fn minutes(leak: &Leak) -> String {
    let minutes = (leak.span_ms as f64 / 60_000.).round().max(1.);
    theme::quantity("performance.span.minutes", minutes)
}

/// What the finding rests on, in one sentence.
pub(super) fn describe(leak: &Leak) -> String {
    let count = theme::count(leak.count as f64);
    let growth = theme::count(leak.growth as f64);
    let span = minutes(leak);
    match (leak.kind, leak.evidence) {
        (LeakKind::Handles, LeakEvidence::Extreme) if leak.growth > 0 => tr!(
            "processes.leak.handlesExtremeGrowing",
            handles = count,
            growth = growth,
            span = span
        ),
        (LeakKind::Handles, LeakEvidence::Extreme) => {
            tr!("processes.leak.handlesExtreme", handles = count)
        }
        (LeakKind::Handles, _) => tr!(
            "processes.leak.handlesGrowing",
            handles = count,
            growth = growth,
            span = span
        ),
        (LeakKind::Children, _) => tr!(
            "processes.leak.childrenGrowing",
            children = count,
            growth = growth,
            span = span
        ),
        (LeakKind::Orphans, _) => tr!(
            "processes.leak.orphansIdle",
            instances = count,
            name = leak.name,
            span = span
        ),
    }
}

/// The figure a menu entry ends with.
fn brief(leak: &Leak) -> String {
    let count = theme::count(leak.count as f64);
    match leak.kind {
        LeakKind::Handles => tr!("processes.leak.brief.handles", handles = count),
        LeakKind::Children => tr!("processes.leak.brief.children", children = count),
        LeakKind::Orphans => tr!("processes.leak.brief.orphans", instances = count),
    }
}

impl Desktop {
    pub(super) fn leak_filter(&self) -> Filter {
        let enabled = self.prefs.get(ALERTS, true);
        if !enabled {
            return Filter::default();
        }
        Filter {
            enabled,
            ignored: self.prefs.get(IGNORED, BTreeSet::new()),
        }
    }

    /// The findings shown with the sample on screen.
    pub(super) fn leak_alerts(&self) -> &[Leak] {
        &self.process.leaks.alerts
    }

    /// The finding that marked `process`.
    pub(super) fn leak_of(&self, process: &ProcessRow) -> Option<&Leak> {
        let kind = self.process.leaks.process_kind(process)?;
        let key = (process.pid, process.create_time);
        self.leak_alerts().iter().find(|leak| {
            leak.kind == kind
                && if kind == LeakKind::Orphans {
                    leak.members
                        .iter()
                        .any(|member| (member.pid, member.create_time) == key)
                } else {
                    (leak.pid, leak.create_time) == key
                }
        })
    }

    /// The first finding among a row's processes, as `row_kind` picks it.
    pub(super) fn row_leak(&self, row: &Row) -> Option<&Leak> {
        let kind = self.process.leaks.row_kind(row)?;
        row.members()
            .filter(|member| self.process.leaks.process_kind(member) == Some(kind))
            .find_map(|member| self.leak_of(member))
    }

    pub(super) fn members_leak(&self, members: &[&ProcessRow]) -> Option<&Leak> {
        let kind = self.process.leaks.members_kind(members.iter().copied())?;
        members
            .iter()
            .copied()
            .filter(|member| self.process.leaks.process_kind(member) == Some(kind))
            .find_map(|member| self.leak_of(member))
    }

    /// The name a finding goes by: its process's, as the list shows it.
    fn leak_title(&self, leak: &Leak) -> String {
        let key = (leak.pid, leak.create_time);
        self.snapshot
            .as_deref()
            .map(|s| s.processes.as_slice())
            .unwrap_or_default()
            .iter()
            .find(|process| (process.pid, process.create_time) == key)
            .map(model::title)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| leak.name.to_string())
    }

    /// Applies the filter to the sample on screen at once.
    fn refresh_leaks(&mut self, cx: &mut Context<Self>) {
        let filter = self.leak_filter();
        self.process.leaks = Arc::new(match self.snapshot.as_deref() {
            Some(snapshot) => LeakAnnotations::compute(snapshot, &filter),
            None => LeakAnnotations::default(),
        });
        if self.nav.page == Page::Processes {
            self.rebuild_rows(false, cx);
        }
        cx.notify();
    }

    pub(super) fn set_leak_alerts(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.set(ALERTS, on);
        self.refresh_leaks(cx);
    }

    pub(super) fn set_ignored_leaks(&mut self, ignored: BTreeSet<String>, cx: &mut Context<Self>) {
        self.prefs.set(IGNORED, ignored);
        self.refresh_leaks(cx);
    }

    pub(super) fn restore_ignored_leaks(&mut self, cx: &mut Context<Self>) {
        self.set_ignored_leaks(BTreeSet::new(), cx);
    }

    /// Stops showing `leak`'s program, with a notice that can take it back.
    pub(super) fn ignore_leak(&mut self, leak: &Leak, cx: &mut Context<Self>) {
        let program = program(leak);
        let mut ignored: BTreeSet<String> = self.prefs.get(IGNORED, BTreeSet::new());
        if ignored.len() >= MAX_IGNORED {
            return;
        }
        ignored.insert(program.clone());
        let name = self.leak_title(leak);
        self.set_ignored_leaks(ignored, cx);
        let undo: Handler = Rc::new(move |this, _, cx| {
            let mut ignored: BTreeSet<String> = this.prefs.get(IGNORED, BTreeSet::new());
            ignored.remove(&program);
            this.set_ignored_leaks(ignored, cx);
        });
        self.toast_with(
            ToastKind::Info,
            tr!("processes.leak.ignored", name = name),
            8000,
            vec![(label("processes.leak.undo"), undo)],
        );
    }

    /// The header mark's list: each finding, which shows its process when
    /// picked, then the way to the setting.
    pub(super) fn open_leak_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items: Vec<MenuItem> = self
            .leak_alerts()
            .iter()
            .map(|leak| {
                MenuItem::new(
                    self.leak_title(leak),
                    FrontendAction::RevealProcess(
                        json!({"pid": leak.pid, "createTime": leak.create_time}),
                    ),
                )
                .icon(kind_icon(leak.kind))
                .detail(brief(leak))
            })
            .collect();
        if items.is_empty() {
            return;
        }
        items.push(MenuItem::separator());
        items.push(
            MenuItem::new(
                label("processes.leak.settings"),
                FrontendAction::SettingsSection("language".into()),
            )
            .icon("SettingsIcon"),
        );
        self.open_anchored(items, MARK, Side::Under, window, cx);
    }

    /// The details pane's notice for a process the alerts mark: what was seen,
    /// how the count went, what can be done, and the way to stop the alert.
    pub(super) fn leak_card(
        &self,
        members: &[&ProcessRow],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let leak = self.members_leak(members)?.clone();
        let kind = kind_str(leak.kind);
        let p = self.nav.palette;
        let chart = (leak.trend.len() >= 2).then(|| {
            let top = leak
                .trend
                .iter()
                .copied()
                .map(|v| v as f64)
                .fold(0., f64::max)
                .max(1.);
            let low = leak
                .trend
                .iter()
                .copied()
                .map(|v| v as f64)
                .fold(f64::MAX, f64::min);
            let last = leak.trend.last().map_or(top, |&v| v as f64);
            // Precomputed once per render rather than reallocated inside `canvas` paint.
            let rise: Vec<Option<f64>> = leak.trend.iter().map(|&v| Some(v as f64 - low)).collect();
            let span = minutes(&leak);
            let caption = if leak.kind == LeakKind::Handles {
                tr!("processes.leak.trend.handles", span = span)
            } else {
                tr!("processes.leak.trend.children", span = span)
            };
            let color = p.io;
            div()
                .mt(px(10.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(caption)
                        .child(format!("{} → {}", theme::count(low), theme::count(last))),
                )
                .child(
                    div().h(px(32.)).child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let scale = window.scale_factor();
                                let size = (
                                    (f32::from(bounds.size.width) * scale).round() as u32,
                                    (f32::from(bounds.size.height) * scale).round() as u32,
                                );
                                if size.0 == 0 || size.1 == 0 {
                                    return;
                                }
                                if let Some(image) = charts::sparkline_image(
                                    &rise,
                                    (top - low).max(1.),
                                    size,
                                    scale,
                                    color,
                                    window,
                                ) {
                                    let _ = window.paint_image(
                                        bounds,
                                        bounds,
                                        Corners::default(),
                                        image,
                                        0,
                                        false,
                                    );
                                }
                            },
                        )
                        .size_full(),
                    ),
                )
        });
        let ignore = leak.clone();
        let button = self
            .btn_small(
                "leak-ignore",
                label("processes.leak.ignore"),
                None,
                Tone::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.ignore_leak(&ignore, cx)));
        Some(
            div()
                .id("leak-card")
                .mt(px(14.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.io.opacity(0.35))
                .bg(p.io.opacity(0.07))
                .text_size(theme::font(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon("WarningIcon", p.io).size(px(14.)).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::font(13.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.ink)
                                .child(label(&format!("processes.leak.title.{kind}"))),
                        )
                        .child(button),
                )
                .child(div().mt(px(6.)).text_color(p.ink).child(describe(&leak)))
                .children(chart)
                .child(
                    div()
                        .mt(px(8.))
                        .text_color(p.muted)
                        .child(label(&format!("processes.leak.advice.{kind}"))),
                )
                .into_any_element(),
        )
    }

    /// The setting: whether to point leaks out, and the programs set aside.
    pub(super) fn leak_setting(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> pages::section_rail::SectionCard {
        let enabled = self.prefs.get(ALERTS, true);
        let ignored: BTreeSet<String> = self.prefs.get(IGNORED, BTreeSet::new());
        let mut controls = vec![self.toggle(
            "leakAlerts",
            label("settings.leaks.title"),
            enabled,
            false,
            |this, on, _, cx| this.set_leak_alerts(on, cx),
            window,
            cx,
        )];
        if !ignored.is_empty() {
            controls.insert(
                0,
                self.btn_small(
                    "leak-restore",
                    theme::counted("settings.leaks.restore", ignored.len() as u64, &[]),
                    None,
                    Tone::Ghost,
                )
                .on_click(cx.listener(|this, _, _, cx| this.restore_ignored_leaks(cx)))
                .into_any_element(),
            );
        }
        self.setting_text(
            "leakAlerts",
            "WarningIcon",
            "settings.leaks.title",
            "settings.leaks.desc",
            controls,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, LeakAnnotations, program};
    use argus_core::leaks::{Leak, LeakEvidence, LeakKind, LeakMember};
    use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};

    fn sample() -> Snapshot {
        Snapshot {
            processes: vec![
                ProcessRow {
                    pid: 10,
                    create_time: ProcessBirthMs(1),
                    name: "agent.exe".into(),
                    path: Some("C:\\Contoso\\Agent.exe".into()),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 11,
                    create_time: ProcessBirthMs(2),
                    name: "launcher.exe".into(),
                    path: Some("C:\\Contoso\\Launcher.exe".into()),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 12,
                    create_time: ProcessBirthMs(3),
                    name: "bash.exe".into(),
                    path: Some("C:\\Tools\\bash.exe".into()),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 13,
                    create_time: ProcessBirthMs(4),
                    name: "bash.exe".into(),
                    path: Some("C:\\Tools\\bash.exe".into()),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 10,
                    create_time: ProcessBirthMs(9),
                    name: "agent.exe".into(),
                    path: Some("C:\\Contoso\\Agent.exe".into()),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 14,
                    create_time: ProcessBirthMs(5),
                    name: "other.exe".into(),
                    ..Default::default()
                },
            ],
            leaks: vec![
                Leak {
                    kind: LeakKind::Handles,
                    evidence: LeakEvidence::Extreme,
                    pid: 10,
                    create_time: ProcessBirthMs(1),
                    name: "agent.exe".into(),
                    path: Some("C:\\Contoso\\Agent.exe".into()),
                    count: 250000,
                    ..Default::default()
                },
                Leak {
                    kind: LeakKind::Children,
                    evidence: LeakEvidence::Growing,
                    pid: 11,
                    create_time: ProcessBirthMs(2),
                    name: "launcher.exe".into(),
                    path: Some("C:\\Contoso\\Launcher.exe".into()),
                    count: 30,
                    ..Default::default()
                },
                Leak {
                    kind: LeakKind::Orphans,
                    evidence: LeakEvidence::Idle,
                    pid: 12,
                    create_time: ProcessBirthMs(3),
                    name: "bash.exe".into(),
                    path: Some("C:\\Tools\\bash.exe".into()),
                    count: 2,
                    members: vec![
                        LeakMember {
                            pid: 12,
                            create_time: ProcessBirthMs(3),
                        },
                        LeakMember {
                            pid: 13,
                            create_time: ProcessBirthMs(4),
                        },
                    ],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn marks(snap: &Snapshot, ann: &LeakAnnotations) -> Vec<Option<LeakKind>> {
        snap.processes.iter().map(|p| ann.process_kind(p)).collect()
    }

    #[test]
    fn marks_the_instances_each_finding_concerns() {
        let snap = sample();
        let ann = LeakAnnotations::compute(
            &snap,
            &Filter {
                enabled: true,
                ..Default::default()
            },
        );
        // A reused PID is another instance.
        assert_eq!(
            marks(&snap, &ann),
            [
                Some(LeakKind::Handles),
                Some(LeakKind::Children),
                Some(LeakKind::Orphans),
                Some(LeakKind::Orphans),
                None,
                None,
            ]
        );
        assert_eq!(ann.alerts.len(), 3);
    }

    #[test]
    fn ignored_programs_and_the_switch_hide_findings_again_and_again() {
        let snap = sample();
        let mut filter = Filter {
            enabled: true,
            ..Default::default()
        };
        filter.ignored.insert(program(&snap.leaks[0]));
        let ann = LeakAnnotations::compute(&snap, &filter);
        assert_eq!(marks(&snap, &ann)[0], None);
        assert_eq!(ann.alerts.len(), 2);
        // The same sample with another filter: it starts again from `leaks`.
        filter.ignored.clear();
        let ann = LeakAnnotations::compute(&snap, &filter);
        assert_eq!(marks(&snap, &ann)[0], Some(LeakKind::Handles));
        let ann = LeakAnnotations::compute(&snap, &Filter::default());
        assert!(marks(&snap, &ann).iter().all(Option::is_none));
        assert!(ann.alerts.is_empty());
    }

    #[test]
    fn a_row_shows_the_first_kind_among_its_processes() {
        let p1 = ProcessRow {
            pid: 1,
            create_time: ProcessBirthMs(1),
            ..Default::default()
        };
        let p2 = ProcessRow {
            pid: 2,
            create_time: ProcessBirthMs(2),
            ..Default::default()
        };
        let p3 = ProcessRow {
            pid: 3,
            create_time: ProcessBirthMs(3),
            ..Default::default()
        };
        let mut ann = LeakAnnotations::default();
        ann.by_process
            .insert((1, ProcessBirthMs(1)), LeakKind::Orphans);
        ann.by_process
            .insert((3, ProcessBirthMs(3)), LeakKind::Handles);
        assert_eq!(ann.members_kind([&p1, &p2, &p3]), Some(LeakKind::Handles));
        assert_eq!(ann.members_kind([&p2]), None);
    }
}
