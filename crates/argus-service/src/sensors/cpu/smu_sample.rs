//! Raw frames of a power table that Argus does not decode, for the support
//! report a user asks for. The same two read-only calls as for a decoded
//! table, bounded by the table's known size: what lies behind the table is
//! not the table's and must not get into a public report. The table's
//! address stays here.
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argus_core::hardware::{CpuSensors, SmuRead, SmuSampleState, SmuTableFrame, SmuTableSample};

use super::smu::{BLOB, candidate_metrics, layout_for, table_bytes};
use super::{Affinity, Identity, Module, PciGuard};

/// Enough to tell a counter from a setpoint, short enough to wait for.
const FRAMES: usize = 3;
const SPACING: Duration = Duration::from_millis(500);
/// A reference farther away may be closer to the neighbouring frame.
const TOLERANCE: Duration = Duration::from_millis(250);
/// The least time between two samples, whoever asks.
const COOLDOWN: Duration = Duration::from_secs(10);
/// The signed module maps one page.
const PAGE: usize = 4096;

trait Table {
    fn version(&mut self) -> Result<u32, SmuRead>;
    fn read(&mut self, cells: &mut [u64]) -> Result<(), SmuRead>;
}

struct ModuleTable {
    module: Module,
}

impl ModuleTable {
    /// The bus is shared with the sensor readers and other monitors, which
    /// hold it for a few milliseconds.
    fn bus() -> Option<crate::platform::locks::BusLock> {
        (0..10).find_map(|_| PciGuard::acquire())
    }
}

impl Table for ModuleTable {
    fn version(&mut self) -> Result<u32, SmuRead> {
        let _bus = Self::bus().ok_or(SmuRead::BusBusy)?;
        let mut info = [0u64; 2];
        // info[1] is the table's physical address: used by the module only.
        self.module
            .call(b"ioctl_resolve_pm_table", &[], &mut info)
            .then(|| u32::try_from(info[0]).ok())
            .flatten()
            .ok_or(SmuRead::Failed)
    }

    fn read(&mut self, cells: &mut [u64]) -> Result<(), SmuRead> {
        let _bus = Self::bus().ok_or(SmuRead::BusBusy)?;
        (self
            .module
            .call_retry_prereq(b"ioctl_update_pm_table", &[], &mut [])
            && self.module.call(b"ioctl_read_pm_table", &[], cells))
        .then_some(())
        .ok_or(SmuRead::Failed)
    }
}

/// Admits one sample at a time and none within the cooldown of the last.
#[derive(Default)]
struct Turn {
    last: Option<Instant>,
}

impl Turn {
    fn take(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < COOLDOWN)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Samples the table; `readings` gives what the other sensors read at the
/// time of each frame, to check the offsets against.
pub(crate) fn sample(
    readings: impl Fn(Instant, Duration) -> Option<(Instant, CpuSensors)>,
) -> SmuTableSample {
    static TURN: Mutex<Turn> = Mutex::new(Turn { last: None });
    let Some(id) = Identity::current().filter(|id| !id.intel && id.family >= 0x17) else {
        return ended(None, SmuSampleState::NotNeeded);
    };
    let Ok(mut turn) = TURN.try_lock() else {
        return ended(None, SmuSampleState::Busy);
    };
    if !turn.take(Instant::now()) {
        return ended(None, SmuSampleState::Busy);
    }
    let _affinity = Affinity::set(0, 0);
    let module = match Module::open(BLOB) {
        Ok(module) => module,
        Err(state) => {
            return SmuTableSample {
                sensor_failure: Some(state),
                ..ended(None, SmuSampleState::Unavailable)
            };
        }
    };
    frames(&mut ModuleTable { module }, id, readings, SPACING)
}

fn ended(version: Option<u32>, state: SmuSampleState) -> SmuTableSample {
    SmuTableSample {
        version,
        state,
        ..Default::default()
    }
}

fn reference(at: Instant, result: Option<(Instant, CpuSensors)>) -> (Option<i32>, CpuSensors) {
    let Some((completed, mut frame)) = result else {
        return (None, CpuSensors::default());
    };
    let earliest = frame.reference_started.unwrap_or(completed);
    if at.saturating_duration_since(earliest) > TOLERANCE
        || completed.saturating_duration_since(at) > TOLERANCE
    {
        return (None, CpuSensors::default());
    }
    if frame.held_control {
        frame.control_celsius = None;
    }
    // Never shift CCD indices by removing just one held reading.
    if frame.held_ccd {
        frame.ccd_temperatures.clear();
    }
    let offset = completed.saturating_duration_since(at).as_millis() as i32
        - at.saturating_duration_since(completed).as_millis() as i32;
    (Some(offset), frame)
}

fn frames(
    table: &mut dyn Table,
    id: Identity,
    readings: impl Fn(Instant, Duration) -> Option<(Instant, CpuSensors)>,
    spacing: Duration,
) -> SmuTableSample {
    let version = match table.version() {
        Ok(version) => version,
        Err(reason) => {
            return SmuTableSample {
                attempts: vec![reason],
                ..ended(None, SmuSampleState::Unavailable)
            };
        }
    };
    if layout_for(version, id).is_ok() {
        return ended(Some(version), SmuSampleState::NotNeeded);
    }
    let Some(bytes) = table_bytes(version) else {
        return ended(Some(version), SmuSampleState::SizeUnknown);
    };
    let started = Instant::now();
    let shown = bytes.min(PAGE);
    let mut sample = SmuTableSample {
        version: Some(version),
        bytes: bytes as u32,
        ..Default::default()
    };
    let mut next = started;
    for _ in 0..FRAMES {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let mut cells = [0u64; PAGE / 8];
        let cells = &mut cells[..shown.div_ceil(8)];
        let result = table.read(cells);
        let at = Instant::now();
        next = at + spacing;
        if let Err(reason) = result {
            sample.attempts.push(reason);
            continue;
        }
        let mut words: Vec<u32> = cells
            .iter()
            .flat_map(|v| [*v as u32, (v >> 32) as u32])
            .collect();
        words.truncate(shown / 4);
        if words.iter().all(|word| *word == 0) {
            sample.attempts.push(SmuRead::Empty);
            continue;
        }
        sample.attempts.push(SmuRead::Read);
        let (reference_offset_ms, readings) = reference(at, readings(at, TOLERANCE));
        let smu_slots = readings
            .cores
            .iter()
            .map(|c| c.smu_slot)
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        sample.frames.push(SmuTableFrame {
            smu_slots,
            repeated_rails: false,
            elapsed_ms: at.duration_since(started).as_millis() as u32,
            reference_offset_ms,
            package_interval_ms: readings.package_interval_ms,
            words,
            readings,
            candidate: Vec::new(),
        });
    }
    sample.state = if sample.frames.is_empty() {
        SmuSampleState::Unavailable
    } else {
        SmuSampleState::Sampled
    };
    sample
}

/// Adds what the unconfirmed offsets give for each frame. In the asking
/// process: the service returns the table only.
pub(crate) fn with_candidates(mut sample: SmuTableSample) -> SmuTableSample {
    if let Some(version) = sample.version {
        for frame in &mut sample.frames {
            if version == 0x540208 && frame.words.len() >= 62 {
                let header: [f32; 62] = std::array::from_fn(|i| f32::from_bits(frame.words[i]));
                frame.repeated_rails = super::smu::incomplete_sample(version, &header);
            }
            frame.candidate = if frame.repeated_rails {
                Vec::new()
            } else {
                candidate_metrics(version, &frame.words)
            };
        }
    }
    sample
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::CpuMetricKind;

    struct Fake {
        version: Option<u32>,
        fill: u64,
        reads: Vec<usize>,
    }
    impl Table for Fake {
        fn version(&mut self) -> Result<u32, SmuRead> {
            self.version.ok_or(SmuRead::Failed)
        }
        fn read(&mut self, cells: &mut [u64]) -> Result<(), SmuRead> {
            self.reads.push(cells.len());
            cells.fill(self.fill);
            Ok(())
        }
    }

    const PHOENIX: Identity = Identity {
        intel: false,
        family: 0x19,
        model: 0x74,
        thermal: 0,
    };

    fn run(version: Option<u32>, id: Identity, fill: u64) -> (SmuTableSample, Vec<usize>) {
        let mut fake = Fake {
            version,
            fill,
            reads: Vec::new(),
        };
        let sample = frames(
            &mut fake,
            id,
            |at, _| {
                Some((
                    at,
                    CpuSensors {
                        package_watts: Some(25.0),
                        ..Default::default()
                    },
                ))
            },
            Duration::ZERO,
        );
        (sample, fake.reads)
    }

    #[test]
    fn references_observe_both_time_bounds_and_omit_held_temperatures() {
        let at = Instant::now();
        let sensor = CpuSensors {
            package_watts: Some(25.),
            control_celsius: Some(55.),
            held_control: true,
            ..Default::default()
        };
        for when in [
            at - Duration::from_millis(908),
            at + Duration::from_millis(251),
        ] {
            let (offset, frame) = reference(at, Some((when, sensor.clone())));
            assert_eq!(offset, None);
            assert!(frame.package_watts.is_none());
        }
        let (offset, frame) = reference(at, Some((at - Duration::from_millis(42), sensor.clone())));
        assert_eq!(offset, Some(-42));
        assert_eq!(frame.package_watts, Some(25.));
        assert_eq!(frame.control_celsius, None);
        let slow = CpuSensors {
            reference_started: Some(at - Duration::from_secs(1)),
            ..sensor
        };
        assert_eq!(reference(at, Some((at, slow))).0, None);
    }

    #[test]
    fn a_table_of_a_known_size_is_read_no_further_than_its_end() {
        let one = u64::from(1f32.to_bits()) << 32 | u64::from(1f32.to_bits());
        let (sample, reads) = run(Some(0x4c0007), PHOENIX, one);
        assert_eq!(sample.state, SmuSampleState::Sampled);
        assert_eq!(sample.bytes, 0xb00);
        assert_eq!(reads, [0xb00 / 8; FRAMES]);
        assert_eq!(sample.frames.len(), FRAMES);
        for frame in &sample.frames {
            assert_eq!(frame.words.len(), 0xb00 / 4);
            assert_eq!(frame.readings.package_watts, Some(25.0));
        }
        // A size that ends inside a cell: the cell's other half is dropped.
        let (sample, reads) = run(Some(0x4c0004), PHOENIX, one);
        assert_eq!(reads[0], 0xb1cusize.div_ceil(8));
        assert_eq!(sample.frames[0].words.len(), 0xb1c / 4);
        // Larger than the one page that the module maps.
        let (sample, reads) = run(Some(0x640207), PHOENIX, one);
        assert_eq!(reads[0], PAGE / 8);
        assert_eq!(sample.bytes, 0x100c);
        assert_eq!(sample.frames[0].words.len(), PAGE / 4);
    }

    #[test]
    fn a_table_of_an_unknown_size_or_with_a_layout_is_not_read() {
        for (version, state) in [
            // Sizes that upstream copied from a neighbour count as unknown.
            (Some(0x4c0001), SmuSampleState::SizeUnknown),
            (Some(0x650008), SmuSampleState::SizeUnknown),
            (Some(0x123456), SmuSampleState::SizeUnknown),
            (Some(0x4c0008), SmuSampleState::NotNeeded),
            (None, SmuSampleState::Unavailable),
        ] {
            let (sample, reads) = run(version, PHOENIX, 1);
            assert_eq!(sample.state, state, "{version:x?}");
            assert_eq!(sample.version, version);
            assert!(sample.frames.is_empty() && reads.is_empty());
        }
    }

    #[test]
    fn supported_hx470_never_exports_the_power_table() {
        let id = Identity {
            family: 0x1a,
            model: 0x24,
            ..PHOENIX
        };
        let (sample, reads) = run(Some(0x5d000c), id, 1);
        assert_eq!(sample.state, SmuSampleState::NotNeeded);
        assert!(reads.is_empty() && sample.frames.is_empty());
        let (sample, reads) = run(Some(0x5d000d), id, 1);
        assert_eq!(sample.state, SmuSampleState::SizeUnknown);
        assert!(reads.is_empty() && sample.frames.is_empty());
    }

    #[test]
    fn a_layout_confirmed_on_another_processor_is_sampled_at_its_own_size() {
        let raphael = Identity {
            model: 0x61,
            ..PHOENIX
        };
        assert_eq!(
            run(Some(0x540104), raphael, 1).0.state,
            SmuSampleState::NotNeeded
        );
        let (sample, _) = run(Some(0x540104), PHOENIX, 1);
        assert_eq!(sample.state, SmuSampleState::Sampled);
        assert_eq!(sample.frames[0].words.len(), 1704 / 4);
    }

    #[test]
    fn an_empty_table_is_no_sample() {
        let (sample, reads) = run(Some(0x4c0007), PHOENIX, 0);
        assert_eq!(sample.state, SmuSampleState::Unavailable);
        assert!(sample.frames.is_empty());
        assert_eq!(reads.len(), FRAMES);
    }

    #[test]
    fn samples_keep_their_distance() {
        let mut turn = Turn::default();
        let now = Instant::now();
        assert!(turn.take(now));
        assert!(!turn.take(now + COOLDOWN / 2));
        assert!(turn.take(now + COOLDOWN));
        assert!(!turn.take(now + COOLDOWN));
    }

    #[test]
    fn bus_contention_is_distinct_from_the_request_cooldown() {
        struct Locked(bool);
        impl Table for Locked {
            fn version(&mut self) -> Result<u32, SmuRead> {
                self.0.then_some(0x4c0007).ok_or(SmuRead::BusBusy)
            }
            fn read(&mut self, _: &mut [u64]) -> Result<(), SmuRead> {
                Err(SmuRead::BusBusy)
            }
        }
        for (resolved, count) in [(false, 1), (true, FRAMES)] {
            let result = frames(
                &mut Locked(resolved),
                PHOENIX,
                |_, _| panic!("unexpected reference"),
                Duration::ZERO,
            );
            assert!(result.frames.is_empty());
            assert_eq!(result.attempts, vec![SmuRead::BusBusy; count]);
            assert_eq!(result.state, SmuSampleState::Unavailable);
        }
    }

    #[test]
    fn reports_separate_failed_and_empty_reads_and_preserve_core_slots() {
        struct Partial(u8);
        impl Table for Partial {
            fn version(&mut self) -> Result<u32, SmuRead> {
                Ok(0x4c0007)
            }
            fn read(&mut self, cells: &mut [u64]) -> Result<(), SmuRead> {
                self.0 += 1;
                if self.0 == 3 {
                    cells[0] = 1;
                }
                (self.0 != 1).then_some(()).ok_or(SmuRead::Failed)
            }
        }
        let sample = frames(
            &mut Partial(0),
            PHOENIX,
            |at, _| {
                Some((
                    at,
                    CpuSensors {
                        cores: vec![argus_core::hardware::CpuCoreSensors {
                            core: 2,
                            smu_slot: Some(4),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ))
            },
            Duration::ZERO,
        );
        assert_eq!(
            sample.attempts,
            [SmuRead::Failed, SmuRead::Empty, SmuRead::Read]
        );
        assert_eq!(sample.frames.len(), 1);
        assert_eq!(sample.frames[0].smu_slots, [4]);
    }

    #[test]
    fn only_the_confirmed_repeated_rail_signature_is_flagged() {
        let mut words = vec![0; 564];
        for i in [11, 51, 56, 61] {
            words[i] = 24.04f32.to_bits();
        }
        for version in [0x540208, 0x540108, 0x540209] {
            let result = with_candidates(SmuTableSample {
                version: Some(version),
                frames: vec![SmuTableFrame {
                    words: words.clone(),
                    ..Default::default()
                }],
                ..Default::default()
            });
            assert_eq!(result.frames[0].words, words);
            assert_eq!(result.frames[0].repeated_rails, version == 0x540208);
        }
    }

    #[test]
    fn unconfirmed_offsets_are_decoded_for_the_report_only() {
        let mut words = vec![0u32; 0xb00 / 4];
        words[0x174 / 4] = 2000f32.to_bits();
        words[0x194 / 4] = 2800f32.to_bits();
        let sample = with_candidates(SmuTableSample {
            version: Some(0x4c0007),
            frames: vec![SmuTableFrame {
                words,
                ..Default::default()
            }],
            ..Default::default()
        });
        let value = |kind| {
            sample.frames[0]
                .candidate
                .iter()
                .find(|m| m.kind == kind)
                .map(|m| m.value)
        };
        assert_eq!(value(CpuMetricKind::FabricMhz), Some(2000.0));
        assert_eq!(value(CpuMetricKind::MemoryMhz), Some(2800.0));
        assert_eq!(value(CpuMetricKind::SocVoltage), None);
    }
}
