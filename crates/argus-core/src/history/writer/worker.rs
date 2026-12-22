//! The worker's side of a v5 day: the state it shares with the sampler, its handles on the
//! day's files, and the writes every sealing command is made of. A failed frame write stops
//! all further frame writes for the day: the frames since then stay in the `.tail` files, which
//! the reopen replays.
use super::*;

/// Hand-over of one `.tail` generation between the worker (which prepares a standby file for a
/// released generation) and the sampler (which writes the active one). All three fields change
/// only under the slot's lock, so a file is never created by one side while the other owns it.
#[derive(Default)]
pub(super) struct TailGenSlot {
    pub(super) standby: Option<File>,
    pub(super) active_on_sampler: bool,
    /// The worker is creating the standby file outside the lock: the sampler must not claim
    /// the generation (it would race the creation) and keeps writing its current one.
    pub(super) preparing: bool,
}

/// Signals once all `File` fields of `V5DayWorkerState` have finished dropping on the worker.
pub(super) struct WorkerHandlesGuard(pub(super) SyncSender<()>);

impl Drop for WorkerHandlesGuard {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

/// What the sampler and the worker of one day both see.
pub(super) struct V5WorkerShared {
    committed_epoch: AtomicU64,
    /// Bytes the worker wrote for the current measurement epoch, not yet counted by the sampler.
    committed_bytes: AtomicU64,
    pending_err: Mutex<Option<(io::Error, PathBuf)>>,
    pub(super) standby_tails: [Mutex<TailGenSlot>; 2],
    /// Signalled when the worker finishes creating a standby file (`TailGenSlot::preparing`);
    /// only tests wait on it (`TEST_TAIL_PREPARE_WAIT`).
    #[cfg(test)]
    pub(super) standby_ready: Condvar,
    /// The generation's name is free on disk (deleted and confirmed gone, or never created),
    /// or its standby file is ready: the sampler may rotate into it.
    pub(super) gen_released: [AtomicBool; 2],
    /// The `.tail` files must stay for the reopen: nothing deletes or creates them.
    preserve_tail: AtomicBool,
    /// A frame write to `.hist` / `.proc` failed: the worker writes no further frames for the
    /// day (they stay in the `.tail` files until a reopen replays them).
    flush_failed: AtomicBool,
    pub(super) closing: AtomicBool,
    /// The close stopped waiting for the worker, which finishes in the background.
    pub(super) abandoned: AtomicBool,
}

impl V5WorkerShared {
    pub(super) fn new(gen_free: [bool; 2], preserve_tail: bool) -> Self {
        Self {
            committed_epoch: AtomicU64::new(0),
            committed_bytes: AtomicU64::new(0),
            pending_err: Mutex::new(None),
            standby_tails: Default::default(),
            #[cfg(test)]
            standby_ready: Condvar::new(),
            gen_released: gen_free.map(AtomicBool::new),
            preserve_tail: AtomicBool::new(preserve_tail),
            flush_failed: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
        }
    }

    #[inline]
    pub(super) fn add_committed(&self, epoch: u64, bytes: u64) {
        if bytes > 0 && self.committed_epoch.load(Ordering::Acquire) == epoch {
            self.committed_bytes.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// The bytes committed since the last call.
    #[inline]
    pub(super) fn take_committed(&self) -> u64 {
        self.committed_bytes.swap(0, Ordering::Relaxed)
    }

    /// Starts counting for `next_epoch`; returns what the previous epoch had left uncounted.
    #[inline]
    pub(super) fn advance_epoch(&self, next_epoch: u64) -> u64 {
        let drained = self.committed_bytes.swap(0, Ordering::AcqRel);
        self.committed_epoch.store(next_epoch, Ordering::Release);
        drained
    }

    /// No further frames are written to `.hist` / `.proc`, and the `.tail` files stay.
    pub(super) fn mark_failed(&self) {
        self.flush_failed.store(true, Ordering::Release);
        self.preserve_tail.store(true, Ordering::Release);
    }

    #[inline]
    pub(super) fn frames_blocked(&self) -> bool {
        self.flush_failed.load(Ordering::Acquire)
    }

    /// A failure pinned the `.tail` files for the reopen: they are neither deleted nor created.
    #[inline]
    pub(super) fn tails_pinned(&self) -> bool {
        self.preserve_tail.load(Ordering::Acquire) || self.flush_failed.load(Ordering::Acquire)
    }

    pub(super) fn record_error(&self, stage: &'static str, err: io::Error, path: PathBuf) {
        // Nobody reads the error once the day is closing: log it instead.
        if self.closing.load(Ordering::Acquire) || self.abandoned.load(Ordering::Acquire) {
            crate::diagnostics::file_failure(stage, &path, &err);
        }
        let mut slot = lock(&self.pending_err);
        if slot.is_none() {
            *slot = Some((err, path));
        }
    }

    pub(super) fn take_error(&self) -> Option<(io::Error, PathBuf)> {
        lock(&self.pending_err).take()
    }

    /// Drops the standby files; neither generation is active any more.
    pub(super) fn release_standby_tails(&self) {
        for slot in &self.standby_tails {
            let mut g = lock(slot);
            g.standby = None;
            g.active_on_sampler = false;
        }
    }
}

/// A day's files and buffers, owned by the worker (or by the sampler while the day has none).
pub(super) struct V5DayWorkerState {
    pub(super) hist_path: PathBuf,
    pub(super) proc_path: PathBuf,
    pub(super) roll_path: PathBuf,
    pub(super) day_base_ts: i64,
    pub(super) hist_file: File,
    /// End of the intact `.hist`; every append starts here, whatever a failed write left behind.
    pub(super) hist_pos: u64,
    pub(super) proc_file: Option<File>,
    /// End of the intact `.proc` (see `hist_pos`).
    pub(super) proc_pos: u64,
    /// Superseded `.tail` generations whose deletion failed; retried by the worker.
    pub(super) pending_removals: [Option<PathBuf>; 2],
    pub(super) checkpoints: Option<v5::V5Checkpoints>,
    pub(super) roll: RollFile,
    pub(super) sys_lz: Option<Box<lz::CausalLzEncoder>>,
    pub(super) proc_lz: Option<Box<lz::CausalLzEncoder>>,
    pub(super) hist_buf: Vec<u8>,
    pub(super) proc_buf: Vec<u8>,
    pub(super) frame_payload_buf: Vec<u8>,
    /// Offset into `hist_buf` where the current chunk's `V5_SEALED_CHUNK`
    /// packet begins; the signature covers exactly this span so it matches
    /// what the index records for the chunk. Set in `pack_chunk_frames`.
    pub(super) chunk_body_start: usize,
    /// SHA-256 of the last signature packet written to this day's `.hist`
    /// (all zeros before the first signed chunk). The next chunk's signature
    /// links to it, so deleting, reordering or duplicating chunks is caught.
    pub(super) last_sig_hash: [u8; 32],
    pub(super) shared: Arc<V5WorkerShared>,
    /// Must remain the last field so all `File` handles above close before signalling `clear()`.
    pub(super) _handles_guard: WorkerHandlesGuard,
}

impl V5DayWorkerState {
    /// After a failed frame write: no further frames are written to `.hist` / `.proc` for this
    /// day (a later frame would hide the failed ones, which stay in the kept `.tail` files, from
    /// the replay on reopen).
    pub(super) fn mark_flush_failure(&mut self) {
        self.shared.mark_failed();
        self.pending_removals = [None, None];
    }

    fn frame_write_failed(&mut self, stage: &'static str, e: &io::Error, path: PathBuf) {
        self.mark_flush_failure();
        self.shared.record_error(stage, io_err_clone(e), path);
    }

    /// Undoes the writes of a frame batch whose write failed part-way: `.proc` and `.hist` are
    /// cut back (best effort) to where the batch began, so neither a torn packet nor a `.proc`
    /// blob without its `.hist` chunk is left behind for the reopen to work around.
    pub(super) fn rollback_frames(&mut self, proc_start: u64, hist_start: u64) {
        self.mark_flush_failure();
        self.proc_pos = proc_start;
        self.hist_pos = hist_start;
        let _ = self.hist_file.set_len(hist_start);
        if let Some(pf) = self.proc_file.as_ref() {
            let _ = pf.set_len(proc_start);
        }
    }

    /// `.tail` files may be deleted or created: no failure has pinned them for a reopen.
    #[inline]
    pub(super) fn may_touch_tails(&self) -> bool {
        !self.shared.tails_pinned()
    }

    /// Bytes the `.idx` holds so far.
    #[inline]
    pub(super) fn index_written(&self) -> u64 {
        self.checkpoints.as_ref().map_or(0, |c| c.written)
    }

    /// Appends to `.proc` at its intact end.
    fn write_proc(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.write_proc_with(|pf| {
            pf.write_all(bytes)?;
            Ok(bytes.len() as u64)
        })
        .map(|_| ())
    }

    /// Appends to `.proc` at its intact end what `fill` writes to the file it is given,
    /// returning how many bytes that was.
    pub(super) fn write_proc_with(
        &mut self,
        fill: impl FnOnce(&mut File) -> io::Result<u64>,
    ) -> io::Result<u64> {
        let pos = self.proc_pos;
        let res = self.ensure_proc_open().and_then(|pf| {
            pf.seek(SeekFrom::Start(pos))?;
            let n = fill(pf)?;
            pf.flush()?;
            Ok(n)
        });
        match res {
            Ok(n) => {
                self.proc_pos += n;
                Ok(n)
            }
            Err(e) => {
                self.frame_write_failed("history frame write", &e, self.proc_path.clone());
                Err(e)
            }
        }
    }

    /// Appends to `.hist` at its intact end and indexes the bytes.
    pub(super) fn write_hist(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let pos = self.hist_pos;
        #[cfg(test)]
        if hooks::take_test_hist_write_failure(&self.hist_path) {
            // A write that failed part-way: half the bytes reached the file.
            let _ = self.hist_file.seek(SeekFrom::Start(pos));
            let _ = self.hist_file.write_all(&bytes[..bytes.len() / 2]);
            let e = io::Error::other("injected history write failure");
            self.frame_write_failed("history frame write", &e, self.hist_path.clone());
            return Err(e);
        }
        let res = self
            .hist_file
            .seek(SeekFrom::Start(pos))
            .and_then(|_| self.hist_file.write_all(bytes))
            .and_then(|()| self.hist_file.flush());
        match res {
            Ok(()) => {
                self.hist_pos += bytes.len() as u64;
                if let Some(cp) = &mut self.checkpoints
                    && let Err(e) = cp.capture_slice(bytes, true)
                {
                    crate::diagnostics::file_failure("history index append", &cp.path, &e);
                    self.checkpoints = None;
                }
                Ok(())
            }
            Err(e) => {
                self.frame_write_failed("history frame write", &e, self.hist_path.clone());
                Err(e)
            }
        }
    }

    /// Signs the given chunk body bytes (the span from the chunk's
    /// `V5_SEALED_CHUNK` packet to the signature packet) and returns the
    /// signature packet payload. The key is unsealed from `history.key` beside
    /// the history folder on each call; failures are non-fatal so the
    /// high-frequency write path is never blocked by a key-store problem.
    pub(super) fn sign_recent_chunk(&mut self, body: &[u8]) -> io::Result<Vec<u8>> {
        use crate::history::signing;
        // The key lives next to the history folder, sealed to this user.
        let key_path = self
            .hist_path
            .parent()
            .map(|parent| parent.join("history.key"))
            .unwrap_or_else(|| std::path::PathBuf::from("history.key"));
        let key = signing::signing_key(&key_path)?;
        let packet = signing::sign_chunk(body, &self.last_sig_hash, &key);
        if let Some(hash) = signing::signature_link(&packet) {
            self.last_sig_hash = hash;
        }
        Ok(packet)
    }

    /// Writes `proc_buf`, then `hist_buf`; a failure cuts both files back to
    /// where the batch began (`rollback_frames`).
    pub(super) fn write_frame_buffers(
        &mut self,
        proc_start: u64,
        hist_start: u64,
    ) -> io::Result<()> {
        let proc_buf = std::mem::take(&mut self.proc_buf);
        let res = self.write_proc(&proc_buf);
        self.proc_buf = proc_buf;
        res.and_then(|()| {
            let hist_buf = std::mem::take(&mut self.hist_buf);
            let res = self.write_hist(&hist_buf);
            self.hist_buf = hist_buf;
            res
        })
        .inspect_err(|_| self.rollback_frames(proc_start, hist_start))
    }

    /// Makes `.proc` and `.hist` durable before a `.tail` copy of their frames is deleted.
    pub(super) fn sync_frames(&mut self, stage: &'static str) -> io::Result<()> {
        let ts0 = DiagClock::start();
        if let Some(Err(e)) = self.proc_file.as_ref().map(File::sync_data) {
            self.frame_write_failed(stage, &e, self.proc_path.clone());
            return Err(e);
        }
        if let Err(e) = self.hist_file.sync_data() {
            self.frame_write_failed(stage, &e, self.hist_path.clone());
            return Err(e);
        }
        diag_add(Diag::SyncNs, ts0.ns());
        Ok(())
    }

    /// Deletes a superseded `.tail` whose frames are durable in `.hist`, and releases its
    /// generation once the name is really free. Otherwise the deletion is retried later
    /// (`retry_pending_removals`) and the sampler keeps writing its current generation.
    pub(super) fn release_tail(&mut self, g: usize, path: &Path) -> bool {
        let tr0 = DiagClock::start();
        let gone = maintenance::remove_if_exists(path).is_ok() && tail_name_free(path);
        diag_add(Diag::TailRotateNs, tr0.ns());
        if gone {
            self.pending_removals[g & 1] = None;
            self.shared.gen_released[g & 1].store(true, Ordering::Release);
        } else {
            self.pending_removals[g & 1] = Some(path.to_path_buf());
        }
        gone
    }

    pub(super) fn has_pending_removals(&self) -> bool {
        self.may_touch_tails()
            && !self.shared.closing.load(Ordering::Acquire)
            && self.pending_removals.iter().any(Option::is_some)
    }

    pub(super) fn retry_pending_removals(&mut self) {
        if !self.may_touch_tails() || self.shared.closing.load(Ordering::Acquire) {
            return;
        }
        for g in 0..2 {
            if let Some(path) = self.pending_removals[g].take()
                && self.release_tail(g, &path)
            {
                self.prepare_standby_tail(g, &path);
            }
        }
    }

    fn ensure_proc_open(&mut self) -> io::Result<&mut File> {
        if self.proc_file.is_none() {
            let mut pf = open_writable(&self.proc_path).inspect_err(|e| {
                self.shared.record_error(
                    "history frame write",
                    io_err_clone(e),
                    self.proc_path.clone(),
                )
            })?;
            pf.seek(SeekFrom::End(0))?;
            self.proc_file = Some(pf);
        }
        Ok(self.proc_file.as_mut().unwrap())
    }

    /// Creates the standby file of a released generation so that the sampler's next rotation
    /// needs no file system call of its own.
    pub(super) fn prepare_standby_tail(&self, generation: usize, path: &Path) {
        let g = generation & 1;
        if !self.may_touch_tails()
            || self.shared.closing.load(Ordering::Acquire)
            || !self.shared.gen_released[g].load(Ordering::Acquire)
        {
            return;
        }
        let t0 = DiagClock::start();
        {
            // Claim the creation: while `preparing`, the sampler keeps its current generation
            // instead of creating this file itself; once the sampler has claimed the generation,
            // the worker leaves it alone.
            let mut slot = lock(&self.shared.standby_tails[g]);
            if self.shared.closing.load(Ordering::Acquire)
                || slot.active_on_sampler
                || slot.standby.is_some()
                || slot.preparing
            {
                return;
            }
            slot.preparing = true;
        }
        let created = open_writable_create_new(path).and_then(|mut tf| {
            tf.write_all(v5::V5_TAIL_MAGIC)?;
            Ok(tf)
        });
        #[cfg(test)]
        hooks::test_bg_gate(&self.hist_path, GatePoint::Standby);
        let unwanted = {
            let mut slot = lock(&self.shared.standby_tails[g]);
            match created {
                Ok(tf)
                    if self.may_touch_tails()
                        && !self.shared.closing.load(Ordering::Acquire)
                        && self.shared.gen_released[g].load(Ordering::Acquire)
                        && !slot.active_on_sampler =>
                {
                    slot.standby = Some(tf);
                    slot.preparing = false;
                    None
                }
                // Still `preparing`: the file goes before the sampler may claim the name.
                Ok(tf) => Some(tf),
                // Something else holds the name; the sampler tries again when it rotates.
                Err(_) => {
                    slot.preparing = false;
                    None
                }
            }
        };
        if let Some(tf) = unwanted {
            drop(tf);
            let _ = maintenance::remove_if_exists(path);
            lock(&self.shared.standby_tails[g]).preparing = false;
        }
        #[cfg(test)]
        self.shared.standby_ready.notify_all();
        diag_add(Diag::TailRotateNs, t0.ns());
    }

    /// Writes what the sampler kept for `generation` while this worker was still creating its
    /// file (the day closed before the file was handed over) to that `.tail`: the standby file,
    /// or one created here. The final chunk holds the same frames; this copy is what a reopen
    /// replays when that seal fails.
    pub(super) fn write_tail_backlog(&self, generation: usize, backlog: &[u8]) {
        let g = generation & 1;
        let path = tail_path_gen(&self.hist_path, g);
        let standby = lock(&self.shared.standby_tails[g]).standby.take();
        let res = standby
            .map_or_else(|| create_tail_file(&path), Ok)
            .and_then(|mut tf| {
                tf.write_all(backlog)?;
                tf.flush()
            });
        if let Err(e) = res {
            crate::diagnostics::file_failure("history tail write", &path, &e);
        }
    }
}
