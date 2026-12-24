//! What processes are kept to, as the process list and the details read it:
//! the cores left by both means, their order, what the members of an app
//! share, and the small strip that shows them in a cell.

use super::{Layout, Part};
use argus_core::actions::{CoreLimits, Processors};
use argus_core::hardware::CpuInfo;
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;

/// The processors both means leave, or the affinity alone where they have
/// nothing in common; none where nothing is limited.
pub fn kept_to(limits: &CoreLimits) -> Cow<'_, Processors> {
    let (sets, affinity) = (&limits.sets, &limits.affinity);
    if sets.is_empty() || affinity.is_empty() {
        return Cow::Borrowed(if sets.is_empty() { affinity } else { sets });
    }
    let both: Processors = affinity
        .iter()
        .filter(|&(group, processor)| sets.contains(group, processor))
        .collect();
    if both.is_empty() {
        Cow::Borrowed(affinity)
    } else {
        Cow::Owned(both)
    }
}

/// Fewer processors first, then by which they are; a process that may run on
/// every one comes last.
pub fn compare(a: &CoreLimits, b: &CoreLimits) -> Ordering {
    let (a, b) = (kept_to(a), kept_to(b));
    a.is_empty()
        .cmp(&b.is_empty())
        .then_with(|| a.len().cmp(&b.len()))
        .then_with(|| a.iter().cmp(b.iter()))
}

/// What every process is kept to; `None` when they differ or one can't be
/// read.
pub fn shared<'a>(
    mut limits: impl Iterator<Item = Option<&'a CoreLimits>>,
) -> Option<&'a CoreLimits> {
    let first = limits.next()??;
    limits.all(|other| other == Some(first)).then_some(first)
}

/// How much of what a strip's cell stands for is among the cores shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lit {
    None,
    /// Some of it, such as one thread of a core that runs two.
    Part,
    All,
}

impl Lit {
    fn of(threads: impl IntoIterator<Item = bool>) -> Self {
        let mut threads = threads.into_iter();
        let first = threads.next().unwrap_or(false);
        if threads.any(|other| other != first) {
            Self::Part
        } else if first {
            Self::All
        } else {
            Self::None
        }
    }
}

/// Cells of a strip that look alike and touch, or a cell on its own; in
/// device pixels from the strip's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub width: u32,
    pub part: Part,
    pub lit: Lit,
}

/// How many blocks a strip sets well apart; more stand closer together.
const APART: usize = 8;

impl Layout {
    /// The layout of `cpu`, made once for all who ask on this thread: the
    /// cells of a list each need it.
    pub fn shared(cpu: &Arc<CpuInfo>) -> Option<Rc<Self>> {
        type Made = (Arc<CpuInfo>, Option<Rc<Layout>>);
        thread_local! {
            static LAST: RefCell<Option<Made>> = const { RefCell::new(None) };
        }
        LAST.with_borrow_mut(|last| match last {
            Some((of, layout)) if Arc::ptr_eq(of, cpu) || **of == **cpu => layout.clone(),
            _ => {
                let layout = Self::of(cpu).map(Rc::new);
                *last = Some((cpu.clone(), layout.clone()));
                layout
            }
        })
    }

    /// The processor in a line at most `room` device pixels wide, with the
    /// threads `shown` lit: its width and its cells. All cells are as wide as
    /// each other, in whole pixels. One stands for a thread, for a core where
    /// threads would be too fine to tell apart, or for a few of either where
    /// even those would not fit. `line` is a pixel of the interface in the
    /// device's: cells with room for it stand that far apart.
    pub fn strip(&self, shown: &[usize], room: u32, line: u32) -> (u32, Vec<Run>) {
        let line = line.max(1);
        let between = if self.blocks.len() > APART { 1 } else { 3 } * line;
        let gaps = between * (self.blocks.len() as u32).saturating_sub(1);
        let inner = room.saturating_sub(gaps).max(1) as usize;
        let threads = inner / self.len().max(1) >= 3 * line as usize;
        let units = if threads {
            self.len()
        } else {
            self.cores.len()
        };
        // Each block rounds its cells up, so a few more may have to share one.
        let mut together = units.div_ceil(inner).max(1);
        let cells = |together: usize| -> usize {
            let units = |block: &super::Block| {
                let cores = block.cores.iter();
                if threads {
                    cores.map(|core| self.cores[*core].threads.len()).sum()
                } else {
                    cores.len()
                }
            };
            let blocks = self.blocks.iter();
            blocks.map(|b| units(b).div_ceil(together)).sum()
        };
        while cells(together) > inner && cells(together) > self.blocks.len() {
            together += 1;
        }
        let is_shown = |thread: &usize| shown.binary_search(thread).is_ok();
        let blocks: Vec<(Part, Vec<Lit>)> = self
            .blocks
            .iter()
            .map(|block| {
                let cells = if threads {
                    let all: Vec<usize> = self.block_threads(block).collect();
                    all.chunks(together)
                        .map(|cell| Lit::of(cell.iter().map(is_shown)))
                        .collect()
                } else {
                    let threads = |core: &usize| self.cores[*core].threads.iter();
                    block
                        .cores
                        .chunks(together)
                        .map(|cell| Lit::of(cell.iter().flat_map(threads).map(is_shown)))
                        .collect()
                };
                (block.part, cells)
            })
            .collect();
        let pitch = (inner / cells(together).max(1)).max(1) as u32;
        let gap = if pitch >= 3 * line { line } else { 0 };
        let mut runs: Vec<Run> = Vec::new();
        let mut at = 0;
        for (part, cells) in blocks {
            if !runs.is_empty() {
                at += between;
            }
            for (index, lit) in cells.into_iter().enumerate() {
                match runs.last_mut().filter(|_| index > 0) {
                    Some(run) if gap == 0 && run.lit == lit => run.width += pitch,
                    _ => runs.push(Run {
                        start: at,
                        width: pitch - gap,
                        part,
                        lit,
                    }),
                }
                at += pitch;
            }
            at -= gap;
        }
        (at, runs)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cpu, hybrid, two_ccds};
    use super::{CoreLimits, Layout, Lit, Part, Processors, Run, compare, kept_to, shared};
    use std::cmp::Ordering;
    use std::rc::Rc;
    use std::sync::Arc;

    fn limits(sets: u64, affinity: u64) -> CoreLimits {
        let of = |mask| match mask {
            0 => Processors::default(),
            mask => Processors::of_group(0, mask),
        };
        CoreLimits {
            sets: of(sets),
            affinity: of(affinity),
        }
    }

    #[test]
    fn both_means_leave_what_they_share_or_the_affinity() {
        let left = |sets, affinity| kept_to(&limits(sets, affinity)).into_owned();
        assert!(left(0, 0).is_empty());
        assert_eq!(left(0b11, 0), Processors::of_group(0, 0b11));
        assert_eq!(left(0, 0b110), Processors::of_group(0, 0b110));
        assert_eq!(left(0b11, 0b110), Processors::of_group(0, 0b10));
        assert_eq!(left(0b11, 0b1100), Processors::of_group(0, 0b1100));
    }

    #[test]
    fn the_most_limited_come_first_and_the_free_last() {
        let mut order = [
            limits(0, 0),
            limits(0xFF, 0),
            limits(0b1100, 0),
            limits(0, 0b11),
            limits(0b11, 0b110),
        ];
        order.sort_by(compare);
        assert_eq!(
            order,
            [
                limits(0b11, 0b110),
                limits(0, 0b11),
                limits(0b1100, 0),
                limits(0xFF, 0),
                limits(0, 0)
            ]
        );
        // The same cores, whichever means keeps a process to them.
        assert_eq!(compare(&limits(3, 0), &limits(0, 3)), Ordering::Equal);
    }

    #[test]
    fn only_what_all_have_is_shared() {
        let (one, other) = (limits(1, 0), limits(2, 0));
        assert_eq!(shared([Some(&one), Some(&one)].into_iter()), Some(&one));
        assert_eq!(shared([Some(&one), Some(&other)].into_iter()), None);
        assert_eq!(shared([Some(&one), None].into_iter()), None);
        assert_eq!(shared([None, None].into_iter()), None);
        assert_eq!(shared([].into_iter()), None);
    }

    #[test]
    fn a_layout_is_made_once_for_the_same_processor() {
        let small = Arc::new(cpu(&[(4, 1, 0, None)], &[], 64));
        let first = Layout::shared(&small).unwrap();
        // Read again, whether or not it is the very same reading.
        assert!(Rc::ptr_eq(&first, &Layout::shared(&small).unwrap()));
        let again = Arc::new((*small).clone());
        assert!(Rc::ptr_eq(&first, &Layout::shared(&again).unwrap()));
        let other = Arc::new(cpu(&[(8, 1, 0, None)], &[], 64));
        assert_eq!(Layout::shared(&other).unwrap().len(), 8);
        assert!(Layout::shared(&Arc::default()).is_none());
    }

    #[test]
    fn a_strip_has_a_cell_for_each_thread_where_they_fit() {
        // 6 cores of 2 threads, 8 and 2 of one: 22 threads in three blocks.
        let (width, runs) = hybrid().strip(&[0, 1, 12], 76, 1);
        assert_eq!(runs.len(), 22);
        assert!(runs.iter().all(|run| run.width == 2));
        assert_eq!(runs[1].start, 3);
        let lit: Vec<usize> = (0..22)
            .filter(|index| runs[*index].lit == Lit::All)
            .collect();
        assert_eq!(lit, [0, 1, 12]);
        assert!(runs.iter().all(|run| run.lit != Lit::Part));
        assert_eq!(runs[12].part, Part::Efficient);
        // The blocks stand three pixels apart, and the strip ends with a cell.
        assert_eq!(runs[12].start, runs[11].start + 2 + 3);
        assert_eq!(width, runs[21].start + 2);
        assert!(width <= 76);
    }

    #[test]
    fn a_strip_of_many_threads_goes_by_cores() {
        let ccds = two_ccds();
        let (width, runs) = ccds.strip(&[0, 1, 17], 76, 1);
        assert_eq!(runs.len(), 16);
        // One thread a core is not the same as both.
        assert_eq!((runs[0].lit, runs[8].lit), (Lit::All, Lit::Part));
        let dark = (0..16).filter(|index| runs[*index].lit == Lit::None);
        assert_eq!(dark.count(), 14);
        assert!(width <= 76);
        // With twice the pixels its threads fit.
        assert_eq!(ccds.strip(&[], 200, 1).1.len(), 32);
    }

    #[test]
    fn cells_too_fine_for_gaps_join_and_never_leave_the_room() {
        let many = Layout::of(&cpu(&[(64, 2, 0, None)], &[], 64)).unwrap();
        let (width, runs) = many.strip(&(0..32).collect::<Vec<_>>(), 76, 1);
        assert_eq!(width, 64);
        let run = |start, width, lit| Run {
            start,
            width,
            part: Part::Whole,
            lit,
        };
        assert_eq!(runs, [run(0, 16, Lit::All), run(16, 48, Lit::None)]);
        // More cores than pixels: a few of them to a cell.
        let caches: Vec<_> = (0..24).map(|l3| (8, 2, 0, Some(l3))).collect();
        let sizes = vec![(32, true); 24];
        let huge = Layout::of(&cpu(&caches, &sizes, 64)).unwrap();
        for (room, line) in [(76, 1), (95, 1), (114, 2), (152, 2), (228, 3)] {
            let (width, runs) = huge.strip(&[0], room, line);
            assert!(width <= room, "{width} of {room}");
            let lit = runs.iter().filter(|run| run.lit != Lit::None);
            assert_eq!(lit.count(), 1);
        }
    }
}
