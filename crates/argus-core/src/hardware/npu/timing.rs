//! Each source keeps its own rate window until DXCore can report a rate.
use super::*;
use std::time::Duration;

#[derive(Default)]
struct Counter(Option<(u64, Instant)>);

impl Counter {
    fn rate(&mut self, value: u64, now: Instant, ticks_per_second: f64) -> Option<f32> {
        let (previous, at) = self.0.replace((value, now))?;
        let elapsed = now.checked_duration_since(at)?;
        if elapsed.is_zero() || elapsed > Duration::from_secs(35) {
            return None;
        }
        let delta = value.checked_sub(previous)?;
        Some((100.0 * delta as f64 / ticks_per_second / elapsed.as_secs_f64()).min(100.0) as f32)
    }
}

enum EngineReading {
    Unavailable,
    Baseline,
    Rate(f32),
}

#[derive(Default)]
pub(super) struct Timing {
    engines: Vec<(dxcore::Engine, Counter)>,
    nodes: Vec<Counter>,
    dx_retry: Retry,
    node_retry: Retry,
}

impl Timing {
    pub(super) fn sample(
        &mut self,
        now: Instant,
        adapter: &IDXCoreAdapter,
        luid: LUID,
    ) -> Option<f32> {
        let key = luid_key(luid);
        let engines = &mut self.engines;
        let reading = self.dx_retry.query(now, || {
            match dxcore_call("npu.engine-time", key, || {
                if engines.is_empty() {
                    *engines = dxcore::engines(adapter)?
                        .into_iter()
                        .map(|e| (e, Counter::default()))
                        .collect();
                    tracing::debug!(
                        key,
                        count = engines.len(),
                        "Sampling NPU engines via DXCore"
                    );
                }
                let mut busiest: Option<f32> = None;
                for (engine, counter) in engines.iter_mut() {
                    let us = engine.running_us(adapter)?;
                    if let Some(rate) = counter.rate(us, Instant::now(), 1e6) {
                        busiest = Some(busiest.map_or(rate, |v| v.max(rate)));
                    }
                }
                Ok(busiest)
            }) {
                Ok(value) => Some(value.map_or(EngineReading::Baseline, EngineReading::Rate)),
                Err(status) => {
                    tracing::debug!(key, ?status, "DXCore timing unavailable, using D3DKMT");
                    engines.clear();
                    None
                }
            }
        });
        self.utilization(
            now,
            reading.unwrap_or(EngineReading::Unavailable),
            || adapter_statistics("npu.adapter-statistics", luid).map(|(count, _)| count),
            |node| {
                let ticks = node_running_time("npu.node-statistics", luid, node)?;
                Some((ticks, Instant::now()))
            },
        )
    }

    fn utilization(
        &mut self,
        now: Instant,
        reading: EngineReading,
        node_count: impl FnOnce() -> Option<u32>,
        mut read_node: impl FnMut(u32) -> Option<(i64, Instant)>,
    ) -> Option<f32> {
        match reading {
            EngineReading::Rate(rate) => {
                self.nodes.clear();
                return Some(rate);
            }
            // A first DXCore sample must neither start nor interrupt node sampling.
            EngineReading::Baseline if self.nodes.is_empty() => return None,
            EngineReading::Baseline | EngineReading::Unavailable => {}
        }

        if self.nodes.is_empty() {
            let count = self.node_retry.query(now, || {
                let count = node_count()?;
                (count > 0).then_some(count.min(MAX_NODES))
            })?;
            self.nodes.resize_with(count as usize, Counter::default);
        }
        let mut any_ok = false;
        let busiest = self
            .nodes
            .iter_mut()
            .enumerate()
            .filter_map(|(node, counter)| {
                let Some((ticks, at)) = read_node(node as u32) else {
                    counter.0 = None;
                    return None;
                };
                any_ok = true;
                // Preserve the unsigned bit pattern of high-bit scheduler counters.
                counter.rate(ticks as u64, at, 1e7)
            })
            .reduce(f32::max);
        if !any_ok {
            self.nodes.clear();
        }
        busiest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intermittent_engine_queries_keep_live_node_rates_until_engines_take_over() {
        use EngineReading::{Baseline, Rate, Unavailable};

        let start = Instant::now();
        let mut timing = Timing::default();
        let mut sample = |step: u64, reading, ticks| {
            let now = start + Duration::from_secs(step * 10);
            timing.utilization(now, reading, || Some(1), |_| Some((ticks, now)))
        };
        assert_eq!(sample(0, Unavailable, 0), None);
        assert_eq!(sample(1, Baseline, 25_000_000), Some(25.0));
        assert_eq!(sample(2, Unavailable, 75_000_000), Some(50.0));
        assert_eq!(sample(3, Baseline, 150_000_000), Some(75.0));
        assert_eq!(sample(4, Rate(0.0), 200_000_000), Some(0.0));
        assert_eq!(sample(5, Unavailable, 250_000_000), None);
        assert_eq!(sample(6, Unavailable, 260_000_000), Some(10.0));
    }

    #[test]
    fn starting_with_dxcore_does_not_query_scheduler_nodes() {
        let mut timing = Timing::default();
        let start = Instant::now();
        let mut sample = |at, reading| {
            timing.utilization(
                at,
                reading,
                || panic!("unexpected node count"),
                |_| panic!("unexpected node read"),
            )
        };
        assert_eq!(sample(start, EngineReading::Baseline), None);
        assert_eq!(
            sample(start + Duration::from_secs(1), EngineReading::Rate(42.0)),
            Some(42.0)
        );
    }

    #[test]
    fn large_microsecond_totals_keep_small_deltas_and_distinguish_idle() {
        let start = Instant::now();
        let mut counter = Counter::default();
        let base = u64::MAX / 10 - 1_000_000;
        let sample = |ms| start + Duration::from_millis(ms);
        assert_eq!(counter.rate(base, start, 1e6), None);
        assert_eq!(counter.rate(base, sample(250), 1e6), Some(0.0));
        assert_eq!(counter.rate(base + 125_000, sample(500), 1e6), Some(50.0));
        assert_eq!(counter.rate(base + 875_000, sample(750), 1e6), Some(100.0));
    }

    #[test]
    fn scheduler_high_bit_and_wrap_are_distinct() {
        let start = Instant::now();
        let mut counter = Counter::default();
        let mut sample = |seconds, ticks: i64| {
            counter.rate(ticks as u64, start + Duration::from_secs(seconds), 1e7)
        };
        assert_eq!(sample(0, -9_000_000), None);
        assert_eq!(sample(1, -6_500_000), Some(25.0));
        assert_eq!(sample(2, 0), None);
        assert_eq!(sample(3, 1_000_000), Some(10.0));
    }

    #[test]
    fn reset_or_invalid_time_window_rebases_the_next_sample() {
        let start = Instant::now();
        let mut counter = Counter::default();
        let mut sample = |seconds, us| counter.rate(us, start + Duration::from_secs(seconds), 1e6);
        assert_eq!(sample(0, 500), None);
        assert_eq!(sample(1, 100), None);
        assert_eq!(sample(2, 250_100), Some(25.0));
        assert_eq!(sample(2, 300_000), None);
        assert_eq!(sample(38, 500_000), None);
        assert_eq!(sample(39, 1_250_000), Some(75.0));
    }
}
