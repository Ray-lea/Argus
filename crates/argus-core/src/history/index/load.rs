//! Reading a day's index: from the cache when the day's files have not
//! changed, else from `.hist` (whole, or only what was appended) and the
//! tails, caching the result.
use super::cache::{
    HistMark, HistStat, cached_entries, cached_index_in, cached_sealed_index, dir_generation_of,
    insert_cached_index, store_recent_hist_bytes,
};
use super::*;

#[cfg(test)]
thread_local! {
    /// How often this thread read a `.hist` from its start.
    pub(in crate::history) static HIST_FULL_READS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// How often a day is read when seals keep moving frames from its tails
/// into `.hist` while it is read. The last read keeps what it found.
const HIST_READ_ATTEMPTS: usize = 3;

/// Where reading a day resumes: from `idx` as read up to `mark` (an empty
/// index reads the day from its start). `changed`: `.hist` has changed
/// since, so whether it still holds what `idx` was read from is checked.
pub(super) struct Resume {
    pub(super) idx: Arc<Index>,
    pub(super) mark: HistMark,
    pub(super) changed: bool,
}

pub(in crate::history) fn index(path: &Path) -> Option<Arc<Index>> {
    let meta = history_read(path, metadata(path))?;
    let hist = HistStat {
        len: meta.len(),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
    };
    index_with_meta_opts(path, hist, None, true)
}

pub(in crate::history) fn index_entry(e: &DayEntry) -> Option<Arc<Index>> {
    index_with_meta_opts(&e.path, entry_stat(e), Some(e.tails), false)
}

fn entry_stat(e: &DayEntry) -> HistStat {
    HistStat {
        len: e.len,
        modified: e.modified,
        created: e.created,
    }
}

/// The indexes of `entries` (sorted by day), from the cache under one lock
/// and, for days missing there, read in parallel when there are several.
pub(in crate::history) fn load_day_entries(
    entries: &[DayEntry],
) -> Vec<(i64, PathBuf, Arc<Index>)> {
    if entries.is_empty() {
        return Vec::new();
    }
    let generation = dir_generation_of(&entries[0].path);
    let mut out = cached_entries(entries, generation);
    let misses: Vec<usize> = (0..out.len()).filter(|&slot| out[slot].is_none()).collect();
    let keep_recent = entries.len() <= 2;
    let load = |slot: usize| {
        let e = &entries[slot];
        index_with_meta_opts(&e.path, entry_stat(e), Some(e.tails), keep_recent)
    };
    if misses.len() >= 3 {
        let helpers = misses.len().min(4) - 1;
        let next = std::sync::atomic::AtomicUsize::new(0);
        let loaded: Mutex<Vec<(usize, Arc<Index>)>> = Mutex::new(Vec::with_capacity(misses.len()));
        let work = || {
            while let Some(&slot) =
                misses.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
            {
                if let Some(idx) = load(slot) {
                    loaded
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .push((slot, idx));
                }
            }
        };
        std::thread::scope(|s| {
            for _ in 0..helpers {
                s.spawn(work);
            }
            work();
        });
        for (slot, idx) in loaded.into_inner().unwrap_or_else(|err| err.into_inner()) {
            out[slot] = Some(idx);
        }
    } else {
        for slot in misses {
            out[slot] = load(slot);
        }
    }
    entries
        .iter()
        .zip(out)
        .filter_map(|(e, idx)| Some((e.day, e.path.clone(), idx?)))
        .collect()
}

/// The indexes of the days `min_day..=max_day` in `dir`, oldest first, from
/// one directory listing.
pub(in crate::history) fn indexes_in(
    dir: &Path,
    min_day: i64,
    max_day: i64,
) -> Vec<(i64, PathBuf, Arc<Index>)> {
    let entries = day_entries_in(dir, min_day, max_day);
    load_day_entries(&entries)
}

fn index_with_meta_opts(
    path: &Path,
    hist: HistStat,
    known_tails: Option<[(u64, Option<SystemTime>); 2]>,
    keep_recent_bytes: bool,
) -> Option<Arc<Index>> {
    if hist.len > MAX_FILE_BYTES as u64 {
        return None;
    }
    let generation = dir_generation_of(path);
    // Sealed days have no tails: serve them before stating any.
    if let Some(idx) = cached_sealed_index(path, generation, hist) {
        return Some(idx);
    }
    let tails = known_tails.unwrap_or_else(|| stat_tails(path));
    // A cached index read at these very stats already holds the frames of
    // the tails, whichever of them was stated first.
    if let Some(idx) = cached_index_in(
        &mut INDEXES.lock().unwrap_or_else(|e| e.into_inner()),
        path,
        generation,
        hist,
        tails,
    ) {
        return Some(idx);
    }
    // To read the day: the tails first, then `.hist`. A seal appends its
    // chunk to `.hist` before it deletes the tail that held the frames, so
    // a `.hist` length taken after the tails covers every frame that has
    // left them. A seal between that length and the reads of the tails
    // shows in `load_and_cache_index`, and the day is read again.
    let mut known_tails = Some(tails);
    for attempt in 1..=HIST_READ_ATTEMPTS {
        let tails = known_tails.take().unwrap_or_else(|| stat_tails(path));
        let meta = history_read(path, metadata(path))?;
        let len = meta.len();
        if len > MAX_FILE_BYTES as u64 {
            return None;
        }
        let mut moved = false;
        let idx = index_with_stats(
            path,
            HistStat {
                len,
                modified: meta.modified().ok(),
                created: meta.created().ok(),
            },
            tails,
            generation,
            keep_recent_bytes,
            (attempt < HIST_READ_ATTEMPTS).then_some(&mut moved),
        );
        if !moved {
            return idx;
        }
    }
    None
}

/// `index_with_meta_opts` past the sealed-day cache, with `.hist` stated
/// after `tails`. Sets `moved` instead of returning an index when `.hist`
/// changed while the tails were read.
fn index_with_stats(
    path: &Path,
    hist: HistStat,
    tails: [(u64, Option<SystemTime>); 2],
    generation: u64,
    keep_recent_bytes: bool,
    moved: Option<&mut bool>,
) -> Option<Arc<Index>> {
    let mut cache = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(idx) = cached_index_in(&mut cache, path, generation, hist, tails) {
        return Some(idx);
    }
    let prev_cached = cache
        .remove(path)
        .filter(|c| c.generation == generation && c.hist.created == hist.created);
    drop(cache);
    let resume = match prev_cached {
        Some(c) => match tails::append_active_tail(path, c, hist, tails) {
            Ok(idx) => return Some(idx),
            Err(resume) => resume,
        },
        None => Resume {
            idx: Arc::default(),
            mark: HistMark::default(),
            changed: false,
        },
    };
    load_and_cache_index(
        path,
        hist,
        tails,
        generation,
        keep_recent_bytes,
        resume,
        moved,
    )
}

/// Reads the day from `.hist` at `hist`, resuming from `resume`, and the
/// tails at `tails`, and caches it. With `moved`, sets it and returns
/// `None` instead when `.hist` changed while the tails were read.
fn load_and_cache_index(
    path: &Path,
    hist: HistStat,
    tails: [(u64, Option<SystemTime>); 2],
    generation: u64,
    keep_recent_bytes: bool,
    resume: Resume,
    moved: Option<&mut bool>,
) -> Option<Arc<Index>> {
    let Resume {
        mut idx,
        mut mark,
        changed,
    } = resume;
    if idx.valid == 0 || (idx.valid as u64) < hist.len || changed {
        mark = read_hist(path, &mut idx, hist, mark, generation, keep_recent_bytes)?;
    }

    // Compare with the original snapshot before tail overlays extend the
    // index. A concurrent append may already have taken us past that size.
    let incomplete = (idx.valid as u64) < hist.len;
    if idx.incomplete_hist != incomplete {
        Arc::make_mut(&mut idx).incomplete_hist = incomplete;
    }
    let base_hist_idx = (idx.version == VERSION).then(|| idx.clone());
    let tails_hold_frames = base_hist_idx.is_some() && tails.iter().any(|&(tl, _)| tl > 5);
    let tail_inc = match &base_hist_idx {
        Some(base) if tails_hold_frames => tails::read_tails(path, base, &mut idx, tails),
        _ => None,
    };

    // A seal after `.hist` was stated appends the frames of a tail to
    // `.hist` past `len` and then deletes the tail: neither read has them.
    if tails_hold_frames
        && let Some(moved) = moved
        && metadata(path).map_or(true, |m| {
            m.len() != hist.len || m.modified().ok() != hist.modified
        })
    {
        *moved = true;
        return None;
    }

    insert_cached_index(
        path,
        generation,
        hist,
        tails,
        idx.clone(),
        base_hist_idx,
        tail_inc,
        mark,
    );
    Some(idx)
}

/// Brings `idx` up to `.hist` at `hist`: an index read before is checked
/// against `mark` and extended by what was appended since, else the file is
/// read from its start. Returns the mark of the index read.
fn read_hist(
    path: &Path,
    idx: &mut Arc<Index>,
    hist: HistStat,
    mark: HistMark,
    generation: u64,
    keep_recent_bytes: bool,
) -> Option<HistMark> {
    let mut f = history_read(path, File::open(path))?;
    if idx.valid > 0 {
        let valid = idx.valid;
        let start = HistMark::start(valid);
        let window = read_window(path, &mut f, start, hist.len)?;
        if mark.matches(valid, &window) {
            if (valid as u64) < hist.len {
                let data = Arc::make_mut(idx);
                data.raw_hist = None;
                data.scan_any(window.get(valid - start..).unwrap_or_default());
                data.shrink_buffers();
            }
            return Some(HistMark::new(&window, start, idx.valid));
        }
        // `.hist` was cut back and written again since `idx` was read.
        *idx = Arc::default();
        f.seek(SeekFrom::Start(0)).ok()?;
    }
    #[cfg(test)]
    HIST_FULL_READS.with(|c| c.set(c.get() + 1));
    let data = Arc::make_mut(idx);
    data.raw_hist = None;
    let mark = if (5..=1_048_576).contains(&hist.len) {
        let full = history_read(path, read_bounded(&mut f))?;
        data.start(path, full.get(..5)?)?;
        if data.version == V3_VERSION {
            data.load_checkpoints(path, full.len() as u64);
        }
        if data.valid < full.len() {
            data.scan_any(&full[data.valid..]);
        }
        if keep_recent_bytes
            && data.version == VERSION
            && full.len() <= 256 * 1024
            && full.len() as u64 == hist.len
            && data.valid == full.len()
        {
            data.raw_hist = Some(Arc::from(full.as_slice()));
            store_recent_hist_bytes(path, generation, hist, &full);
        }
        HistMark::new(&full, 0, data.valid)
    } else {
        let mut magic = [0; 5];
        f.read_exact(&mut magic).ok()?;
        data.start(path, &magic)?;
        if data.version == VERSION {
            data.load_v5_checkpoints(path, hist.len);
        } else if data.version == V3_VERSION {
            data.load_checkpoints(path, hist.len);
        }
        let start = HistMark::start(data.valid);
        let window = read_window(path, &mut f, start, hist.len)?;
        if let Some(rest) = window.get(data.valid - start..) {
            data.scan_any(rest);
        }
        HistMark::new(&window, start, data.valid)
    };
    data.shrink_buffers();
    Some(mark)
}

/// `.hist` from `start` up to `len`.
fn read_window(path: &Path, f: &mut File, start: usize, len: u64) -> Option<Vec<u8>> {
    let rem = len.saturating_sub(start as u64);
    f.seek(SeekFrom::Start(start as u64)).ok()?;
    let mut window = Vec::with_capacity(rem as usize);
    history_read(path, f.take(rem).read_to_end(&mut window))?;
    Some(window)
}

impl Index {
    /// Starts the index of the day at `path` from the file's `magic`. Only
    /// v3 to v6 are read; v1 and v2 days of releases before 0.6 are not.
    fn start(&mut self, path: &Path, magic: &[u8]) -> Option<()> {
        if magic != MAGIC && magic != V3_MAGIC && magic != MINUTE_MAGIC && magic != V4_MAGIC {
            return None;
        }
        self.day = day_of(path.file_name()?)?;
        self.version = magic[4];
        self.valid = 5;
        Some(())
    }

    /// Scans `.hist` packets past `valid`, of whichever version the day is.
    fn scan_any(&mut self, bytes: &[u8]) {
        match self.version {
            VERSION => {
                self.scan_v5(bytes, u64::MAX, None);
            }
            MINUTE_VERSION => {
                self.scan_v6(bytes);
            }
            _ => {
                self.scan(bytes, u64::MAX, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};
    use std::io::Write;

    const DAY: i64 = 20_712;

    /// The `.hist` and `.proc` of a day recorded with `frames` frames from
    /// `from`.
    fn recorded(tag: &str, from: i64, frames: i64) -> (Vec<u8>, Vec<u8>) {
        let dir = temp_dir(tag);
        let mut rec = HistoryRecorder::new(dir.clone());
        for f in 0..frames {
            rec.record(&snapshot(
                from + f * FRAME_MS,
                10.0 + (f % 5) as f32,
                vec![proc(7, "Contoso.exe", 1.0, 1 << 20)],
            ));
        }
        drop(rec);
        let path = day_path(&dir, DAY);
        let files = (
            fs::read(&path).unwrap(),
            fs::read(path.with_extension("proc")).unwrap(),
        );
        let _ = fs::remove_dir_all(dir);
        files
    }

    /// A writer rolling back or reopen trimming a torn end cuts `.hist`
    /// back; written again past where a cached index ended, the file holds
    /// other packets before that end. The next read must not resume from
    /// the cached index.
    #[test]
    fn a_day_cut_back_and_regrown_between_queries_is_read_again() {
        let (hist_a, proc_a) = recorded("index-regrow-a", DAY * DAY_MS + 3_600_000, 20);
        let (hist_b, proc_b) = recorded("index-regrow-b", DAY * DAY_MS + 7_200_000, 40);
        assert!(hist_b.len() > hist_a.len());
        let dir = temp_dir("index-regrow");
        let path = day_path(&dir, DAY);
        fs::write(&path, &hist_a).unwrap();
        fs::write(path.with_extension("proc"), &proc_a).unwrap();
        let before = index(&path).unwrap();

        // Cut back to the header and regrow in place: the file keeps its
        // creation time, so the cached index stays a candidate.
        let mut f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(5).unwrap();
        f.seek(SeekFrom::Start(5)).unwrap();
        f.write_all(&hist_b[5..]).unwrap();
        drop(f);
        fs::write(path.with_extension("proc"), &proc_b).unwrap();
        let after = index(&path).unwrap();

        let mut fresh = Index {
            day: DAY,
            version: VERSION,
            valid: 5,
            ..Default::default()
        };
        fresh.scan_v5(&hist_b[5..], u64::MAX, None);
        let _ = fs::remove_dir_all(dir);
        let first_ts = |idx: &Index| idx.first.map(|s| s.ts);
        assert_ne!(first_ts(&before), first_ts(&fresh));
        assert_eq!(after.frame_len(), fresh.frame_len());
        assert_eq!(first_ts(&after), first_ts(&fresh));
        assert_eq!(after.valid, fresh.valid);
    }
}
