//! Day indexes kept between queries, within a byte budget and for as long
//! as queries keep coming, and the recently read bytes of small days.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// What the day indexes kept between queries may cost.
const INDEX_CACHE_BYTES: usize = 24 * 1024 * 1024;
/// Unused day indexes are evicted once history queries have been idle this long.
pub(in crate::history) const INDEX_IDLE_TTL: std::time::Duration =
    std::time::Duration::from_secs(45);
static INDEX_USES: AtomicU64 = AtomicU64::new(0);
static NEXT_DIR_GENERATION: AtomicU64 = AtomicU64::new(1);
/// Moved on by `forget`: indexes read in an earlier generation of their
/// directory are not served.
static DIR_GENERATIONS: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Default::default);
pub(in crate::history) static INDEXES: LazyLock<Mutex<HashMap<PathBuf, CachedIndex>>> =
    LazyLock::new(Default::default);

/// The `.hist` length and times a day is read at.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct HistStat {
    pub(super) len: u64,
    pub(super) modified: Option<SystemTime>,
    pub(super) created: Option<SystemTime>,
}

/// The last bytes of `.hist` before the end of what an index was read
/// from. `.hist` cut back (a writer rolling back a failed write, or reopen
/// trimming a torn end) and written again past that end has other bytes
/// there: an index read before then points into packets that moved.
#[derive(Clone, Copy, Default)]
pub(super) struct HistMark {
    end: usize,
    bytes: [u8; 8],
}

impl HistMark {
    /// Where to read from to get the mark of an index read up to `end`.
    pub(super) fn start(end: usize) -> usize {
        end.saturating_sub(8)
    }

    /// The mark at `end`, from `window`, which holds the file from `at` on.
    /// A window that misses the mark's bytes gives a mark nothing matches.
    pub(super) fn new(window: &[u8], at: usize, end: usize) -> Self {
        let held = Self::start(end)
            .checked_sub(at)
            .and_then(|from| window.get(from..end - at));
        let mut bytes = [0; 8];
        match held {
            Some(held) => {
                bytes[..held.len()].copy_from_slice(held);
                Self { end, bytes }
            }
            None => Self::default(),
        }
    }

    /// Whether `window`, read from `start(end)`, begins with this mark.
    pub(super) fn matches(&self, end: usize, window: &[u8]) -> bool {
        let n = end - Self::start(end);
        self.end == end && window.get(..n) == Some(&self.bytes[..n])
    }
}

pub(in crate::history) struct CachedIndex {
    pub(super) generation: u64,
    pub(super) hist: HistStat,
    pub(super) tails: [(u64, Option<SystemTime>); 2],
    pub(in crate::history) cost: usize,
    /// When it was last read (`INDEX_USES`), to drop the least recently used first.
    used: u64,
    accessed_at: Instant,
    pub(in crate::history) idx: Arc<Index>,
    /// The day as `.hist` alone holds it, without the tails: when `.hist`
    /// grows by a sealed chunk, reading resumes from here.
    pub(super) base_hist_idx: Option<Arc<Index>>,
    /// Where reading the active tail resumes when only it grew.
    pub(in crate::history) tail_inc: Option<Box<v5::V5TailIncremental>>,
    /// The end of the `.hist`-only index (`base_hist_idx`, else `idx`).
    pub(super) hist_mark: HistMark,
}

impl CachedIndex {
    #[inline]
    fn hist_fully_valid(&self) -> bool {
        let hist_valid = match &self.base_hist_idx {
            Some(base) => base.valid,
            None => self
                .idx
                .tail_overlay
                .as_ref()
                .map_or(self.idx.valid, |ov| ov.hist_base),
        };
        (hist_valid as u64) == self.hist.len
    }

    /// Whether this was read whole from `.hist` at `hist` in `generation`.
    fn read_at(&self, generation: u64, hist: HistStat) -> bool {
        self.generation == generation && self.hist == hist && self.hist_fully_valid()
    }

    /// The index, counted as used now.
    fn take(&mut self, now: Instant) -> Arc<Index> {
        self.used = INDEX_USES.fetch_add(1, Ordering::Relaxed);
        self.accessed_at = now;
        self.idx.clone()
    }
}

fn generation_of_dir(dir: &Path) -> u64 {
    DIR_GENERATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(dir)
        .copied()
        .unwrap_or(0)
}

pub(super) fn dir_generation_of(path: &Path) -> u64 {
    path.parent().map_or(0, generation_of_dir)
}

/// The cached index of the day at `path` if it is a sealed day read at
/// `hist`: sealed days have no tails, so they need not be stated.
pub(super) fn cached_sealed_index(
    path: &Path,
    generation: u64,
    hist: HistStat,
) -> Option<Arc<Index>> {
    let mut cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache.get_mut(path)?;
    (c.idx.is_sealed() && c.read_at(generation, hist)).then(|| c.take(Instant::now()))
}

/// The cached index of the day at `path` if it was read at `hist` and
/// `tails`.
pub(super) fn cached_index_in(
    cache: &mut HashMap<PathBuf, CachedIndex>,
    path: &Path,
    generation: u64,
    hist: HistStat,
    tails: [(u64, Option<SystemTime>); 2],
) -> Option<Arc<Index>> {
    let c = cache.get_mut(path)?;
    (c.read_at(generation, hist) && c.tails == tails).then(|| c.take(Instant::now()))
}

/// The cached indexes of `entries`, `None` for days not cached at their
/// stats, under one lock.
pub(super) fn cached_entries(entries: &[DayEntry], generation: u64) -> Vec<Option<Arc<Index>>> {
    let now = Instant::now();
    let mut cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    entries
        .iter()
        .map(|e| {
            let hist = HistStat {
                len: e.len,
                modified: e.modified,
                created: e.created,
            };
            let c = cache.get_mut(&e.path)?;
            (e.len <= MAX_FILE_BYTES as u64 && c.read_at(generation, hist) && c.tails == e.tails)
                .then(|| c.take(now))
        })
        .collect()
}

/// Caches `idx`, read at `hist` and `tails`, evicting the least recently
/// used indexes of other days to stay within `INDEX_CACHE_BYTES`. An
/// index too large for the budget, or read before its directory was
/// forgotten, is not kept.
#[allow(clippy::too_many_arguments)]
pub(super) fn insert_cached_index(
    path: &Path,
    generation: u64,
    hist: HistStat,
    tails: [(u64, Option<SystemTime>); 2],
    idx: Arc<Index>,
    base_hist_idx: Option<Arc<Index>>,
    tail_inc: Option<Box<v5::V5TailIncremental>>,
    hist_mark: HistMark,
) {
    let base_extra = base_hist_idx.as_ref().map_or(0, |b| {
        if Arc::ptr_eq(b, &idx) {
            0
        } else {
            b.heap_cost()
        }
    });
    let inc_extra = tail_inc.as_ref().map_or(0, |inc| inc.heap_cost(&idx));
    let extra = base_extra.saturating_add(inc_extra);
    let size = idx.heap_cost().saturating_add(extra).max(512);
    let current_gen = dir_generation_of(path);
    let mut cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    if size > INDEX_CACHE_BYTES || generation != current_gen {
        return;
    }
    let sys_extra = decoded_sys::CACHED_DECODED_SYS_BYTES.load(Ordering::Relaxed);
    let mut total = sys_extra.saturating_add(
        cache
            .iter()
            .filter(|(p, _)| p.as_path() != path)
            .map(|(_, c)| c.cost)
            .sum::<usize>(),
    );
    while total + size > INDEX_CACHE_BYTES {
        let Some(oldest) = cache
            .iter()
            .filter(|(p, _)| p.as_path() != path)
            .min_by_key(|(_, c)| c.used)
            .map(|(p, _)| p.clone())
        else {
            break;
        };
        if let Some(dropped) = cache.remove(&oldest) {
            total = total.saturating_sub(dropped.cost);
        }
    }
    cache.insert(
        path.into(),
        CachedIndex {
            generation,
            hist,
            tails,
            cost: size,
            used: INDEX_USES.fetch_add(1, Ordering::Relaxed),
            accessed_at: Instant::now(),
            idx,
            base_hist_idx,
            tail_inc,
            hist_mark,
        },
    );
}

/// Indexes of days `lo_day..=hi_day` of `dir` from the cache alone, when
/// every one of them that exists is a sealed day cached at its current
/// stats. Merged days never change, so warm queries over them skip listing
/// the directory and stating tails. `None` sends the caller to the
/// directory listing.
pub(in crate::history) fn try_load_warm_sealed_days(
    dir: &Path,
    lo_day: i64,
    hi_day: i64,
) -> Option<Vec<(i64, PathBuf, Arc<Index>)>> {
    let generation = generation_of_dir(dir);
    let paths: Vec<(i64, PathBuf, bool)> = {
        let cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
        let mut any_cached = false;
        let mut out = Vec::with_capacity(2);
        for d in lo_day..=hi_day {
            let p = day_path(dir, d);
            if let Some(c) = cache.get(&p) {
                if !c.idx.is_sealed() || c.generation != generation || !c.hist_fully_valid() {
                    return None;
                }
                any_cached = true;
                out.push((d, p, true));
            } else {
                out.push((d, p, false));
            }
        }
        if !any_cached {
            return None;
        }
        out
    };

    let now = Instant::now();
    let mut resolved = Vec::with_capacity(paths.len());
    for (d, p, was_cached) in paths {
        match metadata(&p) {
            Ok(m) => {
                if !was_cached {
                    return None;
                }
                let hist = HistStat {
                    len: m.len(),
                    modified: m.modified().ok(),
                    created: m.created().ok(),
                };
                let mut cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
                let c = cache.get_mut(&p)?;
                if !c.idx.is_sealed() || !c.read_at(generation, hist) {
                    return None;
                }
                resolved.push((d, p, c.take(now)));
            }
            Err(_) => {
                if was_cached {
                    return None;
                }
            }
        }
    }
    Some(resolved)
}

/// Small `.hist` files read lately, at most two: a query over the last
/// hour or day reads the same file for its index and then for its frames.
/// Swept with the indexes and by `forget`.
static RECENT_HIST_BYTES: LazyLock<Mutex<Vec<CachedHistBytes>>> = LazyLock::new(Default::default);

pub fn index_memory() -> Option<crate::diagnostics::memory::Estimate> {
    let cache = INDEXES.try_lock().ok()?;
    let mut size = crate::diagnostics::memory::Estimate::map(&cache);
    size.bytes += cache.values().map(|entry| entry.cost).sum::<usize>();
    // Index::heap_cost counts the slots, but their shared contents are
    // populated lazily and charged to the decoded cache only once.
    size.bytes += decoded_sys::CACHED_DECODED_SYS_BYTES.load(Ordering::Relaxed);
    drop(cache);
    let recent = RECENT_HIST_BYTES.try_lock().ok()?;
    size.bytes += recent.iter().map(|entry| entry.bytes.len()).sum::<usize>();
    Some(size)
}

struct CachedHistBytes {
    path: PathBuf,
    generation: u64,
    hist: HistStat,
    accessed_at: Instant,
    bytes: Arc<[u8]>,
}

pub(super) fn store_recent_hist_bytes(path: &Path, generation: u64, hist: HistStat, raw: &[u8]) {
    if raw.len() > 256 * 1024 {
        return;
    }
    let mut slots = RECENT_HIST_BYTES.lock().unwrap_or_else(|e| e.into_inner());
    slots.retain(|s| s.path.as_path() != path);
    if slots.len() >= 2 {
        slots.remove(0);
    }
    slots.push(CachedHistBytes {
        path: path.to_path_buf(),
        generation,
        hist,
        accessed_at: Instant::now(),
        bytes: Arc::from(raw),
    });
}

/// `len` bytes of `.hist` from `offset`, from the recently read bytes if
/// the file has not changed since.
pub(in crate::history) fn read_or_cached_hist_slice(
    path: &Path,
    offset: u64,
    len: usize,
) -> Option<Vec<u8>> {
    if len > MAX_FILE_BYTES {
        return None;
    }
    let generation = dir_generation_of(path);
    let end = usize::try_from(offset.checked_add(len as u64)?).ok()?;
    {
        let mut slots = RECENT_HIST_BYTES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = slots.iter().position(|s| {
            s.generation == generation && s.path.as_path() == path && end <= s.bytes.len()
        }) {
            // Another process may have changed the file since (no writer of
            // this process saw it): check its stats every time.
            let valid = metadata(path).ok().is_some_and(|m| {
                HistStat {
                    len: m.len(),
                    modified: m.modified().ok(),
                    created: m.created().ok(),
                } == slots[pos].hist
            });
            if valid {
                slots[pos].accessed_at = Instant::now();
                return Some(slots[pos].bytes[offset as usize..end].to_vec());
            }
            slots.remove(pos);
        }
    }
    read_slice(path, offset, len)
}

/// Drops cached day indexes that have not been queried for `INDEX_IDLE_TTL`.
pub fn sweep_index_cache() {
    if let Some(cutoff) = Instant::now().checked_sub(INDEX_IDLE_TTL) {
        release_indexes_before(cutoff);
    }
}

/// Release indexes last used before the history view was left. Readers
/// retain their own Arc, and a later query keeps its cache entry.
pub fn release_indexes_before(cutoff: Instant) {
    sweep_idle(cutoff, None);
}

/// The sweep as it would run at `now`, for the days of `dir` only: tests
/// running alongside keep their cached indexes.
#[cfg(test)]
pub(in crate::history) fn sweep_index_cache_in_at(dir: &Path, now: Instant) {
    sweep_idle(now - INDEX_IDLE_TTL, Some(dir));
}

/// Skips a turn while another thread holds a lock.
fn sweep_idle(cutoff: Instant, dir: Option<&Path>) {
    let stale = |path: &Path, accessed_at: Instant| {
        dir.is_none_or(|d| path.parent() == Some(d)) && accessed_at < cutoff
    };
    if let Ok(mut recent) = RECENT_HIST_BYTES.try_lock() {
        recent.retain(|s| !stale(&s.path, s.accessed_at));
        recent.shrink_to_fit();
    }
    if let Ok(mut cache) = INDEXES.try_lock() {
        cache.retain(|p, c| !stale(p, c.accessed_at));
        shrink_cache(&mut cache);
    }
}

fn shrink_cache(cache: &mut HashMap<PathBuf, CachedIndex>) {
    let reserve = cache.len() + 4;
    if cache.capacity() > reserve * 2 {
        cache.shrink_to(reserve);
    }
}

pub(in crate::history) fn evict_cached_day(path: &Path) {
    if let Ok(mut cache) = INDEXES.try_lock() {
        cache.remove(path);
    }
}

const MAX_DIR_GENERATIONS: usize = 1024;

/// Moves `dir` to the next generation in `gens`, which holds at most `cap`
/// directories: returns the generation and the directory dropped for it.
pub(in crate::history) fn record_dir_generation_in(
    gens: &mut HashMap<PathBuf, u64>,
    next_gen: &AtomicU64,
    cap: usize,
    dir: &Path,
) -> (u64, Option<PathBuf>) {
    let mut evicted_dir = None;
    if gens.len() >= cap
        && !gens.contains_key(dir)
        && let Some(oldest_key) = gens.iter().min_by_key(|(_, g)| **g).map(|(k, _)| k.clone())
    {
        gens.remove(&oldest_key);
        evicted_dir = Some(oldest_key);
    }
    let next = next_gen.fetch_add(1, Ordering::Relaxed);
    gens.insert(dir.to_path_buf(), next);
    (next, evicted_dir)
}

/// Drops everything kept for the days of `dir`, and makes indexes being
/// read from it now uncacheable.
pub(in crate::history) fn forget(dir: &Path) {
    let evicted_dir = {
        let mut gens = DIR_GENERATIONS.lock().unwrap_or_else(|e| e.into_inner());
        record_dir_generation_in(&mut gens, &NEXT_DIR_GENERATION, MAX_DIR_GENERATIONS, dir).1
    };
    // A directory whose generation was dropped would read as generation 0
    // again, which its cached indexes may carry.
    if let Some(old_dir) = evicted_dir.as_deref() {
        RECENT_HIST_BYTES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s| s.path.parent() != Some(old_dir));
        INDEXES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|p, _| p.parent() != Some(old_dir));
    }
    if let Ok(mut recent) = RECENT_HIST_BYTES.try_lock() {
        recent.retain(|s| s.path.parent() != Some(dir));
        recent.shrink_to_fit();
    }
    if let Ok(mut cache) = INDEXES.try_lock() {
        cache.retain(|p, _| p.parent() != Some(dir));
        shrink_cache(&mut cache);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // By the path the module's other tests use.
    use crate::history::index::sweep_index_cache_in_at;
    use crate::history::tests::{proc, snapshot, temp_dir};

    /// Records a day of two frames into a new directory and caches its index.
    fn cached_day(name: &str) -> (PathBuf, PathBuf) {
        let dir = temp_dir(name);
        prepare_directory(&dir, None).unwrap();
        let ts = 20_700 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.record(&snapshot(ts, 10., vec![proc(1, "app.exe", 5., 4096)]));
        rec.record(&snapshot(ts + FRAME_MS, 12., vec![]));
        drop(rec);
        let path = day_path(&dir, 20_700);
        assert!(index(&path).is_some());
        (dir, path)
    }

    fn is_cached(path: &Path) -> bool {
        INDEXES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(path)
    }

    #[test]
    fn thirty_days_idle_sweep_reclaims_cached_day_indexes() {
        let dir = temp_dir("index-idle-sweep");
        prepare_directory(&dir, None).unwrap();
        let base = 20_700 * DAY_MS;
        for day in 0..16 {
            let mut rec = HistoryRecorder::new(dir.clone());
            let day_start = base + day * DAY_MS;
            rec.record(&snapshot(
                day_start,
                10.,
                vec![proc(1, "app.exe", 5., 4096)],
            ));
            rec.record(&snapshot(day_start + FRAME_MS, 12., vec![]));
            drop(rec);
        }
        // The cache is the process's: count only this test's days, and never
        // hold the lock across an assertion (a panic would poison it for
        // every other test).
        let own = || {
            INDEXES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .filter(|p| p.parent() == Some(dir.as_path()))
                .count()
        };
        // Another test opening a day of its own while these days are read
        // (`forget` moves the cache's generation on) keeps them out of the
        // cache: read the range again until every day is in.
        let mut cached_before = 0;
        for _ in 0..100 {
            let queried = series(
                &dir,
                base,
                base + 15 * DAY_MS + FRAME_MS,
                3_600_000,
                0,
                &["cpu".into()],
            );
            assert!(!queried.ts.is_empty());
            cached_before = own();
            if cached_before >= 16 {
                break;
            }
        }
        assert!(cached_before >= 16, "{cached_before} days cached");

        // The sweep skips a turn while another thread holds the cache
        // (`try_lock`): repeat it until it has run, as the sampler's would.
        let idle = Instant::now() + INDEX_IDLE_TTL + std::time::Duration::from_secs(1);
        let mut cached_after = cached_before;
        for _ in 0..100_000 {
            sweep_index_cache_in_at(&dir, idle);
            cached_after = own();
            if cached_after == 0 {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(cached_after, 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_query_after_leaving_keeps_the_index() {
        let (dir, path) = cached_day("index-after-leaving");
        let mut checked = false;
        for _ in 0..1000 {
            let cutoff = Instant::now();
            let reader = index(&path).unwrap();
            sweep_idle(cutoff, Some(&dir));
            if !is_cached(&path) {
                continue;
            }
            sweep_idle(Instant::now(), Some(&dir));
            if !is_cached(&path) {
                assert!(reader.frame_len() > 0);
                checked = true;
                break;
            }
            std::thread::yield_now();
        }
        let _ = fs::remove_dir_all(dir);
        assert!(checked);
    }

    #[test]
    fn a_sweep_of_one_directory_leaves_the_others_alone() {
        let (kept_dir, kept) = cached_day("index-sweep-kept");
        let (swept_dir, swept) = cached_day("index-sweep-swept");
        let idle = Instant::now() + INDEX_IDLE_TTL + std::time::Duration::from_secs(1);
        // The sweep skips a turn while another thread holds the cache, and
        // other tests may evict either day: read both again each turn.
        let mut kept_alone = false;
        for _ in 0..1000 {
            assert!(index(&kept).is_some() && index(&swept).is_some());
            sweep_index_cache_in_at(&swept_dir, idle);
            if !is_cached(&swept) && is_cached(&kept) {
                kept_alone = true;
                break;
            }
            std::thread::yield_now();
        }
        let _ = fs::remove_dir_all(kept_dir);
        let _ = fs::remove_dir_all(swept_dir);
        assert!(kept_alone);
    }
}
