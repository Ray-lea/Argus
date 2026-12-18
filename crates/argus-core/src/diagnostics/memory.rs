//! Numeric, best-effort snapshots. Owners publish sizes, never keys or payloads.
use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Estimate {
    pub count: usize,
    pub bytes: usize,
}

impl Estimate {
    pub const fn new(count: usize, bytes: usize) -> Self {
        Self { count, bytes }
    }

    pub fn map<K, V, S>(map: &HashMap<K, V, S>) -> Self {
        Self::new(map.len(), map.capacity() * size_of::<(K, V)>())
    }

    /// Bound the number of payloads inspected while holding the owner's lock.
    pub(crate) fn sampled_map<K, V, S>(
        map: &HashMap<K, V, S>,
        mut payload: impl FnMut(&K, &V) -> usize,
    ) -> Self {
        let mut size = Self::map(map);
        let sample = size.count.min(32);
        if sample > 0 {
            let bytes: usize = map.iter().take(sample).map(|(k, v)| payload(k, v)).sum();
            size.bytes += bytes.saturating_mul(size.count) / sample;
        }
        size
    }

    pub fn vector<T>(items: &Vec<T>) -> Self {
        Self::new(items.len(), items.capacity() * size_of::<T>())
    }
}

impl std::ops::AddAssign for Estimate {
    fn add_assign(&mut self, rhs: Self) {
        self.count += rhs.count;
        self.bytes += rhs.bytes;
    }
}

pub struct Gauge {
    count: AtomicUsize,
    bytes: AtomicUsize,
}

impl Gauge {
    pub const fn empty() -> Self {
        Self {
            count: AtomicUsize::new(usize::MAX),
            bytes: AtomicUsize::new(0),
        }
    }

    pub fn publish(&self, value: Estimate) {
        self.bytes.store(value.bytes, Relaxed);
        self.count.store(value.count, Relaxed);
    }

    pub fn read(&self) -> Option<Estimate> {
        let count = self.count.load(Relaxed);
        (count != usize::MAX).then(|| Estimate::new(count, self.bytes.load(Relaxed)))
    }

    pub fn clear(&self) {
        self.count.store(usize::MAX, Relaxed);
    }
}

macro_rules! gauges {
    ($($name:ident),*) => { $(pub static $name: Gauge = Gauge::empty();)* };
}
gauges!(
    ETW_BATCH,
    ETW_TOTALS,
    ETW_IDS,
    ETW_RATES,
    NET_FRAME,
    NET_IDS,
    NET_RATES,
    NET_OLD,
    NET_CURRENT,
    INSTANCES,
    HANDLE_SLOTS,
    FACTS,
    CANDIDATES,
    ROWS,
    GPU_COUNTERS,
    LEAKS,
    HISTORY_WINDOW,
    HISTORY_QUEUE,
    WATCH_INSTANCES
);

#[cfg(test)]
mod tests {
    use super::{Estimate, Gauge, HashMap};

    #[test]
    fn samples_at_most_32_payloads_and_keeps_the_full_table_capacity() {
        for n in [0, 7, 32, 512] {
            let table: HashMap<_, _> = (0..n).map(|i| (i, 41usize)).collect();
            let mut visits = 0;
            let estimate = Estimate::sampled_map(&table, |_, &bytes| {
                visits += 1;
                bytes
            });
            assert_eq!(visits, n.min(32));
            assert_eq!(estimate.count, n);
            assert_eq!(estimate.bytes, Estimate::map(&table).bytes + 41 * n);
        }
    }

    #[test]
    fn estimates_retained_capacity_even_after_clear() {
        let gauge = Gauge::empty();
        assert_eq!(gauge.read(), None);
        let mut table = HashMap::from([(1u32, 22u64)]);
        let mut estimate = Estimate::map(&table);
        estimate += Estimate::vector(&Vec::<u32>::with_capacity(10));
        gauge.publish(estimate);
        assert_eq!(
            gauge.read(),
            Some(Estimate::new(
                1,
                table.capacity() * size_of::<(u32, u64)>() + 40
            ))
        );
        table.clear();
        assert_eq!(Estimate::map(&table).count, 0);
        assert!(Estimate::map(&table).bytes > 0);
    }
}
