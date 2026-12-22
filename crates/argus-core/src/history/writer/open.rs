//! Opening a day for recording: a new day starts in v5, a v5 day is repaired and continued, and
//! a day begun in v3 by 0.8.0 is continued in v3.
use super::*;

#[cfg(test)]
pub(in crate::history) fn open_day(dir: &Path, day: i64) -> io::Result<DayFile> {
    open_day_with_worker(dir, day, None)
}

/// Opens `day` in `dir`; its frames are sealed by the worker in `worker` (started when first
/// needed), or by the sampler itself without one.
pub(in crate::history) fn open_day_with_worker(
    dir: &Path,
    day: i64,
    worker: Option<Arc<Mutex<Option<V5RecorderWorker>>>>,
) -> io::Result<DayFile> {
    let owner = owned_directory(dir)?;
    let path = day_path(dir, day);
    let mut file = open_writable(&path)?;
    let mut bytes = read_bounded(&mut file)?;
    let mut hist_len = bytes.len();
    // A day begun by a pre-0.6 release (v1/v2) restarts in v5, as an empty or torn header
    // does. A day begun in v3 (0.8.0) is repaired and continued in v3 until midnight.
    let other = bytes.starts_with(b"ARGH")
        && bytes.len() >= 5
        && !bytes.starts_with(MAGIC)
        && !bytes.starts_with(V3_MAGIC)
        && !bytes.starts_with(MINUTE_MAGIC)
        && !bytes.starts_with(V4_MAGIC);
    if (bytes.len() < 5 && MAGIC.starts_with(&bytes)) || other {
        if other {
            maintenance::remove_sidecars(&path)?;
        }
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(MAGIC)?;
        bytes = MAGIC.to_vec();
        hist_len = MAGIC.len();
    }
    let (writer, recorded_until) = if bytes.starts_with(MAGIC) {
        open_v5(dir, day, path, file, bytes, hist_len, worker)?
    } else if bytes.starts_with(V3_MAGIC) {
        open_v3(day, path, file, &bytes)?
    } else {
        return Err(invalid());
    };
    Ok(DayFile {
        _owner: owner,
        recorded_until,
        writer,
        day,
    })
}

/// Tests that keep the day's files in memory record without a worker.
#[cfg(test)]
fn force_inline(dir: &Path) -> bool {
    test_files::day(dir).is_some()
}

#[cfg(not(test))]
fn force_inline(_dir: &Path) -> bool {
    false
}

/// Repairs a v5 day (`recover_v5_day`), unless it holds nothing but its header and has no
/// sidecar files.
fn recover_or_fresh(
    dir: &Path,
    day: i64,
    path: &Path,
    hist: HistFile<'_>,
) -> io::Result<RecoveredDay> {
    let brand_new_empty = !force_inline(dir)
        && *hist.len == MAGIC.len()
        && !path.with_extension("proc").exists()
        && !path.with_extension("roll").exists()
        && !path.with_extension("idx").exists()
        && !tail_path_gen(path, 0).exists()
        && !tail_path_gen(path, 1).exists();
    if brand_new_empty {
        Ok(RecoveredDay::fresh(day))
    } else {
        recover_v5_day(day, path, hist)
    }
}

fn open_v5(
    dir: &Path,
    day: i64,
    path: PathBuf,
    mut file: File,
    mut bytes: Vec<u8>,
    mut hist_len: usize,
    worker: Option<Arc<Mutex<Option<V5RecorderWorker>>>>,
) -> io::Result<(DayWriter, Option<i64>)> {
    let hist = HistFile {
        file: &mut file,
        bytes: &mut bytes,
        len: &mut hist_len,
    };
    let RecoveredDay {
        idx,
        proc,
        roll,
        tails_kept,
        valid_idx_bytes,
        covered_hist_by_idx,
        tails_absent,
    } = recover_or_fresh(dir, day, &path, hist)?;
    let idx_path = path.with_extension("idx");
    let verified_main = bytes.get(..idx.valid).ok_or_else(invalid)?;
    let checkpoints = v5::V5Checkpoints::open_with_verified_prefix(
        idx_path.clone(),
        verified_main,
        valid_idx_bytes,
        covered_hist_by_idx.min(idx.valid),
    )
    .inspect_err(|e| crate::diagnostics::file_failure("history index open", &idx_path, e))
    .ok();

    let next_prog_id = idx.programs.len() as u32;
    let mut exact_prog_ids: quant::FastMap<Arc<str>, (u32, u32)> = quant::FastMap::default();
    let mut program_ids = quant::FastMap::default();
    for (i, name) in idx.programs.iter().enumerate() {
        let id = i as u32;
        let ci_id = *program_ids.entry(name.to_lowercase()).or_insert(id);
        exact_prog_ids
            .entry(Arc::from(name.as_str()))
            .or_insert((id, ci_id));
    }
    let mut by_pid_birth = quant::FastMap::default();
    let mut collision_ids = quant::FastMap::default();
    for (i, ident) in idx.ids.iter().enumerate() {
        let key = (ident.pid, ident.created);
        if let std::collections::hash_map::Entry::Vacant(v) = by_pid_birth.entry(key) {
            v.insert(i as u32);
        } else {
            collision_ids.insert(ident.clone(), i as u32);
        }
    }
    let presence = idx.masks.last().map(|(_, m)| m.clone()).unwrap_or_default();
    let recorded_until = idx.last.map(|s| s.ts + s.span);
    let valid_len = idx.valid;
    // Continue the signature chain from the last signed chunk already in
    // `.hist`, so a new chunk links to it even after a restart.
    let last_sig_hash = idx
        .v5_chunks
        .iter()
        .rev()
        .find_map(|c| c.sig_hash)
        .unwrap_or(signing::ZERO_PREV);
    if hist_len != valid_len {
        file.set_len(valid_len as u64)?;
    }
    file.seek(SeekFrom::End(0))?;

    let (handles_dropped_tx, handles_dropped_rx) = mpsc::sync_channel(1);
    // A delete-pending `.tail` (still open elsewhere) is not free: `Path::exists` says no.
    let gen_free = [0, 1].map(|g| tails_absent[g] || tail_name_free(&tail_path_gen(&path, g)));
    // The worker keeps checking a name that is taken by something it cannot open: a file
    // still being deleted (a delete without POSIX semantics, as on FAT, exFAT or SMB, waits
    // for every other handle; its directory entry still reads as a file), and releases it
    // once it is gone. A leftover tail file there is left alone. (Something other than a
    // file at a tail name keeps the `.tail` files, see `RecoveredDay::tails_kept`.)
    let pending_name = |g: usize| {
        let p = tail_path_gen(&path, g);
        let usable = || metadata(&p).is_ok_and(|m| m.is_file()) && File::open(&p).is_ok();
        (!gen_free[g] && !usable()).then_some(p)
    };
    let pending_removals = [pending_name(0), pending_name(1)];
    // Frames start in `.tail1` while `.tail` is still being deleted: its name cannot be
    // created again until then, and creating it would fail and disable the `.tail`.
    let start_gen = usize::from(pending_removals[0].is_some() && gen_free[1]);
    let shared = Arc::new(V5WorkerShared::new(gen_free, tails_kept));

    let worker_state = Box::new(V5DayWorkerState {
        hist_path: path.clone(),
        proc_path: path.with_extension("proc"),
        roll_path: path.with_extension("roll"),
        day_base_ts: day * DAY_MS,
        hist_file: file,
        hist_pos: valid_len as u64,
        proc_file: proc,
        proc_pos: idx.proc_end,
        pending_removals,
        checkpoints,
        roll,
        sys_lz: None,
        proc_lz: None,
        hist_buf: Vec::with_capacity(512),
        proc_buf: Vec::with_capacity(1024),
        frame_payload_buf: Vec::with_capacity(256),
        chunk_body_start: 0,
        last_sig_hash,
        shared: shared.clone(),
        _handles_guard: WorkerHandlesGuard(handles_dropped_tx),
    });

    let backend = match worker.filter(|_| !force_inline(dir)) {
        Some(worker_slot) => V5Backend::Deferred {
            state: Some(worker_state),
            worker_slot,
        },
        None => V5Backend::Inline(Some(worker_state)),
    };

    let writer = DayWriter::V5(Box::new(V5DayWriter {
        dir: dir.to_path_buf(),
        backend,
        shared,
        handles_dropped_rx: Some(handles_dropped_rx),
        measure_epoch: 0,
        presence,
        system: SystemRoll::default(),
        roll: DenseRoll::default(),
        roll_network: true,
        plan: None,
        plan_channels: 0,
        catalog: idx.catalog,
        program_ids,
        exact_prog_ids,
        next_prog_id,
        ids: idx.ids,
        by_pid_birth,
        collision_ids,
        pred: v5::ChunkPredictor::default(),
        // A copy is sized to the path; `path` itself keeps the spare room `join` gave it.
        hist_path: path.clone(),
        last_err_path: None,
        tail_gen: start_gen,
        tail_file: None,
        tail_len: 0,
        tail_backlog: Vec::new(),
        rotation_failure_logged: false,
        tail_has_frames: false,
        tail_touched: false,
        tail_lz: lz::CausalLzEncoder::with_window_log(11),
        tail_disabled: tails_kept,
        closed: false,
        closing_inline: false,
        pending_close_sys_roll: Vec::new(),
        direct_chunk_raw_bytes: 0,
        staged: StagedChunk::default(),
        chunk_frames: 0,
        prev_frame_end: recorded_until,
        idle_res_vec: Vec::new(),
        idle_touched: Vec::new(),
        tail_pkt_buf: Vec::with_capacity(512),
        tail_comb_buf: Vec::with_capacity(512),
        sys_raw_buf: Vec::with_capacity(256),
        proc_raw_buf: Vec::with_capacity(1024),
        frame_payload_buf: Vec::with_capacity(256),
        rows_state_buf: Vec::with_capacity(64),
        counted_buf: Vec::with_capacity(PROGRAMS_KEPT),
        in_file_buf: Vec::with_capacity(64),
        values_buf: Vec::with_capacity(64),
        raw_values_backup: Vec::with_capacity(64),
        presence_buf: Vec::with_capacity(16),
    }));
    Ok((writer, recorded_until))
}

/// Continues a day begun in v3: `.proc` and `.roll` are cut back to what `.hist` covers.
fn open_v3(
    day: i64,
    path: PathBuf,
    mut file: File,
    bytes: &[u8],
) -> io::Result<(DayWriter, Option<i64>)> {
    let mut idx = Index {
        day,
        version: V3_VERSION,
        valid: 5,
        ..Default::default()
    };
    let side = path.with_extension("proc");
    let mut proc = open_writable(&side)?;
    idx.scan(&bytes[5..], proc.metadata()?.len(), None);
    if idx.limited {
        return Err(invalid());
    }
    proc.set_len(idx.proc_end)?;
    proc.seek(SeekFrom::End(0))?;
    let roll_path = path.with_extension("roll");
    let mut roll_file = open_writable(&roll_path)?;
    let rolls = if roll_file.metadata()?.len() > MAX_FILE_BYTES as u64 {
        Vec::new()
    } else {
        read_bounded(&mut roll_file)?
    };
    let valid = packets(&rolls, 0, |_, tag, p| {
        tag == 1
            && Roll::header(p, &idx)
                .and_then(|mut roll| roll.read_rows(p, &idx))
                .is_some()
    });
    roll_file.set_len(valid as u64)?;
    roll_file.seek(SeekFrom::End(0))?;
    let idx_path = path.with_extension("idx");
    let verified_main = bytes.get(..idx.valid).ok_or_else(invalid)?;
    let checkpoints = Checkpoints::open(idx_path.clone(), verified_main)
        .inspect_err(|e| crate::diagnostics::file_failure("history index open", &idx_path, e))
        .ok();
    file.set_len(idx.valid as u64)?;
    file.seek(SeekFrom::End(0))?;
    let recorded_until = idx.last.map(|s| s.ts + s.span);
    let writer = DayWriter::V3(Box::new(V3DayWriter {
        out: BufWriter::new(file),
        checkpoints,
        presence: Vec::new(),
        system: SystemRoll::default(),
        roll: Roll::default(),
        roll_network: true,
        roll_file: BufWriter::new(roll_file),
        proc: BufWriter::new(proc),
        hist_path: path,
        proc_path: side,
        roll_path,
        last_err_path: None,
        pos: idx.proc_end,
        catalog: idx.catalog,
        next_id: idx.ids.len() as u32,
        program_ids: idx
            .programs
            .iter()
            .enumerate()
            .map(|(i, name)| (name.to_lowercase(), i as u32))
            .collect(),
        ids: idx
            .ids
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, i as u32))
            .collect(),
    }));
    Ok((writer, recorded_until))
}
