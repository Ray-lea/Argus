//! The processor's cores as menus, dialogs and notices speak of them: the
//! names of its parts, the page of a process menu that chooses between them,
//! and the strip that shows a choice.
use super::*;
use argus_core::ProcessRow;
use argus_core::actions::{CoreChange, CoreLimits, Processors};
use argus_view_logic::cores::{Layout, Means, Part, Preset, ranges};

/// What a menu item has to do with the processor's cores.
#[derive(Clone)]
pub(super) enum CoreItem {
    /// The row that draws them, lit where the processes run now.
    Strip(Rc<Layout>, Rc<[usize]>),
    /// A choice of them: the strip shows it while it is pointed at.
    Choice(Rc<[usize]>),
}

/// More threads than this are drawn a core at a time in the strip.
const STRIP_THREADS: usize = 48;
/// Numbers longer than this are told as how many they are.
const BRIEF: usize = 24;

pub(super) fn color(part: Part, p: Palette) -> Hsla {
    match part {
        Part::Efficient => p.cpu_e,
        Part::LowPower => p.cpu_lp,
        _ => p.cpu,
    }
}

/// The name of a part, as a heading has it.
pub(super) fn part_name(part: Part) -> String {
    match part {
        Part::Whole => label("processes.cores.all"),
        Part::Performance => label("performance.cpu.coreKind.p"),
        Part::Efficient => label("performance.cpu.coreKind.e"),
        Part::LowPower => label("performance.cpu.coreKind.lp"),
        Part::Cache {
            index, ccd: true, ..
        } => format!("CCD {}", index + 1),
        Part::Cache { index, .. } => tr!("processes.cores.cache", index = index + 1),
        Part::Group(group) => tr!("processes.cores.group", index = group),
    }
}

/// A choice as a menu and the notices name it.
pub(super) fn choice_name(preset: &Preset) -> String {
    match preset.part {
        None => label("processes.cores.all"),
        Some(Part::Performance) => label("processes.cores.performance"),
        Some(Part::Efficient) => label("processes.cores.efficient"),
        Some(Part::LowPower) => label("performance.cpu.filter.lp"),
        Some(part) => with_cache(part),
    }
}

/// A part's name, and that its cache is the larger one.
fn with_cache(part: Part) -> String {
    let name = part_name(part);
    if matches!(part, Part::Cache { large: true, .. }) {
        format!("{name} · {}", label("processes.cores.large"))
    } else {
        name
    }
}

/// Cores by their numbers, or how many there are where those would be long.
pub(super) fn brief(numbers: &[usize]) -> String {
    let text = ranges(numbers);
    if text.chars().count() <= BRIEF {
        text
    } else {
        threads(numbers.len())
    }
}

pub(super) fn threads(count: usize) -> String {
    tr!("details.overview.threads", count = count)
}

/// Cores as a notice names them: a part of the processor by its name.
pub(super) fn named(layout: &Layout, numbers: &[usize]) -> String {
    layout
        .named(numbers)
        .map_or_else(|| brief(numbers), |preset| choice_name(&preset))
}

/// What a menu's choice changes. Every core stands for no limit by either
/// means; a part of the processor is kept to by CPU Sets.
fn quick(layout: &Layout, preset: &Preset) -> CoreChange {
    let sets = layout.processors(preset.threads.iter().copied());
    CoreChange {
        affinity: sets.is_empty().then(Processors::default),
        sets: Some(sets),
    }
}

/// What every process is kept to; `None` when they differ or one can't be
/// read.
pub(super) fn shared<'a>(
    mut limits: impl Iterator<Item = Option<&'a CoreLimits>>,
) -> Option<&'a CoreLimits> {
    let first = limits.next()??;
    limits.all(|other| other == Some(first)).then_some(first)
}

/// The page of a process menu that chooses the cores of `members`.
pub(super) fn menu_page(layout: &Rc<Layout>, members: &[&ProcessRow], base: &Value) -> MenuItem {
    let shared = shared(members.iter().map(|member| member.core_limits.as_ref()));
    // Processes that differ: wherever one of them runs.
    let mut now: Vec<usize> = members
        .iter()
        .flat_map(|member| match &member.core_limits {
            Some(limits) => layout.effective(limits),
            None => Vec::new(),
        })
        .collect();
    now.sort_unstable();
    now.dedup();
    let mut items = vec![MenuItem::strip(layout.clone(), now.into())];
    let mut named = false;
    for preset in layout.menu_presets() {
        let current = shared.is_some_and(|limits| {
            limits.affinity.is_empty() && layout.numbers(&limits.sets) == preset.threads
        });
        named |= current;
        let mut args = base.clone();
        args["change"] = json!(quick(layout, &preset));
        items.push(
            MenuItem::new(
                choice_name(&preset),
                FrontendAction::Dialog("cores".into(), args),
            )
            .detail(threads(preset.threads.len()))
            .checked(current)
            .choice(preset.threads.into()),
        );
    }
    items.push(MenuItem::separator());
    let choose = MenuItem::new(
        label("processes.cores.choose"),
        FrontendAction::Dialog("corePicker".into(), base.clone()),
    );
    items.push(match shared.filter(|_| !named) {
        Some(limits) => {
            let (key, means) = if limits.affinity.is_empty() {
                ("processes.cores.current", Means::Sets)
            } else {
                ("processes.cores.currentAffinity", Means::Affinity)
            };
            let numbers = layout.numbers(means.of(limits));
            choose.checked(true).detail(argus_core::i18n::format(
                key,
                &[("cores", &brief(&numbers))],
            ))
        }
        None => choose,
    });
    MenuItem::new(label("processes.menu.cores"), FrontendAction::CloseOverlay).submenu(items)
}

impl MenuItem {
    fn strip(layout: Rc<Layout>, now: Rc<[usize]>) -> Self {
        let mut item = Self::new("", FrontendAction::CloseOverlay).disabled(true);
        item.cores = Some(CoreItem::Strip(layout, now));
        item
    }

    fn choice(mut self, cores: Rc<[usize]>) -> Self {
        self.cores = Some(CoreItem::Choice(cores));
        self
    }
}

/// The processor in one line, a cell for each thread or core, `shown` ones in
/// the colour of their part.
pub(super) fn strip(layout: &Layout, shown: &[usize], p: Palette) -> Div {
    let whole_cores = layout.len() > STRIP_THREADS;
    let is_shown = |thread: &usize| shown.binary_search(thread).is_ok();
    div()
        .flex()
        .w_full()
        .h(px(14.))
        .gap(px(5.))
        .children(layout.blocks.iter().map(|block| {
            let color = color(block.part, p);
            let threads = |core: &usize| layout.cores[*core].threads.iter();
            let cells: Vec<bool> = if whole_cores {
                let any = |core| threads(core).any(is_shown);
                block.cores.iter().map(any).collect()
            } else {
                block.cores.iter().flat_map(threads).map(is_shown).collect()
            };
            div()
                .flex()
                .flex_grow(cells.len() as f32)
                .flex_basis(px(0.))
                .min_w_0()
                .gap(px(1.))
                .children(cells.into_iter().map(|on| {
                    div().flex_1().min_w_0().rounded(px(1.)).bg(if on {
                        color
                    } else {
                        p.stroke_strong
                    })
                }))
        }))
}

impl Desktop {
    /// The processor's cores; `None` before the first sample.
    pub(super) fn processor_layout(&self) -> Option<Rc<Layout>> {
        Layout::of(&self.snapshot.as_deref()?.hardware.cpu).map(Rc::new)
    }

    /// What a process of the list is kept to; `None` when it is gone or that
    /// can't be read.
    pub(super) fn core_limits(&self, pid: u32, create_time: i64) -> Option<&CoreLimits> {
        self.snapshot
            .as_deref()?
            .processes
            .iter()
            .find(|row| row.pid == pid && row.create_time.0 == create_time)?
            .core_limits
            .as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreItem, menu_page};
    use crate::frontend::{FrontendAction, MenuItem};
    use argus_core::ProcessRow;
    use argus_core::actions::{CoreChange, CoreLimits, Processors};
    use argus_core::hardware::{CpuInfo, CpuThread};
    use argus_view_logic::cores::Layout;
    use serde_json::json;
    use std::rc::Rc;

    /// Two cores of two threads, then `efficient` ones of one.
    fn layout(efficient: u8) -> Rc<Layout> {
        let mut cpu = CpuInfo::default();
        cpu.threads = (0..4 + efficient)
            .map(|processor| CpuThread {
                processor,
                core: u32::from(if processor < 4 {
                    processor / 2
                } else {
                    processor
                }),
                efficient: processor >= 4,
                ..Default::default()
            })
            .collect();
        Rc::new(Layout::of(&cpu).unwrap())
    }

    fn row(pid: u32, limits: Option<CoreLimits>) -> ProcessRow {
        ProcessRow {
            pid,
            core_limits: limits,
            ..Default::default()
        }
    }

    fn limits(sets: u64, affinity: u64) -> Option<CoreLimits> {
        let of = |mask| match mask {
            0 => Processors::default(),
            mask => Processors::of_group(0, mask),
        };
        Some(CoreLimits {
            sets: of(sets),
            affinity: of(affinity),
        })
    }

    fn page(layout: &Rc<Layout>, members: &[&ProcessRow]) -> Vec<MenuItem> {
        menu_page(layout, members, &json!({"members": members})).children
    }

    fn checked(items: &[MenuItem]) -> Vec<usize> {
        (0..items.len())
            .filter(|index| items[*index].checked)
            .collect()
    }

    #[test]
    fn every_processor_has_its_choices_and_the_picker_last() {
        let free = row(1, limits(0, 0));
        // The strip, every core, a separator, the picker.
        let uniform = page(&layout(0), &[&free]);
        assert_eq!(uniform.len(), 4);
        assert_eq!(checked(&uniform), [1]);
        assert!(uniform[0].disabled && uniform[2].separator);
        let hybrid = page(&layout(4), &[&free]);
        assert_eq!(hybrid.len(), 6);
        let FrontendAction::Dialog(kind, args) = &hybrid[5].action else {
            panic!("no dialog");
        };
        assert_eq!(kind, "corePicker");
        assert_eq!(args["members"][0]["pid"], 1);
    }

    #[test]
    fn a_choice_carries_its_change_and_every_core_lifts_both_means() {
        let items = page(&layout(4), &[&row(1, None)]);
        assert!(checked(&items).is_empty());
        let change = |index: usize| {
            let FrontendAction::Dialog(kind, args) = &items[index].action else {
                panic!("no dialog");
            };
            assert_eq!(kind, "cores");
            serde_json::from_value::<CoreChange>(args["change"].clone()).unwrap()
        };
        assert_eq!(
            change(1),
            CoreChange {
                sets: Some(Processors::default()),
                affinity: Some(Processors::default())
            }
        );
        assert_eq!(
            change(3),
            CoreChange {
                sets: Some(Processors::of_group(0, 0xF0)),
                affinity: None
            }
        );
    }

    #[test]
    fn what_all_share_is_checked_and_other_cores_are_told_on_the_picker() {
        let layout = layout(4);
        let performance = row(1, limits(0xF, 0));
        assert_eq!(checked(&page(&layout, &[&performance])), [2]);
        assert_eq!(checked(&page(&layout, &[&performance, &performance])), [2]);
        let free = row(2, limits(0, 0));
        let mixed = page(&layout, &[&performance, &free]);
        assert!(checked(&mixed).is_empty() && mixed[5].detail.is_none());
        // The same cores by affinity are another limit, and so are others.
        for limits in [limits(0, 0xF), limits(0b11, 0)] {
            let custom = page(&layout, &[&row(3, limits)]);
            assert_eq!(checked(&custom), [5]);
            assert!(custom[5].detail.is_some());
        }
    }

    #[test]
    fn the_strip_shows_where_the_processes_run() {
        let layout = layout(4);
        let run_on = |members: &[&ProcessRow]| match &page(&layout, members)[0].cores {
            Some(CoreItem::Strip(_, now)) => now.to_vec(),
            _ => panic!("no strip"),
        };
        let performance = row(1, limits(0xF, 0));
        let one = row(2, limits(0x3, 0x31));
        assert_eq!(run_on(&[&performance]), [0, 1, 2, 3]);
        assert_eq!(run_on(&[&one]), [0]);
        assert_eq!(run_on(&[&one, &row(3, limits(0xC0, 0))]), [0, 6, 7]);
        assert!(run_on(&[&row(4, None)]).is_empty());
    }
}
