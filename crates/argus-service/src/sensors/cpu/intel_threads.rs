//! Intel logical processors are sampled by stationary, leased workers. A slow
//! migration during one worker's first read cannot starve the remaining cores.
use super::{Affinity, Identity, Module, telemetry::Telemetry};
use argus_core::hardware::{
    CoreTemperature, CpuCoreSensors, CpuInfo, CpuMetricKind as Kind, CpuSensorSource, CpuSensors,
    CpuThread,
};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long `Readers::sample` waits in total for freshly triggered per-thread
/// readers to complete in parallel (e.g. on slow background cadences exceeding
/// `POLICY.max_age`). Workers already in flight are skipped without waiting.
const THREAD_WAIT: Duration = Duration::from_millis(150);

pub(super) struct Readers {
    workers: Vec<(CpuThread, crate::snapshot::Reader<Option<CpuCoreSensors>>)>,
}

impl Readers {
    pub fn new(info: Arc<CpuInfo>, id: Identity, processors: &[(u16, u8)]) -> Self {
        let workers = processors
            .iter()
            .filter_map(|&(group, processor)| {
                let thread = *info.threads.get(info.thread_index(group, processor)?)?;
                let info = info.clone();
                Some((
                    thread,
                    crate::snapshot::Reader::spawn(
                        "argus-service-cpu-thread",
                        super::super::POLICY,
                        move || Source {
                            info,
                            id,
                            thread,
                            reader: None,
                            affinity: None,
                            attempt: None,
                        },
                    ),
                ))
            })
            .collect();
        Self { workers }
    }

    pub fn sample(&self, frame: &mut CpuSensors) {
        self.sample_with_wait(frame, THREAD_WAIT);
    }

    fn sample_with_wait(&self, frame: &mut CpuSensors, wait: Duration) {
        use crate::snapshot::Trigger;
        // Pass 1: collect warm readings and wake all expired idle workers in parallel.
        let mut slots: Vec<(CpuThread, Option<CpuCoreSensors>, bool)> =
            Vec::with_capacity(self.workers.len());
        let mut any_triggered = false;
        for (thread, worker) in &self.workers {
            match worker.trigger_or_cached() {
                Trigger::Cached(value) => slots.push((*thread, (*value).clone(), false)),
                Trigger::Triggered => {
                    any_triggered = true;
                    slots.push((*thread, None, true));
                }
                Trigger::Busy => slots.push((*thread, None, false)),
            }
        }
        // Pass 2: await freshly triggered workers under one shared deadline.
        if any_triggered {
            let deadline = Instant::now() + wait;
            for ((_, reading, triggered), (_, worker)) in slots.iter_mut().zip(&self.workers) {
                if *triggered {
                    *reading = worker
                        .wait_for(deadline.saturating_duration_since(Instant::now()))
                        .and_then(|value| (*value).clone());
                }
            }
        }
        frame.cores = combine(
            slots
                .into_iter()
                .map(|(thread, reading, _)| (thread, reading)),
        );
        frame.core_temperatures = frame
            .cores
            .iter()
            .filter_map(|core| {
                Some(CoreTemperature {
                    group: core.group,
                    processor: core.processor,
                    celsius: core.celsius?,
                })
            })
            .collect();
        let mean = |field: fn(&CpuCoreSensors) -> Option<f32>| {
            let values: Option<Vec<_>> = frame.cores.iter().map(field).collect();
            values
                .filter(|values| !values.is_empty())
                .map(|values| values.iter().sum::<f32>() / values.len() as f32)
        };
        let average = mean(|core| core.clock_mhz);
        let effective = mean(|core| core.effective_mhz);
        frame.metric(Kind::AverageMhz, average, CpuSensorSource::Msr);
        frame.metric(Kind::EffectiveMhz, effective, CpuSensorSource::Msr);
        frame.core_vid = frame
            .cores
            .iter()
            .filter_map(|core| core.vid)
            .reduce(f32::max)
            .or(frame.core_vid);
        let flags: Option<Vec<_>> = frame
            .cores
            .iter()
            .map(|core| core.thermal_throttling)
            .collect();
        frame.thermal_throttling = flags
            .filter(|v| !v.is_empty())
            .map(|v| v.into_iter().any(|v| v));
    }
}

struct Source {
    info: Arc<CpuInfo>,
    id: Identity,
    thread: CpuThread,
    reader: Option<(Module, Telemetry)>,
    affinity: Option<Affinity>,
    attempt: Option<Instant>,
}

impl crate::snapshot::Source for Source {
    type Value = Option<CpuCoreSensors>;
    fn read(&mut self) -> Self::Value {
        if self.reader.is_none() {
            if self
                .attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
            {
                return None;
            }
            self.attempt = Some(Instant::now());
            if self.affinity.is_none() {
                self.affinity = Some(Affinity::set(self.thread.group, self.thread.processor)?);
            }
            let module = Module::open(super::INTEL).ok()?;
            let telemetry = Telemetry::new(
                &module,
                self.id,
                &self.info,
                &[(self.thread.group, self.thread.processor)],
            );
            self.reader = Some((module, telemetry));
        }
        let (module, telemetry) = self.reader.as_mut()?;
        let mut frame = CpuSensors::default();
        telemetry.sample_cores(module, self.id, &mut frame, Instant::now(), None);
        frame.cores.into_iter().next()
    }
    fn idle(&mut self) {
        self.reader = None;
        self.affinity = None;
        self.attempt = None;
    }
}

fn combine(
    readings: impl Iterator<Item = (CpuThread, Option<CpuCoreSensors>)>,
) -> Vec<CpuCoreSensors> {
    let mut groups = BTreeMap::<u32, Vec<_>>::new();
    for (thread, reading) in readings {
        groups
            .entry(thread.core)
            .or_default()
            .push((thread, reading));
    }
    groups
        .into_values()
        .map(|members| {
            let first = members[0].0;
            let mut core = members
                .iter()
                .find_map(|(_, value)| value.clone())
                .unwrap_or_default();
            core.core = first.core;
            core.group = first.group;
            core.processor = first.processor;
            core.efficient = first.efficient;
            let mean = |field: fn(&CpuCoreSensors) -> Option<f32>| {
                let values: Option<Vec<_>> = members
                    .iter()
                    .map(|(_, value)| value.as_ref().and_then(field))
                    .collect();
                values.map(|values| values.iter().sum::<f32>() / values.len() as f32)
            };
            core.effective_mhz = mean(|core| core.effective_mhz);
            core.c0_percent = mean(|core| core.c0_percent);
            core
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Readers, combine};
    use crate::snapshot::{
        Reader,
        tests::{Callback, PATIENCE, POLICY},
    };
    use argus_core::hardware::{CpuCoreSensors, CpuSensors, CpuThread};
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn slow_cadence_collects_all_threads_and_a_stalled_thread_does_not_starve_siblings() {
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut slow_reads = 0u32;
        let mut fast_reads = 0u32;
        let mut readers = Readers {
            workers: vec![
                (
                    CpuThread {
                        core: 0,
                        processor: 0,
                        ..Default::default()
                    },
                    Reader::spawn("intel-thread-slow", POLICY, move || {
                        Callback(move || {
                            slow_reads += 1;
                            if slow_reads == 3 {
                                entered.send(()).unwrap();
                                gate.recv_timeout(PATIENCE).unwrap();
                            }
                            Some(CpuCoreSensors {
                                core: 0,
                                processor: 0,
                                clock_mhz: Some(4000. + slow_reads as f32),
                                ..Default::default()
                            })
                        })
                    }),
                ),
                (
                    CpuThread {
                        core: 1,
                        processor: 1,
                        ..Default::default()
                    },
                    Reader::spawn("intel-thread-fast", POLICY, move || {
                        Callback(move || {
                            fast_reads += 1;
                            Some(CpuCoreSensors {
                                core: 1,
                                processor: 1,
                                clock_mhz: Some(3000. + fast_reads as f32),
                                ..Default::default()
                            })
                        })
                    }),
                ),
            ],
        };

        // Cold first read and slow-cadence read (> max_age) both return all cores.
        let mut frame = CpuSensors::default();
        readers.sample_with_wait(&mut frame, PATIENCE);
        assert_eq!(frame.cores.len(), 2);
        assert_eq!(frame.cores[0].clock_mhz, Some(4001.));
        assert_eq!(frame.cores[1].clock_mhz, Some(3001.));

        for (_, worker) in &readers.workers {
            worker.advance(POLICY.max_age + Duration::from_secs(1));
        }
        let mut frame = CpuSensors::default();
        readers.sample_with_wait(&mut frame, PATIENCE);
        assert_eq!(frame.cores[0].clock_mhz, Some(4002.));
        assert_eq!(frame.cores[1].clock_mhz, Some(3002.));

        // Core 0 stalls on read #3; core 1 still completes within the shared wait,
        // and the next call skips core 0 without waiting.
        for (_, worker) in &readers.workers {
            worker.advance(POLICY.max_age + Duration::from_secs(1));
        }
        let mut frame = CpuSensors::default();
        readers.sample_with_wait(&mut frame, Duration::from_millis(50));
        started.recv_timeout(PATIENCE).unwrap();
        assert_eq!(frame.cores[0].clock_mhz, None);
        // Core 1 may have finished before or right as the 50 ms budget expired;
        // once core 0 is Busy, a follow-up read gets core 1 with zero wait on core 0.
        readers.workers[1]
            .1
            .advance(POLICY.max_age + Duration::from_secs(1));
        let start = Instant::now();
        let mut frame = CpuSensors::default();
        readers.sample_with_wait(&mut frame, PATIENCE);
        assert!(start.elapsed() < PATIENCE / 2);
        assert_eq!(frame.cores[0].clock_mhz, None);
        assert!(frame.cores[1].clock_mhz.is_some_and(|mhz| mhz >= 3003.));

        release.send(()).unwrap();
        for (_, worker) in &mut readers.workers {
            worker.stop_and_join();
        }
    }

    #[test]
    fn slow_logical_processors_keep_identity_and_do_not_fabricate_smt_averages() {
        let thread = |core, processor| CpuThread {
            core,
            processor,
            ..Default::default()
        };
        let reading = |mhz| {
            Some(CpuCoreSensors {
                celsius: Some(65.),
                effective_mhz: Some(mhz),
                c0_percent: Some(50.),
                ..Default::default()
            })
        };
        let merged = combine(
            [
                (thread(0, 0), reading(1000.)),
                (thread(0, 1), reading(3000.)),
                (thread(1, 2), None),
                (thread(1, 3), reading(2000.)),
            ]
            .into_iter(),
        );
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].effective_mhz, Some(2000.));
        assert_eq!(merged[1].core, 1);
        assert_eq!(merged[1].processor, 2);
        assert_eq!(merged[1].celsius, Some(65.));
        assert_eq!(merged[1].effective_mhz, None);
        assert_eq!(merged[1].c0_percent, None);
    }
}
