//! A package may span several Windows processor groups. Conversely, one
//! group may contain processors from several packages.
use super::CpuInfo;
use std::collections::BTreeMap;

pub(super) fn assign(info: &CpuInfo, packages: &[Vec<(u16, usize)>]) -> Option<Vec<u16>> {
    if packages.len() != info.sockets as usize
        || info.threads.len() != info.logical as usize
        || info.cores == 0
        || info.cores > info.logical
    {
        return None;
    }
    let mut owners = BTreeMap::new();
    for (package, masks) in packages.iter().enumerate() {
        for &(group, mut mask) in masks {
            while mask != 0 {
                let bit = mask.trailing_zeros() as u8;
                mask &= mask - 1;
                if owners.insert((group, bit), package).is_some() {
                    return None;
                }
            }
        }
    }

    // cpu_info sorted the threads by (group, processor). Assign socket
    // numbers on first use, independently of the order of package records.
    let mut numbers = vec![None; packages.len()];
    let mut cores = vec![None; info.cores as usize];
    let mut next = 0u16;
    for thread in &info.threads {
        let package = owners.remove(&(thread.group, thread.processor))?;
        let number = match numbers[package] {
            Some(n) => n,
            None => {
                numbers[package] = Some(next);
                next = next.checked_add(1)?;
                next - 1
            }
        };
        let core = cores.get_mut(thread.core as usize)?;
        if core
            .replace(number)
            .is_some_and(|previous| previous != number)
        {
            return None;
        }
    }
    if !owners.is_empty() || usize::from(next) != packages.len() {
        return None;
    }
    cores.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::CpuThread;

    fn topology() -> CpuInfo {
        CpuInfo {
            sockets: 2,
            cores: 3,
            logical: 6,
            threads: [
                (0, 0, 0),
                (0, 1, 0),
                (0, 2, 1),
                (0, 3, 1),
                (1, 0, 2),
                (1, 1, 2),
            ]
            .map(|(group, processor, core)| CpuThread {
                group,
                processor,
                core,
                ..Default::default()
            })
            .into(),
            ..Default::default()
        }
    }

    #[test]
    fn packages_can_cross_groups_and_share_one_group() {
        let a = vec![(0, 3), (1, 3)];
        let b = vec![(0, 12)];
        let mut info = topology();
        let map = assign(&info, &[b.clone(), a.clone()]).unwrap();
        assert_eq!(map, vec![0, 1, 0]);
        assert_eq!(assign(&info, &[a, b]).unwrap(), map);
        info.core_sockets = map;
        let json = serde_json::to_value(&info).unwrap();
        let restored: CpuInfo = serde_json::from_value(json).unwrap();
        assert_eq!(restored.core_sockets, info.core_sockets);
        let old: CpuInfo = serde_json::from_str(r#"{"sockets":2}"#).unwrap();
        assert!(old.core_sockets.is_empty());
    }

    #[test]
    fn dual_xeon_reports_cover_all_logical_processors() {
        for per_socket in [36u8, 40, 44] {
            let mask = (1usize << per_socket) - 1;
            let mut info = CpuInfo {
                sockets: 2,
                cores: per_socket.into(),
                logical: u32::from(per_socket) * 2,
                ..Default::default()
            };
            for group in [0, 1] {
                for processor in 0..per_socket {
                    info.threads.push(CpuThread {
                        group,
                        processor,
                        core: (u32::from(group) * u32::from(per_socket) + u32::from(processor)) / 2,
                        ..Default::default()
                    });
                }
            }
            let owners = assign(&info, &[vec![(1, mask)], vec![(0, mask)]]).unwrap();
            let (first, second) = owners.split_at(per_socket as usize / 2);
            assert!(first.iter().all(|n| *n == 0));
            assert!(second.iter().all(|n| *n == 1));
        }
    }

    #[test]
    fn reject_holes_overlaps_split_siblings_and_unknown_threads() {
        for masks in [
            [vec![(0, 3)], vec![(0, 12)]],
            [vec![(0, 7)], vec![(0, 12), (1, 3)]],
            [vec![(0, 1)], vec![(0, 14), (1, 3)]],
            [vec![(0, 3)], vec![(0, 12), (1, 7)]],
            [vec![(0, 15), (1, 3)], vec![]],
        ] {
            assert!(assign(&topology(), &masks).is_none());
        }
    }
}
