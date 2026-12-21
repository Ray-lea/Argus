//! A source switch always starts a new rate window.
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
                Ok(value) => Some(value),
                Err(status) => {
                    tracing::debug!(key, ?status, "DXCore timing unavailable, using D3DKMT");
                    engines.clear();
                    None
                }
            }
        });
        if let Some(util) = reading {
            self.nodes.clear();
            return util;
        }

        if self.nodes.is_empty() {
            let count = self.node_retry.query(now, || {
                let (count, _) = adapter_statistics("npu.adapter-statistics", luid)?;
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
                let Some(ticks) = node_running_time("npu.node-statistics", luid, node as u32)
                else {
                    counter.0 = None;
                    return None;
                };
                any_ok = true;
                // Preserve the unsigned bit pattern of high-bit scheduler counters.
                counter.rate(ticks as u64, Instant::now(), 1e7)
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
