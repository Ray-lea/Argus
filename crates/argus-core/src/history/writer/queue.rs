//! The background worker (`argus-hist-seal`): the commands the sampler queues for it, the
//! queue itself, and the thread that runs them in order.
use super::*;

/// How often an idle worker retries deleting a superseded `.tail` that could not be deleted.
const TAIL_REMOVAL_RETRY: Duration = Duration::from_millis(1000);

/// A quarter's process summary on its way to `.roll`, with the time of the frame after it
/// (`None`: the day ends there) and the bound on its instance ids.
pub(super) struct PendingRoll {
    pub(super) roll: DenseRoll,
    pub(super) next_ts: Option<i64>,
    pub(super) max_ids: usize,
}

#[allow(clippy::large_enum_variant)]
pub(super) enum V5WorkerCmd {
    InstallDay {
        state: Box<V5DayWorkerState>,
    },
    PrepareStandby {
        generation: usize,
        path: PathBuf,
    },
    SealChunk {
        epoch: u64,
        chunk: StagedChunk,
        sys_roll_pkt: Vec<u8>,
        post_hist_pkt: Vec<u8>,
        rotated: RotatedTail,
        pending_roll: Option<PendingRoll>,
    },
    FlushRoll {
        epoch: u64,
        roll: PendingRoll,
    },
    WriteHistPacket {
        epoch: u64,
        bytes: Vec<u8>,
    },
    DegradedFrame {
        epoch: u64,
        frame: DirectFrame<Vec<u8>>,
    },
    CloseDay {
        args: Box<CloseDayArgs>,
        ack: SyncSender<io::Result<u64>>,
    },
    /// Acknowledged once every command queued before it has run (tests).
    #[cfg(test)]
    Barrier {
        ack: SyncSender<()>,
    },
}

impl V5WorkerCmd {
    /// Heap the command holds, roughly (`MAX_PENDING_WORKER_BYTES`).
    fn approx_bytes(&self) -> usize {
        match self {
            Self::InstallDay { .. } | Self::PrepareStandby { .. } => 256,
            Self::CloseDay { args, .. } => {
                256 + args
                    .final_chunk
                    .as_ref()
                    .map_or(0, StagedChunk::approx_bytes)
            }
            #[cfg(test)]
            Self::Barrier { .. } => 64,
            Self::SealChunk {
                chunk,
                sys_roll_pkt,
                post_hist_pkt,
                ..
            } => 256 + chunk.approx_bytes() + sys_roll_pkt.len() + post_hist_pkt.len(),
            Self::FlushRoll { .. } => 4096,
            Self::WriteHistPacket { bytes, .. } => 64 + bytes.len(),
            Self::DegradedFrame { frame: f, .. } => {
                128 + f.meta.len() + f.sys_raw.len() + f.proc_raw.len() + f.sys_roll_pkt.len()
            }
        }
    }

    /// Uncompressed frame bytes this command will seal (whose other copy is a `.tail`).
    pub(super) fn frame_raw_bytes(&self) -> usize {
        match self {
            Self::SealChunk { chunk, .. } => chunk.raw_bytes(),
            Self::CloseDay { args, .. } => {
                args.final_chunk.as_ref().map_or(0, StagedChunk::raw_bytes)
            }
            _ => 0,
        }
    }
}

struct QueuedCmd {
    cmd: V5WorkerCmd,
    bytes: usize,
    tail_raw: usize,
}

#[derive(Default)]
struct WorkerQueueState {
    cmds: VecDeque<QueuedCmd>,
    /// Heap held by queued commands and the one running (`MAX_PENDING_WORKER_BYTES`).
    bytes: usize,
    /// Of that, uncompressed frames whose only other copy is a `.tail`.
    tail_raw: usize,
    senders: usize,
    alive: bool,
}

impl WorkerQueueState {
    fn publish_size(&self) {
        use crate::diagnostics::memory::{Estimate, HISTORY_QUEUE};
        HISTORY_QUEUE.publish(Estimate::new(self.cmds.len(), self.bytes));
    }
}

/// Commands from the sampler to the background worker, in order. The sampler appends without
/// waiting for the disk and the worker drains the queue on its own, so queued commands never
/// depend on further frames arriving; nothing queued is dropped. The sampler bounds the
/// backlog (`enqueue_worker_cmd`).
struct WorkerQueue {
    state: Mutex<WorkerQueueState>,
    cv: Condvar,
}

impl WorkerQueue {
    fn lock(&self) -> MutexGuard<'_, WorkerQueueState> {
        lock(&self.state)
    }
}

/// A sender handle on the background worker. The worker exits once every handle is gone and
/// the queue is drained.
pub(in crate::history) struct V5RecorderWorker {
    queue: Arc<WorkerQueue>,
}

impl Clone for V5RecorderWorker {
    fn clone(&self) -> Self {
        self.queue.lock().senders += 1;
        Self {
            queue: self.queue.clone(),
        }
    }
}

impl Drop for V5RecorderWorker {
    fn drop(&mut self) {
        let mut st = self.queue.lock();
        st.senders = st.senders.saturating_sub(1);
        if st.senders == 0 {
            self.queue.cv.notify_all();
        }
    }
}

/// Marks the queue dead when the worker thread ends (also by a panic in tests).
struct WorkerAliveGuard(Arc<WorkerQueue>);

impl Drop for WorkerAliveGuard {
    fn drop(&mut self) {
        let mut st = self.0.lock();
        st.alive = false;
        // Commands that can no longer run release their files here, not on the sampler.
        let cmds = std::mem::take(&mut st.cmds);
        st.bytes = 0;
        st.tail_raw = 0;
        st.publish_size();
        drop(st);
        drop(cmds);
    }
}

impl V5RecorderWorker {
    pub(super) fn spawn() -> Option<Self> {
        let queue = Arc::new(WorkerQueue {
            state: Mutex::new(WorkerQueueState {
                senders: 1,
                alive: true,
                ..Default::default()
            }),
            cv: Condvar::new(),
        });
        let worker_queue = queue.clone();
        std::thread::Builder::new()
            .name("argus-hist-seal".into())
            .stack_size(1024 * 1024)
            .spawn(move || v5_worker_loop(worker_queue))
            .ok()?;
        Some(Self { queue })
    }

    /// Appends a command; returns the backlog (`bytes`, `tail_raw`) including it, or gives the
    /// command back when the worker has exited.
    pub(super) fn push(
        &self,
        cmd: V5WorkerCmd,
        tail_raw: usize,
    ) -> Result<(usize, usize), Box<V5WorkerCmd>> {
        let bytes = cmd.approx_bytes();
        let mut st = self.queue.lock();
        if !st.alive {
            return Err(Box::new(cmd));
        }
        st.bytes = st.bytes.saturating_add(bytes);
        st.tail_raw = st.tail_raw.saturating_add(tail_raw);
        st.cmds.push_back(QueuedCmd {
            cmd,
            bytes,
            tail_raw,
        });
        let backlog = (st.bytes, st.tail_raw);
        st.publish_size();
        drop(st);
        self.queue.cv.notify_all();
        Ok(backlog)
    }

    pub(super) fn alive(&self) -> bool {
        self.queue.lock().alive
    }

    pub(super) fn is_empty(&self) -> bool {
        self.queue.lock().cmds.is_empty()
    }

    /// Takes every queued command that has not started (`clear()` discards the day).
    pub(super) fn take_queued(&self) -> Vec<V5WorkerCmd> {
        let mut st = self.queue.lock();
        let cmds: Vec<QueuedCmd> = st.cmds.drain(..).collect();
        for c in &cmds {
            st.bytes = st.bytes.saturating_sub(c.bytes);
            st.tail_raw = st.tail_raw.saturating_sub(c.tail_raw);
        }
        st.publish_size();
        cmds.into_iter().map(|c| c.cmd).collect()
    }

    /// Waits until every command queued so far has run.
    #[cfg(test)]
    pub(in crate::history) fn wait_idle(&self) {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.push(V5WorkerCmd::Barrier { ack: tx }, 0).is_ok() {
            let _ = rx.recv();
        }
    }
}

fn v5_worker_loop(queue: Arc<WorkerQueue>) {
    let _alive = WorkerAliveGuard(queue.clone());
    let mut active: Option<Box<V5DayWorkerState>> = None;
    loop {
        let next = {
            let mut st = queue.lock();
            loop {
                if let Some(q) = st.cmds.pop_front() {
                    break Some(q);
                }
                if st.senders == 0 {
                    break None;
                }
                if active.as_ref().is_some_and(|a| a.has_pending_removals()) {
                    let (guard, timeout) = queue
                        .cv
                        .wait_timeout(st, TAIL_REMOVAL_RETRY)
                        .unwrap_or_else(|e| e.into_inner());
                    st = guard;
                    if timeout.timed_out() && st.cmds.is_empty() {
                        drop(st);
                        if let Some(a) = active.as_mut() {
                            a.retry_pending_removals();
                        }
                        st = queue.lock();
                    }
                } else {
                    st = queue.cv.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            }
        };
        let Some(QueuedCmd {
            cmd,
            bytes,
            tail_raw,
        }) = next
        else {
            break;
        };
        if let Some(a) = active.as_mut()
            && a.has_pending_removals()
        {
            a.retry_pending_removals();
        }
        stage_mark(STAGE_WORKER_START);
        worker_phase_set(WORKER_OTHER_CMD);
        run_worker_cmd(&mut active, cmd);
        worker_phase_set(WORKER_IDLE);
        stage_mark(STAGE_WORKER_END);
        let mut st = queue.lock();
        st.bytes = st.bytes.saturating_sub(bytes);
        st.tail_raw = st.tail_raw.saturating_sub(tail_raw);
        st.publish_size();
    }
}

fn run_worker_cmd(active: &mut Option<Box<V5DayWorkerState>>, cmd: V5WorkerCmd) {
    match cmd {
        V5WorkerCmd::InstallDay { state } => *active = Some(state),
        V5WorkerCmd::PrepareStandby { generation, path } => {
            if let Some(st) = active.as_ref() {
                st.prepare_standby_tail(generation, &path);
            }
        }
        V5WorkerCmd::SealChunk {
            epoch,
            chunk,
            sys_roll_pkt,
            post_hist_pkt,
            rotated,
            pending_roll,
        } => {
            if let Some(st) = active.as_mut() {
                // The quarter's process summary goes to `.roll` after the chunk: as packet rows
                // it is a fraction of its accumulator, and its compressor then never runs next
                // to the chunk's buffers.
                let roll = pending_roll.map(|p| {
                    worker_phase_set(WORKER_ROLL_ROWS);
                    (p.roll.into_raw(), p.next_ts, p.max_ids)
                });
                let _ = st.execute_seal_chunk(
                    epoch,
                    chunk,
                    &sys_roll_pkt,
                    &post_hist_pkt,
                    rotated,
                    false,
                );
                if let Some((roll, next_ts, max_ids)) = roll {
                    let _ = st.execute_flush_roll(epoch, roll, next_ts, max_ids);
                }
            }
        }
        V5WorkerCmd::FlushRoll { epoch, roll: p } => {
            if let Some(st) = active.as_mut() {
                let _ = st.execute_flush_roll(epoch, p.roll.into_raw(), p.next_ts, p.max_ids);
            }
        }
        V5WorkerCmd::WriteHistPacket { epoch, bytes } => {
            if let Some(st) = active.as_mut() {
                let _ = st.execute_write_hist_packet(epoch, &bytes);
            }
        }
        V5WorkerCmd::DegradedFrame { epoch, frame } => {
            if let Some(st) = active.as_mut() {
                let _ = st.execute_degraded_frame(epoch, frame.as_slices());
            }
        }
        V5WorkerCmd::CloseDay { args, ack } => {
            let res = match active.take() {
                Some(st) => st.execute_close_day(*args),
                None => Ok(0),
            };
            let _ = ack.send(res);
        }
        #[cfg(test)]
        V5WorkerCmd::Barrier { ack } => {
            if let Some(st) = active.as_mut() {
                // Idle includes superseded tails being gone; a reader may hold one for a
                // moment. A folder in a tail's place is not waited for.
                for _ in 0..200 {
                    st.retry_pending_removals();
                    let transient = st.has_pending_removals()
                        && st
                            .pending_removals
                            .iter()
                            .flatten()
                            .any(|p| !metadata(p).is_ok_and(|m| m.is_dir()));
                    if !transient {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let _ = ack.send(());
        }
    }
}
