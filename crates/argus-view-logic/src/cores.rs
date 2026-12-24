//! The processor as a choice of cores: what kinds of cores and caches it is
//! made of, the choices that go by them, and the selection the core picker
//! edits. Logical processors go by their number here, counted from 0 across
//! processor groups, as the performance page numbers them.

use argus_core::actions::{CoreChange, CoreLimits, Processors};
use argus_core::hardware::CpuInfo;

/// What a part of the processor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The cores of a processor that has nothing to tell them apart.
    Whole,
    Performance,
    /// Efficiency cores; among the choices, with the low-power ones.
    Efficient,
    LowPower,
    /// The cores behind a level-3 cache, counted from 0.
    Cache {
        index: usize,
        /// They are one AMD CCD.
        ccd: bool,
        /// The cache is larger than those of other parts.
        large: bool,
    },
    /// A Windows processor group.
    Group(u16),
}

/// Cores drawn together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub part: Part,
    /// Indexes into `Layout::cores`.
    pub cores: Vec<usize>,
}

/// A level-3 cache and the blocks it serves.
#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    pub bytes: u64,
    /// Its size against the largest cache of the processor, 0 to 1.
    pub share: f32,
    /// Indexes into `Layout::blocks`, one after another.
    pub blocks: std::ops::Range<usize>,
}

/// A choice that goes by the parts of the processor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// None is every core: no limit.
    pub part: Option<Part>,
    pub threads: Vec<usize>,
}

/// The least room a block takes beside others, in threads.
pub const NARROWEST: usize = 4;

/// How many caches a processor has at most for each to be a choice in a menu.
const MENU_CACHES: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Core {
    /// Logical processor numbers, in order.
    pub threads: Vec<usize>,
    pub group: u16,
}

/// Where a key moves on the drawn map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
    Up,
    Down,
    First,
    Last,
}

/// The processor as the picker draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// (group, number in the group) of each logical processor.
    threads: Vec<(u16, u8)>,
    /// The core each logical processor belongs to.
    core_of: Vec<usize>,
    pub cores: Vec<Core>,
    pub blocks: Vec<Block>,
    /// The caches under the blocks, left to right; none where a block has a
    /// cache only in part.
    pub caches: Vec<Cache>,
}

impl Layout {
    /// None before the processor is known.
    pub fn of(cpu: &CpuInfo) -> Option<Self> {
        if cpu.threads.is_empty() {
            return None;
        }
        let mut layout = Self::default();
        let mut known = std::collections::HashMap::new();
        // What each core is drawn with: its kind, then its cache.
        let mut kinds: Vec<(u8, Option<u16>)> = Vec::new();
        for (number, thread) in cpu.threads.iter().enumerate() {
            let core = *known.entry((thread.core, thread.group)).or_insert_with(|| {
                layout.cores.push(Core {
                    threads: Vec::new(),
                    group: thread.group,
                });
                kinds.push((
                    u8::from(thread.efficient) + u8::from(thread.low_power),
                    thread.l3,
                ));
                layout.cores.len() - 1
            });
            layout.cores[core].threads.push(number);
            layout.threads.push((thread.group, thread.processor));
            layout.core_of.push(core);
        }
        let hybrid = kinds.iter().any(|(kind, _)| *kind != kinds[0].0);
        for kind in 0..=2 {
            let caches = distinct(kinds.iter().filter(|(k, _)| *k == kind).map(|(_, l3)| *l3));
            // Cores without a cache of their own stand apart from those with
            // one only where that is all that tells them apart.
            let split = caches.iter().flatten().count() > 1;
            for cache in if split { caches } else { vec![None] } {
                let cores: Vec<usize> = kinds
                    .iter()
                    .enumerate()
                    .filter(|(_, (k, l3))| *k == kind && (!split || *l3 == cache))
                    .map(|(core, _)| core)
                    .collect();
                if cores.is_empty() {
                    continue;
                }
                let part = match (cache, kind) {
                    (Some(cache), _) if !hybrid => cache_part(cpu, cache),
                    (_, 0) if !hybrid => Part::Whole,
                    (_, 0) => Part::Performance,
                    (_, 1) => Part::Efficient,
                    _ => Part::LowPower,
                };
                layout.blocks.push(Block { part, cores });
            }
        }
        layout.caches = layout.cache_rail(cpu, &kinds);
        Some(layout)
    }

    /// The caches in the order of the blocks, where each serves whole blocks
    /// that stand side by side; nothing otherwise, rather than a rail that
    /// says something else.
    fn cache_rail(&self, cpu: &CpuInfo, kinds: &[(u8, Option<u16>)]) -> Vec<Cache> {
        let largest = cpu.l3_caches.iter().map(|c| c.bytes).max().unwrap_or(0);
        let mut rail: Vec<(u16, Cache)> = Vec::new();
        for (index, block) in self.blocks.iter().enumerate() {
            let serving = distinct(block.cores.iter().map(|core| kinds[*core].1));
            let [serving] = serving[..] else {
                return Vec::new();
            };
            let Some(cache) = serving else {
                continue;
            };
            let Some(bytes) = cpu.l3_caches.get(usize::from(cache)).map(|c| c.bytes) else {
                return Vec::new();
            };
            match rail.iter_mut().find(|(known, _)| *known == cache) {
                Some((_, known)) if known.blocks.end == index => known.blocks.end += 1,
                Some(_) => return Vec::new(),
                None => rail.push((
                    cache,
                    Cache {
                        bytes,
                        share: bytes as f32 / largest.max(1) as f32,
                        blocks: index..index + 1,
                    },
                )),
            }
        }
        rail.into_iter().map(|(_, cache)| cache).collect()
    }

    pub fn len(&self) -> usize {
        self.threads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.threads.is_empty()
    }

    pub fn core_of(&self, thread: usize) -> usize {
        self.core_of[thread]
    }

    /// Whether there are too many threads to number each on screen.
    pub fn dense(&self) -> bool {
        self.len() > 64
    }

    /// The blocks as they stand side by side, a row of them after another:
    /// each with how many of its cores go in a line.
    pub fn shelves(&self) -> Vec<Vec<(usize, usize)>> {
        let (side_by_side, widest) = match (self.blocks.len(), self.dense()) {
            (count @ 0..=3, false) => (count.max(1), 18),
            (count @ 0..=3, true) => (count.max(1), 40),
            (_, false) => (2, 18),
            (_, true) => (4, 40),
        };
        let all: Vec<usize> = (0..self.blocks.len()).collect();
        let cores = |block: &usize| self.blocks[*block].cores.len();
        // As many lines in every row, for cells of one size: a row with
        // fewer blocks leaves room.
        let longest = all.iter().map(cores).max().unwrap_or(1);
        let fits = |lines: &usize| {
            all.chunks(side_by_side).all(|blocks| {
                let line =
                    |block| cores(block).div_ceil(*lines) * self.block_threads_a_core(*block);
                blocks.iter().map(line).sum::<usize>() <= widest
            })
        };
        let lines = (1..longest).find(fits).unwrap_or(longest);
        all.chunks(side_by_side)
            .map(|blocks| {
                blocks
                    .iter()
                    .map(|block| {
                        let mut line = cores(block).div_ceil(lines);
                        // A small one beside others fills the room it has.
                        if all.len() > 1 {
                            let room = NARROWEST / self.block_threads_a_core(*block);
                            line = line.max(room.min(cores(block)));
                        }
                        (*block, line)
                    })
                    .collect()
            })
            .collect()
    }

    /// The core a key leads to from `core`: along the order they are drawn in,
    /// or to the line above or below within its block. The same one where
    /// there is none.
    pub fn step(&self, core: usize, step: Step) -> usize {
        let drawn: Vec<usize> = self
            .blocks
            .iter()
            .flat_map(|block| block.cores.iter().copied())
            .collect();
        let Some(at) = drawn.iter().position(|other| *other == core) else {
            return core;
        };
        // The block's cores in the drawn order, and how many go in a line.
        let mut end = 0;
        let (block, line) = self
            .shelves()
            .into_iter()
            .flatten()
            .find_map(|(block, line)| {
                let start = end;
                end += self.blocks[block].cores.len();
                (start..end).contains(&at).then_some((start..end, line))
            })
            .unwrap_or((at..at + 1, 1));
        let to = match step {
            Step::Back => at.checked_sub(1),
            Step::Forward => Some(at + 1),
            Step::First => Some(0),
            Step::Last => drawn.len().checked_sub(1),
            Step::Up => at.checked_sub(line).filter(|to| block.contains(to)),
            Step::Down => Some(at + line).filter(|to| block.contains(to)),
        };
        to.and_then(|to| drawn.get(to)).copied().unwrap_or(core)
    }

    /// The most threads a core of the block runs.
    pub fn block_threads_a_core(&self, block: usize) -> usize {
        self.blocks[block]
            .cores
            .iter()
            .map(|core| self.cores[*core].threads.len())
            .max()
            .unwrap_or(1)
    }

    /// What a process kept to `limits` has left: what both means hold, or the
    /// affinity alone where they have nothing in common.
    pub fn effective(&self, limits: &CoreLimits) -> Vec<usize> {
        let affinity = self.numbers(&limits.affinity);
        let sets = self.numbers(&limits.sets);
        let both: Vec<usize> = affinity
            .iter()
            .copied()
            .filter(|number| sets.binary_search(number).is_ok())
            .collect();
        if both.is_empty() { affinity } else { both }
    }

    /// The processor groups, where there is more than one.
    pub fn groups(&self) -> Vec<u16> {
        let groups = distinct(self.cores.iter().map(|core| core.group));
        if groups.len() > 1 { groups } else { Vec::new() }
    }

    /// Whether a core runs two or more threads.
    pub fn threaded(&self) -> bool {
        self.cores.iter().any(|core| core.threads.len() > 1)
    }

    /// The choices worth a place in a menu: every core, then the kinds of
    /// cores, or the caches where there are a few, or the processor groups.
    pub fn menu_presets(&self) -> Vec<Preset> {
        self.presets_with(false)
    }

    /// The picker's: the menu's, and the low-power efficiency cores alone.
    pub fn presets(&self) -> Vec<Preset> {
        self.presets_with(true)
    }

    fn presets_with(&self, low_power: bool) -> Vec<Preset> {
        let mut presets = vec![Preset {
            part: None,
            threads: (0..self.len()).collect(),
        }];
        let of = |parts: &[Part]| -> Vec<usize> {
            let mut threads: Vec<usize> = self
                .blocks
                .iter()
                .filter(|block| parts.contains(&block.part))
                .flat_map(|block| self.block_threads(block))
                .collect();
            threads.sort_unstable();
            threads
        };
        let has = |part| self.blocks.iter().any(|block| block.part == part);
        let mut add = |part, threads: Vec<usize>| {
            presets.push(Preset {
                part: Some(part),
                threads,
            })
        };
        let caches: Vec<Part> = self
            .blocks
            .iter()
            .map(|block| block.part)
            .filter(|part| matches!(part, Part::Cache { .. }))
            .collect();
        if has(Part::Performance) {
            add(Part::Performance, of(&[Part::Performance]));
            add(Part::Efficient, of(&[Part::Efficient, Part::LowPower]));
            if low_power && has(Part::Efficient) && has(Part::LowPower) {
                add(Part::LowPower, of(&[Part::LowPower]));
            }
        } else if (2..=MENU_CACHES).contains(&caches.len()) {
            for part in caches {
                add(part, of(&[part]));
            }
        } else {
            for group in self.groups() {
                add(
                    Part::Group(group),
                    (0..self.len())
                        .filter(|thread| self.threads[*thread].0 == group)
                        .collect(),
                );
            }
        }
        presets
    }

    fn block_threads(&self, block: &Block) -> impl Iterator<Item = usize> + '_ {
        block
            .cores
            .clone()
            .into_iter()
            .flat_map(|core| self.cores[core].threads.iter().copied())
    }

    /// The numbers as Windows names the processors; every one limits nothing.
    pub fn processors(&self, threads: impl IntoIterator<Item = usize>) -> Processors {
        let processors: Processors = threads.into_iter().map(|n| self.threads[n]).collect();
        if processors.len() == self.len() {
            Processors::default()
        } else {
            processors
        }
    }

    /// The numbers of `processors`, every one where they limit nothing.
    pub fn numbers(&self, processors: &Processors) -> Vec<usize> {
        self.threads
            .iter()
            .enumerate()
            .filter(|(_, (group, processor))| {
                processors.is_empty() || processors.contains(*group, *processor)
            })
            .map(|(number, _)| number)
            .collect()
    }
}

fn cache_part(cpu: &CpuInfo, cache: u16) -> Part {
    let index = usize::from(cache);
    let bytes = |index: usize| cpu.l3_caches.get(index).map_or(0, |c| c.bytes);
    let smallest = cpu.l3_caches.iter().map(|c| c.bytes).min().unwrap_or(0);
    Part::Cache {
        index,
        ccd: cpu.l3_caches.get(index).is_some_and(|c| c.ccd),
        large: bytes(index) > smallest,
    }
}

/// Each value once, in the order they first come.
fn distinct<T: PartialEq>(values: impl Iterator<Item = T>) -> Vec<T> {
    let mut seen = Vec::new();
    for value in values {
        if !seen.contains(&value) {
            seen.push(value);
        }
    }
    seen
}

/// Numbers as ranges: `0–7, 16`.
pub fn ranges(numbers: &[usize]) -> String {
    let mut text = String::new();
    let mut at = 0;
    while at < numbers.len() {
        let first = numbers[at];
        while numbers.get(at + 1) == Some(&(numbers[at] + 1)) {
            at += 1;
        }
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str(&first.to_string());
        if numbers[at] > first {
            text.push('–');
            text.push_str(&numbers[at].to_string());
        }
        at += 1;
    }
    text
}

/// What a change came to, as read back from the process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// It runs on every core again.
    Free,
    /// It is kept to what was asked for.
    Kept(Vec<usize>),
    /// No affinity limits it, but Windows leaves it in one processor group
    /// until it starts anew.
    Confined(u16),
    /// Something else, such as a job or the other means, holds it to these.
    Held(Vec<usize>),
}

impl Layout {
    pub fn settled(&self, change: &CoreChange, now: &CoreLimits) -> Settled {
        let left = self.effective(now);
        let wanted: Vec<&Processors> = [&change.sets, &change.affinity]
            .into_iter()
            .flatten()
            .collect();
        let lifted = wanted.iter().all(|processors| processors.is_empty());
        if left.len() == self.len() {
            return Settled::Free;
        }
        if change.fulfilled_by(now)
            && wanted
                .iter()
                .any(|processors| !processors.is_empty() && self.numbers(processors) == left)
        {
            return Settled::Kept(left);
        }
        let groups = self.groups();
        let whole = groups.into_iter().find(|group| {
            let members = (0..self.len()).filter(|number| self.threads[*number].0 == *group);
            members.eq(left.iter().copied())
        });
        match whole {
            Some(group) if lifted && change.affinity.is_some() => Settled::Confined(group),
            _ => Settled::Held(left),
        }
    }

    /// The menu's choice that is just these, if one is.
    pub fn named(&self, numbers: &[usize]) -> Option<Preset> {
        self.presets()
            .into_iter()
            .find(|preset| preset.threads == numbers)
    }
}

/// Why typed numbers name no choice of cores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeError {
    /// Processors of several groups, where only those of one can be had.
    Groups,
    /// Not numbers and ranges.
    Unreadable,
    /// A number the processor does not have; the highest is given.
    Beyond(usize),
}

/// Reads what `ranges` writes, and what people type for it: any dash, and
/// commas of any script or spaces between.
pub fn parse_ranges(text: &str, count: usize) -> Result<Vec<usize>, RangeError> {
    let spaced: String = text
        .chars()
        .map(|c| match c {
            '-' | '–' | '—' | '−' | '~' | '～' | '－' => '-',
            ',' | '，' | '、' | ';' | '；' | '،' => ' ',
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            c => c,
        })
        .collect();
    // A dash belongs to the numbers beside it, however it is spaced.
    let mut joined = String::new();
    for word in spaced.replace('-', " - ").split_whitespace() {
        if word == "-" || joined.ends_with('-') || joined.is_empty() {
            joined.push_str(word);
        } else {
            joined.push(' ');
            joined.push_str(word);
        }
    }
    let number = |digits: &str| {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(RangeError::Unreadable);
        }
        // Digits too many to count are a number too high.
        match digits.parse::<usize>() {
            Ok(number) if number < count => Ok(number),
            _ => Err(RangeError::Beyond(count.saturating_sub(1))),
        }
    };
    let mut chosen = vec![false; count];
    for word in joined.split(' ').filter(|word| !word.is_empty()) {
        let (first, last) = match word.split_once('-') {
            Some((first, last)) => (number(first)?, number(last)?),
            None => (number(word)?, number(word)?),
        };
        if first > last {
            return Err(RangeError::Unreadable);
        }
        chosen[first..=last].fill(true);
    }
    Ok((0..count).filter(|number| chosen[*number]).collect())
}

/// The two means of keeping a process to its cores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Means {
    /// CPU Sets.
    #[default]
    Sets,
    Affinity,
}

impl Means {
    pub fn of(self, limits: &CoreLimits) -> &Processors {
        match self {
            Self::Sets => &limits.sets,
            Self::Affinity => &limits.affinity,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Sets => Self::Affinity,
            Self::Affinity => Self::Sets,
        }
    }

    pub fn change(self, processors: Processors) -> CoreChange {
        match self {
            Self::Sets => CoreChange {
                sets: Some(processors),
                affinity: None,
            },
            Self::Affinity => CoreChange {
                sets: None,
                affinity: Some(processors),
            },
        }
    }
}

/// How much of a part is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    None,
    Some,
    All,
}

/// What the core picker edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub layout: Layout,
    /// What every process it is for is kept to now; None when they differ.
    current: Option<CoreLimits>,
    means: Means,
    chosen: Vec<bool>,
    single: bool,
    /// Lift the limit the other means has set.
    pub lift_other: bool,
}

impl Picker {
    /// Opens on what the processes share, by the means that limits them.
    pub fn new(layout: Layout, current: Option<CoreLimits>) -> Self {
        let means = match &current {
            Some(limits) if limits.sets.is_empty() && !limits.affinity.is_empty() => {
                Means::Affinity
            }
            _ => Means::Sets,
        };
        let mut picker = Self {
            chosen: vec![true; layout.len()],
            layout,
            current,
            means,
            single: false,
            lift_other: false,
        };
        picker.read_current();
        picker
    }

    fn read_current(&mut self) {
        let free = Processors::default();
        let processors = self
            .current
            .as_ref()
            .map_or(&free, |limits| self.means.of(limits));
        let numbers = self.layout.numbers(processors);
        self.choose(&numbers);
        self.single = self.layout.threaded()
            && self.layout.cores.iter().all(|core| {
                let chosen = core.threads.iter().filter(|n| self.chosen[**n]).count();
                chosen <= 1
            });
    }

    fn choose(&mut self, numbers: &[usize]) {
        self.chosen.fill(false);
        for number in numbers {
            self.chosen[*number] = true;
        }
    }

    pub fn means(&self) -> Means {
        self.means
    }

    /// Changes the means and keeps the cores, but for those an affinity can't
    /// hold: it stays within one processor group.
    pub fn set_means(&mut self, means: Means) {
        self.means = means;
        self.lift_other = false;
        if self.one_group() && !self.is_all() {
            let group = self.group();
            self.keep_group(group);
        }
    }

    /// The limit the other means has set on every process, if any. The two
    /// together leave a process only what both hold.
    pub fn other_limit(&self) -> Option<Vec<usize>> {
        let limits = self.current.as_ref()?;
        let other = self.means.other().of(limits);
        (!other.is_empty()).then(|| self.layout.numbers(other))
    }

    /// Whether the other means leaves nothing of what is chosen.
    pub fn disjoint(&self) -> bool {
        !self.lift_other
            && self
                .other_limit()
                .is_some_and(|other| !other.iter().any(|number| self.chosen[*number]))
    }

    pub fn single(&self) -> bool {
        self.single
    }

    /// One thread for each chosen core, or all of them again.
    pub fn set_single(&mut self, single: bool) {
        self.single = single;
        for core in 0..self.layout.cores.len() {
            if self.core_extent(core) != Extent::None {
                self.set_core(core, true);
            }
        }
    }

    pub fn chosen(&self, thread: usize) -> bool {
        self.chosen[thread]
    }

    pub fn numbers(&self) -> Vec<usize> {
        (0..self.chosen.len())
            .filter(|number| self.chosen[*number])
            .collect()
    }

    pub fn is_all(&self) -> bool {
        self.chosen.iter().all(|chosen| *chosen)
    }

    /// (cores, threads) chosen.
    pub fn counts(&self) -> (usize, usize) {
        let cores = (0..self.layout.cores.len())
            .filter(|core| self.core_extent(*core) != Extent::None)
            .count();
        (cores, self.chosen.iter().filter(|chosen| **chosen).count())
    }

    fn extent(&self, threads: impl Iterator<Item = usize>) -> Extent {
        let (mut some, mut all) = (false, true);
        for thread in threads {
            some |= self.chosen[thread];
            all &= self.chosen[thread];
        }
        match (some, all) {
            (false, _) => Extent::None,
            (true, true) => Extent::All,
            (true, false) => Extent::Some,
        }
    }

    pub fn core_extent(&self, core: usize) -> Extent {
        self.extent(self.layout.cores[core].threads.iter().copied())
    }

    /// With one thread a core, a block is whole once each core has its one.
    pub fn block_extent(&self, block: usize) -> Extent {
        let cores = &self.layout.blocks[block].cores;
        let extents: Vec<Extent> = cores.iter().map(|core| self.core_extent(*core)).collect();
        let whole = |extent: &Extent| match extent {
            Extent::All => true,
            Extent::Some => self.single,
            Extent::None => false,
        };
        if extents.iter().all(|extent| *extent == Extent::None) {
            Extent::None
        } else if extents.iter().all(whole) {
            Extent::All
        } else {
            Extent::Some
        }
    }

    /// Whether the choice must stay within one processor group.
    pub fn one_group(&self) -> bool {
        self.means == Means::Affinity && !self.layout.groups().is_empty()
    }

    /// The group chosen from: that of the first chosen processor.
    fn group(&self) -> u16 {
        let first = self.chosen.iter().position(|chosen| *chosen).unwrap_or(0);
        self.layout.threads[first].0
    }

    fn keep_group(&mut self, group: u16) {
        for (number, chosen) in self.chosen.iter_mut().enumerate() {
            *chosen &= self.layout.threads[number].0 == group;
        }
    }

    /// Before `group` is chosen from: another one is let go where only one
    /// can be had.
    fn enter_group(&mut self, group: u16) {
        if self.one_group() {
            self.keep_group(group);
        }
    }

    fn set_core(&mut self, core: usize, on: bool) {
        let threads = self.layout.cores[core].threads.clone();
        // The thread already chosen is the one kept.
        let kept = threads
            .iter()
            .copied()
            .find(|thread| self.chosen[*thread])
            .or(threads.first().copied());
        for thread in threads {
            self.chosen[thread] = on && (!self.single || Some(thread) == kept);
        }
    }

    /// Adds or removes a core, as painting over it does.
    pub fn paint_core(&mut self, core: usize, on: bool) {
        self.enter_group(self.layout.cores[core].group);
        self.set_core(core, on);
    }

    /// Adds or removes one thread of a core.
    pub fn paint_thread(&mut self, thread: usize, on: bool) {
        self.enter_group(self.layout.threads[thread].0);
        self.chosen[thread] = on;
        if on && self.single {
            // Its core's other threads give way: the switch stays true.
            let core = self.layout.core_of[thread];
            for other in self.layout.cores[core].threads.clone() {
                self.chosen[other] = other == thread;
            }
        }
    }

    /// Selects a block, or clears it where all of it is selected.
    pub fn toggle_block(&mut self, block: usize) {
        let on = self.block_extent(block) != Extent::All;
        let cores = self.layout.blocks[block].cores.clone();
        if let Some(first) = cores.first() {
            self.enter_group(self.layout.cores[*first].group);
        }
        let group = self.one_group().then(|| self.layout.cores[cores[0]].group);
        for core in cores {
            if group.is_none_or(|group| self.layout.cores[core].group == group) {
                self.set_core(core, on);
            }
        }
    }

    /// Whether what is chosen is what `preset` chooses.
    pub fn is_preset(&self, preset: &Preset) -> bool {
        let chosen = self.numbers();
        if self.single && preset.part.is_some() {
            let cores = |numbers: &[usize]| {
                distinct(numbers.iter().map(|number| self.layout.core_of[*number]))
            };
            return cores(&chosen) == cores(&preset.threads);
        }
        chosen == preset.threads
    }

    /// Chooses what `preset` names; every core is always all of its threads,
    /// as it stands for no limit.
    pub fn apply_preset(&mut self, preset: &Preset) {
        if preset.part.is_none() {
            self.single = false;
            self.chosen.fill(true);
            return;
        }
        self.choose(&preset.threads);
        if self.one_group() {
            let group = self.group();
            self.keep_group(group);
        }
        if self.single {
            self.set_single(true);
        }
    }

    /// Chooses every core that is not, and none that is; within the group
    /// chosen from, where only one can be had.
    pub fn invert(&mut self) {
        let group = (self.one_group() && !self.is_all()).then(|| self.group());
        for core in 0..self.layout.cores.len() {
            if group.is_some_and(|group| self.layout.cores[core].group != group) {
                continue;
            }
            match self.core_extent(core) {
                Extent::None => self.set_core(core, true),
                Extent::All => self.set_core(core, false),
                Extent::Some if self.single => self.set_core(core, false),
                // Single threads chosen by hand: the others of the core.
                Extent::Some => {
                    for thread in self.layout.cores[core].threads.clone() {
                        self.chosen[thread] = !self.chosen[thread];
                    }
                }
            }
        }
    }

    /// Takes typed numbers. An affinity across groups is refused rather than
    /// cut to what it can hold.
    pub fn set_text(&mut self, text: &str) -> Result<(), RangeError> {
        let numbers = parse_ranges(text, self.layout.len())?;
        let mut next = self.clone();
        next.choose(&numbers);
        if next.one_group() && !next.is_all() {
            let before = next.numbers().len();
            let group = next.group();
            next.keep_group(group);
            if next.numbers().len() != before {
                return Err(RangeError::Groups);
            }
        }
        next.single &= (0..next.layout.cores.len()).all(|core| {
            let threads = &next.layout.cores[core].threads;
            threads.iter().filter(|n| next.chosen[**n]).count() <= 1
        });
        *self = next;
        Ok(())
    }

    /// Every core again, by either means.
    pub fn reset(&mut self) {
        self.single = false;
        self.chosen.fill(true);
        self.lift_other = self.other_limit().is_some();
    }

    pub fn text(&self) -> String {
        ranges(&self.numbers())
    }

    /// What applying it asks for; None with no core chosen.
    pub fn change(&self) -> Option<CoreChange> {
        let numbers = self.numbers();
        if numbers.is_empty() {
            return None;
        }
        let mut change = self.means.change(self.layout.processors(numbers));
        if self.lift_other && self.other_limit().is_some() {
            let lifted = Some(Processors::default());
            match self.means.other() {
                Means::Sets => change.sets = lifted,
                Means::Affinity => change.affinity = lifted,
            }
        }
        Some(change)
    }

    /// Whether applying it would change something.
    pub fn changes(&self) -> bool {
        self.change().is_some_and(|change| {
            self.current
                .as_ref()
                .is_none_or(|current| !change.fulfilled_by(current))
        })
    }
}

/// What takes `change` back from a process that was kept to `before`.
pub fn undo(change: &CoreChange, before: &CoreLimits) -> CoreChange {
    CoreChange {
        sets: change.sets.as_ref().map(|_| before.sets.clone()),
        affinity: change.affinity.as_ref().map(|_| before.affinity.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CoreChange, CoreLimits, CpuInfo, Extent, Layout, Means, Part, Picker, Processors,
        RangeError, Settled, Step, parse_ranges, ranges, undo,
    };
    use argus_core::hardware::{CpuThread, L3Cache};

    /// Runs of cores: (cores, threads each, kind, cache). Groups of `split`.
    fn cpu(
        runs: &[(usize, usize, u8, Option<u16>)],
        caches: &[(u64, bool)],
        split: usize,
    ) -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.l3_caches = caches
            .iter()
            .map(|&(bytes, ccd)| L3Cache { bytes, ccd })
            .collect();
        let mut core = 0;
        for &(cores, threads, kind, l3) in runs {
            for _ in 0..cores {
                for _ in 0..threads {
                    let number = cpu.threads.len();
                    cpu.threads.push(CpuThread {
                        group: (number / split) as u16,
                        processor: (number % split) as u8,
                        core,
                        efficient: kind > 0,
                        low_power: kind == 2,
                        l3,
                    });
                }
                core += 1;
            }
        }
        cpu
    }

    fn hybrid() -> Layout {
        Layout::of(&cpu(
            &[(6, 2, 0, Some(0)), (8, 1, 1, Some(0)), (2, 1, 2, None)],
            &[(24, false)],
            64,
        ))
        .unwrap()
    }

    fn two_ccds() -> Layout {
        Layout::of(&cpu(
            &[(8, 2, 0, Some(0)), (8, 2, 0, Some(1))],
            &[(96, true), (32, true)],
            64,
        ))
        .unwrap()
    }

    fn two_groups() -> Layout {
        let runs: Vec<_> = (0..8).map(|ccd| (8, 2, 0, Some(ccd))).collect();
        Layout::of(&cpu(&runs, &[(32, true); 8], 64)).unwrap()
    }

    fn parts(layout: &Layout) -> Vec<Part> {
        layout.blocks.iter().map(|block| block.part).collect()
    }

    fn choices(layout: &Layout) -> Vec<(Option<Part>, usize)> {
        layout
            .menu_presets()
            .into_iter()
            .map(|preset| (preset.part, preset.threads.len()))
            .collect()
    }

    #[test]
    fn a_hybrid_processor_goes_by_its_kinds_of_cores() {
        let layout = hybrid();
        assert_eq!(
            parts(&layout),
            [Part::Performance, Part::Efficient, Part::LowPower]
        );
        // Low-power cores count among the efficiency cores, but stand alone
        // in the picker.
        assert_eq!(
            choices(&layout),
            [
                (None, 22),
                (Some(Part::Performance), 12),
                (Some(Part::Efficient), 10)
            ]
        );
        assert_eq!(layout.presets().last().unwrap().threads, [20, 21]);
        // One cache under the first two, none under the low-power cores.
        assert_eq!(layout.caches.len(), 1);
        assert_eq!(layout.caches[0].blocks, 0..2);
    }

    #[test]
    fn several_caches_are_choices_and_the_larger_one_is_marked() {
        let layout = two_ccds();
        let cache = |index, large| Part::Cache {
            index,
            ccd: true,
            large,
        };
        assert_eq!(parts(&layout), [cache(0, true), cache(1, false)]);
        assert_eq!(
            choices(&layout),
            [
                (None, 32),
                (Some(cache(0, true)), 16),
                (Some(cache(1, false)), 16)
            ]
        );
        assert_eq!(layout.caches[1].share, 32. / 96.);
        // Too many for a menu: the processor groups stand in.
        let large = two_groups();
        assert_eq!(large.blocks.len(), 8);
        assert_eq!(
            choices(&large),
            [
                (None, 128),
                (Some(Part::Group(0)), 64),
                (Some(Part::Group(1)), 64)
            ]
        );
    }

    #[test]
    fn a_uniform_processor_offers_every_core_and_no_other_choice() {
        let layout = Layout::of(&cpu(&[(8, 2, 0, Some(0))], &[(32, false)], 64)).unwrap();
        assert_eq!(parts(&layout), [Part::Whole]);
        assert_eq!(choices(&layout), [(None, 16)]);
        assert!(Layout::of(&CpuInfo::default()).is_none());
        // Without a word on caches the cores are still there to choose.
        let bare = Layout::of(&cpu(&[(4, 1, 0, None)], &[], 64)).unwrap();
        assert!(bare.caches.is_empty() && !bare.threaded());
        assert_eq!(bare.blocks[0].cores.len(), 4);
    }

    /// An APU of one die: two kinds of cores, each behind a cache of its own.
    #[test]
    fn kinds_of_cores_come_before_the_caches_behind_them() {
        let layout = Layout::of(&cpu(
            &[(4, 2, 0, Some(0)), (8, 2, 1, Some(1))],
            &[(16, false), (8, false)],
            64,
        ))
        .unwrap();
        assert_eq!(parts(&layout), [Part::Performance, Part::Efficient]);
        assert_eq!(layout.caches.len(), 2);
        assert_eq!(choices(&layout).len(), 3);
    }

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!(ranges(&[0, 1, 2, 3, 7, 9, 10]), "0–3, 7, 9–10");
        assert_eq!(ranges(&[]), "");
        for text in [
            "0-3,7",
            "0–3，7",
            " 3 , 0 - 2、7 ",
            "0~3 7",
            "０－３；7",
            "7 1-3 0",
        ] {
            assert_eq!(parse_ranges(text, 8), Ok(vec![0, 1, 2, 3, 7]), "{text}");
        }
        assert_eq!(parse_ranges("", 8), Ok(vec![]));
        for text in ["a", "1-", "-1", "3-1", "1-2-3", "0x1", "1.5"] {
            assert_eq!(parse_ranges(text, 8), Err(RangeError::Unreadable), "{text}");
        }
        for text in ["8", "0-8", "99999999999999999999999"] {
            assert_eq!(parse_ranges(text, 8), Err(RangeError::Beyond(7)), "{text}");
        }
    }

    #[test]
    fn the_picker_opens_on_what_the_processes_share() {
        let layout = hybrid();
        let limits = |sets: &[usize], affinity: &[usize]| CoreLimits {
            sets: layout.processors(sets.iter().copied()),
            affinity: layout.processors(affinity.iter().copied()),
        };
        let free = Picker::new(layout.clone(), Some(CoreLimits::default()));
        assert!(free.is_all() && !free.changes() && free.means() == Means::Sets);
        let set = Picker::new(layout.clone(), Some(limits(&[0, 2, 4], &[])));
        assert_eq!(set.numbers(), [0, 2, 4]);
        assert!(set.single() && !set.changes());
        // An affinity alone opens on it.
        let bound = Picker::new(layout.clone(), Some(limits(&[], &[0, 1, 12])));
        assert_eq!(
            (bound.means(), bound.text().as_str()),
            (Means::Affinity, "0–1, 12")
        );
        // Processes that differ: whatever is chosen changes something.
        let mixed = Picker::new(layout, None);
        assert!(mixed.is_all() && mixed.changes());
    }

    #[test]
    fn cores_are_chosen_whole_and_threads_by_themselves() {
        let mut picker = Picker::new(hybrid(), Some(CoreLimits::default()));
        picker.set_text("0-3").unwrap();
        assert_eq!(picker.counts(), (2, 4));
        picker.paint_core(0, false);
        picker.paint_thread(5, true);
        assert_eq!(picker.text(), "2–3, 5");
        assert_eq!(picker.core_extent(2), Extent::Some);
        picker.paint_core(2, true);
        assert_eq!(picker.text(), "2–5");
        assert_eq!(picker.block_extent(0), Extent::Some);
        picker.toggle_block(0);
        assert_eq!(picker.block_extent(0), Extent::All);
        picker.toggle_block(0);
        assert!(picker.numbers().is_empty() && picker.change().is_none());
        picker.paint_core(6, true);
        picker.invert();
        assert_eq!(picker.numbers().len(), 21);
        assert!(!picker.chosen(12));
    }

    #[test]
    fn one_thread_a_core_holds_while_the_choice_changes() {
        let mut picker = Picker::new(hybrid(), Some(CoreLimits::default()));
        picker.set_text("1, 2-3, 12").unwrap();
        picker.set_single(true);
        // The thread chosen by hand is the one that stays.
        assert_eq!(picker.numbers(), [1, 2, 12]);
        picker.paint_core(3, true);
        picker.paint_thread(3, true);
        assert_eq!(picker.numbers(), [1, 3, 6, 12]);
        let performance = picker.layout.presets()[1].clone();
        picker.apply_preset(&performance);
        assert_eq!(picker.numbers(), [0, 2, 4, 6, 8, 10]);
        assert!(picker.is_preset(&performance));
        assert_eq!(picker.block_extent(0), Extent::All);
        picker.invert();
        assert_eq!(picker.text(), "12–21");
        picker.set_single(false);
        assert_eq!(picker.text(), "12–21");
        // Every core stands for no limit, so it is never thinned out.
        picker.set_single(true);
        let all = picker.layout.presets()[0].clone();
        picker.apply_preset(&all);
        assert!(picker.is_all() && !picker.single());
        // Typing both threads of a core turns the switch off.
        picker.set_single(true);
        picker.set_text("0-1").unwrap();
        assert!(!picker.single());
    }

    #[test]
    fn an_affinity_stays_within_one_processor_group() {
        let mut picker = Picker::new(two_groups(), Some(CoreLimits::default()));
        assert!(!picker.one_group());
        picker.set_text("60-70").unwrap();
        picker.set_means(Means::Affinity);
        assert_eq!(picker.text(), "60–63");
        // Choosing in the other group moves there; painting out of it does not.
        picker.paint_core(40, true);
        assert_eq!(picker.text(), "80–81");
        assert_eq!(picker.set_text("0, 64"), Err(RangeError::Groups));
        picker.invert();
        assert_eq!(picker.numbers().len(), 62);
        assert!(picker.change().unwrap().acceptable());
        let all = picker.layout.presets()[0].clone();
        picker.apply_preset(&all);
        assert_eq!(
            picker.change(),
            Some(Means::Affinity.change(Processors::default()))
        );
    }

    #[test]
    fn a_limit_by_the_other_means_is_told_and_lifted_only_on_request() {
        let layout = hybrid();
        let limits = CoreLimits {
            sets: Processors::default(),
            affinity: layout.processors(0..4),
        };
        let mut picker = Picker::new(layout.clone(), Some(limits));
        picker.set_means(Means::Sets);
        assert_eq!(picker.other_limit(), Some(vec![0, 1, 2, 3]));
        picker.set_text("8-11").unwrap();
        assert!(picker.disjoint());
        let change = picker.change().unwrap();
        assert_eq!(
            (change.sets, change.affinity),
            (Some(layout.processors(8..12)), None)
        );
        // Every core by both means.
        let mut free = picker.clone();
        free.reset();
        assert_eq!(
            free.change(),
            Some(CoreChange {
                sets: Some(Processors::default()),
                affinity: Some(Processors::default())
            })
        );
        picker.lift_other = true;
        assert!(!picker.disjoint());
        assert_eq!(
            picker.change().unwrap().affinity,
            Some(Processors::default())
        );
    }

    #[test]
    fn blocks_stand_side_by_side_as_wide_as_the_dialog() {
        // 6 cores of two threads and 8 of one in two lines; the 2 of one have
        // room for both in one.
        assert_eq!(hybrid().shelves(), [vec![(0, 3), (1, 4), (2, 2)]]);
        assert_eq!(two_ccds().shelves(), [vec![(0, 4), (1, 4)]]);
        // Eight CCDs in two rows of four.
        let large = two_groups();
        assert!(large.dense());
        assert_eq!(large.shelves().len(), 2);
        assert!(
            large
                .shelves()
                .iter()
                .all(|shelf| shelf.len() == 4 && shelf.iter().all(|(_, cores)| *cores == 4))
        );
        let single = Layout::of(&cpu(&[(8, 2, 0, Some(0))], &[(32, false)], 64)).unwrap();
        assert_eq!(single.shelves(), [vec![(0, 8)]]);
        // A CCD left over has lines as long as those above it.
        let runs: Vec<_> = (0..3).map(|cache| (8, 2, 0, Some(cache))).collect();
        let mut odd = Layout::of(&cpu(&runs, &[(32, true); 3], 64)).unwrap();
        assert_eq!(odd.shelves().len(), 1);
        odd.blocks.extend(odd.blocks.clone());
        odd.blocks.pop();
        assert_eq!(
            odd.shelves(),
            [vec![(0, 4), (1, 4)], vec![(2, 4), (3, 4)], vec![(4, 4)]]
        );
    }

    #[test]
    fn keys_go_along_the_cores_and_up_and_down_within_a_block() {
        // Lines of three, four and two: 0–2 over 3–5, 6–9 over 10–13, 14
        // beside 15.
        let layout = hybrid();
        for (from, step, to) in [
            (0, Step::Back, 0),
            (2, Step::Forward, 3),
            (5, Step::Forward, 6),
            (15, Step::Forward, 15),
            (1, Step::Down, 4),
            (4, Step::Down, 4),
            (6, Step::Up, 6),
            (13, Step::Up, 9),
            (14, Step::Down, 14),
            (9, Step::First, 0),
            (9, Step::Last, 15),
        ] {
            assert_eq!(layout.step(from, step), to, "{from} {step:?}");
        }
    }

    #[test]
    fn what_a_change_came_to_is_what_the_process_has_left() {
        let layout = hybrid();
        let limits = |sets: std::ops::Range<usize>, affinity: std::ops::Range<usize>| CoreLimits {
            sets: layout.processors(sets),
            affinity: layout.processors(affinity),
        };
        let to_performance = Means::Sets.change(layout.processors(0..12));
        assert_eq!(
            layout.settled(&to_performance, &limits(0..12, 0..22)),
            Settled::Kept((0..12).collect())
        );
        // An affinity set before still holds: what both have, or it alone.
        assert_eq!(
            layout.settled(&to_performance, &limits(0..12, 8..16)),
            Settled::Held((8..12).collect())
        );
        assert_eq!(
            layout.settled(&to_performance, &limits(0..12, 12..16)),
            Settled::Held((12..16).collect())
        );
        // A job let Windows take the affinity without a change.
        let bound = Means::Affinity.change(layout.processors(0..2));
        assert_eq!(
            layout.settled(&bound, &limits(0..22, 0..4)),
            Settled::Held((0..4).collect())
        );
        let free = Means::Affinity.change(Processors::default());
        assert_eq!(layout.settled(&free, &CoreLimits::default()), Settled::Free);

        let layout = two_groups();
        let confined = CoreLimits {
            sets: Processors::default(),
            affinity: layout.processors(64..128),
        };
        assert_eq!(layout.settled(&free, &confined), Settled::Confined(1));
        let asked = Means::Affinity.change(layout.processors(64..128));
        assert_eq!(
            layout.settled(&asked, &confined),
            Settled::Kept((64..128).collect())
        );
        assert_eq!(
            layout.named(&(64..128).collect::<Vec<_>>()).unwrap().part,
            Some(Part::Group(1))
        );
    }

    #[test]
    fn a_change_is_taken_back_only_where_it_changed_something() {
        let layout = hybrid();
        let before = CoreLimits {
            sets: layout.processors(0..2),
            affinity: layout.processors(0..4),
        };
        let change = Means::Sets.change(Processors::default());
        assert_eq!(
            undo(&change, &before),
            CoreChange {
                sets: Some(before.sets.clone()),
                affinity: None
            }
        );
    }
}
