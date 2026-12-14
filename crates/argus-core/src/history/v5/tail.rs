//! The `.tail` write-ahead log (`ARGT\x01`): frames not yet sealed, and their replay into
//! the streams of a day.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn encode_v5_tail_frame(
    keyframe: bool,
    ts: i64,
    awake: i64,
    span: i64,
    prev_ts: i64,
    prev_awake: i64,
    sys_raw: &[u8],
    proc_raw: &[u8],
    tail_lz: &mut CausalLzEncoder,
    combined_scratch: &mut Vec<u8>,
    payload_out: &mut Vec<u8>,
) -> usize {
    if keyframe {
        tail_lz.reset();
    }
    payload_out.clear();
    payload_out.push(u8::from(keyframe));
    put_clock_header(payload_out, keyframe, ts, awake, span, prev_ts, prev_awake);
    let lz_offset = payload_out.len();
    combined_scratch.clear();
    combined_scratch.reserve(4 + sys_raw.len() + proc_raw.len());
    put_uvar(combined_scratch, sys_raw.len() as u64);
    combined_scratch.extend_from_slice(sys_raw);
    combined_scratch.extend_from_slice(proc_raw);
    if keyframe && combined_scratch.len() > 20 * 1024 {
        // A large keyframe (the first frame after a start lists every process) has no
        // history to match against; storing it verbatim spares the encoder probing for
        // matches it will not find, and a `.tail` is short-lived anyway.
        put_verbatim_lz_frame(combined_scratch, payload_out);
    } else {
        tail_lz.encode_frame(combined_scratch, payload_out);
    }
    lz_offset
}

/// Inspects the first valid `V5_TAIL_FRAME` packet in a `.tail` / `.tail1` buffer and returns
/// its timestamp, allowing two coexisting tail generations to be replayed in chronological order.
pub(in crate::history) fn peek_v5_tail_first_frame_ts(tail_bytes: &[u8]) -> Option<i64> {
    if !tail_bytes.starts_with(V5_TAIL_MAGIC) || tail_bytes.len() <= V5_TAIL_MAGIC.len() {
        return None;
    }
    let mut pos = V5_TAIL_MAGIC.len();
    while pos < tail_bytes.len() {
        let (tag, payload, total) = next_v5_packet(&tail_bytes[pos..])?;
        if tag == V5_TAIL_FRAME {
            let (&kf_b, mut rest) = payload.split_first()?;
            if kf_b > 1 {
                return None;
            }
            let (ts, _, _) = get_clock_header(&mut rest, kf_b == 1, 0, 0)?;
            return Some(ts);
        }
        pos += total;
    }
    None
}

/// The state both `.tail` readers share, `unpack_v5_tail_to_streams` and
/// `V5TailIncremental`: what the dictionaries hold and how much of them is written out,
/// and the clock of the open chunk. Both check every packet the same way and stop at the
/// first one that fails; they differ in where the frames they keep go.
pub(super) struct TailReplay {
    day: i64,
    pub(super) day_base_ts: i64,
    /// Frames and markers before this are in the `.hist` already.
    min_ts: Option<i64>,
    last_marker: Option<Stamp>,
    channels: Vec<HistoryChannel>,
    emitted_channels: Vec<HistoryChannel>,
    presence: Vec<u8>,
    emitted_presence: Vec<u8>,
    programs: Vec<Arc<str>>,
    program_ids: FastMap<Arc<str>, u32>,
    emitted_programs: usize,
    /// A keyframe opened the chunk and no dictionary packet or marker closed it since:
    /// delta frames may follow.
    chunk_open: bool,
    prev_ts: i64,
    prev_awake: i64,
    prev_span: i64,
    last_ts: Option<i64>,
    chunk_frames: usize,
    total_frames: usize,
    total_unpacked: usize,
}

/// A frame `TailReplay::read_frame` took, borrowing the decoder's output.
pub(super) struct TailFrame<'a> {
    pub(super) keyframe: bool,
    pub(super) ts: i64,
    pub(super) awake: i64,
    pub(super) span: i64,
    /// Not in the `.hist` yet.
    pub(super) keep: bool,
    pub(super) sys: &'a [u8],
    pub(super) procs: &'a [u8],
}

impl TailReplay {
    /// A replay of a `.tail` that follows the `.hist` `idx` was read from.
    pub(super) fn new(idx: &Index) -> Self {
        let presence = idx.masks.last().map(|(_, m)| m.clone()).unwrap_or_default();
        let programs: Vec<Arc<str>> = idx.programs.iter().map(|s| Arc::from(s.as_str())).collect();
        let mut program_ids = FastMap::default();
        for (i, arc) in programs.iter().enumerate() {
            program_ids.entry(arc.clone()).or_insert(i as u32);
        }
        Self {
            day: idx.day,
            day_base_ts: idx.day * DAY_MS,
            min_ts: idx.last.map(|s| s.ts.saturating_add(s.span.max(1))),
            last_marker: idx.last,
            channels: idx.catalog.rows.clone(),
            emitted_channels: idx.catalog.rows.clone(),
            emitted_presence: presence.clone(),
            presence,
            emitted_programs: programs.len(),
            programs,
            program_ids,
            chunk_open: false,
            prev_ts: 0,
            prev_awake: 0,
            prev_span: 0,
            last_ts: None,
            chunk_frames: 0,
            total_frames: 0,
            total_unpacked: 0,
        }
    }

    pub(super) fn heap_cost(&self) -> usize {
        (self.channels.capacity() + self.emitted_channels.capacity())
            * std::mem::size_of::<HistoryChannel>()
            + self.presence.capacity()
            + self.emitted_presence.capacity()
            + self.programs.capacity() * std::mem::size_of::<Arc<str>>()
            + self.program_ids.capacity() * (std::mem::size_of::<(Arc<str>, u32)>() + 8)
    }

    /// `(ts, awake)` of the last frame of the open chunk.
    fn clock(&self) -> (i64, i64) {
        (self.prev_ts, self.prev_awake)
    }

    /// Applies a `V5_CHANNEL` packet: new channels, and new labels of known ones.
    pub(super) fn read_channels(&mut self, payload: &[u8]) -> Option<()> {
        self.chunk_open = false;
        for (i, row) in decode_v5_channels(payload)? {
            if i > self.channels.len() || i >= MAX_CHANNELS {
                return None;
            }
            match self.channels.get_mut(i) {
                Some(known) if known.key != row.key || known.unit != row.unit => return None,
                Some(known) => known.label = row.label,
                None => self.channels.push(row),
            }
        }
        Some(())
    }

    /// Applies a `V5_PRESENCE` packet.
    pub(super) fn read_presence(&mut self, payload: &[u8]) -> Option<()> {
        if payload.len() > MAX_CHANNELS.div_ceil(8) {
            return None;
        }
        self.chunk_open = false;
        self.presence.clear();
        self.presence.extend_from_slice(payload);
        Some(())
    }

    /// Checks a `V5_MARKER` packet. `Some(true)`: a marker the `.hist` does not have yet,
    /// to be written before the frames that follow it.
    pub(super) fn read_marker(&mut self, payload: &[u8]) -> Option<bool> {
        if payload.len() != 25 || !matches!(payload[0], 1..=3) {
            return None;
        }
        let field = |at: usize| i64::from_le_bytes(payload[at..at + 8].try_into().unwrap());
        let (stop, ts, boot, awake) = (payload[0], field(1), field(9), field(17));
        if ts.div_euclid(DAY_MS) != self.day {
            return None;
        }
        self.chunk_open = false;
        let new = self.min_ts.is_none_or(|m| ts >= m)
            && !self.last_marker.is_some_and(|s| {
                s.stop == stop && s.ts == ts && s.boot == boot && s.awake == awake
            });
        if new {
            self.last_marker = Some(Stamp {
                ts,
                span: 0,
                boot,
                awake,
                stop,
            });
        }
        Some(new)
    }

    /// Applies a `V5_PROGRAM` packet.
    pub(super) fn read_programs(&mut self, payload: &[u8]) -> Option<()> {
        let (first_id, names) = decode_v5_program_batch(payload)?;
        if first_id > self.programs.len()
            || first_id.saturating_add(names.len()) > usize::from(u16::MAX)
        {
            return None;
        }
        for (pid, name) in (first_id..).zip(names) {
            if let Some(known) = self.programs.get(pid) {
                if **known != *name {
                    return None;
                }
            } else {
                let arc: Arc<str> = Arc::from(name);
                self.program_ids.entry(arc.clone()).or_insert(pid as u32);
                self.programs.push(arc);
            }
        }
        Some(())
    }

    /// Decodes a `V5_INSTANCE` packet and hands each identity to `each` with its id, in
    /// order, while `each` accepts them. `defined` is the number of instances defined so
    /// far: the packet may repeat some of them but not skip any.
    pub(super) fn read_instances(
        &self,
        payload: &[u8],
        defined: usize,
        mut each: impl FnMut(usize, Identity) -> bool,
    ) -> Option<()> {
        let (first_id, idents) =
            decode_v5_instance_batch_shared(payload, self.day_base_ts, &self.programs)?;
        if first_id > defined || first_id.saturating_add(idents.len()) > MAX_INSTANCES {
            return None;
        }
        (first_id..)
            .zip(idents)
            .all(|(iid, ident)| each(iid, ident))
            .then_some(())
    }

    /// The program dictionary's id for `name`, which instance records refer to instead of
    /// repeating it.
    pub(super) fn program_id(&self, name: &Arc<str>) -> Option<u32> {
        self.program_ids.get(name).copied()
    }

    /// Checks a `V5_TAIL_FRAME` packet and decodes its frame with `dec`, the decoder of
    /// the open chunk.
    pub(super) fn read_frame<'d>(
        &mut self,
        dec: &'d mut CausalLzDecoder,
        payload: &[u8],
    ) -> Option<TailFrame<'d>> {
        let (&kf_b, mut rest) = payload.split_first()?;
        if kf_b > 1 {
            return None;
        }
        let keyframe = kf_b == 1;
        if keyframe {
            dec.reset();
            self.prev_ts = 0;
            self.prev_awake = 0;
            self.prev_span = 0;
            self.chunk_frames = 0;
        } else if !self.chunk_open {
            return None;
        }
        let (ts, awake, span) =
            get_clock_header(&mut rest, keyframe, self.prev_ts, self.prev_awake)?;
        if ts.div_euclid(DAY_MS) != self.day || !(1..=FRAME_MS).contains(&span) {
            return None;
        }
        if !keyframe && ts < self.prev_ts.checked_add(self.prev_span.max(1))? {
            return None;
        }
        if self.last_ts.is_some_and(|last| ts <= last) {
            return None;
        }
        self.chunk_open = true;
        self.prev_ts = ts;
        self.prev_awake = awake;
        self.prev_span = span;
        self.last_ts = Some(ts);

        let mut comb = dec.decode_frame(rest)?;
        let keep = self.min_ts.is_none_or(|m| ts >= m);
        // Only frames replayed count against the bound: frames a seal already holds can
        // precede them in the same file (the writer bounds the rest).
        if keep {
            self.total_unpacked = self.total_unpacked.saturating_add(comb.len());
            if self.total_unpacked > lz::MAX_TAIL_UNPACK_BYTES {
                return None;
            }
        }
        let sys_len = usize::try_from(get_uvar(&mut comb)?).ok()?;
        let (sys, procs) = comb.split_at_checked(sys_len)?;
        self.chunk_frames += 1;
        self.total_frames += 1;
        if self.chunk_frames > usize::from(MAX_CHUNK_FRAMES) || self.total_frames > MAX_FRAMES {
            return None;
        }
        Some(TailFrame {
            keyframe,
            ts,
            awake,
            span,
            keep,
            sys,
            procs,
        })
    }

    /// Writes what the dictionaries gained since they were last written: changed
    /// channels, a changed presence map and new programs. Instances are the caller's.
    pub(super) fn write_dictionaries(&mut self, out: &mut Vec<u8>, compress: bool) {
        let changed: Vec<(usize, HistoryChannel)> = (self.channels.iter().enumerate())
            .filter(|&(i, row)| {
                (self.emitted_channels.get(i)).is_none_or(|prev| prev.label != row.label)
            })
            .map(|(i, row)| (i, row.clone()))
            .collect();
        if !changed.is_empty() {
            write_v5_channel_batch_with(out, &changed, compress);
            self.emitted_channels.clone_from(&self.channels);
        }
        if self.presence != self.emitted_presence {
            write_v5_packet(out, V5_PRESENCE, &self.presence);
            self.emitted_presence.clone_from(&self.presence);
        }
        if self.emitted_programs < self.programs.len() {
            let names: Vec<&str> = (self.programs[self.emitted_programs..].iter())
                .map(|s| s.as_ref())
                .collect();
            write_v5_program_batches_with(out, self.emitted_programs as u32, &names, compress);
            self.emitted_programs = self.programs.len();
        }
    }
}

#[derive(Default)]
pub(in crate::history) struct V5TailUnpack {
    pub(in crate::history) hist_bytes: Vec<u8>,
    pub(in crate::history) proc_bytes: Vec<u8>,
    pub(in crate::history) replayed_frames: usize,
    pub(in crate::history) discarded_bytes: usize,
    pub(in crate::history) bad_header: bool,
    pub(in crate::history) has_unreplayed_new_frame: bool,
}

/// Packet bytes a remainder scan may check (CRC) while looking for frames past damage.
const TAIL_RESYNC_CRC_BUDGET: usize = 8 * lz::MAX_TAIL_FILE_BYTES;

/// Whether the part of a `.tail` the replay did not take (from the packet it stopped at) still
/// holds a complete frame newer than `min_ts`: such a file is quarantined, not deleted.
/// `clock` is `(ts, awake)` before that packet, `None` if unknown (a damaged header). Past
/// damage the scan resumes at the next intact frame packet; a delta frame there cannot be
/// placed in time and counts as new, and so does damage too large to scan.
fn tail_remainder_has_complete_new_frame(
    mut rem: &[u8],
    day: i64,
    min_ts: Option<i64>,
    mut clock: Option<(i64, i64)>,
) -> bool {
    let mut budget = TAIL_RESYNC_CRC_BUDGET;
    let mut damaged = false;
    while !rem.is_empty() {
        let mut exhausted = false;
        let packet = v5_packet_extent(rem)
            // Past damage only frame packets matter (and only they are worth a CRC).
            .filter(|&(tag, _)| !damaged || tag == V5_TAIL_FRAME)
            .and_then(|(_, extent)| {
                let Some(left) = budget.checked_sub(extent) else {
                    exhausted = true;
                    return None;
                };
                budget = left;
                next_v5_packet(rem)
            });
        let Some((tag, payload, total)) = packet else {
            if exhausted {
                return true;
            }
            rem = &rem[1..];
            damaged = true;
            clock = None;
            continue;
        };
        rem = &rem[total..];
        if tag != V5_TAIL_FRAME {
            continue;
        }
        let Some((&kf_b, mut rest)) = payload.split_first() else {
            continue;
        };
        if kf_b > 1 {
            continue;
        }
        let kf = kf_b == 1;
        let (prev_ts, prev_awake) = match clock {
            _ if kf => (0, 0),
            Some(c) => c,
            None => return true,
        };
        match get_clock_header(&mut rest, kf, prev_ts, prev_awake) {
            Some((ts, aw, sp)) => {
                clock = Some((ts, aw));
                if ts.div_euclid(DAY_MS) == day
                    && (1..=FRAME_MS).contains(&sp)
                    && min_ts.is_none_or(|m| ts >= m)
                {
                    return true;
                }
            }
            None => clock = None,
        }
    }
    false
}

/// Replays a `.tail` (`ARGT\x01`) onto the day `base_idx` was read from, as the packets
/// the writer would have appended to `.hist` and `.proc`:
/// - dictionary entries and markers the `.hist` holds already, or that only came before
///   frames it holds, are left out;
/// - frames must be of the same day, with clocks that advance and do not overlap, and
///   `span in 1..=FRAME_MS`;
/// - a `.tail` may hold several chunks, each opened by a keyframe; the frames replayed are
///   bounded by `MAX_TAIL_UNPACK_BYTES`.
///
/// The replay stops at the first packet that is damaged or fails these checks.
pub(in crate::history) fn unpack_v5_tail_to_streams(
    tail_bytes: &[u8],
    base_idx: &Index,
    seal_threshold: usize,
    deflate_level: i32,
) -> V5TailUnpack {
    if tail_bytes.is_empty() {
        return V5TailUnpack::default();
    }
    let day = base_idx.day;
    let min_ts = base_idx.last.map(|s| s.ts.saturating_add(s.span.max(1)));
    if tail_bytes.len() < V5_TAIL_MAGIC.len() {
        return V5TailUnpack {
            discarded_bytes: tail_bytes.len(),
            bad_header: !V5_TAIL_MAGIC.starts_with(tail_bytes),
            ..Default::default()
        };
    }
    if !tail_bytes.starts_with(V5_TAIL_MAGIC) {
        // Not replayable, but frames past a damaged header keep the file for inspection.
        return V5TailUnpack {
            discarded_bytes: tail_bytes.len(),
            bad_header: true,
            has_unreplayed_new_frame: tail_remainder_has_complete_new_frame(
                tail_bytes, day, min_ts, None,
            ),
            ..Default::default()
        };
    }
    if tail_bytes.len() == V5_TAIL_MAGIC.len() {
        return V5TailUnpack::default();
    }

    let mut unpacker = TailUnpacker {
        base_ids: &base_idx.ids,
        seal_threshold,
        deflate_level,
        replay: TailReplay::new(base_idx),
        dec: CausalLzDecoder::with_window_log(15),
        new_insts: Vec::new(),
        emitted_insts: 0,
        pending_markers: Vec::new(),
        clocks: Vec::new(),
        sys_frames: Vec::new(),
        proc_frames: Vec::new(),
        hist: Vec::new(),
        procs: Vec::new(),
        replayed_frames: 0,
    };
    let mut pos = V5_TAIL_MAGIC.len();
    // Clock before the packet at `pos`: where a scan of the unreplayed rest starts from.
    let mut clock_at_pos = unpacker.replay.clock();
    while pos < tail_bytes.len() {
        clock_at_pos = unpacker.replay.clock();
        let Some((tag, payload, total)) = next_v5_packet(&tail_bytes[pos..]) else {
            break;
        };
        if unpacker.read_packet(tag, payload).is_none() {
            break;
        }
        pos += total;
    }

    let discarded_bytes = tail_bytes.len() - pos;
    let has_unreplayed_new_frame = discarded_bytes > 0
        && tail_remainder_has_complete_new_frame(
            &tail_bytes[pos..],
            day,
            min_ts,
            Some(clock_at_pos),
        );
    unpacker.flush();

    V5TailUnpack {
        hist_bytes: unpacker.hist,
        proc_bytes: unpacker.procs,
        replayed_frames: unpacker.replayed_frames,
        discarded_bytes,
        bad_header: false,
        has_unreplayed_new_frame,
    }
}

/// `unpack_v5_tail_to_streams` at work. The frames of the open chunk are collected and
/// written out, sealed or as live frames, when a dictionary packet, a marker or a keyframe
/// ends the chunk, or the replay ends.
struct TailUnpacker<'a> {
    base_ids: &'a [Identity],
    seal_threshold: usize,
    deflate_level: i32,
    replay: TailReplay,
    dec: CausalLzDecoder,
    /// Instances the `.tail` defines past `base_ids`, with their program ids.
    new_insts: Vec<(u32, Identity, Option<u32>)>,
    emitted_insts: usize,
    pending_markers: Vec<[u8; 25]>,
    clocks: Vec<(i64, i64, i64)>,
    sys_frames: Vec<Vec<u8>>,
    proc_frames: Vec<Vec<u8>>,
    hist: Vec<u8>,
    procs: Vec<u8>,
    replayed_frames: usize,
}

impl TailUnpacker<'_> {
    /// Takes one packet; `None` ends the replay before it.
    fn read_packet(&mut self, tag: u8, payload: &[u8]) -> Option<()> {
        match tag {
            V5_CHANNEL => {
                self.flush();
                self.replay.read_channels(payload)
            }
            V5_PRESENCE => {
                self.flush();
                self.replay.read_presence(payload)
            }
            V5_MARKER => {
                self.flush();
                if self.replay.read_marker(payload)? {
                    self.pending_markers.push(payload.try_into().ok()?);
                }
                Some(())
            }
            V5_PROGRAM => self.replay.read_programs(payload),
            V5_INSTANCE => {
                let (base, new, replay) = (self.base_ids, &mut self.new_insts, &self.replay);
                replay.read_instances(payload, base.len() + new.len(), |iid, ident| {
                    if let Some(known) = base.get(iid) {
                        *known == ident
                    } else if let Some((_, known, _)) = new.get(iid - base.len()) {
                        *known == ident
                    } else {
                        let program = replay.program_id(&ident.name);
                        new.push((iid as u32, ident, program));
                        true
                    }
                })
            }
            V5_TAIL_FRAME => {
                if payload.first() == Some(&1) {
                    self.flush();
                }
                let frame = self.replay.read_frame(&mut self.dec, payload)?;
                if frame.keep {
                    if self.clocks.len() >= usize::from(MAX_CHUNK_FRAMES)
                        || (self.clocks.is_empty() && !frame.keyframe)
                    {
                        return None;
                    }
                    self.clocks.push((frame.ts, frame.awake, frame.span));
                    self.sys_frames.push(frame.sys.to_vec());
                    self.proc_frames.push(frame.procs.to_vec());
                }
                Some(())
            }
            _ => None,
        }
    }

    /// Writes the pending markers, then the collected chunk with the dictionary entries it
    /// needs: sealed when it is long enough, else as live frames.
    fn flush(&mut self) {
        for m in self.pending_markers.drain(..) {
            write_v5_packet(&mut self.hist, V5_MARKER, &m);
        }
        if self.clocks.is_empty() {
            return;
        }
        self.replay.write_dictionaries(&mut self.hist, true);
        if self.emitted_insts < self.new_insts.len() {
            let items: Vec<(&Identity, Option<u32>)> = (self.new_insts[self.emitted_insts..]
                .iter())
            .map(|(_, id, program)| (id, *program))
            .collect();
            let first_id = (self.base_ids.len() + self.emitted_insts) as u32;
            write_v5_instance_batches(&mut self.hist, first_id, self.replay.day_base_ts, &items);
            self.emitted_insts = self.new_insts.len();
        }

        let fits = |frames: &[Vec<u8>]| {
            frames.iter().map(|f| f.len() + 3).sum::<usize>() < lz::MAX_CHUNK_RAW_BYTES
        };
        if self.clocks.len() >= self.seal_threshold
            && fits(&self.sys_frames)
            && fits(&self.proc_frames)
        {
            let packed = pack_v5_sealed_proc(&self.proc_frames);
            let procs = &mut self.procs;
            let blob_len = stream_v5_sealed_proc_blob(&packed, self.deflate_level, |piece| {
                procs.extend_from_slice(piece);
                Ok(())
            })
            .expect("a Vec takes every piece");
            let packed_sys = pack_v5_sealed_sys(&self.sys_frames);
            write_v5_sealed_chunk_packet(
                &mut self.hist,
                &self.clocks,
                blob_len as usize,
                packed_sys,
                self.deflate_level,
            );
        } else {
            let mut sys_lz = CausalLzEncoder::with_window_log(14);
            let mut proc_lz = CausalLzEncoder::with_window_log(15);
            let (mut prev_ts, mut prev_awake) = (0, 0);
            for (k, &(ts, awake, span)) in self.clocks.iter().enumerate() {
                let keyframe = k == 0;
                let proc_start = self.procs.len();
                encode_v5_proc_slice(
                    keyframe,
                    &mut proc_lz,
                    &self.proc_frames[k],
                    &mut self.procs,
                );
                let start = begin_v5_packet_in_place(&mut self.hist);
                let tag = build_v5_hist_frame_payload(
                    keyframe,
                    ts,
                    awake,
                    span,
                    prev_ts,
                    prev_awake,
                    self.procs.len() - proc_start,
                    &mut sys_lz,
                    &self.sys_frames[k],
                    &mut self.hist,
                );
                end_v5_packet_in_place(&mut self.hist, start, tag);
                (prev_ts, prev_awake) = (ts, awake);
            }
        }
        self.replayed_frames += self.clocks.len();
        self.clocks.clear();
        self.sys_frames.clear();
        self.proc_frames.clear();
    }
}
