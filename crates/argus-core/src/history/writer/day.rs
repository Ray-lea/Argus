//! The sampler's side of a v5 day: what it keeps between frames, and how its seals, summaries
//! and markers reach the day's files (queued for the worker, or written here while the day has
//! none).
use super::*;

/// Who writes the day's `.hist`, `.proc` and `.roll`.
pub(super) enum V5Backend {
    /// The sampler until the day first needs the worker (the state then goes to it).
    Deferred {
        state: Option<Box<V5DayWorkerState>>,
        worker_slot: Arc<Mutex<Option<V5RecorderWorker>>>,
    },
    /// The background worker.
    Async {
        worker: V5RecorderWorker,
        worker_slot: Arc<Mutex<Option<V5RecorderWorker>>>,
    },
    /// The sampler itself (tests, or no worker could be started).
    Inline(Option<Box<V5DayWorkerState>>),
}

impl V5Backend {
    /// The day's state while the sampler writes it.
    pub(super) fn state_mut(&mut self) -> Option<&mut V5DayWorkerState> {
        match self {
            Self::Inline(Some(st))
            | Self::Deferred {
                state: Some(st), ..
            } => Some(st),
            _ => None,
        }
    }
}

pub(in crate::history) struct V5DayWriter {
    pub(super) dir: PathBuf,
    pub(super) backend: V5Backend,
    pub(super) shared: Arc<V5WorkerShared>,
    /// Signalled once the worker has closed the day's files (`files::clear` waits for it).
    pub(super) handles_dropped_rx: Option<Receiver<()>>,
    /// Counts the bytes committed for the current recording settings (`on_recording_changed`).
    pub(super) measure_epoch: u64,
    pub(super) presence: Vec<u8>,
    pub(super) system: SystemRoll,
    pub(super) roll: DenseRoll,
    pub(super) roll_network: bool,
    pub(super) catalog: Catalog,
    pub(super) plan: Option<v5::ChannelPlan>,
    pub(super) plan_channels: usize,
    pub(super) ids: Vec<Identity>,
    pub(super) by_pid_birth: quant::FastMap<(u32, i64), u32>,
    pub(super) collision_ids: quant::FastMap<Identity, u32>,
    pub(super) program_ids: quant::FastMap<String, u32>,
    /// Maps exact `Arc<str>` spelling to `(exact_prog_id, canonical_ci_prog_id)` in one lookup.
    pub(super) exact_prog_ids: quant::FastMap<Arc<str>, (u32, u32)>,
    pub(super) next_prog_id: u32,
    pub(super) pred: v5::ChunkPredictor,
    pub(super) hist_path: PathBuf,
    pub(super) last_err_path: Option<PathBuf>,
    pub(super) tail_gen: usize,
    pub(super) tail_file: Option<File>,
    /// Bytes in the active `.tail` (`MAX_TAIL_FILE_BYTES` is what replay reads of one file).
    pub(super) tail_len: u64,
    /// Tail packets not yet written because the worker was still creating the active
    /// generation's file; written ahead of the next packet.
    pub(super) tail_backlog: Vec<u8>,
    /// A failed rotation was already logged for this day (the next success logs again).
    pub(super) rotation_failure_logged: bool,
    pub(super) tail_has_frames: bool,
    pub(super) tail_touched: bool,
    pub(super) tail_lz: lz::CausalLzEncoder,
    /// The day records without a `.tail`: frames go straight to `.hist` and `.proc`.
    pub(super) tail_disabled: bool,
    pub(super) closed: bool,
    /// The day is stopping before the worker took it: the stop seals the open chunk itself.
    pub(super) closing_inline: bool,
    pub(super) pending_close_sys_roll: Vec<u8>,
    pub(super) direct_chunk_raw_bytes: usize,
    pub(super) staged: StagedChunk,
    pub(super) chunk_frames: u16,
    pub(super) prev_frame_end: Option<i64>,
    // Scratch buffers reused from frame to frame.
    pub(super) idle_res_vec: Vec<quant::IdleResidualAcc>,
    pub(super) idle_touched: Vec<u32>,
    pub(super) tail_pkt_buf: Vec<u8>,
    pub(super) tail_comb_buf: Vec<u8>,
    pub(super) sys_raw_buf: Vec<u8>,
    pub(super) proc_raw_buf: Vec<u8>,
    pub(super) frame_payload_buf: Vec<u8>,
    pub(super) rows_state_buf: Vec<(u32, v5::ProcState)>,
    pub(super) counted_buf: Vec<(u16, u16)>,
    pub(super) in_file_buf: Vec<Option<u16>>,
    pub(super) values_buf: Vec<f64>,
    pub(super) raw_values_backup: Vec<f64>,
    pub(super) presence_buf: Vec<u8>,
}

/// The first error met while a frame is on its way to the `.tail` (a worker failure learned
/// of, a backlog past its cap), with the path it concerns. It is returned only once the frame
/// is in the `.tail`, which the day then keeps for the reopen.
#[derive(Default)]
pub(super) struct DeferredError(Option<(io::Error, Option<PathBuf>)>);

impl DeferredError {
    /// The bytes `res` committed, or 0 after keeping its error (the first error is kept).
    fn note(&mut self, res: io::Result<u64>, err_path: &Option<PathBuf>) -> u64 {
        match res {
            Ok(bytes) => bytes,
            Err(e) => {
                if self.0.is_none() {
                    self.0 = Some((e, err_path.clone()));
                }
                0
            }
        }
    }

    /// The kept error (restoring its path), or `committed`.
    pub(super) fn finish(self, err_path: &mut Option<PathBuf>, committed: u64) -> io::Result<u64> {
        match self.0 {
            Some((e, path)) => {
                *err_path = path;
                Err(e)
            }
            None => Ok(committed),
        }
    }
}

/// After a write by the sampler failed: the path the day's state recorded with the error.
pub(super) fn note_error_path(shared: &V5WorkerShared, last_err_path: &mut Option<PathBuf>) {
    if let Some((_, path)) = shared.take_error() {
        *last_err_path = Some(path);
    }
}

/// A `V5_MARKER` packet: the kind, then wall time, boot time and awake time.
pub(super) fn marker_packet(kind: u8, ts: i64, boot: i64, awake: i64) -> Vec<u8> {
    let mut payload = [0u8; 25];
    payload[0] = kind;
    payload[1..9].copy_from_slice(&ts.to_le_bytes());
    payload[9..17].copy_from_slice(&boot.to_le_bytes());
    payload[17..25].copy_from_slice(&awake.to_le_bytes());
    let mut pkt = Vec::with_capacity(36);
    v5::write_v5_packet(&mut pkt, v5::V5_MARKER, &payload);
    pkt
}

impl V5DayWriter {
    /// Bytes the worker committed since the last call, or the error it met (which pins the
    /// `.tail` files for the reopen).
    #[inline]
    pub(super) fn drain_committed_bytes(&mut self) -> io::Result<u64> {
        if let V5Backend::Async { worker, .. } = &self.backend
            && !worker.alive()
        {
            return Err(self.worker_exited(self.hist_path.clone()));
        }
        if let Some((err, path)) = self.shared.take_error() {
            self.last_err_path = Some(path);
            self.shared.mark_failed();
            return Err(err);
        }
        Ok(self.shared.take_committed())
    }

    /// Hands the day's state to the worker the first time the day needs it, starting the
    /// worker if there is none. Without a worker the sampler keeps writing the day itself.
    pub(super) fn ensure_backend_ready(&mut self) {
        let V5Backend::Deferred { state, worker_slot } = &mut self.backend else {
            return;
        };
        let Some(st) = state.take() else {
            self.backend = V5Backend::Inline(None);
            return;
        };
        let mut guard = lock(worker_slot);
        if guard.is_none() {
            *guard = V5RecorderWorker::spawn();
        }
        let Some(worker) = guard.as_ref().cloned() else {
            drop(guard);
            self.backend = V5Backend::Inline(Some(st));
            return;
        };
        drop(guard);
        let worker_slot = worker_slot.clone();
        self.backend = match worker.push(V5WorkerCmd::InstallDay { state: st }, 0) {
            Ok(_) => V5Backend::Async {
                worker,
                worker_slot,
            },
            Err(cmd) => {
                drop(worker);
                *lock(&worker_slot) = None;
                match *cmd {
                    V5WorkerCmd::InstallDay { state } => V5Backend::Inline(Some(state)),
                    _ => V5Backend::Inline(None),
                }
            }
        };
    }

    /// The worker thread is gone (only a panic ends it early): nothing more reaches `.hist`, so
    /// the `.tail` files stay for the reopen.
    fn worker_exited(&mut self, err_path: PathBuf) -> io::Error {
        self.last_err_path = Some(err_path);
        self.shared.mark_failed();
        io::Error::other("history background worker exited")
    }

    /// Queues a command for the worker without waiting for the disk. Every queued command is
    /// written, in order (none is shed: a later seal would hide a missing one from the replay).
    /// When the backlog passes its cap the command is still queued but the day reports
    /// `TimedOut`, so the recorder closes it and backs off instead of growing the backlog.
    pub(super) fn enqueue_worker_cmd(
        &mut self,
        cmd: V5WorkerCmd,
        err_path: PathBuf,
    ) -> io::Result<()> {
        let V5Backend::Async { worker, .. } = &self.backend else {
            return Err(invalid());
        };
        let tail_raw = if self.tail_disabled {
            0
        } else {
            cmd.frame_raw_bytes()
        };
        let Ok((bytes, raw)) = worker.push(cmd, tail_raw) else {
            return Err(self.worker_exited(err_path));
        };
        let (cap_bytes, cap_raw) = pending_caps(&self.dir);
        if bytes > cap_bytes || raw > cap_raw {
            self.last_err_path = Some(err_path);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "history background worker backlog exceeded its cap",
            ));
        }
        Ok(())
    }

    /// Notes what a seal or drain on the way to this frame's `.tail` write returned. While the
    /// `.tail` keeps frames, an error waits in `deferred` until this frame is there as well, and
    /// an open chunk the seal could not take is dropped: its frames are in the `.tail`, nothing
    /// seals it after the failure, and the next frame opens a new chunk as after a seal.
    /// Without a `.tail` (or while the stop seals inline) the error returns at once.
    pub(super) fn note_before_tail(
        &mut self,
        deferred: &mut DeferredError,
        res: io::Result<u64>,
    ) -> io::Result<u64> {
        match res {
            Ok(bytes) => Ok(bytes),
            Err(e) if self.tail_disabled || self.closing_inline => Err(e),
            Err(e) => {
                self.staged = StagedChunk::default();
                Ok(deferred.note(Err(e), &self.last_err_path))
            }
        }
    }

    pub(super) fn submit_staged_seal(
        &mut self,
        sys_roll_pkt: Vec<u8>,
        post_hist_pkt: Vec<u8>,
        pending_roll: Option<PendingRoll>,
    ) -> io::Result<u64> {
        let epoch = self.measure_epoch;
        self.submit_staged_seal_for_epoch(epoch, sys_roll_pkt, post_hist_pkt, pending_roll)
    }

    /// Hands the open chunk to be sealed, with `sys_roll_pkt` (a quarter's system summary),
    /// `post_hist_pkt` (a packet after the chunk) and `pending_roll` (a quarter's process
    /// summary); the `.tail` rotates to the other generation. Returns the bytes committed so far.
    fn submit_staged_seal_for_epoch(
        &mut self,
        epoch: u64,
        sys_roll_pkt: Vec<u8>,
        post_hist_pkt: Vec<u8>,
        pending_roll: Option<PendingRoll>,
    ) -> io::Result<u64> {
        let drained = self.drain_committed_bytes()?;
        if self.staged.is_empty()
            && sys_roll_pkt.is_empty()
            && post_hist_pkt.is_empty()
            && pending_roll.is_none()
        {
            return Ok(drained);
        }

        index::evict_cached_day(&self.hist_path);
        let chunk = std::mem::take(&mut self.staged);
        self.chunk_frames = 0;
        self.direct_chunk_raw_bytes = 0;
        let rotated = if self.tail_disabled || (!self.tail_has_frames && self.tail_file.is_none()) {
            (None, None)
        } else {
            self.rotate_tail_generation()
        };

        self.ensure_backend_ready();
        if matches!(self.backend, V5Backend::Async { .. }) {
            let cmd = V5WorkerCmd::SealChunk {
                epoch,
                chunk,
                sys_roll_pkt,
                post_hist_pkt,
                rotated,
                pending_roll,
            };
            self.enqueue_worker_cmd(cmd, self.hist_path.clone())?;
            return Ok(drained);
        }
        let st = self.backend.state_mut().ok_or_else(invalid)?;
        if let Some(p) = pending_roll {
            st.execute_flush_roll(epoch, p.roll.into_raw(), p.next_ts, p.max_ids)
                .inspect_err(|_| note_error_path(&self.shared, &mut self.last_err_path))?;
        }
        st.execute_seal_chunk(epoch, chunk, &sys_roll_pkt, &post_hist_pkt, rotated, false)
            .inspect_err(|_| note_error_path(&self.shared, &mut self.last_err_path))?;
        Ok(drained + self.shared.take_committed())
    }

    /// Hands the quarter's process summary over once the frame at `next_ts` falls in another
    /// quarter or records network rates differently (`None`: the day ends).
    pub(super) fn submit_roll_if_due(
        &mut self,
        next_ts: Option<i64>,
        next_net: bool,
    ) -> io::Result<u64> {
        let due = self.roll.recorded > 0
            && next_ts.is_none_or(|ts| {
                self.roll_network != next_net
                    || self.roll.first.div_euclid(ROLL_MS) != ts.div_euclid(ROLL_MS)
            });
        if !due {
            return Ok(0);
        }
        let roll = PendingRoll {
            roll: std::mem::take(&mut self.roll),
            next_ts,
            max_ids: self.ids.len().max(1),
        };
        let epoch = self.measure_epoch;
        self.ensure_backend_ready();
        if matches!(self.backend, V5Backend::Async { .. }) {
            self.enqueue_worker_cmd(
                V5WorkerCmd::FlushRoll { epoch, roll },
                self.hist_path.with_extension("roll"),
            )?;
            return self.drain_committed_bytes();
        }
        let st = self.backend.state_mut().ok_or_else(invalid)?;
        st.execute_flush_roll(epoch, roll.roll.into_raw(), next_ts, roll.max_ids)
            .inspect_err(|_| note_error_path(&self.shared, &mut self.last_err_path))?;
        Ok(self.shared.take_committed())
    }

    /// Writes the start marker straight to `.hist`. Its only caller is the recorder, right after
    /// it opens the day (`HistoryRecorder::open`): no frame is staged, nothing waits for a
    /// `.tail` and none was touched, so no frame can end up behind the marker. The stop marker
    /// goes with the close (`close_with_budget`).
    pub(super) fn write_marker(
        &mut self,
        kind: u8,
        ts: i64,
        boot: i64,
        awake: i64,
    ) -> io::Result<u64> {
        debug_assert!(
            self.staged.is_empty() && self.tail_backlog.is_empty() && !self.tail_touched,
            "a marker is written only before the day's first frame"
        );
        let drained = self.drain_committed_bytes()?;
        let pkt = marker_packet(kind, ts, boot, awake);
        let epoch = self.measure_epoch;
        self.chunk_frames = 0;
        self.direct_chunk_raw_bytes = 0;
        if let V5Backend::Async { .. } = self.backend {
            self.enqueue_worker_cmd(
                V5WorkerCmd::WriteHistPacket { epoch, bytes: pkt },
                self.hist_path.clone(),
            )?;
            return Ok(drained);
        }
        // While no worker has the day the sampler writes it: none is started for the marker.
        let st = self.backend.state_mut().ok_or_else(invalid)?;
        st.execute_write_hist_packet(epoch, &pkt)
            .inspect_err(|_| self.last_err_path = Some(self.hist_path.clone()))?;
        Ok(drained + self.shared.take_committed())
    }

    /// A change of the recording settings starts a new measurement epoch at once: seals still
    /// running for the old settings neither delay the switch nor count toward the new
    /// measurement.
    pub(super) fn on_recording_changed(&mut self) -> io::Result<u64> {
        #[cfg(test)]
        hooks::run_test_before_recording_change(self);
        let old_epoch = self.measure_epoch;
        let next_epoch = old_epoch.wrapping_add(1);
        self.measure_epoch = next_epoch;
        let drained = self
            .drain_committed_bytes()?
            .saturating_add(self.shared.advance_epoch(next_epoch));
        if !self.staged.is_empty() {
            self.submit_staged_seal_for_epoch(old_epoch, Vec::new(), Vec::new(), None)?;
        }
        Ok(drained)
    }
}
