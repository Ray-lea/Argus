//! Closing a v5 day: at a stop or at midnight (within a time budget, after which the worker
//! finishes in the background and the `.tail` files stay for the reopen), or for `clear()`
//! (nothing more is written).
use super::*;

pub(super) struct CloseDayArgs {
    pub(super) epoch: u64,
    pub(super) final_chunk: Option<StagedChunk>,
    pub(super) final_sys_roll: Vec<u8>,
    pub(super) final_roll: Option<PendingRoll>,
    pub(super) stop_marker: Vec<u8>,
    /// `.tail` packets the sampler kept because the worker was still creating the active
    /// generation's file (`tail_backlog`), and that generation: written there before the final
    /// seal, so a failed seal does not lose them.
    pub(super) tail_backlog: Vec<u8>,
    pub(super) tail_gen: usize,
    /// Nothing failed: the `.tail` files may go once the last chunk is durable.
    pub(super) clean_close: bool,
    pub(super) sync_before_tail_delete: bool,
    pub(super) cleanup_tails: bool,
    /// `clear()`: write nothing, only release the files.
    pub(super) discard_all: bool,
}

impl V5DayWorkerState {
    pub(super) fn execute_close_day(mut self, args: CloseDayArgs) -> io::Result<u64> {
        let CloseDayArgs {
            epoch,
            final_chunk,
            final_sys_roll,
            final_roll,
            stop_marker,
            tail_backlog,
            tail_gen,
            clean_close,
            sync_before_tail_delete,
            cleanup_tails,
            discard_all,
        } = args;
        if discard_all {
            self.shared.release_standby_tails();
            return Ok(0);
        }
        if !tail_backlog.is_empty() {
            self.write_tail_backlog(tail_gen, &tail_backlog);
        }
        #[cfg(test)]
        if final_chunk.is_none() {
            hooks::test_bg_gate(&self.hist_path, GatePoint::Close);
        }
        // After a failed frame write nothing more is written: the frames since stay in the
        // `.tail` files, and the reopen replays them before the stop marker.
        if let Some(chunk) = final_chunk {
            self.execute_seal_chunk(
                epoch,
                chunk,
                &final_sys_roll,
                &stop_marker,
                (None, None),
                sync_before_tail_delete,
            )?;
        } else {
            if !final_sys_roll.is_empty() {
                let mut pkt = Vec::new();
                v5::finish_v5_sys_roll_packet(&final_sys_roll, &mut pkt);
                self.execute_write_hist_packet(epoch, &pkt)?;
            }
            if !stop_marker.is_empty() {
                self.execute_write_hist_packet(epoch, &stop_marker)?;
            }
            if self.shared.frames_blocked() {
                return Err(frames_blocked_error());
            }
            if sync_before_tail_delete {
                self.sync_frames("history close flush")?;
            }
        }
        if let Some(cp) = &mut self.checkpoints
            && let Err(e) = cp.commit()
        {
            crate::diagnostics::file_failure("history index close", &cp.path, &e);
        }
        if let Some(p) = final_roll
            && let Err(e) = self.execute_flush_roll(epoch, p.roll.into_raw(), None, p.max_ids)
        {
            crate::diagnostics::warn(
                "history process summary",
                format!("win32={:?}", e.raw_os_error()),
            );
        }
        self.shared.release_standby_tails();
        if cleanup_tails
            && clean_close
            && self.may_touch_tails()
            && !self.shared.abandoned.load(Ordering::Acquire)
        {
            let tr0 = DiagClock::start();
            for g in 0..2 {
                if maintenance::remove_if_exists(&tail_path_gen(&self.hist_path, g)).is_ok() {
                    self.shared.gen_released[g].store(true, Ordering::Release);
                }
            }
            diag_add(Diag::TailRotateNs, tr0.ns());
        }
        Ok(self.shared.take_committed())
    }
}

impl V5DayWriter {
    /// Closes the day for `HistoryRecorder::clear`: drops what is not on disk yet and the
    /// queued commands without writing anything, and registers the release of the worker's file
    /// handles, which `files::clear` awaits (bounded) before deleting the folder's contents.
    /// Never waits itself: the worker may be stuck on the disk.
    pub(super) fn close_for_clear(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.shared.closing.store(true, Ordering::Release);
        self.tail_file = None;
        self.tail_backlog = Vec::new();
        self.staged = StagedChunk::default();
        self.roll = DenseRoll::default();
        self.pending_close_sys_roll.clear();
        index::evict_cached_day(&self.hist_path);

        match &mut self.backend {
            V5Backend::Async {
                worker,
                worker_slot,
            } => {
                drop(worker.take_queued());
                let (ack_tx, _ack_rx) = mpsc::sync_channel(1);
                let args = Box::new(CloseDayArgs {
                    epoch: self.measure_epoch,
                    final_chunk: None,
                    final_sys_roll: Vec::new(),
                    final_roll: None,
                    stop_marker: Vec::new(),
                    tail_backlog: Vec::new(),
                    tail_gen: 0,
                    clean_close: false,
                    sync_before_tail_delete: false,
                    cleanup_tails: false,
                    discard_all: true,
                });
                let _ = worker.push(V5WorkerCmd::CloseDay { args, ack: ack_tx }, 0);
                // The next day gets a fresh worker; this one exits once it has run `CloseDay`.
                *lock(worker_slot) = None;
            }
            V5Backend::Inline(slot) | V5Backend::Deferred { state: slot, .. } => {
                let _ = slot.take();
            }
        }
        self.backend = V5Backend::Inline(None);
        if let Some(rx) = self.handles_dropped_rx.take() {
            register_pending_close(&self.dir, rx);
        }
    }

    /// Seals what is open, writes `stop_marker` and closes the day. Waits for the worker at
    /// most `budget`; past it the worker finishes in the background and the `.tail` files stay
    /// for the reopen. `clean_close: false` keeps the `.tail` files in any case.
    pub(super) fn close_with_budget(
        &mut self,
        stop_marker: Vec<u8>,
        clean_close: bool,
        budget: Duration,
    ) -> io::Result<u64> {
        if self.closed {
            return Ok(0);
        }
        self.closed = true;

        let is_async = matches!(self.backend, V5Backend::Async { .. });
        if !stop_marker.is_empty() && !self.tail_disabled && (is_async || self.tail_touched) {
            let _ = self.write_tail_packet(&stop_marker);
        }
        // Packets (the stop marker among them) still waiting for the worker's first `.tail`
        // go to that file with the close instead of being dropped here.
        let tail_backlog = std::mem::take(&mut self.tail_backlog);

        // The worker's `CloseDay` releases the standby files; the sampler does not wait for
        // their locks.
        self.shared.closing.store(true, Ordering::Release);
        self.tail_file = None;

        let final_chunk = (!self.staged.is_empty()).then(|| std::mem::take(&mut self.staged));
        let final_roll = (self.roll.recorded > 0).then(|| PendingRoll {
            roll: std::mem::take(&mut self.roll),
            next_ts: None,
            max_ids: self.ids.len().max(1),
        });
        self.free_sampler_state();
        index::evict_cached_day(&self.hist_path);
        let clean = clean_close && !self.shared.tails_pinned();
        let close_args = CloseDayArgs {
            epoch: self.measure_epoch,
            final_chunk,
            final_sys_roll: std::mem::take(&mut self.pending_close_sys_roll),
            final_roll,
            stop_marker,
            tail_backlog,
            tail_gen: self.tail_gen,
            clean_close: clean,
            sync_before_tail_delete: clean && (self.tail_has_frames || self.tail_touched),
            cleanup_tails: self.tail_touched,
            discard_all: false,
        };

        let (worker, worker_slot) = match &mut self.backend {
            V5Backend::Async {
                worker,
                worker_slot,
            } => (worker, worker_slot),
            V5Backend::Inline(slot) | V5Backend::Deferred { state: slot, .. } => {
                let _ = self.handles_dropped_rx.take();
                let Some(st) = slot.take() else {
                    return Ok(0);
                };
                let res = st.execute_close_day(close_args);
                return self.close_result(res);
            }
        };
        let deadline = Instant::now() + budget;
        // `CloseDay` runs after everything queued before it; nothing queued is dropped,
        // whether or not the wait below gives up.
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        let close_cmd = V5WorkerCmd::CloseDay {
            args: Box::new(close_args),
            ack: ack_tx,
        };
        if worker.push(close_cmd, 0).is_err() {
            self.shared.abandoned.store(true, Ordering::Release);
            self.backend = V5Backend::Inline(None);
            return Ok(self.shared.take_committed());
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        if let Ok(res) = ack_rx.recv_timeout(rem) {
            let _ = self.handles_dropped_rx.take();
            return self.close_result(res);
        }
        // The worker keeps draining its queue in the background and exits after `CloseDay`;
        // the next day gets a fresh worker.
        self.shared.abandoned.store(true, Ordering::Release);
        *lock(worker_slot) = None;
        if let Some(rx) = self.handles_dropped_rx.take() {
            register_pending_close(&self.dir, rx);
        }
        crate::diagnostics::warn(
            "history close timeout",
            "background writes outlasted the close budget; they finish in the background and the tail is kept for reopen",
        );
        let bytes = self.shared.take_committed();
        self.backend = V5Backend::Inline(None);
        Ok(bytes)
    }

    /// `res`, unless the worker recorded an error on the way, which is returned instead.
    fn close_result(&mut self, res: io::Result<u64>) -> io::Result<u64> {
        if let Some((err, path)) = self.shared.take_error() {
            self.last_err_path = Some(path);
            return Err(err);
        }
        res
    }

    /// Frees the sampler's dictionaries, predictor and scratch buffers before the close is
    /// handed over, so the worker's last seal and compaction do not run next to them.
    fn free_sampler_state(&mut self) {
        self.ids = Vec::new();
        self.by_pid_birth = Default::default();
        self.collision_ids = Default::default();
        self.program_ids = Default::default();
        self.exact_prog_ids = Default::default();
        self.pred = Default::default();
        self.tail_lz.clear_and_free();
        self.idle_res_vec = Vec::new();
        self.idle_touched = Vec::new();
        self.tail_pkt_buf = Vec::new();
        self.tail_comb_buf = Vec::new();
        self.sys_raw_buf = Vec::new();
        self.proc_raw_buf = Vec::new();
        self.frame_payload_buf = Vec::new();
        self.rows_state_buf = Vec::new();
    }
}
