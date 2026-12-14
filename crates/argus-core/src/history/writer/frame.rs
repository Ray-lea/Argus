//! A v5 frame on the sampler: its channels and processes registered with the day, its rows
//! quantized and encoded, and the frame staged in the open chunk and written to the `.tail` (or
//! written straight to `.hist` while the day has no `.tail`).
use super::*;

/// The frame's clock header.
#[derive(Clone, Copy)]
pub(super) struct FrameClock {
    /// The frame opens a chunk: it is encoded without reference to earlier frames.
    pub(super) keyframe: bool,
    pub(super) ts: i64,
    pub(super) awake: i64,
    pub(super) span: i64,
    pub(super) prev_ts: i64,
    pub(super) prev_awake: i64,
}

/// Dictionary entries a frame adds: new programs and new process instances.
#[derive(Default)]
struct NewNames {
    progs: Vec<(u32, Arc<str>)>,
    insts: Vec<(u32, Identity, Option<u32>)>,
}

impl V5DayWriter {
    pub(super) fn frame(
        &mut self,
        catalog: &Catalog,
        w: &Window,
        picked: &[&ProcAcc],
        groups: RecordGroups,
    ) -> io::Result<u64> {
        self.sys_raw_buf.clear();
        self.proc_raw_buf.clear();
        self.frame_payload_buf.clear();
        self.rows_state_buf.clear();
        self.counted_buf.clear();

        self.last_err_path = None;
        let day_base_ts = w.start.div_euclid(DAY_MS) * DAY_MS;
        // A worker failure or a full backlog found here is returned once this frame is in the
        // `.tail`, which the day then keeps for the reopen: the frame is not lost with it.
        let mut deferred = DeferredError::default();
        let res = self.drain_committed_bytes();
        let mut committed = self.note_before_tail(&mut deferred, res)?;

        // The previous quarter's system summary goes with the chunk that ends the quarter.
        if self.system.count > 0
            && self.system.start.div_euclid(ROLL_MS) != w.start.div_euclid(ROLL_MS)
        {
            let mut sys_roll = Vec::with_capacity(256);
            self.system.finish_v5_raw(&self.catalog, &mut sys_roll);
            committed += self.seal_before_frame(&mut deferred, sys_roll)?;
        }
        stage_mark(STAGE_SYS_ROLL);

        let changed_channels = self.map_channels(catalog, w);
        let presence_changed = self.update_presence();
        let time_discontinuity = self.prev_frame_end.is_some_and(|pe| {
            w.start < pe
                || w.start.saturating_sub(pe) > MAX_CONTINUOUS_GAP_MS
                || (pe - 1).div_euclid(ROLL_MS) != w.start.div_euclid(ROLL_MS)
        });
        if (!self.staged.clocks.is_empty() || self.chunk_frames > 0)
            && (!changed_channels.is_empty() || presence_changed || time_discontinuity)
        {
            committed += self.seal_before_frame(&mut deferred, Vec::new())?;
        }
        stage_mark(STAGE_FRAME_SEAL);

        let mut tail_meta = Vec::new();
        if !changed_channels.is_empty() {
            v5::write_v5_channel_batch_with(&mut tail_meta, &changed_channels, self.tail_disabled);
        }
        let mut presence_pkt = Vec::new();
        if presence_changed {
            v5::write_v5_packet(&mut presence_pkt, v5::V5_PRESENCE, &self.presence_buf);
            tail_meta.extend_from_slice(&presence_pkt);
            self.presence.clone_from(&self.presence_buf);
        }

        if self.plan.is_none() || self.plan_channels != self.catalog.rows.len() {
            self.plan = Some(v5::ChannelPlan::build(&self.catalog));
            self.plan_channels = self.catalog.rows.len();
        }

        let res = self.submit_roll_if_due(Some(w.start), groups.process_network);
        committed += self.note_before_tail(&mut deferred, res)?;
        if self.roll.recorded == 0 {
            self.roll.first = w.start;
            self.roll_network = groups.process_network;
        }

        let mut names = NewNames::default();
        self.process_rows(w, picked, groups, &mut names);
        stage_mark(STAGE_PROCESS_ROWS);

        // Rows sorted by id (a rare duplicate dropped) for the delta coding of the keep-mask.
        let t_enc0 = DiagClock::start();
        self.rows_state_buf.sort_unstable_by_key(|(id, _)| *id);
        self.rows_state_buf.dedup_by_key(|row| row.0);

        let span = w.span();
        let mut keyframe = if self.tail_disabled {
            self.chunk_frames == 0
        } else {
            self.staged.clocks.is_empty()
        };
        if keyframe {
            self.start_chunk();
        }
        let mut prev_ts = self.pred.prev_ts;
        let mut prev_awake = self.pred.prev_awake;

        self.raw_values_backup.clear();
        self.raw_values_backup.extend_from_slice(&self.values_buf);
        self.encode_rows(w, groups);

        // A chunk holds at most `WRITER_CHUNK_RAW_BUDGET` raw bytes. A frame that would pass it
        // seals the open chunk before its dictionary entries are staged, and is encoded again
        // as the keyframe of the next one.
        let cur_chunk_raw = if self.tail_disabled {
            self.direct_chunk_raw_bytes
        } else {
            self.staged.raw_bytes()
        };
        let add_raw = self
            .sys_raw_buf
            .len()
            .saturating_add(self.proc_raw_buf.len());
        if !keyframe && cur_chunk_raw.saturating_add(add_raw) > lz::WRITER_CHUNK_RAW_BUDGET {
            if !self.tail_disabled {
                let res = self.submit_staged_seal(Vec::new(), Vec::new(), None);
                committed += self.note_before_tail(&mut deferred, res)?;
            }
            keyframe = true;
            self.start_chunk();
            prev_ts = 0;
            prev_awake = 0;
            self.sys_raw_buf.clear();
            self.proc_raw_buf.clear();
            self.values_buf.clear();
            self.values_buf.extend_from_slice(&self.raw_values_backup);
            self.encode_rows(w, groups);
        }
        stage_mark(STAGE_ENCODE);

        // The `.tail` gets the dictionary entries uncompressed, keeping Deflate off the sampler;
        // the worker compresses them for `.hist` when it seals the chunk. Without a `.tail` they
        // go to `.hist` with this frame, compressed here.
        let compress_meta_now = self.tail_disabled;
        if !names.progs.is_empty() {
            let progs: Vec<&str> = names.progs.iter().map(|(_, s)| s.as_ref()).collect();
            v5::write_v5_program_batches_with(
                &mut tail_meta,
                names.progs[0].0,
                &progs,
                compress_meta_now,
            );
        }
        if !names.insts.is_empty() {
            let items: Vec<(&Identity, Option<u32>)> =
                names.insts.iter().map(|(_, id, mp)| (id, *mp)).collect();
            v5::write_v5_instance_batches_with(
                &mut tail_meta,
                names.insts[0].0,
                day_base_ts,
                &items,
                compress_meta_now,
            );
        }

        // The system summary takes the values as stored (`encode_sys_raw` quantized them).
        let peak_canonical = self
            .catalog
            .by_key
            .get("cpuPeak")
            .and_then(|&idx| self.values_buf.get(idx).copied())
            .filter(|v| v.is_finite())
            .map_or(w.cpu_peak, |v| v as f32);
        self.system.add(w.start, &self.values_buf, peak_canonical);

        self.pred.prev_ts = w.start;
        self.pred.prev_awake = w.awake;
        self.chunk_frames += 1;
        self.prev_frame_end = Some(w.start + span);
        let quarter_boundary = (w.start + span).rem_euclid(ROLL_MS) == 0;

        // Before the seal below, so that a quarter's process summary goes with its last chunk.
        self.add_to_roll(w.start, span, groups);
        diag_max(Diag::SamplerMaxEncodeNs, t_enc0.ns());
        stage_mark(STAGE_SUMMARIES);

        let clock = FrameClock {
            keyframe,
            ts: w.start,
            awake: w.awake,
            span,
            prev_ts,
            prev_awake,
        };
        if self.tail_disabled {
            committed += self.write_direct_frame(tail_meta, clock, quarter_boundary)?;
        } else {
            self.stage_frame(changed_channels, presence_pkt, names, clock);
            stage_mark(STAGE_TAIL_ENCODE);
            if self.closing_inline {
                // The stop seals the chunk itself; it takes the quarter's summary from here.
                if quarter_boundary {
                    self.pending_close_sys_roll.clear();
                    self.system
                        .finish_v5_raw(&self.catalog, &mut self.pending_close_sys_roll);
                }
            } else {
                committed += self.write_tail_frame(
                    &mut deferred,
                    &tail_meta,
                    w.start + span,
                    quarter_boundary,
                )?;
            }
        }

        self.trim_scratch();
        stage_mark(STAGE_SCRATCH);

        deferred.finish(&mut self.last_err_path, committed)
    }

    /// Seals the open chunk ahead of this frame, with `sys_roll` (the summary of the quarter
    /// that ended); the frame starts the next chunk.
    fn seal_before_frame(
        &mut self,
        deferred: &mut DeferredError,
        sys_roll: Vec<u8>,
    ) -> io::Result<u64> {
        let res = self.submit_staged_seal(sys_roll, Vec::new(), None);
        let committed = self.note_before_tail(deferred, res)?;
        self.chunk_frames = 0;
        self.direct_chunk_raw_bytes = 0;
        Ok(committed)
    }

    /// Maps the channels present in `w` onto the day's catalog (registering new ones) and fills
    /// `values_buf` and `in_file_buf`. Returns the channels that are new or have a new label.
    fn map_channels(&mut self, catalog: &Catalog, w: &Window) -> Vec<(usize, HistoryChannel)> {
        self.values_buf.clear();
        self.values_buf
            .resize(self.catalog.rows.len(), f64::NEG_INFINITY);
        self.in_file_buf.clear();
        self.in_file_buf.resize(catalog.rows.len(), None);

        let mut changed_channels = Vec::new();
        for (i, c) in catalog
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| w.present.get(*i) == Some(&true))
        {
            let known = self.catalog.by_key.get(&c.key).copied();
            let changed = known.is_none_or(|j| self.catalog.rows[j].label != c.label);
            let Some(j) = self.catalog.register(
                &c.key,
                &c.unit,
                &c.group,
                &c.label,
                c.device.as_deref(),
                w.start,
            ) else {
                continue;
            };
            self.in_file_buf[i] = u16::try_from(j).ok();
            if changed {
                let mut row = self.catalog.rows[j].clone();
                row.first = w.start;
                row.last = w.start;
                changed_channels.push((j, row));
            }
            if self.values_buf.len() < self.catalog.rows.len() {
                self.values_buf
                    .resize(self.catalog.rows.len(), f64::NEG_INFINITY);
            }
            self.values_buf[j] = if c.key == "cpuPeak" {
                w.cpu_peak as f64
            } else {
                w.values[i].get().unwrap_or(f64::NAN)
            };
        }
        changed_channels
    }

    /// Fills `presence_buf` from `values_buf`; whether it differs from the presence last written.
    fn update_presence(&mut self) -> bool {
        self.presence_buf.clear();
        self.presence_buf
            .resize(self.values_buf.len().div_ceil(8), 0);
        for (i, &v) in self.values_buf.iter().enumerate() {
            if v != f64::NEG_INFINITY {
                self.presence_buf[i / 8] |= 1 << (i % 8);
            }
        }
        self.presence_buf != self.presence
    }

    /// Registers the frame's programs and processes and quantizes the process rows into
    /// `rows_state_buf` (program counts into `counted_buf`).
    fn process_rows(
        &mut self,
        w: &Window,
        picked: &[&ProcAcc],
        groups: RecordGroups,
        names: &mut NewNames,
    ) {
        for &slot in &self.idle_touched {
            if let Some(entry) = self.idle_res_vec.get_mut(slot as usize) {
                *entry = quant::IdleResidualAcc::default();
            }
        }
        self.idle_touched.clear();
        // Shared by the frame's processes of programs the day can no longer register.
        let mut fallback_idle = quant::IdleResidualAcc::default();

        // Program counts use the case-insensitive program ids.
        for (name, count) in &w.programs {
            if let Some(id) = self.register_or_lookup_program_ci(name, &mut names.progs) {
                let count = u16::try_from(*count).unwrap_or(u16::MAX);
                if count > 0 {
                    self.counted_buf.push((id as u16, count));
                }
            }
        }

        for p in picked {
            let Some(id) = self.instance_id(p, names) else {
                continue;
            };
            let state = self.process_state(p, w, groups, &mut names.progs, &mut fallback_idle);
            self.rows_state_buf.push((id, state));
        }
    }

    /// The day's id of the process `p`, registered (with its program) when first seen; `None`
    /// once the day holds `MAX_INSTANCES`. A process is known by pid and start time; a second
    /// name for the same pair (a rare collision) gets an id of its own.
    #[inline]
    fn instance_id(&mut self, p: &ProcAcc, names: &mut NewNames) -> Option<u32> {
        let pid_key = (p.pid, p.create_time.raw());
        let primary = self.by_pid_birth.get(&pid_key).copied();
        if let Some(primary_id) = primary {
            let known = &self.ids[primary_id as usize].name;
            if Arc::ptr_eq(known, &p.name) || **known == *p.name {
                return Some(primary_id);
            }
        }
        let ident = Identity {
            name: p.name.clone(),
            pid: p.pid,
            created: p.create_time.raw(),
        };
        if primary.is_some()
            && let Some(&existing) = self.collision_ids.get(&ident)
        {
            return Some(existing);
        }
        if self.ids.len() >= MAX_INSTANCES {
            return None;
        }
        if self.ids.len() == self.ids.capacity() {
            self.ids.reserve_exact(64);
        }
        let next = self.ids.len() as u32;
        let matched_prog = self.lookup_or_register_exact_program(&p.name, &mut names.progs);
        names.insts.push((next, ident.clone(), matched_prog));
        if primary.is_some() {
            self.collision_ids.insert(ident.clone(), next);
        } else {
            self.by_pid_birth.insert(pid_key, next);
        }
        self.ids.push(ident);
        Some(next)
    }

    /// The program id that counts `name` in the frame's program table: one id for all
    /// spellings that differ only in case. Cached per spelling, so a known name allocates
    /// nothing.
    #[inline]
    fn register_or_lookup_program_ci(
        &mut self,
        name: &Arc<str>,
        new_progs: &mut Vec<(u32, Arc<str>)>,
    ) -> Option<u32> {
        if let Some(&(_, ci_id)) = self.exact_prog_ids.get(name) {
            return Some(ci_id);
        }
        let key = name.to_lowercase();
        match self.program_ids.get(&key) {
            Some(&ci_id) => Some(ci_id),
            None if self.next_prog_id as usize >= usize::from(u16::MAX) => None,
            None => {
                let id = self.next_prog_id;
                self.next_prog_id += 1;
                new_progs.push((id, name.clone()));
                self.program_ids.insert(key, id);
                self.exact_prog_ids.insert(name.clone(), (id, id));
                Some(id)
            }
        }
    }

    /// The program id a process instance refers to: its exact spelling (`chrome.exe` and
    /// `Chrome.exe` are two programs here).
    #[inline]
    fn lookup_or_register_exact_program(
        &mut self,
        name: &Arc<str>,
        new_progs: &mut Vec<(u32, Arc<str>)>,
    ) -> Option<u32> {
        if let Some(&(exact_id, _)) = self.exact_prog_ids.get(name) {
            return Some(exact_id);
        }
        if self.next_prog_id as usize >= usize::from(u16::MAX) {
            return None;
        }
        let id = self.next_prog_id;
        self.next_prog_id += 1;
        new_progs.push((id, name.clone()));
        let ci_id = *self.program_ids.entry(name.to_lowercase()).or_insert(id);
        self.exact_prog_ids.insert(name.clone(), (id, ci_id));
        Some(id)
    }

    /// The quantized row of process `p` for this frame.
    #[inline]
    fn process_state(
        &mut self,
        p: &ProcAcc,
        w: &Window,
        groups: RecordGroups,
        new_progs: &mut Vec<(u32, Arc<str>)>,
        fallback_idle: &mut quant::IdleResidualAcc,
    ) -> v5::ProcState {
        let n = p.divisor(w.samples);
        let gpu = ((p.gpu / n) as f32) as f64;
        let mut metrics = Metrics {
            cpu: ((p.cpu / n) as f32) as f64,
            gpu,
            gpu_shares: self.gpu_shares(p, n, gpu),
            mem: p.mem,
            io: p.io / n,
            net: if groups.process_network {
                p.net / n
            } else {
                f64::NAN
            },
            disk_read: groups.process_disk.then(|| p.disk_read.get()).flatten(),
            disk_write: groups.process_disk.then(|| p.disk_write.get()).flatten(),
            gpu_mem: groups.process_gpu.then_some(p.gpu_mem).flatten(),
            power: p.power.get().map(|v| (v as f32) as f64),
            threads: groups.process_gpu.then_some(p.threads),
            handles: groups.process_gpu.then_some(p.handles),
        };
        let acc = match self.register_or_lookup_program_ci(&p.name, new_progs) {
            Some(ci_id) => {
                let slot = ci_id as usize;
                if slot >= self.idle_res_vec.len() {
                    let add = (slot + 1 - self.idle_res_vec.len()).max(64);
                    if self.idle_res_vec.capacity() < slot + 1 {
                        self.idle_res_vec.reserve_exact(add);
                    }
                    self.idle_res_vec
                        .resize(slot + 1, quant::IdleResidualAcc::default());
                }
                self.idle_touched.push(ci_id);
                &mut self.idle_res_vec[slot]
            }
            None => fallback_idle,
        };
        diffuse_idle(&mut metrics, acc);
        let mut state = v5::ProcState::from_metrics(&metrics);
        if !groups.process_network {
            state.net_q = v5::NONE_U32;
        }
        if !groups.process_gpu {
            state.threads = v5::NONE_U32;
            state.handles = v5::NONE_U32;
        }
        state
    }

    /// The process's GPU use per adapter, as the day's channels; untold when an adapter has
    /// no channel in the file or part of the use has no adapter.
    #[inline]
    fn gpu_shares(&self, p: &ProcAcc, n: f64, gpu: f64) -> GpuShares {
        if gpu == 0.0 || p.total_gpu_untold() != 0.0 {
            return GpuShares::untold(gpu);
        }
        let mut means = GpuShares::default();
        let told = p
            .gpu_adapter_iter()
            .filter(|&(_, sum)| (sum / n) as f32 != 0.0)
            .try_for_each(|(channel, sum)| {
                let ch = self
                    .in_file_buf
                    .get(usize::from(channel))
                    .copied()
                    .flatten()?;
                means.add(ch, f64::from((sum / n) as f32));
                Some(())
            });
        match told {
            Some(()) => means,
            None => GpuShares::untold(gpu),
        }
    }

    /// Starts a chunk with this frame: the predictor and the `.tail` encoder forget the frames
    /// before it.
    fn start_chunk(&mut self) {
        self.pred.reset();
        self.pred.trim_to_live(self.rows_state_buf.len());
        self.chunk_frames = 0;
        self.direct_chunk_raw_bytes = 0;
        self.tail_lz.reset();
    }

    /// Encodes the frame's system values and process rows into `sys_raw_buf` and
    /// `proc_raw_buf`.
    fn encode_rows(&mut self, w: &Window, groups: RecordGroups) {
        let plan = self.plan.as_ref().unwrap();
        v5::encode_sys_raw(
            &mut self.sys_raw_buf,
            plan,
            &mut self.pred,
            &mut self.values_buf,
        );
        v5::encode_proc_raw(
            &mut self.proc_raw_buf,
            &mut self.pred,
            &self.rows_state_buf,
            w.program_count,
            &self.counted_buf,
            groups,
        );
    }

    /// Adds the frame's process rows, as stored, to the quarter's process summary.
    fn add_to_roll(&mut self, start: i64, span: i64, groups: RecordGroups) {
        self.roll.recorded += span;
        self.roll.end = start + span;
        let ids = self
            .rows_state_buf
            .iter()
            .map(|&(id, _)| id as usize + 1)
            .max();
        self.roll
            .reserve_first_frame(self.rows_state_buf.len(), ids.unwrap_or(0));
        for (id, state) in &self.rows_state_buf {
            let mut m = state.to_metrics();
            if !groups.process_network {
                m.net = f64::NAN;
            }
            if !groups.process_gpu {
                m.threads = None;
                m.handles = None;
            }
            self.roll
                .merge_obs(*id as usize, Totals::observation(m, start, span));
        }
    }

    /// Adds the frame to the open chunk, as the bytes it is written to the `.tail` with.
    fn stage_frame(
        &mut self,
        channels: Vec<(usize, HistoryChannel)>,
        presence_pkt: Vec<u8>,
        names: NewNames,
        clock: FrameClock,
    ) {
        if !channels.is_empty() {
            self.staged.meta.push(StagedMetaItem::Channels(channels));
        }
        if !presence_pkt.is_empty() {
            self.staged.meta.push(StagedMetaItem::Raw(presence_pkt));
        }
        self.staged.progs.extend(names.progs);
        self.staged.insts.extend(names.insts);
        let lz_off = v5::encode_v5_tail_frame(
            clock.keyframe,
            clock.ts,
            clock.awake,
            clock.span,
            clock.prev_ts,
            clock.prev_awake,
            &self.sys_raw_buf,
            &self.proc_raw_buf,
            &mut self.tail_lz,
            &mut self.tail_comb_buf,
            &mut self.frame_payload_buf,
        );
        self.staged.push_lz_frame(
            (clock.ts, clock.awake, clock.span),
            self.sys_raw_buf.len(),
            self.proc_raw_buf.len(),
            &self.frame_payload_buf[lz_off..],
        );
        if self.staged.clocks.len() == 8 && !self.closing_inline {
            self.maybe_prepare_alt_standby_tail();
        }
    }

    /// Writes the staged frame to the active `.tail`, then seals the chunk when it is full or
    /// the quarter ends. The frame reaches the `.tail` before the seal rotates it, so a stop
    /// during the seal loses nothing.
    fn write_tail_frame(
        &mut self,
        deferred: &mut DeferredError,
        tail_meta: &[u8],
        frame_end: i64,
        quarter_boundary: bool,
    ) -> io::Result<u64> {
        let seal_now = self.staged.clocks.len() >= V5_SEAL_FRAMES || quarter_boundary;
        self.tail_pkt_buf.clear();
        self.tail_pkt_buf.extend_from_slice(tail_meta);
        v5::write_v5_packet(
            &mut self.tail_pkt_buf,
            v5::V5_TAIL_FRAME,
            &self.frame_payload_buf,
        );
        let tail_path = self.active_tail_path();
        let pkt = std::mem::take(&mut self.tail_pkt_buf);
        let res = self.write_tail_packet(&pkt);
        self.tail_pkt_buf = pkt;
        // Without its `.tail` the open chunk is sealed at once: it holds the only copy.
        let tail_failed = match res {
            Ok(written) => {
                self.tail_has_frames |= written;
                false
            }
            Err(e) => {
                crate::diagnostics::file_failure("history tail write", &tail_path, &e);
                self.tail_file = None;
                self.tail_backlog = Vec::new();
                self.tail_disabled = true;
                true
            }
        };
        stage_mark(STAGE_TAIL_WRITE);

        let mut committed = 0;
        if seal_now || tail_failed {
            let t0 = DiagClock::start();
            let mut sys_roll = Vec::new();
            let mut roll = None;
            if quarter_boundary {
                self.system.finish_v5_raw(&self.catalog, &mut sys_roll);
                if self.roll.recorded > 0 {
                    roll = Some(PendingRoll {
                        roll: std::mem::take(&mut self.roll),
                        next_ts: Some(frame_end),
                        max_ids: self.ids.len().max(1),
                    });
                }
            }
            let res = self.submit_staged_seal(sys_roll, Vec::new(), roll);
            committed = self.note_before_tail(deferred, res)?;
            diag_max(Diag::SamplerMaxSealSubmitNs, t0.ns());
        }
        stage_mark(STAGE_SEAL_SUBMIT);
        Ok(committed)
    }

    /// Writes the frame straight to `.hist` and `.proc` (the day has no `.tail`): queued for
    /// the worker, or written here while the day has none.
    fn write_direct_frame(
        &mut self,
        meta: Vec<u8>,
        clock: FrameClock,
        quarter_boundary: bool,
    ) -> io::Result<u64> {
        let mut sys_roll = Vec::new();
        if quarter_boundary {
            self.system.finish_v5_raw(&self.catalog, &mut sys_roll);
        }
        let epoch = self.measure_epoch;
        self.ensure_backend_ready();
        let committed = if matches!(self.backend, V5Backend::Async { .. }) {
            let frame = DirectFrame {
                meta,
                clock,
                sys_raw: self.sys_raw_buf.clone(),
                proc_raw: self.proc_raw_buf.clone(),
                sys_roll_pkt: sys_roll,
            };
            self.enqueue_worker_cmd(
                V5WorkerCmd::DegradedFrame { epoch, frame },
                self.hist_path.clone(),
            )?;
            self.drain_committed_bytes()?
        } else {
            let st = self.backend.state_mut().ok_or_else(invalid)?;
            let frame = DirectFrame {
                meta: &meta[..],
                clock,
                sys_raw: &self.sys_raw_buf[..],
                proc_raw: &self.proc_raw_buf[..],
                sys_roll_pkt: &sys_roll[..],
            };
            let bytes = st
                .execute_degraded_frame(epoch, frame)
                .inspect_err(|_| note_error_path(&self.shared, &mut self.last_err_path))?;
            let _ = self.shared.take_committed();
            bytes
        };
        self.direct_chunk_raw_bytes = self
            .direct_chunk_raw_bytes
            .saturating_add(self.sys_raw_buf.len() + self.proc_raw_buf.len());
        if usize::from(self.chunk_frames) >= V5_SEAL_FRAMES || quarter_boundary {
            self.chunk_frames = 0;
            self.direct_chunk_raw_bytes = 0;
        }
        Ok(committed)
    }

    /// Lets go of scratch capacity a burst left behind, so idle buffers do not add to the
    /// worker's peak while it seals.
    fn trim_scratch(&mut self) {
        if self.tail_comb_buf.capacity() > 4096 {
            self.tail_comb_buf = Vec::new();
        }
        shrink_scratch(&mut self.tail_pkt_buf);
        shrink_scratch(&mut self.sys_raw_buf);
        shrink_scratch(&mut self.proc_raw_buf);
        shrink_scratch(&mut self.frame_payload_buf);
        let row_keep = (self.rows_state_buf.len() + 16).max(32);
        if self.rows_state_buf.capacity() > row_keep * 2 && self.rows_state_buf.capacity() > 128 {
            self.rows_state_buf.clear();
            self.rows_state_buf.shrink_to(row_keep);
        }
    }
}

fn shrink_scratch(buf: &mut Vec<u8>) {
    let keep = (buf.len() + 256).max(1024);
    if buf.capacity() > keep * 2 && buf.capacity() > 4096 {
        buf.clear();
        buf.shrink_to(keep);
    }
}

/// Near-idle readings are rounded with the residue of the program's earlier rounding added
/// (`quant::diffuse_idle_val`), so that many tiny readings neither all vanish nor all round up.
fn diffuse_idle(m: &mut Metrics, acc: &mut quant::IdleResidualAcc) {
    let byte_rate = |x| {
        quant::dequantize_proc_byte_rate_u32(quant::quantize_proc_byte_rate_u32(x)).unwrap_or(0.0)
    };
    m.cpu = quant::diffuse_idle_val(m.cpu, &mut acc.cpu, 0.01, |x| {
        quant::dequantize_pct(quant::quantize_pct(x))
    });
    m.gpu = quant::diffuse_idle_val(m.gpu, &mut acc.gpu, 0.01, |x| {
        quant::dequantize_pct(quant::quantize_pct(x))
    });
    if let Some(pw) = m.power {
        m.power = Some(quant::diffuse_idle_val(pw, &mut acc.power, 0.01, |x| {
            quant::dequantize_proc_power(quant::quantize_proc_power(x)).unwrap_or(0.0)
        }));
    }
    m.io = quant::diffuse_idle_val(m.io, &mut acc.io, 0.1, byte_rate);
    if let Some(dr) = m.disk_read {
        m.disk_read = Some(quant::diffuse_idle_val(dr, &mut acc.read, 0.1, byte_rate));
    }
    if let Some(dw) = m.disk_write {
        m.disk_write = Some(quant::diffuse_idle_val(dw, &mut acc.write, 0.1, byte_rate));
    }
    if m.net.is_finite() {
        m.net = quant::diffuse_idle_val(m.net, &mut acc.net, 0.0125, |x| {
            quant::dequantize_proc_net_rate_u32(quant::quantize_proc_net_rate_u32(x)).unwrap_or(0.0)
        });
    }
}
