//! The CPU worker is the only owner of the SMU mailbox. Keep the two UMC
//! fields and the original sample time locally, outside the CPU IPC reply.
use super::{AMD_READING_MAX_AGE, CachedTable, Identity, SmuState};
use argus_core::hardware::{CpuSensors, MemoryBandwidth, SensorState};
use std::sync::Mutex;
use std::time::Instant;

type Sample = Result<(Instant, [f32; 2]), SensorState>;

#[derive(Default)]
pub(in crate::sensors) struct Traffic(Mutex<Option<Sample>>);

impl Traffic {
    pub(in crate::sensors) fn supported(family: u32, model: u32, version: Option<u32>) -> bool {
        umc_index(family, model, version).is_some()
    }

    pub(in crate::sensors) fn current() -> Option<Self> {
        Identity::current()
            .filter(|id| !id.intel)
            .map(|_| Self::default())
    }

    pub(in crate::sensors) fn publish(&self, reader: &super::super::CpuReader, frame: &CpuSensors) {
        let sample = match frame.smu_state {
            Some(SmuState::Ready) => reader
                .smu
                .cached
                .as_ref()
                .filter(|table| Some(table.version) == frame.smu_table_version)
                .ok_or(SensorState::NoData)
                .and_then(|table| fields(reader.id, table)),
            Some(SmuState::UnsupportedTable) => Err(SensorState::Unsupported),
            Some(SmuState::Unavailable) => Err(SensorState::NoData),
            _ => Err(SensorState::Pending),
        };
        *self.0.lock().unwrap() = Some(sample);
    }

    pub(in crate::sensors) fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }

    pub(in crate::sensors) fn snapshot(&self) -> MemoryBandwidth {
        let sample = *self.0.lock().unwrap();
        sample
            .unwrap_or(Err(SensorState::Pending))
            .and_then(|(at, pair)| rate(at, pair))
            .unwrap_or_else(|state| MemoryBandwidth {
                state,
                ..Default::default()
            })
    }
}

// Before kernel sensors are enabled only the CPU identity is known. Once
// firmware reports a version, require an exact match for that processor.
fn umc_index(family: u32, model: u32, version: Option<u32>) -> Option<usize> {
    // Zero-based float indices for CS_UMC_READS / CS_UMC_WRITES. Never
    // substitute CCM traffic, graphics traffic or peak DRAM bandwidth.
    // See ryzen_monitor 7529c7c, src/pm_tables.c, and the Vermeer captures.
    match (family, model, version) {
        (0x17, 0x71, None | Some(0x240803 | 0x240903)) => Some(64), // Matisse
        (0x19, 0x21, None | Some(0x380804 | 0x380805 | 0x380904 | 0x380905)) => Some(68), // Vermeer
        (0x19, 0x50, None | Some(0x400005)) => Some(190),           // Cezanne
        _ => None,
    }
}

fn fields(id: Identity, table: &CachedTable) -> Sample {
    if id.intel {
        return Err(SensorState::Unsupported);
    }
    let index =
        umc_index(id.family, id.model, Some(table.version)).ok_or(SensorState::Unsupported)?;
    let pair = table
        .values
        .get(index..index + 2)
        .ok_or(SensorState::NoData)?;
    Ok((table.at, [pair[0], pair[1]]))
}

fn rate(at: Instant, pair: [f32; 2]) -> Result<MemoryBandwidth, SensorState> {
    // Firmware rates (GiB/s), not running counters. Preserve actual idle
    // zero and discard impossible values for these dual-channel DDR4 parts.
    let [read, write] = pair.map(f64::from);
    if at.elapsed() >= AMD_READING_MAX_AGE
        || ![read, write, read + write]
            .iter()
            .all(|n| (0.0..=128.0).contains(n))
    {
        return Err(SensorState::NoData);
    }
    let bytes = |n: f64| (n * 1073741824.).round() as u64;
    let (read, write) = (bytes(read), bytes(write));
    Ok(MemoryBandwidth {
        state: SensorState::Ready,
        read,
        write,
        total: read + write,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amd(family: u32, model: u32) -> Identity {
        Identity {
            intel: false,
            family,
            model,
            thermal: 0,
        }
    }

    #[test]
    fn bandwidth_uses_exact_amd_model_and_version_pairs() {
        for (id, version, index) in [
            (amd(0x17, 0x71), 0x240803, 64),
            (amd(0x17, 0x71), 0x240903, 64),
            (amd(0x19, 0x21), 0x380804, 68),
            (amd(0x19, 0x21), 0x380805, 68),
            (amd(0x19, 0x21), 0x380904, 68),
            (amd(0x19, 0x21), 0x380905, 68),
            (amd(0x19, 0x50), 0x400005, 190),
        ] {
            let mut values = vec![f32::NAN; index + 2];
            values[index..].copy_from_slice(&[1.5, 0.25]);
            let mut table = CachedTable {
                at: Instant::now(),
                version,
                values,
            };
            let (at, pair) = fields(id, &table).unwrap();
            let sample = rate(at, pair).unwrap();
            assert_eq!(
                (sample.read, sample.write, sample.total),
                (1610612736, 268435456, 1879048192)
            );
            assert_eq!(
                fields(amd(0x19, 0x61), &table),
                Err(SensorState::Unsupported)
            );
            table.values.pop();
            assert_eq!(fields(id, &table), Err(SensorState::NoData));
        }
    }

    #[test]
    fn bandwidth_replays_vermeer_and_rejects_bad_or_stale_data() {
        let traffic = Traffic::default();
        assert_eq!(traffic.snapshot().state, SensorState::Pending);
        for raw in [
            include_bytes!("../../../../vendor/cpu-layouts/fixtures/vermeer-idle_01.bin"),
            include_bytes!("../../../../vendor/cpu-layouts/fixtures/vermeer-core0_load.bin"),
        ] {
            let values = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            let table = CachedTable {
                at: Instant::now(),
                version: 0x380905,
                values,
            };
            *traffic.0.lock().unwrap() = Some(fields(amd(0x19, 0x21), &table));
            let sample = traffic.snapshot();
            assert_eq!(sample.state, SensorState::Ready);
            assert!((300_000_000..380_000_000).contains(&sample.read));
            assert!((60_000_000..85_000_000).contains(&sample.write));
            assert_eq!(sample.total, sample.read + sample.write);
            assert_eq!(traffic.snapshot(), sample);
        }
        traffic.clear();
        assert_eq!(traffic.snapshot().state, SensorState::Pending);
        let now = Instant::now();
        assert_eq!(rate(now, [0., 0.]).unwrap().total, 0);
        assert_eq!(
            rate(now - AMD_READING_MAX_AGE, [1., 2.]),
            Err(SensorState::NoData)
        );
        for invalid in [f32::NAN, -1., f32::INFINITY, 130.] {
            assert_eq!(rate(now, [1., invalid]), Err(SensorState::NoData));
        }
    }
}
