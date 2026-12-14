//! Reading a `.tail` that keeps growing: only the bytes appended since the last read are
//! decoded.

use super::*;

/// A `.tail` replay kept between reads of the day's index, so that each read decodes only
/// the packets appended since the last one, across as many chunks as the generation holds.
/// The index it extends and the bytes it adds to `V5TailOverlay` are shared, and copied
/// only while an older reader still holds them (`Arc::make_mut`).
pub(in crate::history) struct V5TailIncremental {
    pub(in crate::history) tail_gen: usize,
    pub(in crate::history) file_pos: usize,
    replay: TailReplay,
    dec: CausalLzDecoder,
    known_inst_len: usize,
    cur_inst_len: usize,
    /// Instances the tail defines that `running_idx` does not hold yet, with their program
    /// ids, in id order: the first `emitted_insts` were written out with a frame of the
    /// current read and reach `running_idx` when it ends, the rest wait for a frame.
    pending_insts: Vec<(u32, Identity, Option<u32>)>,
    emitted_insts: usize,
    out_pt: i64,
    out_pa: i64,
    chunk_emitted_frames: usize,
    hist_base: usize,
    proc_base: u64,
    pub(super) running_idx: Arc<Index>,
}

impl V5TailIncremental {
    pub(in crate::history) fn new(tail_gen: usize, base_idx: Arc<Index>) -> Self {
        Self {
            tail_gen,
            file_pos: V5_TAIL_MAGIC.len(),
            replay: TailReplay::new(&base_idx),
            dec: CausalLzDecoder::with_window_log(15),
            known_inst_len: base_idx.ids.len(),
            cur_inst_len: base_idx.ids.len(),
            pending_insts: Vec::new(),
            emitted_insts: 0,
            out_pt: 0,
            out_pa: 0,
            chunk_emitted_frames: 0,
            hist_base: base_idx.valid,
            proc_base: base_idx.proc_end,
            running_idx: base_idx,
        }
    }

    pub(in crate::history) fn heap_cost(&self, cached_idx: &Arc<Index>) -> usize {
        let idx_extra = if Arc::ptr_eq(&self.running_idx, cached_idx) {
            0
        } else {
            self.running_idx.heap_cost()
        };
        std::mem::size_of::<Self>()
            + self.dec.heap_cost()
            + self.replay.heap_cost()
            + self.pending_insts.capacity() * std::mem::size_of::<(u32, Identity, Option<u32>)>()
            + idx_extra
    }

    /// Reads the packets appended since the last call (`slice` starts at `file_pos`) up to
    /// the first incomplete or invalid one, and returns the index with their frames, or
    /// `None` if the index cannot take them.
    pub(in crate::history) fn append_slice(
        &mut self,
        base_ids: &[Identity],
        slice: &[u8],
    ) -> Option<Arc<Index>> {
        let mut pos = 0usize;
        let mut delta_hist = Vec::new();
        let mut delta_proc = Vec::new();
        while pos < slice.len() {
            let Some((tag, payload, total)) = next_v5_packet(&slice[pos..]) else {
                break;
            };
            if (self.read_packet(base_ids, tag, payload, &mut delta_hist, &mut delta_proc))
                .is_none()
            {
                break;
            }
            pos += total;
        }

        // The instances written out are in `running_idx` once the scan below takes them (or
        // the read fails and this reader is dropped).
        self.pending_insts.drain(..self.emitted_insts);
        self.emitted_insts = 0;
        self.file_pos += pos;
        if !delta_hist.is_empty() {
            let idx_mut = Arc::make_mut(&mut self.running_idx);
            let proc_limit = idx_mut.proc_end.saturating_add(delta_proc.len() as u64);
            let scanned = idx_mut.scan_v5(&delta_hist, proc_limit, None);
            if scanned != delta_hist.len() || idx_mut.limited {
                return None;
            }
            let ov = idx_mut
                .tail_overlay
                .get_or_insert_with(|| index::V5TailOverlay {
                    hist_base: self.hist_base,
                    proc_base: self.proc_base,
                    hist_bytes: Arc::new(Vec::with_capacity(delta_hist.len().max(4096))),
                    hist_len: 0,
                    proc_bytes: Arc::new(Vec::with_capacity(delta_proc.len().max(8192))),
                    proc_len: 0,
                });
            let hvec = Arc::make_mut(&mut ov.hist_bytes);
            hvec.truncate(ov.hist_len);
            hvec.extend_from_slice(&delta_hist);
            ov.hist_len = hvec.len();

            let pvec = Arc::make_mut(&mut ov.proc_bytes);
            pvec.truncate(ov.proc_len);
            pvec.extend_from_slice(&delta_proc);
            ov.proc_len = pvec.len();
        }
        Some(self.running_idx.clone())
    }

    /// Takes one packet, writing what it adds to `hist` and `procs` as the writer would
    /// have: each kept frame as a live frame, stored verbatim, after the dictionary entries
    /// it needs. `None` ends the read before the packet.
    fn read_packet(
        &mut self,
        base_ids: &[Identity],
        tag: u8,
        payload: &[u8],
        hist: &mut Vec<u8>,
        procs: &mut Vec<u8>,
    ) -> Option<()> {
        match tag {
            V5_CHANNEL => {
                self.chunk_emitted_frames = 0;
                self.replay.read_channels(payload)
            }
            V5_PRESENCE => {
                self.replay.read_presence(payload)?;
                self.chunk_emitted_frames = 0;
                Some(())
            }
            V5_MARKER => {
                let new = self.replay.read_marker(payload)?;
                self.chunk_emitted_frames = 0;
                if new {
                    write_v5_packet(hist, V5_MARKER, payload);
                }
                Some(())
            }
            V5_PROGRAM => self.replay.read_programs(payload),
            V5_INSTANCE => {
                let defined = self.cur_inst_len;
                let (known, running) = (self.known_inst_len, &self.running_idx);
                let (pending, cur, replay) = (
                    &mut self.pending_insts,
                    &mut self.cur_inst_len,
                    &self.replay,
                );
                replay.read_instances(payload, defined, |iid, ident| {
                    if iid < known {
                        base_ids.get(iid) == Some(&ident)
                    } else if iid < *cur {
                        // Pending ids run up to `cur` without a hole, written out or not.
                        let pending_at = (iid + pending.len()).checked_sub(*cur);
                        running.ids.get(iid).map_or_else(
                            || {
                                (pending_at.and_then(|at| pending.get(at)))
                                    .is_some_and(|(_, ex, _)| *ex == ident)
                            },
                            |ex| *ex == ident,
                        )
                    } else {
                        let program = replay.program_id(&ident.name);
                        pending.push((iid as u32, ident, program));
                        *cur += 1;
                        true
                    }
                })
            }
            V5_TAIL_FRAME => {
                if payload.first() == Some(&1) {
                    self.out_pt = 0;
                    self.out_pa = 0;
                    self.chunk_emitted_frames = 0;
                }
                let frame = self.replay.read_frame(&mut self.dec, payload)?;
                if !frame.keep {
                    return Some(());
                }
                if self.chunk_emitted_frames >= usize::from(MAX_CHUNK_FRAMES)
                    || (self.chunk_emitted_frames == 0 && !frame.keyframe)
                {
                    return None;
                }
                self.replay.write_dictionaries(hist, false);
                let waiting = &self.pending_insts[self.emitted_insts..];
                if let Some(&(first_id, ..)) = waiting.first() {
                    let items: Vec<(&Identity, Option<u32>)> = (waiting.iter())
                        .map(|(_, id, program)| (id, *program))
                        .collect();
                    let base_ts = self.replay.day_base_ts;
                    write_v5_instance_batches_with(hist, first_id, base_ts, &items, false);
                    // Kept until the read ends: the tail may declare them again before then.
                    self.emitted_insts = self.pending_insts.len();
                }
                let proc_start = procs.len();
                encode_v5_proc_slice_verbatim(frame.procs, procs);
                let start = begin_v5_packet_in_place(hist);
                let tag = build_v5_hist_frame_payload_verbatim(
                    self.chunk_emitted_frames == 0,
                    frame.ts,
                    frame.awake,
                    frame.span,
                    self.out_pt,
                    self.out_pa,
                    procs.len() - proc_start,
                    frame.sys,
                    hist,
                );
                end_v5_packet_in_place(hist, start, tag);
                self.out_pt = frame.ts;
                self.out_pa = frame.awake;
                self.chunk_emitted_frames += 1;
                Some(())
            }
            _ => None,
        }
    }
}
