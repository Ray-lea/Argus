//! Fixed Intel client IMC free-running counters (Linux uncore_snb.c,
//! Intel PCM ClientBW). This also covers Xeon E3 with a client IMC.
//! This reader has its own lease: no timing, DIMM or SMBus query is needed.
use super::{INTEL, Identity, Module, PciGuard};
use argus_core::hardware::{MemoryBandwidth, SensorState};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Legacy,
    Dual(u32),
}

pub(in crate::sensors) fn supported(family: u32, model: u32) -> bool {
    family == 6 && Layout::detect(model).is_some()
}

impl Layout {
    fn detect(model: u32) -> Option<Self> {
        match model {
            // Sandy/Ivy Bridge, Haswell and Broadwell E3 share this layout.
            // The corresponding EP/EX and Xeon Scalable models do not.
            0x2a | 0x3a | 0x3c | 0x3d | 0x47 | 0x4e | 0x5e | 0x8e | 0x9e | 0xa5 | 0xa6 | 0x7d
            | 0x7e | 0xa7 => Some(Self::Legacy),
            0x8c => Some(Self::Dual(0x5000)),
            0x8d | 0x97 | 0x9a | 0xb7 | 0xba | 0xbf | 0xaa | 0xac | 0xb5 | 0xc5 | 0xc6 | 0xbd
            | 0xcc => Some(Self::Dual(0xd800)),
            _ => None,
        }
    }

    fn read(self, mut get: impl FnMut(u32, bool) -> Option<u64>) -> Option<Counters> {
        let Self::Dual(base) = self else {
            let read = u32::try_from(get(0x5050, false)?).ok()?;
            let write = u32::try_from(get(0x5054, false)?).ok()?;
            return (read != u32::MAX || write != u32::MAX)
                .then_some(Counters::Legacy(read, write));
        };
        let mut groups = [None; 2];
        for (slot, mc) in groups.iter_mut().zip([base, base + 0x10000]) {
            let values = [
                get(mc + 0x58, true)?,
                get(mc + 0xa0, true)?,
                get(mc + 0x40, true)?,
            ];
            if values == [u64::MAX; 3] {
                continue;
            }
            if values.contains(&u64::MAX) {
                return None;
            }
            *slot = Some(values);
        }
        groups
            .iter()
            .any(Option::is_some)
            .then_some(Counters::Dual(groups))
    }
}

#[derive(Clone, Copy)]
enum Counters {
    Legacy(u32, u32),
    Dual([Option<[u64; 3]>; 2]),
}

impl Counters {
    fn rate(self, previous: Self, elapsed: Duration) -> Option<MemoryBandwidth> {
        if elapsed.is_zero() || elapsed > crate::sensors::COUNTER_GAP {
            return None;
        }
        let [read, write, total] = match (self, previous) {
            // Each DWORD wraps after 256 GiB. Don't guess after a long gap.
            (Self::Legacy(r, w), Self::Legacy(pr, pw)) if elapsed <= Duration::from_secs(3) => {
                let r = u64::from(r.wrapping_sub(pr));
                let w = u64::from(w.wrapping_sub(pw));
                [r, w, r + w]
            }
            (Self::Dual(now), Self::Dual(old)) => {
                let mut delta = [0u64; 3];
                for (new, prev) in now.into_iter().zip(old) {
                    match (new, prev) {
                        (None, None) => continue,
                        (Some(n), Some(p)) => {
                            for i in 0..3 {
                                delta[i] = delta[i].checked_add(n[i].checked_sub(p[i])?)?;
                            }
                        }
                        _ => return None,
                    }
                }
                delta
            }
            _ => return None,
        };
        let bytes = |count: u64| (count as f64 * 64.0 / elapsed.as_secs_f64()).round() as u64;
        Some(MemoryBandwidth {
            state: SensorState::Ready,
            read: bytes(read),
            write: bytes(write),
            total: bytes(total),
        })
    }
}

#[derive(Default)]
pub(in crate::sensors) struct Source {
    reader: Option<(Layout, Module)>,
    previous: Option<(Instant, Counters)>,
    failure: Option<(Instant, SensorState)>,
}

impl Source {
    fn open() -> Result<Option<(Layout, Module)>, SensorState> {
        let layout = Identity::current()
            .filter(|id| id.intel && id.family == 6)
            .and_then(|id| Layout::detect(id.model))
            .filter(|_| argus_core::hardware::cpu_info().sockets == 1)
            .ok_or(SensorState::Unsupported)?;
        // Bus contention skips only this sample. It says nothing about the
        // device or the module, so don't start the device retry timer.
        let Some(_guard) = PciGuard::acquire() else {
            return Ok(None);
        };
        Ok(Some((layout, Module::open(INTEL)?)))
    }

    fn sample(
        &mut self,
        open: impl FnOnce() -> Result<Option<(Layout, Module)>, SensorState>,
    ) -> Result<MemoryBandwidth, SensorState> {
        if let Some((at, state)) = self.failure {
            if at.elapsed() < super::RETRY {
                return Err(state);
            }
            self.failure = None;
        }
        if self.reader.is_none() {
            self.reader = open().inspect_err(|&state| {
                self.failure = Some((Instant::now(), state));
            })?;
        }
        let (layout, module) = self.reader.as_ref().ok_or(SensorState::NoData)?;
        let now = Instant::now();
        let Some(current) = layout.read(|offset, wide| {
            let op: &[u8] = if wide {
                b"ioctl_read_qword"
            } else {
                b"ioctl_read_dword"
            };
            module.read(op, &[offset.into()])
        }) else {
            self.previous = None;
            self.reader = None;
            // A rejected register or an inaccessible BAR must not cause a
            // new device open and module load on every sampler tick.
            self.failure = Some((Instant::now(), SensorState::NoData));
            return Err(SensorState::NoData);
        };
        let (at, previous) = self
            .previous
            .replace((now, current))
            .ok_or(SensorState::Pending)?;
        current
            .rate(previous, now.saturating_duration_since(at))
            .ok_or(SensorState::NoData)
    }
}

impl crate::snapshot::Source for Source {
    type Value = MemoryBandwidth;

    fn read(&mut self) -> MemoryBandwidth {
        self.sample(Self::open)
            .unwrap_or_else(|state| MemoryBandwidth {
                state,
                ..Default::default()
            })
    }

    fn idle(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{Counters, Duration, Layout, SensorState, Source};

    #[test]
    fn busy_pci_retries_next_sample_but_module_failures_back_off() {
        let mut source = Source::default();
        assert_eq!(source.sample(|| Ok(None)), Err(SensorState::NoData));
        assert!(source.failure.is_none());
        assert_eq!(
            source.sample(|| Err(SensorState::ModuleRejected)),
            Err(SensorState::ModuleRejected)
        );
        assert_eq!(
            source.sample(|| panic!("reopened during device backoff")),
            Err(SensorState::ModuleRejected)
        );
    }

    #[test]
    fn xeon_e3_never_selects_a_server_uncore_layout() {
        for model in [0x2a, 0x3a, 0x3c, 0x47, 0x5e, 0x9e] {
            assert_eq!(Layout::detect(model), Some(Layout::Legacy));
        }
        for model in [
            0x2d, 0x3e, 0x3f, 0x4f, 0x56, 0x55, 0x6a, 0x6c, 0x8f, 0xcf, 0xad,
        ] {
            assert_eq!(Layout::detect(model), None);
        }
    }

    #[test]
    fn fixed_model_offsets_and_rates() {
        assert_eq!(Layout::detect(0x55), None);
        assert_eq!(Layout::detect(0x8c), Some(Layout::Dual(0x5000)));
        assert_eq!(Layout::detect(0x8d), Some(Layout::Dual(0xd800)));
        let layout = Layout::detect(0xb7).unwrap();
        let mut calls = vec![];
        let before = layout
            .read(|addr, wide| {
                assert!(wide);
                calls.push(addr);
                Some(100)
            })
            .unwrap();
        assert_eq!(calls, [0xd858, 0xd8a0, 0xd840, 0x1d858, 0x1d8a0, 0x1d840]);
        let mut values = [105, 103, 109, 102, 104, 107].into_iter();
        let after = layout.read(|_, _| values.next()).unwrap();
        let sample = after.rate(before, Duration::from_millis(500)).unwrap();
        assert_eq!((sample.read, sample.write, sample.total), (896, 896, 2048));
        assert!(before.rate(after, Duration::from_secs(1)).is_none());
        assert!(layout.read(|_, _| Some(u64::MAX)).is_none());
        let one = layout
            .read(|addr, _| Some(if addr >= 0x10000 { u64::MAX } else { 1 }))
            .unwrap();
        assert!(after.rate(one, Duration::from_secs(1)).is_none());
        assert_eq!(one.rate(one, Duration::from_secs(1)).unwrap().total, 0);
    }

    #[test]
    fn background_cadence_and_incomplete_frames() {
        let layout = Layout::detect(0x97).unwrap();
        let first = layout.read(|_, _| Some(0)).unwrap();
        let next = layout.read(|_, _| Some(30)).unwrap();
        let rate = next.rate(first, crate::sensors::MAX_SENSOR_POLL).unwrap();
        assert_eq!((rate.read, rate.write, rate.total), (128, 128, 128));
        assert!(next.rate(first, Duration::ZERO).is_none());
        assert!(
            next.rate(first, crate::sensors::COUNTER_GAP + Duration::from_secs(1))
                .is_none()
        );
        assert!(
            layout
                .read(|addr, _| (addr != 0xd858).then_some(10))
                .is_none()
        );
        assert!(
            layout
                .read(|addr, _| Some(if addr == 0xd8a0 { u64::MAX } else { 10 }))
                .is_none()
        );
    }

    #[test]
    fn legacy_wrap_and_long_gap() {
        let layout = Layout::detect(0x9e).unwrap();
        let current = layout
            .read(|addr, wide| {
                assert!(!wide);
                match addr {
                    0x5050 => Some(2),
                    0x5054 => Some(5),
                    _ => None,
                }
            })
            .unwrap();
        let prev = Counters::Legacy(u32::MAX - 2, 2);
        let sample = current.rate(prev, Duration::from_secs(1)).unwrap();
        assert_eq!((sample.read, sample.write, sample.total), (320, 192, 512));
        assert!(current.rate(prev, Duration::from_secs(4)).is_none());
    }
}
