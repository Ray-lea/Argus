//! Reopening a v5 day after an unclean stop: `.hist` and `.proc` are cut back to their last
//! intact frame, the frames the `.tail` files hold are replayed into them, and the `.roll` is
//! cut back to its last whole packet. A `.tail` that cannot be replayed is set aside as
//! `.tail.bad` (or, failing that, left in place, and the day records without a `.tail`).
use super::*;

/// What the reopen of a v5 day found and repaired.
pub(super) struct RecoveredDay {
    pub(super) idx: Index,
    pub(super) proc: Option<File>,
    pub(super) roll: RollFile,
    /// A `.tail` could be neither replayed nor set aside: it stays where it is for a later
    /// reopen, and the day records without a `.tail`.
    pub(super) tails_kept: bool,
    /// Bytes of the `.idx` that match `.hist` and are kept.
    pub(super) valid_idx_bytes: usize,
    /// How much of `.hist` those bytes describe.
    pub(super) covered_hist_by_idx: usize,
    /// The tail names had nothing at all behind them: they are free without asking the file
    /// system again.
    pub(super) tails_absent: [bool; 2],
}

impl RecoveredDay {
    /// A day with nothing but its header and no sidecar files.
    pub(super) fn fresh(day: i64) -> Self {
        Self {
            idx: fresh_v5_index(day),
            proc: None,
            roll: RollFile::empty(None),
            tails_kept: false,
            valid_idx_bytes: 0,
            covered_hist_by_idx: 5,
            tails_absent: [false; 2],
        }
    }
}

fn fresh_v5_index(day: i64) -> Index {
    Index {
        day,
        version: VERSION,
        valid: 5,
        ..Default::default()
    }
}

/// The intact part of `.hist` as the reopen sees it: the file, its bytes as read, and the file's
/// length on disk.
pub(super) struct HistFile<'a> {
    pub(super) file: &'a mut File,
    pub(super) bytes: &'a mut Vec<u8>,
    pub(super) len: &'a mut usize,
}

/// Repairs the v5 day at `path` for appending (see the module comment).
pub(super) fn recover_v5_day(
    day: i64,
    path: &Path,
    hist: HistFile<'_>,
) -> io::Result<RecoveredDay> {
    let HistFile { file, bytes, len } = hist;
    let side = path.with_extension("proc");
    let mut proc = open_writable(&side)?;
    let proc_len = proc.metadata()?.len();
    let mut idx = fresh_v5_index(day);
    let mut valid_idx_bytes = idx.load_v5_checkpoints(path, bytes.len() as u64);
    let mut covered_hist_by_idx = idx.valid;
    if idx.proc_end > proc_len {
        idx = fresh_v5_index(day);
        valid_idx_bytes = 0;
        covered_hist_by_idx = 5;
    }
    if idx.valid < bytes.len() {
        idx.scan_v5(&bytes[idx.valid..], proc_len, None);
    }
    if idx.limited || idx.valid > bytes.len() {
        return Err(invalid());
    }
    // A `.proc` slice that fails its check (a zero-filled end after a power loss) cuts `.hist`
    // and `.proc` back to the last intact frame.
    if let Some(trunc_hist) = find_corrupt_v5_trailing_proc(
        bytes.get(..idx.valid).ok_or_else(invalid)?,
        &idx,
        &mut proc,
        &side,
    ) {
        idx = fresh_v5_index(day);
        valid_idx_bytes = 0;
        covered_hist_by_idx = 5;
        if trunc_hist > 5 {
            let sub = bytes.get(5..trunc_hist).ok_or_else(invalid)?;
            idx.scan_v5(sub, proc_len, None);
        }
        if idx.limited || idx.valid > bytes.len() {
            return Err(invalid());
        }
    }
    bytes.truncate(idx.valid);
    if proc_len != idx.proc_end {
        proc.set_len(idx.proc_end)?;
    }
    proc.seek(SeekFrom::End(0))?;
    if *len != idx.valid {
        file.set_len(idx.valid as u64)?;
        *len = idx.valid;
    }
    file.seek(SeekFrom::End(0))?;

    let mut replay = TailReplay {
        path,
        proc_path: &side,
        hist: HistFile { file, bytes, len },
        proc: &mut proc,
        idx: &mut idx,
        kept: false,
    };
    let tails_absent = replay.run();
    let tails_kept = replay.kept;
    let roll = open_v5_roll(&path.with_extension("roll"), &idx)?;
    Ok(RecoveredDay {
        idx,
        proc: Some(proc),
        roll,
        tails_kept,
        valid_idx_bytes,
        covered_hist_by_idx,
        tails_absent,
    })
}

/// Finds a damaged frame at the end of a reopened v5 day: a frame whose `.proc` slice fails
/// its check (`verify_v5_proc_slice`), as a zero-filled `.proc` end after a power loss leaves.
/// Returns the `.hist` offset of the earliest damaged frame of the trailing chunks, to cut at.
fn find_corrupt_v5_trailing_proc(
    hist_bytes: &[u8],
    idx: &Index,
    proc_file: &mut File,
    proc_path: &Path,
) -> Option<usize> {
    let mut trunc_hist: Option<usize> = None;
    for chunk in idx.v5_chunks.iter().rev() {
        let h_start = chunk.hist_offset as usize;
        let h_end = chunk.hist_end as usize;
        let Some(mut h_slice) = hist_bytes.get(h_start..h_end) else {
            trunc_hist = Some(h_start);
            continue;
        };
        let Ok(p_want) = usize::try_from(chunk.proc_end.saturating_sub(chunk.proc_offset)) else {
            trunc_hist = Some(h_start);
            continue;
        };
        let p_bytes = if p_want == 0 {
            Vec::new()
        } else {
            read_slice_clamped_from_open(proc_file, proc_path, chunk.proc_offset, p_want)
                .unwrap_or_default()
        };
        let mut h_cursor = h_start;
        let mut p_cursor = 0usize;
        let mut prev_ts = 0i64;
        let mut prev_awake = 0i64;
        let mut frame_in_chunk = 0usize;
        let mut chunk_bad_at: Option<usize> = None;

        while !h_slice.is_empty() {
            let Some((tag, payload, total)) = v5::next_v5_packet(h_slice) else {
                chunk_bad_at = Some(h_cursor);
                break;
            };
            if tag == v5::V5_SEALED_CHUNK {
                let ok = v5::parse_v5_sealed_chunk_header(payload)
                    .and_then(|(_, proc_blob_len, _)| {
                        let pe = p_cursor.checked_add(proc_blob_len)?;
                        let ps = p_bytes.get(p_cursor..pe)?;
                        v5::verify_v5_sealed_proc_blob(ps)?;
                        p_cursor = pe;
                        Some(())
                    })
                    .is_some();
                if !ok {
                    chunk_bad_at = Some(h_cursor);
                    break;
                }
                frame_in_chunk += 1;
            } else if tag == v5::V5_KEYFRAME || tag == v5::V5_DELTA_FRAME || tag == v5::V5_STD_DELTA
            {
                let Some((ts, awake, _span, proc_len, _)) =
                    v5::split_v5_hist_frame_payload(payload, tag, prev_ts, prev_awake)
                else {
                    chunk_bad_at = Some(h_cursor);
                    break;
                };
                prev_ts = ts;
                prev_awake = awake;
                let ok = p_cursor
                    .checked_add(proc_len)
                    .and_then(|pe| p_bytes.get(p_cursor..pe))
                    .and_then(v5::verify_v5_proc_slice)
                    .is_some();
                if !ok {
                    chunk_bad_at = Some(h_cursor);
                    break;
                }
                p_cursor += proc_len;
                frame_in_chunk += 1;
            } else if tag == signing::V5_CHUNK_SIGNATURE {
                // The signature packet after a sealed chunk carries no frame
                // data and no proc bytes; skip it without affecting recovery.
            }
            h_cursor += total;
            h_slice = &h_slice[total..];
        }

        match chunk_bad_at {
            None => break,
            Some(bad_off) => {
                trunc_hist = Some(bad_off);
                if frame_in_chunk > 0 {
                    // At least frame 0 of this chunk was intact, so all earlier chunks are intact.
                    break;
                }
            }
        }
    }
    trunc_hist
}

/// Replays the `.tail` files of a reopened day.
struct TailReplay<'a> {
    path: &'a Path,
    proc_path: &'a Path,
    hist: HistFile<'a>,
    proc: &'a mut File,
    idx: &'a mut Index,
    /// A `.tail` stays where it is (`RecoveredDay::tails_kept`).
    kept: bool,
}

fn warn_tail(message: String) {
    crate::diagnostics::warn("history tail recovery", message);
}

impl TailReplay<'_> {
    /// Replays the `.tail` files, oldest first, and deletes or sets aside each. Returns which
    /// tail names had nothing behind them.
    fn run(&mut self) -> [bool; 2] {
        let mut tails_absent = [false; 2];
        let mut candidates: Vec<(Option<i64>, usize, PathBuf, Vec<u8>)> = Vec::new();
        for (g, absent) in tails_absent.iter_mut().enumerate() {
            let tpath = tail_path_gen(self.path, g);
            match fs::symlink_metadata(&tpath) {
                // Something other than a file at the name: it is left alone.
                Ok(disk_meta) if !disk_meta.is_file() => {
                    self.kept = true;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    *absent = true;
                    continue;
                }
                _ => {}
            }
            let Ok(tmeta) = metadata(&tpath) else {
                continue;
            };
            if tmeta.len() > lz::MAX_TAIL_FILE_BYTES as u64 {
                warn_tail(format!(
                    "oversized tail quarantined; len={}; path={}",
                    tmeta.len(),
                    crate::diagnostics::path(&tpath)
                ));
                self.set_aside(g, &tpath);
                continue;
            }
            match File::open(&tpath).and_then(|mut tf| read_tail_bounded(&mut tf)) {
                Ok(tbytes) => {
                    let first_ts = v5::peek_v5_tail_first_frame_ts(&tbytes);
                    candidates.push((first_ts, g, tpath, tbytes));
                }
                Err(e) => {
                    crate::diagnostics::file_failure("history tail recovery", &tpath, &e);
                    self.set_aside(g, &tpath);
                }
            }
        }
        candidates.sort_by_key(|&(ts, g, _, _)| (ts.is_none(), ts.unwrap_or(i64::MAX), g));
        for (_, g, tpath, tbytes) in candidates {
            self.replay(g, &tpath, &tbytes);
        }
        tails_absent
    }

    /// Moves a `.tail` that cannot be replayed to `.tail.bad`; when that fails, it stays.
    fn set_aside(&mut self, g: usize, tpath: &Path) {
        let bad_path = bad_tail_path_gen(self.path, g);
        if let Err(e) = maintenance::quarantine_file(tpath, &bad_path) {
            crate::diagnostics::file_failure("history tail quarantine", tpath, &e);
            self.kept = true;
        }
    }

    fn replay(&mut self, g: usize, tpath: &Path, tbytes: &[u8]) {
        let unpack = v5::unpack_v5_tail_to_streams(tbytes, self.idx, 1, 9);
        if unpack.hist_bytes.is_empty() {
            if unpack.has_unreplayed_new_frame {
                warn_tail(format!(
                    "unrecoverable tail with new frames quarantined; discarded={}; path={}",
                    unpack.discarded_bytes,
                    crate::diagnostics::path(tpath)
                ));
                self.set_aside(g, tpath);
            } else {
                if unpack.bad_header || unpack.discarded_bytes > 0 {
                    warn_tail(format!(
                        "discarding tail with no replayable new frames; bad_header={}; len={}; discarded={}; path={}",
                        unpack.bad_header,
                        tbytes.len(),
                        unpack.discarded_bytes,
                        crate::diagnostics::path(tpath)
                    ));
                }
                let _ = maintenance::remove_if_exists(tpath);
            }
            return;
        }
        let fits = self
            .hist
            .bytes
            .len()
            .saturating_add(unpack.hist_bytes.len())
            <= MAX_FILE_BYTES;
        let mut trial_idx = self.idx.clone();
        let new_proc_limit = trial_idx
            .proc_end
            .saturating_add(unpack.proc_bytes.len() as u64);
        let scanned = if fits {
            trial_idx.scan_v5(&unpack.hist_bytes, new_proc_limit, None)
        } else {
            0
        };
        if !fits || scanned != unpack.hist_bytes.len() || trial_idx.limited {
            if unpack.replayed_frames > 0 || unpack.has_unreplayed_new_frame {
                warn_tail(format!(
                    "rejected tail replay quarantined; bytes={}; path={}",
                    tbytes.len(),
                    crate::diagnostics::path(tpath)
                ));
                self.set_aside(g, tpath);
            } else {
                warn_tail(format!(
                    "rejected metadata-only tail deleted; bytes={}; path={}",
                    tbytes.len(),
                    crate::diagnostics::path(tpath)
                ));
                let _ = maintenance::remove_if_exists(tpath);
            }
            return;
        }

        let base_hist = self.idx.valid;
        let base_proc = self.idx.proc_end;
        let mut failing_path = self.proc_path;
        let committed = (|| -> io::Result<()> {
            if !unpack.proc_bytes.is_empty() {
                self.proc.write_all(&unpack.proc_bytes)?;
                self.proc.flush()?;
                self.proc.sync_data()?;
            }
            failing_path = self.path;
            let file = &mut *self.hist.file;
            file.seek(SeekFrom::Start(base_hist as u64))?;
            file.write_all(&unpack.hist_bytes)?;
            file.flush()?;
            file.sync_data()?;
            Ok(())
        })();
        if let Err(e) = committed {
            let _ = self.proc.set_len(base_proc);
            let _ = self.proc.seek(SeekFrom::End(0));
            let _ = self.hist.file.set_len(base_hist as u64);
            let _ = self.hist.file.seek(SeekFrom::End(0));
            crate::diagnostics::file_failure("history tail recovery", failing_path, &e);
            self.kept = true;
            return;
        }
        self.hist.bytes.extend_from_slice(&unpack.hist_bytes);
        *self.hist.len = self.hist.bytes.len();
        *self.idx = trial_idx;
        if unpack.has_unreplayed_new_frame {
            warn_tail(format!(
                "quarantined tail with un-replayable trailing frames after replaying {} frames; discarded={}; path={}",
                unpack.replayed_frames,
                unpack.discarded_bytes,
                crate::diagnostics::path(tpath)
            ));
            self.set_aside(g, tpath);
        } else {
            if unpack.discarded_bytes > 0 {
                warn_tail(format!(
                    "discarded {} trailing tail bytes after replaying {} frames; path={}",
                    unpack.discarded_bytes,
                    unpack.replayed_frames,
                    crate::diagnostics::path(tpath)
                ));
            }
            let _ = maintenance::remove_if_exists(tpath);
        }
    }
}

/// Opens the day's `.roll` for appending: it is cut back to its last packet that is whole,
/// belongs to the day and follows the one before, and the hour group its next packets join is
/// found (`RollFile`).
fn open_v5_roll(roll_path: &Path, idx: &Index) -> io::Result<RollFile> {
    let mut roll_file = open_writable(roll_path)?;
    let rolls = if roll_file.metadata()?.len() > MAX_FILE_BYTES as u64 {
        Vec::new()
    } else {
        read_bounded(&mut roll_file)?
    };
    let mut hour_start = 5u64;
    let mut hour: Option<i64> = None;
    let mut hour_packets = 0u8;
    let mut last_roll_end: Option<i64> = None;
    let valid_roll = if rolls.starts_with(v5::V5_ROLL_MAGIC) {
        let mut at = 5usize;
        let mut max_prev_end: Option<i64> = None;
        let mut count_15m = 0usize;
        let mut count_1h = 0usize;
        while let Some((tag, p, total)) = v5::next_v5_packet(&rolls[at..]) {
            let mut pkt_first = 0i64;
            let ok = (tag == 1 || tag == 2)
                && v5::decode_v5_roll_header_tagged(tag, p, idx)
                    .filter(|&(first, end, _, _)| {
                        pkt_first = first;
                        end > first
                            && max_prev_end.is_none_or(|pe| first >= pe)
                            && if tag == 1 {
                                count_15m < 300
                            } else {
                                count_1h < 30
                            }
                    })
                    .map(|(_, end, _, _)| {
                        max_prev_end = Some(end);
                        if tag == 1 {
                            count_15m += 1;
                        } else {
                            count_1h += 1;
                        }
                    })
                    .is_some();
            if !ok {
                break;
            }
            if tag == 1 {
                let hr = pkt_first.div_euclid(HOUR_ROLL_MS);
                if hour == Some(hr) {
                    hour_packets = hour_packets.saturating_add(1);
                } else {
                    hour_start = at as u64;
                    hour = Some(hr);
                    hour_packets = 1;
                }
            } else {
                hour_start = (at + total) as u64;
                hour = None;
                hour_packets = 0;
            }
            at += total;
        }
        last_roll_end = max_prev_end;
        at
    } else {
        0
    };
    let end = if valid_roll == 0 {
        roll_file.set_len(0)?;
        roll_file.rewind()?;
        roll_file.write_all(v5::V5_ROLL_MAGIC)?;
        hour_start = 5;
        hour = None;
        hour_packets = 0;
        5u64
    } else {
        if valid_roll < rolls.len() {
            roll_file.set_len(valid_roll as u64)?;
        }
        valid_roll as u64
    };
    // Frames past the last summary have none of their own (a crash, or a summary lost to a
    // failed write); the table reads them. The packets before them are not merged with later
    // ones into an hour packet, whose range would cover them without their totals.
    if idx
        .last
        .is_some_and(|s| last_roll_end.is_none_or(|e| s.ts + s.span > e))
    {
        hour_start = end;
        hour = None;
        hour_packets = 0;
    }
    roll_file.seek(SeekFrom::End(0))?;
    Ok(RollFile {
        file: Some(roll_file),
        hour_start,
        hour,
        hour_packets,
        reported_end: end,
    })
}
