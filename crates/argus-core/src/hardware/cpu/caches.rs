//! Which level-3 cache serves each logical processor, and whether the cores
//! behind one cache are a whole AMD CCD.

use serde::{Deserialize, Serialize};

#[cfg(any(windows, test))]
use super::CpuThread;

/// One level-3 cache; `CpuThread::l3` says which processors it serves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct L3Cache {
    pub bytes: u64,
    /// The processors it serves are exactly one AMD CCD. False where two
    /// caches share a die (Zen 2, compact-core servers, some APUs), on other
    /// vendors' processors, and where nothing says.
    pub ccd: bool,
}

/// A cache as Windows lists it: its size and a (group, mask) per group.
#[cfg(any(windows, test))]
pub(super) struct Listed {
    pub bytes: u64,
    pub masks: Vec<(u16, usize)>,
}

/// Gives each of `threads`, sorted by (group, processor), the index of the
/// cache serving it, and returns the caches in the order of their first
/// processor. A cache serving none of them is left out.
#[cfg(any(windows, test))]
pub(super) fn assign(threads: &mut [CpuThread], listed: &[Listed]) -> Vec<L3Cache> {
    let mut caches = Vec::new();
    let mut numbers = vec![None; listed.len()];
    for thread in threads {
        thread.l3 = listed
            .iter()
            .position(|cache| {
                cache.masks.iter().any(|(group, mask)| {
                    *group == thread.group && mask & (1usize << thread.processor) != 0
                })
            })
            .map(|found| {
                *numbers[found].get_or_insert_with(|| {
                    caches.push(L3Cache {
                        bytes: listed[found].bytes,
                        ccd: false,
                    });
                    (caches.len() - 1) as u16
                })
            });
    }
    caches
}

/// Marks the caches as CCDs when each serves a die of its own. `die_of` reads
/// the die of a processor (`amd_die`); where the processor does not say, Zen 3
/// is known to put one cache on each die. One cache alone is not marked: the
/// processor may be a single piece of silicon.
#[cfg(any(windows, test))]
pub(super) fn mark_ccds(
    caches: &mut [L3Cache],
    threads: &[CpuThread],
    (vendor, family, model): (&str, u32, u32),
    die_of: impl FnMut(&CpuThread) -> Option<u32> + Send,
) {
    if vendor != "AuthenticAMD" || caches.len() < 2 {
        return;
    }
    let firsts: Vec<_> = (0..caches.len() as u16)
        .filter_map(|cache| threads.iter().find(|t| t.l3 == Some(cache)))
        .collect();
    let dies = std::thread::scope(|scope| {
        // The reader moves its thread between processors: never the caller's.
        std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                firsts.into_iter().map(die_of).collect::<Vec<_>>()
            })
            .inspect_err(|e| {
                crate::diagnostics::warn("cpu.topology.worker", crate::diagnostics::io(e))
            })
            .ok()?
            .join()
            .ok()
    });
    let Some(dies) = dies else {
        return;
    };
    let own_die = match dies.iter().copied().collect::<Option<Vec<_>>>() {
        Some(mut dies) => {
            dies.sort_unstable();
            dies.windows(2).all(|pair| pair[0] != pair[1])
        }
        // Zen 3 (Milan, Chagall, Vermeer) predates the CPUID leaf.
        None => {
            dies.iter().all(Option::is_none)
                && family == 0x19
                && matches!(model, 0x00..=0x0f | 0x20..=0x2f)
        }
    };
    if own_die {
        for cache in caches {
            cache.ccd = true;
        }
    }
}

/// The die a processor is on, from AMD's extended topology leaf (Zen 4 and
/// later): the extended APIC ID without the bits numbering processors within
/// the die. Moves the calling thread to that processor.
#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn amd_die(thread: &CpuThread) -> Option<u32> {
    use std::arch::x86_64::{__cpuid, __cpuid_count};
    const LEAF: u32 = 0x8000_0026;
    super::move_to(thread)?;
    if __cpuid(0x8000_0000).eax < LEAF {
        return None;
    }
    die_id(|level| {
        let r = __cpuid_count(LEAF, level);
        [r.eax, r.ebx, r.ecx, r.edx]
    })
}

#[cfg(all(windows, not(target_arch = "x86_64")))]
pub(super) fn amd_die(_thread: &CpuThread) -> Option<u32> {
    None
}

/// Walks the levels of the leaf to the die's.
#[cfg(any(all(windows, target_arch = "x86_64"), test))]
fn die_id(level: impl Fn(u32) -> [u32; 4]) -> Option<u32> {
    const DIE: u32 = 3;
    for index in 0..8 {
        let [eax, _, ecx, apic] = level(index);
        match (ecx >> 8) & 0xff {
            0 => return None,
            DIE => return Some(apic >> (eax & 0x1f)),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{CpuThread, L3Cache, Listed, assign, die_id, mark_ccds};

    fn threads(count: u8) -> Vec<CpuThread> {
        (0..count)
            .map(|processor| CpuThread {
                processor,
                core: u32::from(processor / 2),
                ..Default::default()
            })
            .collect()
    }

    fn listed(bytes: u64, group: u16, mask: usize) -> Listed {
        Listed {
            bytes,
            masks: vec![(group, mask)],
        }
    }

    #[test]
    fn caches_are_numbered_by_their_first_processor() {
        let mut threads = threads(8);
        // Listed out of order, one of them serving no processor of ours.
        let caches = assign(
            &mut threads,
            &[
                listed(32, 0, 0b0011_0000),
                listed(8, 1, 0b1111),
                listed(96, 0, 0b0000_1111),
            ],
        );
        assert_eq!(caches.iter().map(|c| c.bytes).collect::<Vec<_>>(), [96, 32]);
        let served: Vec<_> = threads.iter().map(|t| t.l3).collect();
        assert_eq!(served[..4], [Some(0); 4]);
        assert_eq!(served[4..6], [Some(1); 2]);
        // An LP E-core's place: no cache serves it.
        assert_eq!(served[6..], [None; 2]);
    }

    fn marked(id: (&str, u32, u32), dies: [Option<u32>; 2]) -> bool {
        let mut threads = threads(8);
        let mut caches = assign(&mut threads, &[listed(32, 0, 0x0f), listed(32, 0, 0xf0)]);
        mark_ccds(&mut caches, &threads, id, |thread| {
            dies[usize::from(thread.processor / 4)]
        });
        assert_eq!(caches[0].ccd, caches[1].ccd);
        caches[0].ccd
    }

    #[test]
    fn a_cache_is_a_ccd_only_where_it_has_the_die_to_itself() {
        const AMD: &str = "AuthenticAMD";
        // Zen 4 with two CCDs, and one die holding two caches.
        assert!(marked((AMD, 0x19, 0x61), [Some(0), Some(1)]));
        assert!(!marked((AMD, 0x1a, 0x24), [Some(0), Some(0)]));
        // Zen 3 has no leaf but one cache a die; Zen 2 has two.
        assert!(marked((AMD, 0x19, 0x21), [None, None]));
        assert!(!marked((AMD, 0x17, 0x71), [None, None]));
        // Not told, told in part, or not AMD's.
        assert!(!marked((AMD, 0x19, 0x61), [None, None]));
        assert!(!marked((AMD, 0x19, 0x21), [Some(0), None]));
        assert!(!marked(("GenuineIntel", 6, 0xbf), [Some(0), Some(1)]));
    }

    #[test]
    fn one_cache_alone_is_never_a_ccd() {
        let mut caches = [L3Cache {
            bytes: 32,
            ccd: false,
        }];
        mark_ccds(
            &mut caches,
            &threads(2),
            ("AuthenticAMD", 0x19, 0x21),
            |_| panic!("nothing to tell apart"),
        );
        assert!(!caches[0].ccd);
    }

    #[test]
    fn the_die_is_found_past_the_core_and_complex_levels() {
        // SMT pair, complex of 16, die of 16, then the socket.
        let levels = [
            [1, 2, 0x100, 0x35],
            [4, 16, 0x201, 0x35],
            [4, 16, 0x302, 0x35],
        ];
        let read = |index: u32| levels.get(index as usize).copied().unwrap_or_default();
        assert_eq!(die_id(read), Some(3));
        assert_eq!(
            die_id(|index| if index < 2 { read(index) } else { [0; 4] }),
            None
        );
    }
}
