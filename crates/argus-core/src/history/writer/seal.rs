//! Frames reaching `.hist` and `.proc`: a staged chunk sealed by the worker, a single packet,
//! or a frame written directly while the day has no `.tail`.
use super::*;

/// A frame written straight to `.hist` and `.proc` because the day has no `.tail`.
pub(super) struct DirectFrame<B> {
    /// Dictionary and metadata packets that come before the frame.
    pub(super) meta: B,
    pub(super) clock: FrameClock,
    pub(super) sys_raw: B,
    pub(super) proc_raw: B,
    /// The quarter's system summary when the frame ends a quarter.
    pub(super) sys_roll_pkt: B,
}

impl DirectFrame<Vec<u8>> {
    pub(super) fn as_slices(&self) -> DirectFrame<&[u8]> {
        DirectFrame {
            meta: &self.meta,
            clock: self.clock,
            sys_raw: &self.sys_raw,
            proc_raw: &self.proc_raw,
            sys_roll_pkt: &self.sys_roll_pkt,
        }
    }
}

/// Calls `write` with each run of `items` whose ids (`id`) count up by one, and the run's
/// first id: dictionary batches hold consecutive ids.
fn for_each_id_run<T>(items: &[T], id: impl Fn(&T) -> u32, mut write: impl FnMut(u32, &[T])) {
    let mut start = 0usize;
    while start < items.len() {
        let first_id = id(&items[start]);
        let mut end = start + 1;
        while end < items.len() && id(&items[end]) == first_id + ((end - start) as u32) {
            end += 1;
        }
        write(first_id, &items[start..end]);
        start = end;
    }
}

impl V5DayWorkerState {
    /// Seals a chunk into `.hist` / `.proc`. Once the chunk is durable, the `.tail` the sampler
    /// rotated away from (`rotated`, whose frames this chunk holds) is deleted and its
    /// generation released. After any failed frame write the day writes no further frames
    /// (`mark_flush_failure`).
    pub(super) fn execute_seal_chunk(
        &mut self,
        epoch: u64,
        mut chunk: StagedChunk,
        sys_roll_pkt: &[u8],
        post_hist_pkt: &[u8],
        rotated: RotatedTail,
        sync_before_tail_delete: bool,
    ) -> io::Result<u64> {
        let (mut old_tail_file, superseded_tail) = rotated;
        #[cfg(test)]
        hooks::test_bg_gate(&self.hist_path, GatePoint::Seal);
        if self.shared.frames_blocked() {
            // The chunk's frames stay in the kept `.tail` files for the replay on reopen.
            drop(old_tail_file.take());
            return Err(frames_blocked_error());
        }
        index::evict_cached_day(&self.hist_path);
        let index_before = self.index_written();
        let (proc_start, hist_start) = (self.proc_pos, self.hist_pos);
        self.hist_buf.clear();
        self.proc_buf.clear();

        worker_phase_set(WORKER_SEAL_META);
        for item in chunk.meta.drain(..) {
            match item {
                StagedMetaItem::Raw(bytes) => self.hist_buf.extend_from_slice(&bytes),
                StagedMetaItem::Channels(chs) => {
                    v5::write_v5_channel_batch(&mut self.hist_buf, &chs);
                }
            }
        }
        for_each_id_run(
            &chunk.progs,
            |p| p.0,
            |first_id, run| {
                let names: Vec<&str> = run.iter().map(|(_, s)| s.as_ref()).collect();
                v5::write_v5_program_batches(&mut self.hist_buf, first_id, &names);
            },
        );
        chunk.progs.clear();
        for_each_id_run(
            &chunk.insts,
            |i| i.0,
            |first_id, run| {
                let items: Vec<(&Identity, Option<u32>)> =
                    run.iter().map(|(_, id, mp)| (id, *mp)).collect();
                v5::write_v5_instance_batches(
                    &mut self.hist_buf,
                    first_id,
                    self.day_base_ts,
                    &items,
                );
            },
        );
        chunk.insts.clear();

        let mut proc_written_early = 0u64;
        let mut chunk_sealed = false;
        if !chunk.clocks.is_empty() {
            let (bytes, sealed) = self.pack_chunk_frames(&mut chunk, proc_start, hist_start)?;
            proc_written_early = bytes;
            chunk_sealed = sealed;
        }

        if !sys_roll_pkt.is_empty() {
            v5::finish_v5_sys_roll_packet(sys_roll_pkt, &mut self.hist_buf);
        }
        self.hist_buf.extend_from_slice(post_hist_pkt);

        // Sign the sealed chunk we just built. The index records each chunk from
        // its `V5_SEALED_CHUNK` packet, so the signature covers exactly that span
        // — the same bytes the reader indexes — and not the channel/meta packets
        // written ahead of it. `chunk_body_start` was captured right before the
        // sealed chunk packet was appended during frame packing; `chunk_sealed`
        // records which branch `pack_chunk_frames` took, independent of how many
        // bytes the sealed `.proc` blob held (a sealed chunk with an empty
        // process blob still has a `V5_SEALED_CHUNK` packet to attest).
        if chunk_sealed {
            // Split the chunk body out of `hist_buf` before signing so the
            // immutable borrow of the buffer ends; signing_key below needs a
            // mutable borrow of `self`.
            let body_start = self.chunk_body_start;
            let body: Vec<u8> = self.hist_buf[body_start..].to_vec();
            if let Ok(packet) = self.sign_recent_chunk(&body) {
                v5::write_v5_packet(&mut self.hist_buf, signing::V5_CHUNK_SIGNATURE, &packet);
            }
        }

        let tw0 = DiagClock::start();
        worker_phase_set(WORKER_WRITE);
        self.write_frame_buffers(proc_start, hist_start)?;
        diag_add(Diag::WriteNs, tw0.ns());

        // A failed sync leaves the written chunk in place: it is whole, and the kept `.tail`
        // copies of its frames are skipped by the replay as older than it.
        if sync_before_tail_delete || superseded_tail.is_some() {
            self.sync_frames("history frame write")?;
        }

        // The superseded `.tail` handle closes here rather than on the sampler: closing can
        // wait for file system filters (antivirus scans). The file is deleted only once `.proc`
        // and `.hist` are synced, as until then it holds the only durable copy of the frames.
        let tr_close0 = DiagClock::start();
        drop(old_tail_file.take());
        diag_add(Diag::TailRotateNs, tr_close0.ns());
        if self.may_touch_tails()
            && let Some((old_gen, old_tail)) = &superseded_tail
            && self.release_tail(*old_gen, old_tail)
        {
            self.prepare_standby_tail(*old_gen, old_tail);
        }

        let written = proc_written_early + (self.hist_buf.len() + self.proc_buf.len()) as u64;
        self.hist_buf = Vec::new();
        self.proc_buf = Vec::new();
        self.frame_payload_buf = Vec::new();
        drop(chunk);

        let total = written + self.index_written().saturating_sub(index_before);
        self.shared.add_committed(epoch, total);
        Ok(total)
    }

    /// Packs the chunk's frames: as one sealed chunk (a columnar `.proc` blob written now, the
    /// system planes into `hist_buf`), or, for a chunk too short or too large to seal, frame by
    /// frame into `hist_buf` and `proc_buf`. Returns the bytes already written to `.proc` and
    /// whether the sealed branch ran.
    fn pack_chunk_frames(
        &mut self,
        chunk: &mut StagedChunk,
        proc_start: u64,
        hist_start: u64,
    ) -> io::Result<(u64, bool)> {
        let m = chunk.clocks.len();
        let sys_raw_bytes = chunk.sys_raw_bytes;
        let proc_raw_bytes = chunk.proc_raw_bytes;
        let can_seal = m >= V5_MIN_SEAL_ON_CLOSE
            && sys_raw_bytes.saturating_add(m * 3 + 1) <= lz::MAX_CHUNK_RAW_BYTES
            && proc_raw_bytes.saturating_add(m * 3 + 1) <= lz::MAX_CHUNK_RAW_BYTES;
        diag_max(Diag::MaxLzArena, chunk.lz_arena.capacity() as u64);
        worker_phase_set(WORKER_PACK);
        if can_seal
            && let Some((sys_arena, sys_offs, packed_proc, p_pack_ns)) = v5::pack_v5_lz_chunk_arenas(
                m,
                sys_raw_bytes,
                &mut chunk.lz_arena,
                &mut chunk.lz_offs,
            )
        {
            let proc_deflate_level = if proc_raw_bytes > 49_152 { 6 } else { 9 };
            diag_max(Diag::MaxPackedProc, packed_proc.capacity() as u64);
            // The compressed blob goes to `.proc` block by block as Deflate emits it: no
            // copy of it is held next to the packed planes and the compressor. Its time
            // counts as compression.
            let tcp = DiagClock::start();
            worker_phase_set(WORKER_PROC_BLOB);
            #[cfg(test)]
            let mut fail_after_first = hooks::take_test_proc_write_failure(&self.proc_path);
            let write_res = self.write_proc_with(|pf| {
                v5::stream_v5_sealed_proc_blob(&packed_proc, proc_deflate_level, |piece| {
                    #[cfg(test)]
                    if std::mem::take(&mut fail_after_first) {
                        pf.write_all(piece)?;
                        return Err(io::Error::other("injected history write failure"));
                    }
                    pf.write_all(piece)
                })
            });
            drop(packed_proc);
            let p_comp_ns = tcp.ns();
            let proc_blob_len =
                write_res.inspect_err(|_| self.rollback_frames(proc_start, hist_start))? as usize;
            worker_phase_set(WORKER_SYS_PAYLOAD);

            // The raw system frames go once they are packed, and the packet is built in
            // `hist_buf` itself: Deflate runs next to the packed frames only.
            let tsp = DiagClock::start();
            let packed_sys = {
                let sys_slices: Vec<&[u8]> = sys_offs
                    .windows(2)
                    .map(|w| &sys_arena[w[0] as usize..w[1] as usize])
                    .collect();
                v5::pack_v5_sealed_sys(&sys_slices)
            };
            drop(sys_arena);
            drop(sys_offs);
            let s_pack_ns = tsp.ns();
            // The signature covers exactly the bytes from this sealed chunk
            // packet onward — the same span the index records per chunk.
            self.chunk_body_start = self.hist_buf.len();
            let s_comp_ns = v5::write_v5_sealed_chunk_packet(
                &mut self.hist_buf,
                &chunk.clocks,
                proc_blob_len,
                packed_sys,
                9,
            );
            diag_add(Diag::Chunks, 1);
            diag_add(Diag::PackNs, p_pack_ns + s_pack_ns);
            diag_add(Diag::CompressNs, p_comp_ns + s_comp_ns);
            return Ok((proc_blob_len as u64, true));
        }

        let sys_lz = self
            .sys_lz
            .get_or_insert_with(|| Box::new(lz::CausalLzEncoder::with_window_log(14)));
        let proc_lz = self
            .proc_lz
            .get_or_insert_with(|| Box::new(lz::CausalLzEncoder::with_window_log(15)));
        let mut pt = 0i64;
        let mut pa = 0i64;
        let mut single_p = Vec::new();
        let clocks = &chunk.clocks;
        let hist_buf = &mut self.hist_buf;
        let proc_buf = &mut self.proc_buf;
        let frame_payload = &mut self.frame_payload_buf;
        let ok =
            v5::visit_v5_lz_chunk_frames(m, &chunk.lz_arena, &chunk.lz_offs, |k, s_raw, p_raw| {
                let (ts, aw, sp) = clocks[k];
                let kf = k == 0;
                single_p.clear();
                v5::encode_v5_proc_slice(kf, proc_lz, p_raw, &mut single_p);
                frame_payload.clear();
                let ftag = v5::build_v5_hist_frame_payload(
                    kf,
                    ts,
                    aw,
                    sp,
                    pt,
                    pa,
                    single_p.len(),
                    sys_lz,
                    s_raw,
                    frame_payload,
                );
                v5::write_v5_packet(hist_buf, ftag, frame_payload);
                proc_buf.extend_from_slice(&single_p);
                pt = ts;
                pa = aw;
            });
        chunk.lz_arena = Vec::new();
        chunk.lz_offs = Vec::new();
        if !ok {
            self.mark_flush_failure();
            return Err(invalid());
        }
        Ok((0, false))
    }

    /// Writes one packet (a marker, a quarter's system summary) to `.hist`.
    pub(super) fn execute_write_hist_packet(
        &mut self,
        epoch: u64,
        bytes: &[u8],
    ) -> io::Result<u64> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.shared.frames_blocked() {
            // Written after the replayed frames by the reopen instead (`mark_flush_failure`).
            return Err(frames_blocked_error());
        }
        index::evict_cached_day(&self.hist_path);
        let index_before = self.index_written();
        let tw0 = DiagClock::start();
        let (proc_start, hist_start) = (self.proc_pos, self.hist_pos);
        self.write_hist(bytes)
            .inspect_err(|_| self.rollback_frames(proc_start, hist_start))?;
        diag_add(Diag::WriteNs, tw0.ns());
        let total = bytes.len() as u64 + self.index_written().saturating_sub(index_before);
        self.shared.add_committed(epoch, total);
        Ok(total)
    }

    /// Writes a frame of a day without `.tail` (`DirectFrame`) to `.hist` and `.proc`.
    pub(super) fn execute_degraded_frame(
        &mut self,
        epoch: u64,
        f: DirectFrame<&[u8]>,
    ) -> io::Result<u64> {
        #[cfg(test)]
        hooks::test_bg_gate(&self.hist_path, GatePoint::Degraded);
        if self.shared.frames_blocked() {
            // Its predecessor never reached `.hist`: the frame cannot be decoded without it.
            return Err(frames_blocked_error());
        }
        index::evict_cached_day(&self.hist_path);
        let index_before = self.index_written();
        self.hist_buf.clear();
        self.proc_buf.clear();
        self.hist_buf.extend_from_slice(f.meta);
        let proc_lz = self
            .proc_lz
            .get_or_insert_with(|| Box::new(lz::CausalLzEncoder::with_window_log(16)));
        let c = f.clock;
        v5::encode_v5_proc_slice(c.keyframe, proc_lz, f.proc_raw, &mut self.proc_buf);
        self.frame_payload_buf.clear();
        let sys_lz = self
            .sys_lz
            .get_or_insert_with(|| Box::new(lz::CausalLzEncoder::with_window_log(14)));
        let ftag = v5::build_v5_hist_frame_payload(
            c.keyframe,
            c.ts,
            c.awake,
            c.span,
            c.prev_ts,
            c.prev_awake,
            self.proc_buf.len(),
            sys_lz,
            f.sys_raw,
            &mut self.frame_payload_buf,
        );
        v5::write_v5_packet(&mut self.hist_buf, ftag, &self.frame_payload_buf);
        if !f.sys_roll_pkt.is_empty() {
            v5::finish_v5_sys_roll_packet(f.sys_roll_pkt, &mut self.hist_buf);
        }
        let (proc_start, hist_start) = (self.proc_pos, self.hist_pos);
        self.write_frame_buffers(proc_start, hist_start)?;
        let total = (self.hist_buf.len() + self.proc_buf.len()) as u64
            + self.index_written().saturating_sub(index_before);
        self.shared.add_committed(epoch, total);
        Ok(total)
    }
}
