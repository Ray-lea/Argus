//! The logical processors a process is kept to, by either of the two means
//! Windows has: its default CPU Sets and its affinity. Here are the values a
//! process row carries, how they are read through the handle the tracker keeps
//! for each process, and the system's CPU Sets by processor. Changing them is
//! an operation (`actions`), which names the types as `actions::CoreChange`.

use serde::{Deserialize, Serialize};
#[cfg(any(windows, test))]
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(windows)]
mod system;
#[cfg(windows)]
pub(crate) use system::{core_map, read_limits, set_affinity, set_sets};

/// Logical processors as Windows names them: a mask per processor group, a
/// group without any at the end left out. Where it says what a process is kept
/// to, none means that nothing is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<u64>", into = "Vec<u64>")]
pub struct Processors(Vec<u64>);

impl From<Vec<u64>> for Processors {
    fn from(mut masks: Vec<u64>) -> Self {
        while masks.last() == Some(&0) {
            masks.pop();
        }
        Self(masks)
    }
}

impl From<Processors> for Vec<u64> {
    fn from(processors: Processors) -> Self {
        processors.0
    }
}

impl FromIterator<(u16, u8)> for Processors {
    fn from_iter<I: IntoIterator<Item = (u16, u8)>>(processors: I) -> Self {
        let mut masks = Vec::new();
        for (group, processor) in processors {
            let group = usize::from(group);
            if masks.len() <= group {
                masks.resize(group + 1, 0);
            }
            masks[group] |= bit(processor);
        }
        Self(masks)
    }
}

/// The bit of a processor in its group's mask; none for a number no group has.
fn bit(processor: u8) -> u64 {
    1u64.checked_shl(processor.into()).unwrap_or(0)
}

impl Processors {
    /// `mask` of one group.
    pub fn of_group(group: u16, mask: u64) -> Self {
        let mut masks = vec![0; usize::from(group) + 1];
        masks[usize::from(group)] = mask;
        masks.into()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|mask| mask.count_ones() as usize).sum()
    }

    pub fn contains(&self, group: u16, processor: u8) -> bool {
        self.0
            .get(usize::from(group))
            .is_some_and(|mask| mask & bit(processor) != 0)
    }

    /// The groups with processors in it, with their masks.
    pub fn groups(&self) -> impl Iterator<Item = (u16, u64)> + '_ {
        (0..)
            .zip(self.0.iter().copied())
            .filter(|(_, mask)| *mask != 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.groups().flat_map(|(group, mask)| {
            (0..64)
                .filter(move |processor| mask & bit(*processor) != 0)
                .map(move |processor| (group, processor))
        })
    }

    pub fn is_subset(&self, of: &Self) -> bool {
        self.0
            .iter()
            .enumerate()
            .all(|(group, mask)| mask & !of.0.get(group).copied().unwrap_or(0) == 0)
    }
}

/// What a process is kept to: nothing by either means when both are empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CoreLimits {
    /// Its default CPU Sets: where the scheduler puts its threads, without
    /// the affinity the process sees changing. Threads with an affinity or
    /// CPU Sets of their own are left where they are.
    #[serde(skip_serializing_if = "Processors::is_empty")]
    pub sets: Processors,
    /// Its affinity, which binds every thread and which programs it starts
    /// take over. Set together with CPU Sets, only what both hold is used,
    /// or the affinity alone where they have nothing in common.
    #[serde(skip_serializing_if = "Processors::is_empty")]
    pub affinity: Processors,
}

impl CoreLimits {
    pub fn is_free(&self) -> bool {
        self.sets.is_empty() && self.affinity.is_empty()
    }
}

/// A change of what a process is kept to. A part left out stays as it is, an
/// empty one is lifted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CoreChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sets: Option<Processors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affinity: Option<Processors>,
}

impl CoreChange {
    /// More groups than any Windows machine has.
    const MAX_GROUPS: usize = 64;

    /// Whether it can be asked for at all, on whatever processor: it changes
    /// something, and an affinity stays within one group, as Windows has it.
    pub fn acceptable(&self) -> bool {
        let bounded = |part: &Option<Processors>| {
            part.as_ref()
                .is_none_or(|processors| processors.0.len() <= Self::MAX_GROUPS)
        };
        (self.sets.is_some() || self.affinity.is_some())
            && bounded(&self.sets)
            && bounded(&self.affinity)
            && self
                .affinity
                .as_ref()
                .is_none_or(|affinity| affinity.groups().count() <= 1)
    }

    /// Whether a process it was made to is kept to what it asked for.
    pub fn fulfilled_by(&self, limits: &CoreLimits) -> bool {
        self.sets.as_ref().is_none_or(|sets| *sets == limits.sets)
            && self
                .affinity
                .as_ref()
                .is_none_or(|affinity| *affinity == limits.affinity)
    }
}

/// The system's CPU Sets and the processors they stand for.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
pub(crate) struct CoreMap {
    /// (ID, group, processor), sorted by ID.
    sets: Vec<(u32, u16, u8)>,
    /// Every logical processor.
    all: Processors,
}

#[cfg(any(windows, test))]
impl CoreMap {
    fn new(mut sets: Vec<(u32, u16, u8)>) -> Self {
        sets.sort_unstable();
        let all = sets
            .iter()
            .map(|&(_, group, processor)| (group, processor))
            .collect();
        Self { sets, all }
    }

    /// `processors` as a limit: every one there is limits nothing.
    fn limit(&self, processors: Processors) -> Processors {
        if self.all.is_subset(&processors) {
            Processors::default()
        } else {
            processors
        }
    }

    /// Whether it names only processors there are. Windows takes a CPU Set
    /// that does not exist without a word.
    pub(crate) fn has(&self, processors: &Processors) -> bool {
        processors.is_subset(&self.all)
    }

    fn ids(&self, processors: &Processors) -> Vec<u32> {
        self.sets
            .iter()
            .filter(|&&(_, group, processor)| processors.contains(group, processor))
            .map(|&(id, ..)| id)
            .collect()
    }

    fn processors(&self, ids: &[u32]) -> Processors {
        let processors = ids
            .iter()
            .filter_map(|id| {
                let found = self.sets.binary_search_by_key(id, |&(id, ..)| id).ok()?;
                let (_, group, processor) = self.sets[found];
                Some((group, processor))
            })
            .collect();
        self.limit(processors)
    }

    fn several_groups(&self) -> bool {
        self.all.groups().nth(1).is_some()
    }

    /// Every processor of `group`, as a mask.
    fn group(&self, group: u16) -> u64 {
        self.all.0.get(usize::from(group)).copied().unwrap_or(0)
    }

    /// What an affinity `mask` in `group` limits a process to. The whole group
    /// is where Windows puts a process by default, or the group its affinity
    /// is given in when it may run in the others too; only a process
    /// `confined` to it, where others are not, is limited by it.
    fn affinity(&self, group: u16, mask: u64, confined: bool) -> Processors {
        let whole = self.group(group);
        if mask & whole == whole && !confined {
            Processors::default()
        } else {
            Processors::of_group(group, mask & whole)
        }
    }
}

/// The last map read, with the number of processors it is of.
#[cfg(any(windows, test))]
#[derive(Default)]
struct MapCache {
    logical: u32,
    map: Option<Arc<CoreMap>>,
    retry_at: Option<Instant>,
}

#[cfg(any(windows, test))]
impl MapCache {
    fn get(
        &mut self,
        logical: u32,
        now: Instant,
        enumerate: impl FnOnce() -> Vec<(u32, u16, u8)>,
    ) -> Option<Arc<CoreMap>> {
        if logical == 0 {
            return None;
        }
        if self.logical == logical && self.retry_at.is_none_or(|deadline| now < deadline) {
            return self.map.clone();
        }
        // Never apply IDs from the previous topology.
        self.logical = logical;
        self.map = None;
        self.retry_at = Some(now + Duration::from_secs(5));
        let sets = enumerate();
        if sets.len() != logical as usize {
            crate::diagnostics::warn(
                "process.cores.sets",
                format!("{} CPU Sets for {logical} processors", sets.len()),
            );
            return None;
        }
        self.map = Some(Arc::new(CoreMap::new(sets)));
        self.retry_at = None;
        self.map.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreChange, CoreLimits, CoreMap, Duration, Instant, MapCache, Processors};

    fn listed(processors: &[(u16, u8)]) -> Processors {
        processors.iter().copied().collect()
    }

    #[test]
    fn processors_keep_their_groups_and_compare_by_what_they_hold() {
        let some = listed(&[(1, 63), (0, 2), (0, 0)]);
        assert_eq!(some.len(), 3);
        assert_eq!(some.iter().collect::<Vec<_>>(), [(0, 0), (0, 2), (1, 63)]);
        assert!(some.contains(1, 63) && !some.contains(1, 0) && !some.contains(2, 0));
        assert!(!some.contains(0, 64) && !some.contains(0, 200));
        assert!(listed(&[(0, 2)]).is_subset(&some));
        assert!(!some.is_subset(&listed(&[(0, 0), (0, 2)])));
        // A group without processors at the end says nothing.
        assert_eq!(Processors::from(vec![5, 0, 0]), listed(&[(0, 0), (0, 2)]));
        assert_eq!(Processors::of_group(2, 0), Processors::default());
        assert!(Processors::default().is_empty());
        let wire = serde_json::to_string(&some).unwrap();
        assert_eq!(wire, format!("[5,{}]", 1u64 << 63));
        assert_eq!(serde_json::from_str::<Processors>(&wire).unwrap(), some);
    }

    #[test]
    fn a_change_must_change_something_and_keep_affinity_in_one_group() {
        let both = listed(&[(0, 0), (1, 0)]);
        assert!(!CoreChange::default().acceptable());
        let sets = |processors| CoreChange {
            sets: Some(processors),
            affinity: None,
        };
        let affinity = |processors| CoreChange {
            sets: None,
            affinity: Some(processors),
        };
        assert!(sets(both.clone()).acceptable());
        assert!(!affinity(both).acceptable());
        assert!(affinity(listed(&[(1, 0), (1, 7)])).acceptable());
        assert!(affinity(Processors::default()).acceptable());
        assert!(!sets(Processors::from(vec![1; 65])).acceptable());
    }

    #[test]
    fn a_change_is_fulfilled_by_what_it_names_alone() {
        let limits = CoreLimits {
            sets: listed(&[(0, 1)]),
            affinity: listed(&[(0, 1), (0, 2)]),
        };
        let mut change = CoreChange {
            sets: Some(limits.sets.clone()),
            affinity: None,
        };
        assert!(change.fulfilled_by(&limits));
        change.affinity = Some(Processors::default());
        assert!(!change.fulfilled_by(&limits));
        assert!(!limits.is_free() && CoreLimits::default().is_free());
    }

    #[test]
    fn sets_translate_to_processors_and_back() {
        // Set IDs out of order and unlike the processor numbers.
        let map = CoreMap::new(vec![(259, 0, 2), (256, 0, 0), (300, 1, 0), (257, 0, 1)]);
        assert_eq!(map.ids(&listed(&[(0, 2), (1, 0)])), [259, 300]);
        assert_eq!(map.processors(&[300, 257]), listed(&[(0, 1), (1, 0)]));
        // Every set, none, or one that is not there limits nothing.
        for free in [&[300, 259, 257, 256][..], &[], &[1]] {
            assert!(map.processors(free).is_empty());
        }
        assert!(map.has(&listed(&[(1, 0)])));
        assert!(!map.has(&listed(&[(0, 3)])) && !map.has(&listed(&[(2, 0)])));
    }

    #[test]
    fn an_affinity_of_a_whole_group_limits_only_a_process_confined_to_it() {
        let map = CoreMap::new(vec![(1, 0, 0), (2, 0, 1), (3, 1, 0), (4, 1, 1)]);
        assert!(map.several_groups());
        assert!(map.affinity(0, 0b11, false).is_empty());
        assert_eq!(map.affinity(1, 0b11, true), listed(&[(1, 0), (1, 1)]));
        assert_eq!(map.affinity(1, 0b10, false), listed(&[(1, 1)]));
        assert!(!CoreMap::new(vec![(1, 0, 0), (2, 0, 1)]).several_groups());
    }

    #[test]
    fn the_map_is_read_again_until_complete_and_when_the_processors_change() {
        let mut cache = MapCache::default();
        let start = Instant::now();
        let unused = || panic!("unexpected enumeration");
        let two = || vec![(10, 0, 0), (20, 0, 1)];
        assert!(cache.get(0, start, unused).is_none());
        assert!(cache.get(2, start, || vec![(10, 0, 0)]).is_none());
        assert!(cache.get(2, start, unused).is_none());
        let now = start + Duration::from_secs(5);
        let first = cache.get(2, now, two).unwrap();
        assert_eq!(first.ids(&listed(&[(0, 1)])), [20]);
        let later = now + Duration::from_secs(60);
        assert_eq!(cache.get(2, later, unused).unwrap(), first);
        // Another number of processors never keeps the old IDs.
        assert!(cache.get(1, later, Vec::new).is_none());
        let fresh = cache
            .get(2, later, || vec![(30, 0, 0), (40, 0, 1)])
            .unwrap();
        assert_eq!(fresh.ids(&listed(&[(0, 1)])), [40]);
    }
}
