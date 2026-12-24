//! The cores a rule keeps a program to: which part of the processor is meant,
//! rather than the numbers it has on the machine the rule was made on. It is
//! looked up on the processor the rule runs on, and still means the same
//! after the processor was changed. Cores chosen one by one mean nothing on
//! another processor, so the one they were chosen on is kept with them.

use serde::{Deserialize, Serialize};

use crate::actions::{CoreChange, Processors};
use crate::hardware::{CpuInfo, CpuThread};

/// The cores of a rule and what keeps a program to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCores {
    /// By the affinity; by CPU Sets otherwise.
    #[serde(default)]
    pub affinity: bool,
    pub choice: CoreChoice,
}

/// A part of the processor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "part", rename_all = "camelCase")]
pub enum CoreChoice {
    /// Every core: whatever limits the program is lifted.
    All,
    Performance,
    /// Efficiency cores, with the low-power ones.
    Efficient,
    LowPower,
    /// The cores behind the larger level-3 cache, where they differ.
    LargeCache,
    /// The cores behind a level-3 cache, counted from 0.
    Cache {
        index: u16,
    },
    /// A Windows processor group.
    Group {
        index: u16,
    },
    /// Cores chosen one by one.
    Listed {
        processors: Processors,
        /// The processor they were chosen on, by name and logical processors.
        processor: String,
        logical: u32,
    },
}

/// Why a rule's cores can't be had on a processor. The rest of the rule
/// applies all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// The processor's cores are not known.
    Unknown,
    /// It has no such part.
    Missing,
    /// They were chosen one by one on another processor.
    Elsewhere,
    /// They lie in several processor groups, which no affinity spans.
    Groups,
}

/// Performance, efficient and low-power cores in this order.
fn kind(thread: &CpuThread) -> u8 {
    u8::from(thread.efficient) + u8::from(thread.low_power)
}

impl CoreChoice {
    /// The processors it means on `cpu`; none at all stands for every one.
    fn processors(&self, cpu: &CpuInfo) -> Result<Processors, Unfit> {
        let threads = &cpu.threads;
        let Some(first) = threads.first() else {
            return Err(Unfit::Unknown);
        };
        let hybrid = threads.iter().any(|thread| kind(thread) != kind(first));
        // Caches and groups set cores apart only where there are several.
        let caches = !hybrid && threads.iter().any(|thread| thread.l3 != first.l3);
        let groups = threads.iter().any(|thread| thread.group != first.group);
        let sizes = || cpu.l3_caches.iter().map(|cache| cache.bytes);
        let (smallest, largest) = (sizes().min(), sizes().max());
        let those = |means: &dyn Fn(&CpuThread) -> bool| -> Processors {
            threads
                .iter()
                .filter(|thread| means(thread))
                .map(|thread| (thread.group, thread.processor))
                .collect()
        };
        let processors = match self {
            Self::All => return Ok(Processors::default()),
            Self::Performance if hybrid => those(&|thread| kind(thread) == 0),
            Self::Efficient if hybrid => those(&|thread| kind(thread) > 0),
            Self::LowPower if hybrid => those(&|thread| kind(thread) == 2),
            Self::LargeCache if caches && smallest < largest => those(&|thread| {
                let cache = thread.l3.and_then(|l3| cpu.l3_caches.get(usize::from(l3)));
                cache.map(|cache| cache.bytes) == largest
            }),
            Self::Cache { index } if caches => those(&|thread| thread.l3 == Some(*index)),
            Self::Group { index } if groups => those(&|thread| thread.group == *index),
            Self::Listed {
                processors,
                processor,
                logical,
            } => {
                if *processor != cpu.name || *logical as usize != threads.len() {
                    return Err(Unfit::Elsewhere);
                }
                those(&|thread| processors.contains(thread.group, thread.processor))
            }
            _ => Processors::default(),
        };
        if processors.is_empty() {
            Err(Unfit::Missing)
        } else {
            Ok(processors)
        }
    }
}

impl RuleCores {
    /// The change it makes to a program on `cpu`.
    pub fn change(&self, cpu: &CpuInfo) -> Result<CoreChange, Unfit> {
        let processors = self.choice.processors(cpu)?;
        // Neither means may be left to limit it.
        if processors.is_empty() {
            return Ok(CoreChange {
                sets: Some(Processors::default()),
                affinity: Some(Processors::default()),
            });
        }
        let change = if self.affinity {
            CoreChange {
                sets: None,
                affinity: Some(processors),
            }
        } else {
            CoreChange {
                sets: Some(processors),
                affinity: None,
            }
        };
        if change.acceptable() {
            Ok(change)
        } else {
            Err(Unfit::Groups)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreChoice, RuleCores, Unfit};
    use crate::actions::{CoreChange, Processors};
    use crate::hardware::{CpuInfo, CpuThread, L3Cache};

    fn by_sets(choice: CoreChoice) -> RuleCores {
        RuleCores {
            affinity: false,
            choice,
        }
    }

    /// What the choice means there by CPU Sets.
    fn sets(cpu: &CpuInfo, choice: CoreChoice) -> Result<Vec<(u16, u8)>, Unfit> {
        by_sets(choice)
            .change(cpu)
            .map(|change| change.sets.unwrap().iter().collect())
    }

    fn numbered(group: u16, numbers: std::ops::Range<u8>) -> Vec<(u16, u8)> {
        numbers.map(|number| (group, number)).collect()
    }

    /// Two performance cores of two threads, two efficiency cores and one
    /// low-power one.
    fn hybrid() -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.name = "Contoso Hybrid".into();
        cpu.threads = (0..7)
            .map(|processor| CpuThread {
                processor,
                core: u32::from(if processor < 4 {
                    processor / 2
                } else {
                    processor
                }),
                efficient: processor >= 4,
                low_power: processor == 6,
                ..Default::default()
            })
            .collect();
        cpu
    }

    /// Two caches of four cores, the first `first` MB large and the second 32.
    fn cached(first: u64) -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.name = "Contoso Stacked".into();
        cpu.l3_caches = [first, 32]
            .map(|size| L3Cache {
                bytes: size << 20,
                ..Default::default()
            })
            .to_vec();
        cpu.threads = (0..8)
            .map(|processor| CpuThread {
                processor,
                core: processor.into(),
                l3: Some(u16::from(processor / 4)),
                ..Default::default()
            })
            .collect();
        cpu
    }

    fn grouped() -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.threads = (0..8)
            .map(|number| CpuThread {
                group: u16::from(number / 4),
                processor: number % 4,
                core: number.into(),
                efficient: number % 4 == 3,
                ..Default::default()
            })
            .collect();
        cpu
    }

    #[test]
    fn kinds_of_cores_are_found_only_where_they_differ() {
        let cpu = hybrid();
        assert_eq!(sets(&cpu, CoreChoice::Performance), Ok(numbered(0, 0..4)));
        assert_eq!(sets(&cpu, CoreChoice::Efficient), Ok(numbered(0, 4..7)));
        assert_eq!(sets(&cpu, CoreChoice::LowPower), Ok(numbered(0, 6..7)));
        for choice in [
            CoreChoice::LargeCache,
            CoreChoice::Cache { index: 0 },
            CoreChoice::Group { index: 0 },
        ] {
            assert_eq!(sets(&cpu, choice), Err(Unfit::Missing));
        }
        for choice in [
            CoreChoice::Performance,
            CoreChoice::Efficient,
            CoreChoice::LowPower,
        ] {
            assert_eq!(sets(&cached(32), choice), Err(Unfit::Missing));
        }
    }

    #[test]
    fn the_larger_cache_is_found_wherever_it_is() {
        assert_eq!(
            sets(&cached(96), CoreChoice::LargeCache),
            Ok(numbered(0, 0..4))
        );
        assert_eq!(
            sets(&cached(16), CoreChoice::LargeCache),
            Ok(numbered(0, 4..8))
        );
        assert_eq!(
            sets(&cached(32), CoreChoice::LargeCache),
            Err(Unfit::Missing)
        );
        assert_eq!(
            sets(&cached(32), CoreChoice::Cache { index: 1 }),
            Ok(numbered(0, 4..8))
        );
        assert_eq!(
            sets(&cached(32), CoreChoice::Cache { index: 2 }),
            Err(Unfit::Missing)
        );
    }

    #[test]
    fn cores_chosen_one_by_one_hold_on_their_own_processor() {
        let cpu = hybrid();
        let listed = |processor: &str, logical| CoreChoice::Listed {
            processors: Processors::of_group(0, 0b1010),
            processor: processor.into(),
            logical,
        };
        assert_eq!(
            sets(&cpu, listed("Contoso Hybrid", 7)),
            Ok(vec![(0, 1), (0, 3)])
        );
        assert_eq!(
            sets(&cpu, listed("Contoso Stacked", 7)),
            Err(Unfit::Elsewhere)
        );
        // SMT was turned off since.
        assert_eq!(
            sets(&cpu, listed("Contoso Hybrid", 5)),
            Err(Unfit::Elsewhere)
        );
        let none = CoreChoice::Listed {
            processors: Processors::default(),
            processor: "Contoso Hybrid".into(),
            logical: 7,
        };
        assert_eq!(sets(&cpu, none), Err(Unfit::Missing));
    }

    #[test]
    fn an_affinity_stays_within_a_group_and_every_core_lifts_both_means() {
        let cpu = grouped();
        let performance = RuleCores {
            affinity: true,
            choice: CoreChoice::Performance,
        };
        assert_eq!(performance.change(&cpu), Err(Unfit::Groups));
        assert_eq!(
            sets(&cpu, CoreChoice::Performance).map(|all| all.len()),
            Ok(6)
        );
        let group = RuleCores {
            affinity: true,
            choice: CoreChoice::Group { index: 1 },
        };
        assert_eq!(
            group.change(&cpu),
            Ok(CoreChange {
                sets: None,
                affinity: Some(Processors::of_group(1, 0xF))
            })
        );
        assert_eq!(
            by_sets(CoreChoice::All).change(&cpu),
            Ok(CoreChange {
                sets: Some(Processors::default()),
                affinity: Some(Processors::default())
            })
        );
        assert_eq!(
            by_sets(CoreChoice::All).change(&CpuInfo::default()),
            Err(Unfit::Unknown)
        );
    }
}
