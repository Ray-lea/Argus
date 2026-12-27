//! Compact in-memory observation points and `Arc`-chunked rings shared between
//! the active recorder and concurrent series queries without whole-ring copies.
use super::{WatchPoint, WatchState};
#[cfg(test)]
use std::ops::RangeBounds;
use std::{collections::VecDeque, sync::Arc};

pub(super) const PRESENT_MASK: u16 = (1 << 15) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum MetricField {
    Memory = 0,
    Commit = 1,
    WorkingSet = 2,
    Cpu = 3,
    Gpu = 4,
    GpuMemory = 5,
    DiskRead = 6,
    DiskWrite = 7,
    IoRead = 8,
    IoWrite = 9,
    NetReceived = 10,
    NetSent = 11,
    Threads = 12,
    Handles = 13,
    Npu = 14,
}

impl MetricField {
    #[inline]
    pub(super) fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "memory" => Self::Memory,
            "commit" => Self::Commit,
            "workingSet" => Self::WorkingSet,
            "cpu" => Self::Cpu,
            "gpu" => Self::Gpu,
            "npu" => Self::Npu,
            "gpuMemory" => Self::GpuMemory,
            "diskRead" => Self::DiskRead,
            "diskWrite" => Self::DiskWrite,
            "ioRead" => Self::IoRead,
            "ioWrite" => Self::IoWrite,
            "netReceived" => Self::NetReceived,
            "netSent" => Self::NetSent,
            "threads" => Self::Threads,
            "handles" => Self::Handles,
            _ => return None,
        })
    }
}

pub(super) trait PointSample {
    fn ts(&self) -> i64;
    fn state(&self) -> WatchState;
    fn has_any_metric(&self) -> bool;
    fn metric(&self, key: &str) -> Option<f64>;
    fn metric_field(&self, field: MetricField) -> Option<f64> {
        let key = match field {
            MetricField::Memory => "memory",
            MetricField::Commit => "commit",
            MetricField::WorkingSet => "workingSet",
            MetricField::Cpu => "cpu",
            MetricField::Gpu => "gpu",
            MetricField::Npu => "npu",
            MetricField::GpuMemory => "gpuMemory",
            MetricField::DiskRead => "diskRead",
            MetricField::DiskWrite => "diskWrite",
            MetricField::IoRead => "ioRead",
            MetricField::IoWrite => "ioWrite",
            MetricField::NetReceived => "netReceived",
            MetricField::NetSent => "netSent",
            MetricField::Threads => "threads",
            MetricField::Handles => "handles",
        };
        self.metric(key)
    }
}

impl PointSample for WatchPoint {
    fn ts(&self) -> i64 {
        self.ts
    }

    fn state(&self) -> WatchState {
        self.state
    }

    fn has_any_metric(&self) -> bool {
        Self::has_any_metric(self)
    }

    fn metric(&self, key: &str) -> Option<f64> {
        Self::metric(self, key)
    }
}

/// Lossless compact representation of [`WatchPoint`] packing all 15 presence
/// flags into a single bitmask instead of per-field `Option` discriminants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CompactPoint {
    pub ts: i64,
    pub memory: u64,
    pub commit: u64,
    pub working_set: u64,
    pub gpu_memory: u64,
    pub disk_read: u64,
    pub disk_write: u64,
    pub io_read: u64,
    pub io_write: u64,
    pub net_received: u64,
    pub net_sent: u64,
    pub cpu: f32,
    pub gpu: f32,
    pub npu: f32,
    pub threads: u32,
    pub handles: u32,
    pub present: u16,
    pub state: WatchState,
}

impl CompactPoint {
    pub(crate) fn from_watch_point(p: &WatchPoint) -> Self {
        let present: u16 = u16::from(p.memory.is_some())
            | (u16::from(p.commit.is_some()) << 1)
            | (u16::from(p.working_set.is_some()) << 2)
            | (u16::from(p.cpu.is_some()) << 3)
            | (u16::from(p.gpu.is_some()) << 4)
            | (u16::from(p.npu.is_some()) << 14)
            | (u16::from(p.gpu_memory.is_some()) << 5)
            | (u16::from(p.disk_read.is_some()) << 6)
            | (u16::from(p.disk_write.is_some()) << 7)
            | (u16::from(p.io_read.is_some()) << 8)
            | (u16::from(p.io_write.is_some()) << 9)
            | (u16::from(p.net_received.is_some()) << 10)
            | (u16::from(p.net_sent.is_some()) << 11)
            | (u16::from(p.threads.is_some()) << 12)
            | (u16::from(p.handles.is_some()) << 13);
        Self {
            ts: p.ts,
            memory: p.memory.unwrap_or_default(),
            commit: p.commit.unwrap_or_default(),
            working_set: p.working_set.unwrap_or_default(),
            gpu_memory: p.gpu_memory.unwrap_or_default(),
            disk_read: p.disk_read.unwrap_or_default(),
            disk_write: p.disk_write.unwrap_or_default(),
            io_read: p.io_read.unwrap_or_default(),
            io_write: p.io_write.unwrap_or_default(),
            net_received: p.net_received.unwrap_or_default(),
            net_sent: p.net_sent.unwrap_or_default(),
            cpu: p.cpu.unwrap_or_default(),
            gpu: p.gpu.unwrap_or_default(),
            npu: p.npu.unwrap_or_default(),
            threads: p.threads.unwrap_or_default(),
            handles: p.handles.unwrap_or_default(),
            present,
            state: p.state,
        }
    }

    pub(super) fn to_watch_point(self) -> WatchPoint {
        let has = |bit: u16| self.present & (1 << bit) != 0;
        WatchPoint {
            ts: self.ts,
            memory: has(0).then_some(self.memory),
            commit: has(1).then_some(self.commit),
            working_set: has(2).then_some(self.working_set),
            cpu: has(3).then_some(self.cpu),
            gpu: has(4).then_some(self.gpu),
            npu: has(14).then_some(self.npu),
            gpu_memory: has(5).then_some(self.gpu_memory),
            disk_read: has(6).then_some(self.disk_read),
            disk_write: has(7).then_some(self.disk_write),
            io_read: has(8).then_some(self.io_read),
            io_write: has(9).then_some(self.io_write),
            net_received: has(10).then_some(self.net_received),
            net_sent: has(11).then_some(self.net_sent),
            threads: has(12).then_some(self.threads),
            handles: has(13).then_some(self.handles),
            state: self.state,
        }
    }

    pub(super) fn has_any_metric(&self) -> bool {
        self.present != 0
    }

    #[cfg(test)]
    pub(super) fn has_memory(&self) -> bool {
        self.present & 1 != 0
    }

    #[inline]
    pub(super) fn metric_field(&self, field: MetricField) -> Option<f64> {
        let bit = field as u16;
        if self.present & (1 << bit) == 0 {
            return None;
        }
        let v = match field {
            MetricField::Memory => self.memory as f64,
            MetricField::Commit => self.commit as f64,
            MetricField::WorkingSet => self.working_set as f64,
            MetricField::Cpu => f64::from(self.cpu),
            MetricField::Gpu => f64::from(self.gpu),
            MetricField::Npu => f64::from(self.npu),
            MetricField::GpuMemory => self.gpu_memory as f64,
            MetricField::DiskRead => self.disk_read as f64,
            MetricField::DiskWrite => self.disk_write as f64,
            MetricField::IoRead => self.io_read as f64,
            MetricField::IoWrite => self.io_write as f64,
            MetricField::NetReceived => self.net_received as f64,
            MetricField::NetSent => self.net_sent as f64,
            MetricField::Threads => f64::from(self.threads),
            MetricField::Handles => f64::from(self.handles),
        };
        v.is_finite().then_some(v)
    }

    pub(super) fn metric(&self, key: &str) -> Option<f64> {
        MetricField::from_key(key).and_then(|f| self.metric_field(f))
    }
}

impl PointSample for CompactPoint {
    fn ts(&self) -> i64 {
        self.ts
    }

    fn state(&self) -> WatchState {
        self.state
    }

    fn has_any_metric(&self) -> bool {
        Self::has_any_metric(self)
    }

    fn metric(&self, key: &str) -> Option<f64> {
        Self::metric(self, key)
    }

    #[inline]
    fn metric_field(&self, field: MetricField) -> Option<f64> {
        Self::metric_field(self, field)
    }
}

/// Persistent/copy-on-write segmented ring with `O(1)` indexing, `O(1)` clone,
/// zero-allocation front pops within a chunk, and zero-copy sealing of full chunks.
#[derive(Debug)]
pub(super) struct ChunkedRing<T, const CHUNK: usize> {
    sealed: Arc<VecDeque<Arc<Vec<T>>>>,
    tail: Arc<Vec<T>>,
    head_skip: usize,
    len: usize,
}

impl<T, const CHUNK: usize> Clone for ChunkedRing<T, CHUNK> {
    fn clone(&self) -> Self {
        Self {
            sealed: Arc::clone(&self.sealed),
            tail: Arc::clone(&self.tail),
            head_skip: self.head_skip,
            len: self.len,
        }
    }
}

impl<T, const CHUNK: usize> Default for ChunkedRing<T, CHUNK> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const CHUNK: usize> ChunkedRing<T, CHUNK> {
    pub(super) fn new() -> Self {
        const { assert!(CHUNK > 0 && CHUNK.is_power_of_two()) };
        Self {
            sealed: Arc::new(VecDeque::new()),
            tail: Arc::new(Vec::new()),
            head_skip: 0,
            len: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn from_vec(items: Vec<T>) -> Self {
        const { assert!(CHUNK > 0 && CHUNK.is_power_of_two()) };
        let len = items.len();
        if len == 0 {
            return Self::new();
        }
        let mut iter = items.into_iter();
        let full_chunks = len / CHUNK;
        let mut sealed = VecDeque::with_capacity(full_chunks);
        for _ in 0..full_chunks {
            let chunk: Vec<T> = iter.by_ref().take(CHUNK).collect();
            debug_assert_eq!(chunk.len(), CHUNK);
            sealed.push_back(Arc::new(chunk));
        }
        let tail: Vec<T> = iter.collect();
        debug_assert!(tail.len() < CHUNK);
        Self {
            sealed: Arc::new(sealed),
            tail: Arc::new(tail),
            head_skip: 0,
            len,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn get(&self, index: usize) -> Option<&T> {
        if index >= self.len {
            return None;
        }
        let raw = self.head_skip + index;
        let chunk = raw / CHUNK;
        let offset = raw % CHUNK;
        if chunk < self.sealed.len() {
            Some(&self.sealed[chunk][offset])
        } else {
            debug_assert_eq!(chunk, self.sealed.len());
            Some(&self.tail[offset])
        }
    }

    pub(super) fn front(&self) -> Option<&T> {
        self.get(0)
    }

    pub(super) fn back(&self) -> Option<&T> {
        self.len.checked_sub(1).and_then(|last| self.get(last))
    }

    pub(super) fn pop_front(&mut self) -> bool {
        if self.len == 0 {
            return false;
        }
        self.head_skip += 1;
        self.len -= 1;
        if self.len == 0 {
            if !self.sealed.is_empty() {
                Arc::make_mut(&mut self.sealed).clear();
            }
            if !self.tail.is_empty() {
                self.tail = Arc::new(Vec::new());
            }
            self.head_skip = 0;
        } else if self.head_skip == CHUNK {
            Arc::make_mut(&mut self.sealed).pop_front();
            self.head_skip = 0;
        }
        true
    }

    #[cfg(test)]
    pub(super) fn partition_point(&self, mut pred: impl FnMut(&T) -> bool) -> usize {
        let (mut left, mut right) = (0, self.len);
        while left < right {
            let mid = left + (right - left) / 2;
            if pred(self.get(mid).unwrap()) {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        left
    }

    pub(super) fn iter(&self) -> RingIter<'_, T, CHUNK> {
        RingIter {
            ring: self,
            start: 0,
            end: self.len,
        }
    }

    #[cfg(test)]
    pub(super) fn range(&self, bounds: impl RangeBounds<usize>) -> RingIter<'_, T, CHUNK> {
        use std::ops::Bound;
        let start = match bounds.start_bound() {
            Bound::Included(&s) => s,
            Bound::Excluded(&s) => s.saturating_add(1),
            Bound::Unbounded => 0,
        };
        let end = match bounds.end_bound() {
            Bound::Included(&e) => e.saturating_add(1),
            Bound::Excluded(&e) => e,
            Bound::Unbounded => self.len,
        };
        assert!(
            start <= end && end <= self.len,
            "ChunkedRing::range out of bounds"
        );
        RingIter {
            ring: self,
            start,
            end,
        }
    }
}

impl<T: Clone, const CHUNK: usize> ChunkedRing<T, CHUNK> {
    pub(super) fn push_back(&mut self, value: T) {
        if Arc::strong_count(&self.tail) > 1 {
            let mut cloned = Vec::with_capacity(CHUNK);
            cloned.extend(self.tail.iter().cloned());
            cloned.push(value);
            self.tail = Arc::new(cloned);
        } else {
            let tail = Arc::get_mut(&mut self.tail).unwrap();
            if tail.capacity() == 0 {
                tail.reserve_exact(CHUNK);
            }
            tail.push(value);
        }
        self.len += 1;
        if self.tail.len() == CHUNK {
            let full = std::mem::replace(&mut self.tail, Arc::new(Vec::new()));
            Arc::make_mut(&mut self.sealed).push_back(full);
        }
    }

    pub(super) fn replace_back_if(&mut self, pred: impl FnOnce(&T) -> bool, value: T) -> bool {
        if self.len == 0 {
            return false;
        }
        let last_raw = self.head_skip + self.len - 1;
        let chunk = last_raw / CHUNK;
        let offset = last_raw % CHUNK;
        if chunk < self.sealed.len() {
            if !pred(&self.sealed[chunk][offset]) {
                return false;
            }
            let sealed = Arc::make_mut(&mut self.sealed);
            Arc::make_mut(&mut sealed[chunk])[offset] = value;
            true
        } else {
            if !pred(&self.tail[offset]) {
                return false;
            }
            Arc::make_mut(&mut self.tail)[offset] = value;
            true
        }
    }
}

impl<'a, T, const CHUNK: usize> IntoIterator for &'a ChunkedRing<T, CHUNK> {
    type Item = &'a T;
    type IntoIter = RingIter<'a, T, CHUNK>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub(super) struct RingIter<'a, T, const CHUNK: usize> {
    ring: &'a ChunkedRing<T, CHUNK>,
    start: usize,
    end: usize,
}

impl<'a, T, const CHUNK: usize> Iterator for RingIter<'a, T, CHUNK> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        if self.start == self.end {
            return None;
        }
        let index = self.start;
        self.start += 1;
        self.ring.get(index)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.end - self.start;
        (rem, Some(rem))
    }
}

impl<T, const CHUNK: usize> ExactSizeIterator for RingIter<'_, T, CHUNK> {}

impl<T, const CHUNK: usize> DoubleEndedIterator for RingIter<'_, T, CHUNK> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.start == self.end {
            return None;
        }
        self.end -= 1;
        self.ring.get(self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::{ChunkedRing, CompactPoint};
    use crate::history::watch::{WatchPoint, WatchState};

    #[test]
    fn compact_point_roundtrips_all_metrics_and_markers() {
        let full = WatchPoint {
            ts: 123_456,
            memory: Some(1),
            commit: Some(2),
            working_set: Some(3),
            cpu: Some(4.5),
            gpu: Some(6.25),
            npu: Some(48.25),
            gpu_memory: Some(7),
            disk_read: Some(8),
            disk_write: Some(9),
            io_read: Some(10),
            io_write: Some(11),
            net_received: Some(12),
            net_sent: Some(13),
            threads: Some(14),
            handles: Some(15),
            state: WatchState::Recording,
        };
        let compact = CompactPoint::from_watch_point(&full);
        assert!(std::mem::size_of::<CompactPoint>() <= 112);
        let restored = compact.to_watch_point();
        assert_eq!(restored.ts, full.ts);
        assert_eq!(restored.memory, full.memory);
        assert_eq!(restored.commit, full.commit);
        assert_eq!(restored.working_set, full.working_set);
        assert_eq!(restored.cpu, full.cpu);
        assert_eq!(restored.gpu, full.gpu);
        assert_eq!(restored.npu, full.npu);
        assert_eq!(restored.gpu_memory, full.gpu_memory);
        assert_eq!(restored.disk_read, full.disk_read);
        assert_eq!(restored.disk_write, full.disk_write);
        assert_eq!(restored.io_read, full.io_read);
        assert_eq!(restored.io_write, full.io_write);
        assert_eq!(restored.net_received, full.net_received);
        assert_eq!(restored.net_sent, full.net_sent);
        assert_eq!(restored.threads, full.threads);
        assert_eq!(restored.handles, full.handles);
        assert_eq!(restored.state, full.state);

        let marker = WatchPoint::marker(999, WatchState::Stopped);
        let compact_marker = CompactPoint::from_watch_point(&marker);
        assert!(!compact_marker.has_any_metric());
        assert_eq!(compact_marker.to_watch_point().memory, None);
        assert_eq!(compact_marker.to_watch_point().state, WatchState::Stopped);
    }

    #[test]
    fn chunked_ring_preserves_snapshots_across_pushes_pops_and_sealing() {
        let mut ring = ChunkedRing::<u64, 4>::from_vec((0..10).collect());
        let snap1 = ring.clone();
        for _ in 0..5 {
            assert!(ring.pop_front());
        }
        let snap2 = ring.clone();
        for v in 10..19 {
            ring.push_back(v);
        }
        assert!(ring.replace_back_if(|&last| last == 18, 180));
        assert!(!ring.replace_back_if(|&last| last == 999, 0));

        assert_eq!(
            snap1.iter().copied().collect::<Vec<_>>(),
            (0..10).collect::<Vec<_>>()
        );
        assert_eq!(
            snap2.iter().copied().collect::<Vec<_>>(),
            (5..10).collect::<Vec<_>>()
        );
        let expected: Vec<u64> = (5..18).chain([180]).collect();
        assert_eq!(ring.iter().copied().collect::<Vec<_>>(), expected);
        assert_eq!(
            ring.iter().rev().copied().collect::<Vec<_>>(),
            expected.iter().rev().copied().collect::<Vec<_>>()
        );
        assert_eq!(ring.partition_point(|&v| v < 12), 7);
        assert_eq!(
            ring.range(2..6).copied().collect::<Vec<_>>(),
            vec![7, 8, 9, 10]
        );

        while ring.pop_front() {}
        assert!(ring.is_empty());
        assert_eq!(ring.front(), None);
        assert_eq!(ring.back(), None);
    }
}
