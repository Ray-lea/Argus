//! Net deltas may be negative on a thread that frees another thread's blocks.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::{
        OnceLock,
        atomic::{AtomicIsize, AtomicUsize, Ordering::Relaxed},
    },
};

const EXCLUSIVE: usize = 128;
const SHARDS: usize = EXCLUSIVE + 32;
const FLUSH_BYTES: usize = 16 * 1024;
static REGISTERED: OnceLock<&CountingAllocator> = OnceLock::new();
static NEXT: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    // No destructor or allocation, including during runtime teardown.
    static SLOT: usize = NEXT.fetch_add(1, Relaxed);
}

#[repr(align(128))]
struct Shard {
    pending: AtomicIsize,
    blocks: AtomicIsize,
}

pub struct CountingAllocator {
    shards: [Shard; SHARDS],
    flushed: AtomicIsize,
    peak: AtomicUsize,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Live {
    pub bytes: usize,
    pub blocks: usize,
    pub peak: usize,
}

pub(super) fn live() -> Option<Live> {
    REGISTERED.get().map(|allocator| allocator.snapshot())
}

impl Default for CountingAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl CountingAllocator {
    pub const fn new() -> Self {
        Self {
            shards: [const {
                Shard {
                    pending: AtomicIsize::new(0),
                    blocks: AtomicIsize::new(0),
                }
            }; SHARDS],
            flushed: AtomicIsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    pub fn register(&'static self) {
        let _ = REGISTERED.set(self);
    }

    #[inline]
    fn change(&self, bytes: isize, blocks: isize) {
        self.change_in(SLOT.with(|slot| *slot), bytes, blocks);
    }

    #[inline]
    fn change_in(&self, slot: usize, bytes: isize, blocks: isize) {
        // The first 128 allocating threads each get a single-writer slot,
        // regardless of lifetime. Later threads share a separate bank.
        let delta = if slot < EXCLUSIVE {
            let shard = &self.shards[slot];
            if blocks != 0 {
                shard
                    .blocks
                    .store(shard.blocks.load(Relaxed).wrapping_add(blocks), Relaxed);
            }
            let pending = shard.pending.load(Relaxed).wrapping_add(bytes);
            if pending.unsigned_abs() < FLUSH_BYTES {
                shard.pending.store(pending, Relaxed);
                return;
            }
            shard.pending.store(0, Relaxed);
            pending
        } else {
            let shard = &self.shards[EXCLUSIVE + slot % (SHARDS - EXCLUSIVE)];
            if blocks != 0 {
                shard.blocks.fetch_add(blocks, Relaxed);
            }
            let pending = shard.pending.fetch_add(bytes, Relaxed).wrapping_add(bytes);
            if pending.unsigned_abs() < FLUSH_BYTES {
                return;
            }
            // Another writer may already have drained this shard.
            shard.pending.swap(0, Relaxed)
        };
        if delta != 0 {
            let total = self.flushed.fetch_add(delta, Relaxed).wrapping_add(delta);
            self.peak.fetch_max(total.max(0) as usize, Relaxed);
        }
    }

    pub(super) fn snapshot(&self) -> Live {
        let mut bytes = self.flushed.load(Relaxed);
        let mut blocks = 0isize;
        for shard in &self.shards {
            bytes = bytes.wrapping_add(shard.pending.load(Relaxed));
            blocks = blocks.wrapping_add(shard.blocks.load(Relaxed));
        }
        let bytes = bytes.max(0) as usize;
        Live {
            bytes,
            blocks: blocks.max(0) as usize,
            peak: self.peak.fetch_max(bytes, Relaxed).max(bytes),
        }
    }
}

// SAFETY: all operations preserve System's pointer and layout contract.
// A failed realloc leaves the old allocation (and accounting) intact.
//
// The four methods stay out of line: link-time optimization would otherwise
// paste the accounting into every place that allocates or frees, about
// 52,000 of them, which made the program 16 MB larger.
unsafe impl GlobalAlloc for CountingAllocator {
    #[inline(never)]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            self.change(layout.size() as isize, 1);
        }
        ptr
    }

    #[inline(never)]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            self.change(layout.size() as isize, 1);
        }
        ptr
    }

    #[inline(never)]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !ptr.is_null() {
            self.change(new_size as isize - layout.size() as isize, 0);
        }
        ptr
    }

    #[inline(never)]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        self.change(-(layout.size() as isize), -1);
    }
}

#[cfg(test)]
mod tests {
    use super::{CountingAllocator, EXCLUSIVE, FLUSH_BYTES, GlobalAlloc, Layout, Relaxed, System};
    use std::{hint::black_box, thread, time::Instant};

    #[test]
    fn accounts_for_resize_zeroed_and_cross_thread_free() {
        let a = CountingAllocator::new();
        let small = Layout::from_size_align(128, 8).unwrap();
        let large = Layout::from_size_align(32768, 8).unwrap();
        unsafe {
            let p = a.alloc_zeroed(small);
            assert!(!p.is_null());
            assert_eq!(p.read(), 0);
            let q = a.alloc(small);
            assert!(!q.is_null());
            assert_eq!(a.snapshot().blocks, 2);
            let p = a.realloc(p, small, large.size());
            assert!(!p.is_null());
            let p = a.realloc(p, large, small.size());
            assert!(!p.is_null());
            assert_eq!(a.snapshot().bytes, 256);
            a.dealloc(q, small);
            let address = p as usize;
            thread::scope(|scope| {
                scope.spawn(|| a.dealloc(address as *mut u8, small));
            });
        }
        let end = a.snapshot();
        assert_eq!((end.bytes, end.blocks, end.peak), (0, 0, 32896));
        assert!(super::live().is_none());
    }

    #[test]
    fn flushes_both_signs_and_includes_pending_bytes_from_other_threads() {
        let step = FLUSH_BYTES as isize;
        for slot in [0, EXCLUSIVE] {
            let a = CountingAllocator::new();
            a.change_in(slot, step - 1, 1);
            assert_eq!(a.flushed.load(Relaxed), 0);
            a.change_in(slot, 1, 1);
            assert_eq!(a.flushed.load(Relaxed), step);
            assert_eq!(a.peak.load(Relaxed), FLUSH_BYTES);
            a.change_in(slot + 1, -1, -1);
            assert_eq!(a.snapshot().bytes, FLUSH_BYTES - 1);
            a.change_in(slot + 1, 1 - step, -1);
            assert_eq!(a.flushed.load(Relaxed), 0);
            let end = a.snapshot();
            assert_eq!((end.bytes, end.blocks, end.peak), (0, 0, FLUSH_BYTES));
        }
    }

    #[test]
    fn concurrent_flushes_of_one_shared_slot_keep_the_net_sum() {
        let a = CountingAllocator::new();
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..512 {
                        a.change_in(EXCLUSIVE, 4096, 1);
                        a.change_in(EXCLUSIVE, -4048, -1);
                    }
                });
            }
        });
        let end = a.snapshot();
        assert_eq!((end.bytes, end.blocks), (8 * 512 * 48, 0));
    }

    #[test]
    #[ignore = "allocation throughput benchmark, run optimized"]
    fn allocation_throughput() {
        fn bench(a: &(impl GlobalAlloc + Sync), burst: bool) -> f64 {
            const THREADS: usize = 8;
            const N: usize = 1_000_000;
            const BATCH: usize = 2048;
            let start = Instant::now();
            thread::scope(|scope| {
                for _ in 0..THREADS {
                    scope.spawn(|| {
                        if burst {
                            let mut pointers = [std::ptr::null_mut(); BATCH];
                            let layout = Layout::from_size_align(512, 8).unwrap();
                            for _ in 0..N / BATCH {
                                for ptr in &mut pointers {
                                    *ptr = black_box(unsafe { a.alloc(layout) });
                                    assert!(!ptr.is_null());
                                }
                                for &ptr in &pointers {
                                    unsafe { a.dealloc(ptr, layout) };
                                }
                            }
                            return;
                        }
                        for i in 0..N {
                            let layout = Layout::from_size_align(32 << (i % 6), 8).unwrap();
                            unsafe {
                                let p = black_box(a.alloc(layout));
                                assert!(!p.is_null());
                                a.dealloc(p, layout);
                            }
                        }
                    });
                }
            });
            let pairs = if burst { N / BATCH * BATCH } else { N };
            (THREADS * pairs) as f64 / start.elapsed().as_secs_f64() / 1e6
        }
        for (name, burst) in [("pairs", false), ("burst", true)] {
            let a = CountingAllocator::new();
            for i in 0..7 {
                let (base, counted) = if i % 2 == 0 {
                    (bench(&System, burst), bench(&a, burst))
                } else {
                    let counted = bench(&a, burst);
                    (bench(&System, burst), counted)
                };
                println!("{name} M pairs/s system={base:.2} counted={counted:.2}");
            }
            let end = a.snapshot();
            assert_eq!((end.bytes, end.blocks), (0, 0));
            if burst {
                assert!(end.peak >= 1 << 20);
            }
        }
    }
}
