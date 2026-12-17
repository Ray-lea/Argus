//! Adding the frames of a raw day's write-ahead tails (`.tail`, `.tail1`)
//! to its `.hist` index, and reading only what was appended to the active
//! tail since the day was last read.
use super::cache::{CachedIndex, HistStat, insert_cached_index};
use super::load::Resume;
use super::*;

/// The tail that holds frames, if only one does.
fn single_active_gen(tails: [(u64, Option<SystemTime>); 2]) -> Option<usize> {
    match (tails[0].0 > 5, tails[1].0 > 5) {
        (true, false) => Some(0),
        (false, true) => Some(1),
        _ => None,
    }
}

/// When `.hist` is unchanged since `c` was read and only its active tail
/// grew, reads just what was appended to the tail and caches the result.
/// Else where reading the day resumes: from `.hist` as `c` holds it, when
/// that is still a prefix of the file.
pub(super) fn append_active_tail(
    path: &Path,
    mut c: CachedIndex,
    hist: HistStat,
    tails: [(u64, Option<SystemTime>); 2],
) -> Result<Arc<Index>, Resume> {
    let hist_unchanged = c.hist.len == hist.len && c.hist.modified == hist.modified;
    if hist_unchanged
        && let Some(g) = single_active_gen(tails)
        && c.tails[g ^ 1].0 <= 5
        && tails[g].0 >= c.tails[g].0
        && tails[g].0 <= lz::MAX_TAIL_FILE_BYTES as u64
        && let Some(base) = c.base_hist_idx.clone()
        && (base.valid as u64) == hist.len
        && let Some(mut inc) = c.tail_inc.take()
        && inc.tail_gen == g
        && (inc.file_pos as u64) <= tails[g].0
    {
        let (generation, hist_mark) = (c.generation, c.hist_mark);
        // Without `c`'s reference to the index, the tail reader holds the
        // only one and extends it in place.
        drop(c);
        let delta_len = (tails[g].0 - inc.file_pos as u64) as usize;
        if let Ok(mut tf) = File::open(tail_path_gen(path, g))
            && tf.seek(SeekFrom::Start(inc.file_pos as u64)).is_ok()
        {
            let mut delta_buf = Vec::with_capacity(delta_len.min(64 * 1024));
            if tf
                .take(delta_len as u64)
                .read_to_end(&mut delta_buf)
                .is_ok()
                && let Some(idx) = inc.append_slice(&base.ids, &delta_buf)
            {
                insert_cached_index(
                    path,
                    generation,
                    hist,
                    tails,
                    idx.clone(),
                    Some(base),
                    Some(inc),
                    hist_mark,
                );
                return Ok(idx);
            }
        }
        return Err(Resume {
            idx: base,
            mark: hist_mark,
            changed: false,
        });
    }
    // `.hist` unchanged (a tail rotated or emptied) or grown by a sealed
    // chunk: resume from the `.hist`-only index.
    let idx = if c.hist.len <= hist.len {
        c.base_hist_idx.unwrap_or_else(|| {
            if c.tails.iter().all(|&(tl, _)| tl == 0) {
                c.idx
            } else {
                Arc::default()
            }
        })
    } else {
        Arc::default()
    };
    Err(Resume {
        idx,
        mark: c.hist_mark,
        changed: !hist_unchanged,
    })
}

/// Adds the frames of the tails at `tails` to `idx`, a raw day's index as
/// `.hist` alone holds it (`base`). A single active tail is read so that
/// the next read resumes where this one ended: returns where.
pub(super) fn read_tails(
    path: &Path,
    base: &Arc<Index>,
    idx: &mut Arc<Index>,
    tails: [(u64, Option<SystemTime>); 2],
) -> Option<Box<v5::V5TailIncremental>> {
    #[cfg(test)]
    run_test_before_tail_read(path);
    if let Some(g) = single_active_gen(tails)
        && tails[g].0 <= lz::MAX_TAIL_FILE_BYTES as u64
        && let Ok(mut tf) = File::open(tail_path_gen(path, g))
        && let Ok(tbytes) = read_tail_bounded(&mut tf)
        && tbytes.starts_with(v5::V5_TAIL_MAGIC)
    {
        let mut inc = Box::new(v5::V5TailIncremental::new(g, idx.clone()));
        let with_tail = inc.append_slice(&base.ids, &tbytes[v5::V5_TAIL_MAGIC.len()..])?;
        *idx = with_tail;
        return Some(inc);
    }
    let data = Arc::make_mut(idx);
    let mut tail_blobs: Vec<(Option<i64>, usize, Vec<u8>)> = Vec::new();
    for (g, &(tl, _)) in tails.iter().enumerate() {
        if tl > 5
            && tl <= lz::MAX_TAIL_FILE_BYTES as u64
            && let Ok(mut tf) = File::open(tail_path_gen(path, g))
            && let Ok(tbytes) = read_tail_bounded(&mut tf)
        {
            let first_ts = v5::peek_v5_tail_first_frame_ts(&tbytes);
            tail_blobs.push((first_ts, g, tbytes));
        }
    }
    tail_blobs.sort_by_key(|&(ts, g, _)| (ts.is_none(), ts.unwrap_or(i64::MAX), g));
    let hist_base = data.valid;
    let proc_base = data.proc_end;
    let mut combined_hist = Vec::new();
    let mut combined_proc = Vec::new();
    for (_, _, tbytes) in tail_blobs {
        let unpack = v5::unpack_v5_tail_to_streams(&tbytes, data, usize::MAX, 1);
        if !unpack.hist_bytes.is_empty() {
            let proc_limit = data.proc_end.saturating_add(unpack.proc_bytes.len() as u64);
            let mut trial = data.clone();
            let scanned = trial.scan_v5(&unpack.hist_bytes, proc_limit, None);
            if scanned == unpack.hist_bytes.len() && !trial.limited {
                *data = trial;
                combined_hist.extend_from_slice(&unpack.hist_bytes);
                combined_proc.extend_from_slice(&unpack.proc_bytes);
            }
        }
    }
    if !combined_hist.is_empty() {
        let hist_len = combined_hist.len();
        let proc_len = combined_proc.len();
        data.tail_overlay = Some(V5TailOverlay {
            hist_base,
            proc_base,
            hist_bytes: Arc::new(combined_hist),
            hist_len,
            proc_bytes: Arc::new(combined_proc),
            proc_len,
        });
    }
    data.shrink_buffers();
    None
}

#[cfg(test)]
type TestHook = (PathBuf, Box<dyn FnOnce() + Send>);

/// Test hook: runs once, after `.hist` was read and before the tails are,
/// when a day at the path is loaded.
#[cfg(test)]
static TEST_BEFORE_TAIL_READ: Mutex<Option<TestHook>> = Mutex::new(None);

#[cfg(test)]
pub(in crate::history) fn set_test_before_tail_read(
    path: PathBuf,
    hook: impl FnOnce() + Send + 'static,
) {
    *TEST_BEFORE_TAIL_READ
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((path, Box::new(hook)));
}

#[cfg(test)]
fn run_test_before_tail_read(path: &Path) {
    let hook = {
        let mut slot = TEST_BEFORE_TAIL_READ
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(p, _)| p == path) {
            slot.take()
        } else {
            None
        }
    };
    if let Some((_, hook)) = hook {
        hook();
    }
}
