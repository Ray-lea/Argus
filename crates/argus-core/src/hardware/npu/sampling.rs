//! Per-adapter measurements across DXCore list changes.

use std::time::Instant;

use super::memory::{ReadError, Resident};
use super::timing::Counter;
use crate::hardware::query::Retry;

const MAX_NODES: u32 = 64;

#[derive(Default)]
pub(super) struct Sampling {
    prev_running: Vec<Counter>,
    segments: u32,
    topology_query: Retry,
    memory_query: Retry,
}

impl Sampling {
    pub(super) fn refresh(
        &mut self,
        now: Instant,
        read: impl FnOnce() -> Option<(u32, u32)>,
    ) -> (usize, u32) {
        self.topology_query.query(now, || {
            // A failed read says nothing about the layout of a still-valid adapter.
            let (nodes, segments) = read()?;
            let count = nodes.min(MAX_NODES) as usize;
            if count != self.prev_running.len() {
                self.prev_running.clear();
                self.prev_running.resize_with(count, Counter::default);
            }
            if segments != self.segments {
                self.segments = segments;
                self.memory_query = Retry::default();
            }
            (nodes > 0 && segments > 0).then_some(())
        });
        (self.prev_running.len(), self.segments)
    }

    pub(super) fn sample(
        &mut self,
        now: Instant,
        read_topology: impl FnOnce() -> Option<(u32, u32)>,
        mut read_node: impl FnMut(u32) -> (Option<i64>, Instant),
        read_memory: impl FnOnce(u32) -> Result<Resident, ReadError>,
    ) -> (Option<f32>, Option<Resident>) {
        if self.prev_running.is_empty() || self.topology_query.is_pending() {
            self.refresh(now, read_topology);
        }
        let mut any_ok = false;
        let util = self
            .prev_running
            .iter_mut()
            .enumerate()
            .filter_map(|(node, prev)| {
                let (running, at) = read_node(node as u32);
                any_ok |= running.is_some();
                prev.sample(running, at)
            })
            .reduce(f32::max);
        if !any_ok {
            self.prev_running.clear();
        }
        let resident = if self.segments > 0 {
            self.memory_query
                .query(now, || read_memory(self.segments).ok())
        } else {
            None
        };
        (util, resident)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn initial_sample(start: Instant) -> Sampling {
        let mut sampling = Sampling::default();
        sampling.refresh(start, || Some((1, 2)));
        let first = sampling.sample(
            start,
            || panic!("topology already known"),
            |_| (Some(0), start),
            |_| Err(ReadError::Unavailable),
        );
        assert_eq!(first, (None, None));
        sampling
    }

    #[test]
    fn failed_refresh_keeps_node_rates_while_retrying_topology() {
        let start = Instant::now();
        let mut sampling = initial_sample(start);
        let now = start + Duration::from_secs(1);
        sampling.refresh(now, || None);
        let (util, _) = sampling.sample(
            now,
            || panic!("topology retried early"),
            |_| (Some(5_000_000), now),
            |_| Err(ReadError::Unavailable),
        );
        assert_eq!(util, Some(50.0));

        let retry = now + Duration::from_secs(5);
        let (util, memory) = sampling.sample(
            retry,
            || Some((1, 3)),
            |_| (Some(30_000_000), retry),
            |segments| {
                Ok(Resident {
                    shared: 0,
                    total: u64::from(segments),
                })
            },
        );
        assert_eq!(util, Some(50.0));
        assert_eq!(memory.unwrap().total, 3);
    }

    #[test]
    fn unchanged_refresh_keeps_the_original_memory_retry_deadline() {
        let start = Instant::now();
        let mut sampling = initial_sample(start);
        let now = start + Duration::from_secs(4);
        sampling.refresh(now, || Some((1, 2)));
        let sample = sampling.sample(
            now,
            || panic!("topology already known"),
            |_| (Some(10_000_000), now),
            |_| panic!("memory retried early"),
        );
        assert_eq!(sample, (Some(25.0), None));

        let retry = start + Duration::from_secs(5);
        let (_, memory) = sampling.sample(
            retry,
            || panic!("topology already known"),
            |_| (Some(10_000_000), retry),
            |_| Ok(Resident::default()),
        );
        assert_eq!(memory, Some(Resident::default()));
    }

    #[test]
    fn changed_counts_reset_node_baselines_and_allow_new_segments() {
        let start = Instant::now();
        let mut sampling = initial_sample(start);
        let now = start + Duration::from_secs(1);
        sampling.refresh(now, || Some((2, 3)));
        let (util, memory) = sampling.sample(
            now,
            || panic!("topology already known"),
            |_| (Some(5_000_000), now),
            |segments| {
                Ok(Resident {
                    shared: 0,
                    total: u64::from(segments),
                })
            },
        );
        assert_eq!(util, None);
        assert_eq!(memory.unwrap().total, 3);
    }

    #[test]
    fn reported_zero_nodes_stops_node_reads_without_blocking_memory() {
        let start = Instant::now();
        let mut sampling = initial_sample(start);
        let now = start + Duration::from_secs(5);
        sampling.refresh(now, || Some((0, 2)));
        let sample = sampling.sample(
            now,
            || panic!("topology retried early"),
            |_| panic!("no nodes reported"),
            |_| Ok(Resident::default()),
        );
        assert_eq!(sample, (None, Some(Resident::default())));
    }
}
