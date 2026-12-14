//! The chunk predictor: the state the writer and the reader step through in lockstep, so
//! that each frame stores only what the previous frames do not predict.

use super::*;

/// Cross-channel prediction roles for system channels in `Catalog`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChannelRole {
    Normal,
    CpuPeak(usize),
    DiskReadTotal,
    DiskWriteTotal,
    NetReceiveTotal,
    NetSendTotal,
    GpuTotal,
}

pub(in crate::history) struct ChannelPlan {
    pub(super) kinds: Vec<FrameUnitKind>,
    pub(super) roles: Vec<ChannelRole>,
    disk_reads: Vec<usize>,
    disk_writes: Vec<usize>,
    nic_rxs: Vec<usize>,
    nic_txs: Vec<usize>,
    gpu_utils: Vec<usize>,
    pub(in crate::history) mem_used_idx: Option<usize>,
    pub(in crate::history) mem_total_idx: Option<usize>,
}

impl ChannelPlan {
    pub(in crate::history) fn build(catalog: &Catalog) -> Self {
        let n = catalog.rows.len();
        let mut kinds = Vec::with_capacity(n);
        let mut roles = vec![ChannelRole::Normal; n];
        let mut disk_reads = Vec::new();
        let mut disk_writes = Vec::new();
        let mut nic_rxs = Vec::new();
        let mut nic_txs = Vec::new();
        let mut gpu_utils = Vec::new();
        let cpu_idx = catalog.by_key.get("cpu").copied();
        let mem_used_idx = catalog.by_key.get("memUsed").copied();
        let mem_total_idx = catalog.by_key.get("memTotal").copied();

        for (i, c) in catalog.rows.iter().enumerate() {
            kinds.push(FrameUnitKind::of_channel(&c.unit, &c.key));
            let k = c.key.as_str();
            match k {
                "cpuPeak" => {
                    if let Some(ci) = cpu_idx {
                        roles[i] = ChannelRole::CpuPeak(ci);
                    }
                }
                "diskRead" => roles[i] = ChannelRole::DiskReadTotal,
                "diskWrite" => roles[i] = ChannelRole::DiskWriteTotal,
                "netReceive" => roles[i] = ChannelRole::NetReceiveTotal,
                "netSend" => roles[i] = ChannelRole::NetSendTotal,
                "gpu" => roles[i] = ChannelRole::GpuTotal,
                _ if k.starts_with("disk.") && c.device.is_some() => {
                    if k.ends_with(".read") {
                        disk_reads.push(i);
                    } else if k.ends_with(".write") {
                        disk_writes.push(i);
                    }
                }
                _ if k.starts_with("nic.") && c.device.is_some() => {
                    if k.ends_with(".receive") {
                        nic_rxs.push(i);
                    } else if k.ends_with(".send") {
                        nic_txs.push(i);
                    }
                }
                _ if k.starts_with("gpu.") && k.ends_with(".util") && c.device.is_some() => {
                    gpu_utils.push(i);
                }
                _ => {}
            }
        }
        Self {
            kinds,
            roles,
            disk_reads,
            disk_writes,
            nic_rxs,
            nic_txs,
            gpu_utils,
            mem_used_idx,
            mem_total_idx,
        }
    }

    pub(super) fn predict_derived(&self, i: usize, current: &[f64], prev: f64) -> f64 {
        let get = |idx: usize| current.get(idx).copied().unwrap_or(f64::NEG_INFINITY);
        let raw = match self.roles[i] {
            ChannelRole::Normal => return prev,
            ChannelRole::CpuPeak(ci) => {
                let v = get(ci);
                return if v != f64::NEG_INFINITY { v } else { prev };
            }
            ChannelRole::DiskReadTotal => {
                let mut any = false;
                let mut sum = Some(0.0);
                for &d in &self.disk_reads {
                    let v = get(d);
                    if v != f64::NEG_INFINITY {
                        any = true;
                        sum = sum.and_then(|s| v.is_finite().then_some(s + v));
                    }
                }
                if !any {
                    return prev;
                }
                sum.unwrap_or(f64::NAN)
            }
            ChannelRole::DiskWriteTotal => {
                let mut any = false;
                let mut sum = Some(0.0);
                for &d in &self.disk_writes {
                    let v = get(d);
                    if v != f64::NEG_INFINITY {
                        any = true;
                        sum = sum.and_then(|s| v.is_finite().then_some(s + v));
                    }
                }
                if !any {
                    return prev;
                }
                sum.unwrap_or(f64::NAN)
            }
            ChannelRole::NetReceiveTotal => {
                let mut any = false;
                let mut sum = 0.0;
                for &d in &self.nic_rxs {
                    let v = get(d);
                    if v.is_finite() {
                        any = true;
                        sum += v;
                    }
                }
                if !any {
                    return prev;
                }
                sum
            }
            ChannelRole::NetSendTotal => {
                let mut any = false;
                let mut sum = 0.0;
                for &d in &self.nic_txs {
                    let v = get(d);
                    if v.is_finite() {
                        any = true;
                        sum += v;
                    }
                }
                if !any {
                    return prev;
                }
                sum
            }
            ChannelRole::GpuTotal => {
                let mut any = false;
                let mut best = 0.0f64;
                for &d in &self.gpu_utils {
                    let v = get(d);
                    if v.is_finite() {
                        any = true;
                        best = best.max(v);
                    }
                }
                if !any {
                    return prev;
                }
                best
            }
        };
        canonicalize_frame(self.kinds[i], raw)
    }
}

/// Stateful predictor shared identically by the chunk writer and chunk reader. Process slots
/// are a compact map from instance ID rather than indexed by the ID itself, and `reset`
/// shrinks them again after a burst of short-lived processes.
#[derive(Clone)]
pub(in crate::history) struct ChunkPredictor {
    pub(in crate::history) prev_ts: i64,
    pub(in crate::history) prev_awake: i64,
    pub(in crate::history) sys: Vec<f64>,
    pub(in crate::history) sys_last_nz: Vec<f64>,
    pub(in crate::history) roster: Vec<u32>,
    proc_index: FastMap<u32, u32>,
    pub(super) proc_slots: Vec<ProcState>,
    pub(super) proc_nz_slots: Vec<ProcNzState>,
    /// Reader only (empty on the writer): each slot's dequantized `Metrics`, so the many
    /// unchanged rows of a frame are not dequantized again.
    pub(super) cached_metrics: Vec<Option<Metrics>>,
    prev_chunk_procs: usize,
    pub(in crate::history) ref_mem_q: u32,
    pub(in crate::history) ref_threads: u32,
    pub(in crate::history) ref_handles: u32,
    pub(in crate::history) program_count: u32,
    pub(in crate::history) programs: Vec<(u16, u16)>,
    /// Reader-only buffers, kept across chunks (`reset` leaves them).
    pub(super) sealed_sys: SealedSysScratch,
    pub(super) sealed_proc: SealedProcScratch,
    pub(super) proc_scratch: ProcStepScratch,
}

/// `step_proc_raw`'s per-frame buffers.
#[derive(Clone, Default)]
pub(super) struct ProcStepScratch {
    pub(super) row_mask: Vec<u8>,
    pub(super) roster: RosterScratch,
}

impl Default for ChunkPredictor {
    fn default() -> Self {
        Self {
            prev_ts: 0,
            prev_awake: 0,
            sys: Vec::new(),
            sys_last_nz: Vec::new(),
            roster: Vec::new(),
            proc_index: FastMap::default(),
            proc_slots: Vec::new(),
            proc_nz_slots: Vec::new(),
            cached_metrics: Vec::new(),
            prev_chunk_procs: 0,
            ref_mem_q: quantize_mem_u64(32 * 1024 * 1024),
            ref_threads: 12,
            ref_handles: 300,
            program_count: 0,
            programs: Vec::new(),
            sealed_sys: SealedSysScratch::default(),
            sealed_proc: SealedProcScratch::default(),
            proc_scratch: ProcStepScratch::default(),
        }
    }
}

impl ChunkPredictor {
    pub(in crate::history) fn reset(&mut self) {
        let keep = self.proc_slots.len().max(self.prev_chunk_procs) + 32;
        self.prev_chunk_procs = self.proc_slots.len();
        self.prev_ts = 0;
        self.prev_awake = 0;
        self.sys.clear();
        self.sys_last_nz.clear();
        let rkeep = self.roster.len() + 32;
        self.roster.clear();
        if self.roster.capacity() > rkeep * 2 && self.roster.capacity() > 128 {
            self.roster.shrink_to(rkeep);
        }
        self.proc_index.clear();
        if self.proc_index.capacity() > keep * 2 && self.proc_index.capacity() > 128 {
            self.proc_index.shrink_to(keep);
        }
        self.proc_slots.clear();
        if self.proc_slots.capacity() > keep * 2 && self.proc_slots.capacity() > 128 {
            self.proc_slots.shrink_to(keep);
        }
        self.proc_nz_slots.clear();
        if self.proc_nz_slots.capacity() > keep * 2 && self.proc_nz_slots.capacity() > 128 {
            self.proc_nz_slots.shrink_to(keep);
        }
        self.cached_metrics.clear();
        if self.cached_metrics.capacity() > keep * 2 && self.cached_metrics.capacity() > 128 {
            self.cached_metrics.shrink_to(keep);
        }
        self.ref_mem_q = quantize_mem_u64(32 * 1024 * 1024);
        self.ref_threads = 12;
        self.ref_handles = 300;
        self.program_count = 0;
        self.programs.clear();
    }

    /// Writer, after `reset`: gives back the room of instances that ended in the last chunk,
    /// keeping room for the `live` ones the chunk starts with and some to spare. `reset` keeps
    /// room for as many instances as the last chunk had, and after a burst of short-lived
    /// processes that is several times as many, held while the sealing worker needs memory.
    pub(in crate::history) fn trim_to_live(&mut self, live: usize) {
        let keep = live + live / 8 + 64;
        if self.proc_slots.capacity() > keep + keep / 2 {
            self.proc_slots.shrink_to(keep);
            self.proc_nz_slots.shrink_to(keep);
            self.proc_index.shrink_to(keep);
            self.prev_chunk_procs = self.prev_chunk_procs.min(keep);
        }
    }

    #[inline]
    pub(in crate::history) fn get_proc_with_nz(&self, id: u32) -> (Option<ProcState>, ProcNzState) {
        if let Some(&slot) = self.proc_index.get(&id) {
            let idx = slot as usize;
            (
                self.proc_slots.get(idx).cloned(),
                self.proc_nz_slots.get(idx).copied().unwrap_or_default(),
            )
        } else {
            (None, ProcNzState::default())
        }
    }

    #[inline]
    pub(super) fn get_slot_idx(&self, id: u32) -> Option<usize> {
        self.proc_index.get(&id).map(|&s| s as usize)
    }

    #[inline]
    pub(in crate::history) fn set_proc(&mut self, id: u32, state: ProcState) -> usize {
        let (mem_q, threads, handles) = (state.mem_q, state.threads, state.handles);
        let slot_idx = if let Some(&slot) = self.proc_index.get(&id) {
            let idx = slot as usize;
            merge_nz_proc(&mut self.proc_nz_slots[idx], &state);
            self.proc_slots[idx] = state;
            if let Some(cm) = self.cached_metrics.get_mut(idx) {
                *cm = None;
            }
            idx
        } else {
            if self.proc_slots.len() == self.proc_slots.capacity() {
                self.proc_slots.reserve_exact(64);
                self.proc_nz_slots.reserve_exact(64);
            }
            let slot = self.proc_slots.len() as u32;
            let mut nz = ProcNzState::default();
            merge_nz_proc(&mut nz, &state);
            self.proc_slots.push(state);
            self.proc_nz_slots.push(nz);
            self.proc_index.insert(id, slot);
            slot as usize
        };
        if mem_q != 0 {
            self.ref_mem_q = mem_q;
        }
        if threads != NONE_U32 {
            self.ref_threads = threads;
        }
        if handles != NONE_U32 {
            self.ref_handles = handles;
        }
        slot_idx
    }

    /// `set_proc` for the reader, which has looked up the instance's slot
    /// already (`None`: it has none yet). `metrics`, when given, are
    /// `state.to_metrics()`, kept for the instance's next unchanged rows.
    #[inline]
    pub(super) fn set_proc_at(
        &mut self,
        id: u32,
        slot: Option<usize>,
        state: ProcState,
        metrics: Option<Metrics>,
    ) -> usize {
        let slot_idx = match slot {
            Some(idx) => {
                let (mem_q, threads, handles) = (state.mem_q, state.threads, state.handles);
                merge_nz_proc(&mut self.proc_nz_slots[idx], &state);
                self.proc_slots[idx] = state;
                if mem_q != 0 {
                    self.ref_mem_q = mem_q;
                }
                if threads != NONE_U32 {
                    self.ref_threads = threads;
                }
                if handles != NONE_U32 {
                    self.ref_handles = handles;
                }
                idx
            }
            None => self.set_proc(id, state),
        };
        match metrics {
            Some(m) => {
                if slot_idx >= self.cached_metrics.len() {
                    self.cached_metrics.resize(slot_idx + 1, None);
                }
                self.cached_metrics[slot_idx] = Some(m);
            }
            None => {
                if let Some(cm) = self.cached_metrics.get_mut(slot_idx) {
                    *cm = None;
                }
            }
        }
        slot_idx
    }

    #[inline]
    pub(super) fn touch_unchanged_slot(
        &mut self,
        slot_idx: usize,
        has_net: bool,
        has_gpu_counts: bool,
    ) {
        let st = &mut self.proc_slots[slot_idx];
        let mut invalidated = false;
        if !has_net && st.net_q != NONE_U32 {
            st.net_q = NONE_U32;
            invalidated = true;
        }
        if !has_gpu_counts && (st.threads != NONE_U32 || st.handles != NONE_U32) {
            st.threads = NONE_U32;
            st.handles = NONE_U32;
            invalidated = true;
        }
        if invalidated && let Some(cm) = self.cached_metrics.get_mut(slot_idx) {
            *cm = None;
        }
        if st.mem_q != 0 {
            self.ref_mem_q = st.mem_q;
        }
        if st.threads != NONE_U32 {
            self.ref_threads = st.threads;
        }
        if st.handles != NONE_U32 {
            self.ref_handles = st.handles;
        }
    }

    #[inline]
    pub(super) fn slot_metrics(&mut self, slot_idx: usize) -> Metrics {
        if slot_idx >= self.cached_metrics.len() {
            self.cached_metrics.resize(slot_idx + 1, None);
        }
        if let Some(m) = self.cached_metrics[slot_idx] {
            return m;
        }
        let m = self.proc_slots[slot_idx].to_metrics();
        self.cached_metrics[slot_idx] = Some(m);
        m
    }
}
