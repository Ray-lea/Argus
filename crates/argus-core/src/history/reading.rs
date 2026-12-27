//! Reading a day's frames back, and the frame nearest a moment.
use super::*;

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FrameProcess {
    pub name: String,
    pub pid: u32,
    pub create_time: Option<i64>,
    pub cpu: f32,
    pub gpu: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npu: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub npu_adapters: Vec<GpuAdapterUse>,
    /// `gpu` on each adapter: its busiest engine there. Kept where a day
    /// records two or more adapters; an adapter not listed had no use.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gpu_adapters: Vec<GpuAdapterUse>,
    /// The part of `gpu` recorded without its adapter (all of it on a day
    /// with one adapter, or recorded before adapters were told apart).
    pub gpu_untold: f32,
    pub mem: u64,
    pub io: f64,
    pub net: f64,
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    pub gpu_mem: Option<u64>,
    pub power: Option<f64>,
    pub threads: Option<u32>,
    pub handles: Option<u32>,
}
/// How many processes a program ran in a frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ProgramCount {
    pub name: String,
    pub count: u32,
}
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistoryFrame {
    pub ts: i64,
    pub span: i64,
    pub system: BTreeMap<String, Option<f64>>,
    pub processes: Vec<FrameProcess>,
    /// The programs running the most processes, of all the frame's last
    /// sample had (not only the processes it kept): most first, then by
    /// name. Empty when unknown.
    pub programs: Vec<ProgramCount>,
    /// How many programs that sample had; 0 when unknown.
    #[serde(rename = "programCount")]
    pub program_count: u32,
}

type V5ChunkCache = Option<(usize, usize, Vec<v5::V5DecodedFrame>)>;
type V6BlockCache = Option<(
    usize,
    Option<Arc<[minute_v6::V6DecodedSysMinute]>>,
    Option<Vec<minute_v6::V6DecodedProcMinute>>,
)>;

pub(super) struct DayRead {
    pub(super) idx: Arc<Index>,
    base: usize,
    bytes: Vec<u8>,
    proc_base: u64,
    proc: Vec<u8>,
    proc_path: Option<PathBuf>,
    want_system: bool,
    want_processes: bool,
    v5_cache: std::cell::RefCell<V5ChunkCache>,
    v6_cache: std::cell::RefCell<V6BlockCache>,
    pub(super) range: std::ops::Range<usize>,
}

impl DayRead {
    pub(super) fn open(
        path: &Path,
        day: i64,
        idx: Arc<Index>,
        from: i64,
        to: i64,
        processes: bool,
    ) -> Option<Self> {
        let range = idx.range(day, from, to);
        Self::by_frames(path, idx, range, processes)
    }

    pub(super) fn by_frames(
        path: &Path,
        idx: Arc<Index>,
        range: std::ops::Range<usize>,
        processes: bool,
    ) -> Option<Self> {
        Self::by_frames_with_files(path, idx, range, true, processes, None)
    }

    pub(super) fn by_frames_with_files(
        path: &Path,
        idx: Arc<Index>,
        range: std::ops::Range<usize>,
        want_system: bool,
        processes: bool,
        open_files: Option<(&mut File, Option<&mut File>)>,
    ) -> Option<Self> {
        let first = range.start;
        let last = range.end;
        if first >= last || last > idx.frame_len() {
            return None;
        }
        let (hf, pf) = match open_files {
            Some((hf, pf)) => (Some(hf), pf),
            None => (None, None),
        };
        let new = |idx, base, bytes| Self {
            idx,
            base,
            bytes,
            proc_base: 0,
            proc: Vec::new(),
            proc_path: None,
            want_system,
            want_processes: processes,
            v5_cache: std::cell::RefCell::new(None),
            v6_cache: std::cell::RefCell::new(None),
            range: first..last,
        };

        if idx.version == VERSION {
            let (first_c, _) = idx.v5_chunk_of_frame(first)?;
            let (last_c, _) = idx.v5_chunk_of_frame(last - 1)?;
            let base = idx.v5_chunks[first_c].hist_offset as usize;
            let end = idx.v5_chunks[last_c].hist_end as usize;
            let len = end.checked_sub(base)?;
            let proc_base = idx.v5_chunks[first_c].proc_offset;
            let proc_span = idx.v5_chunks[last_c].proc_end.checked_sub(proc_base)?;
            // Process data of more than 4 MiB is read chunk by chunk as the
            // frames are decoded (`proc_path`), not all at once.
            const INLINE_PROC_CAP: u64 = 4 << 20;
            let inline_proc_want = (processes && proc_span > 0 && proc_span <= INLINE_PROC_CAP)
                .then_some(proc_span as usize);
            let proc_path =
                (processes && proc_span > INLINE_PROC_CAP).then(|| path.with_extension("proc"));

            // Bytes of `.hist` that the day's tails do not hold.
            let hist_on_disk = |hf: Option<&mut File>, off: usize, len: usize| -> Option<Vec<u8>> {
                match hf {
                    Some(hf) => read_slice_from_open(hf, path, off as u64, len),
                    None => match &idx.raw_hist {
                        Some(raw) => raw.get(off..off.checked_add(len)?).map(|s| s.to_vec()),
                        None => read_or_cached_hist_slice(path, off as u64, len),
                    },
                }
            };
            let read_hist = |hf: Option<&mut File>, off: usize, len: usize| -> Option<Vec<u8>> {
                if let Some(ov) = &idx.tail_overlay {
                    let tail = ov.hist_slice();
                    let end = off.checked_add(len)?;
                    if off >= ov.hist_base {
                        return tail
                            .get(off - ov.hist_base..end - ov.hist_base)
                            .map(|s| s.to_vec());
                    } else if end > ov.hist_base {
                        let mut out = hist_on_disk(hf, off, ov.hist_base - off)?;
                        out.extend_from_slice(tail.get(..end - ov.hist_base)?);
                        return Some(out);
                    }
                }
                hist_on_disk(hf, off, len)
            };
            // Bytes of `.proc` that the day's tails do not hold; short at
            // its end.
            let proc_on_disk = |pf: Option<&mut File>, off: u64, len: usize| {
                let side = path.with_extension("proc");
                let bytes = match pf {
                    Some(pf) => read_slice_clamped_from_open(pf, &side, off, len),
                    None => read_slice_clamped(&side, off, len),
                };
                bytes.unwrap_or_default()
            };
            let read_proc = |pf: Option<&mut File>, off: u64, len: usize| -> Vec<u8> {
                if let Some(ov) = &idx.tail_overlay {
                    let tail = ov.proc_slice();
                    let end = off.saturating_add(len as u64);
                    if off >= ov.proc_base {
                        let o0 = (off - ov.proc_base) as usize;
                        let o1 = (end - ov.proc_base) as usize;
                        return tail
                            .get(o0..o1.min(tail.len()))
                            .unwrap_or_default()
                            .to_vec();
                    } else if end > ov.proc_base {
                        let mut out = proc_on_disk(pf, off, (ov.proc_base - off) as usize);
                        let ov_len = ((end - ov.proc_base) as usize).min(tail.len());
                        out.extend_from_slice(&tail[..ov_len]);
                        return out;
                    }
                }
                proc_on_disk(pf, off, len)
            };

            let bytes = read_hist(hf, base, len)?;
            let proc = inline_proc_want.map_or_else(Vec::new, |pw| read_proc(pf, proc_base, pw));
            return Some(Self {
                proc_base,
                proc,
                proc_path,
                ..new(idx, base, bytes)
            });
        }
        let read = |base: usize, len: usize| match hf {
            Some(hf) => read_slice_from_open(hf, path, base as u64, len),
            None => read_slice(path, base as u64, len),
        };

        if idx.version == MINUTE_VERSION {
            let (first_b, _) = idx.v6_minute(first)?;
            let (last_b, _) = idx.v6_minute(last - 1)?;
            let base = idx.v6_blocks.get(first_b)?.sys_offset as usize;
            let last_ref = idx.v6_blocks.get(last_b)?;
            let end = if processes {
                last_ref.end_offset() as usize
            } else {
                last_ref.proc_offset() as usize
            };
            let bytes = read(base, end.checked_sub(base)?)?;
            return Some(new(idx, base, bytes));
        }

        let base = idx.frames.get(first)?.1 as usize;
        let end = idx.frames.get(last).map_or(idx.valid, |e| e.1 as usize);
        let bytes = read(base, end.checked_sub(base)?)?;
        let mut d = new(idx, base, bytes);
        if processes && d.idx.version == V3_VERSION {
            let side = path.with_extension("proc");
            let slice = d.stored(first).zip(d.stored(last - 1)).and_then(|(a, b)| {
                let plen =
                    usize::try_from(b.offset.checked_add(b.len as u64)?.checked_sub(a.offset)?)
                        .ok()?;
                Some((a.offset, read_slice(&side, a.offset, plen)?))
            });
            if let Some((pbase, pbytes)) = slice {
                d.proc_base = pbase;
                d.proc = pbytes;
            } else {
                d.proc_path = Some(side);
            }
        }
        Some(d)
    }

    fn v5_chunk_proc_bytes<'a>(
        &'a self,
        chunk: &v5::V5ChunkRef,
        owned: &'a mut Option<Vec<u8>>,
        open_proc: &mut Option<File>,
    ) -> Option<&'a [u8]> {
        let p_want = usize::try_from(chunk.proc_end.checked_sub(chunk.proc_offset)?).ok()?;
        if p_want == 0 {
            return Some(&[]);
        }
        if let Some(ov) = &self.idx.tail_overlay
            && chunk.proc_offset >= ov.proc_base
        {
            let p_slice = ov.proc_slice();
            let o0 = usize::try_from(chunk.proc_offset - ov.proc_base).ok()?;
            let o1 = o0.saturating_add(p_want).min(p_slice.len());
            return p_slice.get(o0..o1);
        }
        if let Some(pp) = &self.proc_path {
            if open_proc.is_none() {
                *open_proc = File::open(pp).ok();
            }
            let f = open_proc.as_mut()?;
            let vec = read_slice_clamped_from_open(f, pp, chunk.proc_offset, p_want)?;
            *owned = Some(vec);
            return owned.as_deref();
        }
        let p_off = usize::try_from(chunk.proc_offset.checked_sub(self.proc_base)?).ok()?;
        if p_off < self.proc.len() {
            let p_end = p_off.saturating_add(p_want).min(self.proc.len());
            Some(&self.proc[p_off..p_end])
        } else {
            None
        }
    }

    fn with_v5_frame<R>(&self, i: usize, f: impl FnOnce(&v5::V5DecodedFrame) -> R) -> Option<R> {
        let (c_idx, local) = self.idx.v5_chunk_of_frame(i)?;
        let mut cache = self.v5_cache.borrow_mut();
        let needs_load = match cache.as_ref() {
            Some((cached_c, start_local, list)) => {
                *cached_c != c_idx || local < *start_local || local >= *start_local + list.len()
            }
            None => true,
        };
        if needs_load {
            let chunk = self.idx.v5_chunks.get(c_idx)?;
            let h_slice = self.v5_hist(chunk)?;

            let mut owned_proc = None;
            let mut open_proc = None;
            let p_slice = if self.want_processes {
                self.v5_chunk_proc_bytes(chunk, &mut owned_proc, &mut open_proc)
            } else {
                None
            };

            // With processes, one frame at a time: their rows are large. Without,
            // the rest of the chunk in one pass, for reads that go through the
            // frames in order (`events::scan_day`).
            #[cfg(test)]
            V5_CHUNK_DECODES.with(|c| c.set(c.get() + 1));
            let lo = local;
            let window_cap = if self.want_processes {
                1
            } else {
                usize::from(v5::MAX_CHUNK_FRAMES)
            };
            let hi = self.v5_local(chunk).end.min(lo + window_cap).max(local + 1);
            let mut decoded = Vec::with_capacity(hi - lo);
            if self.want_processes {
                decoded.push(v5::decode_v5_single_frame(
                    h_slice,
                    p_slice,
                    &self.idx,
                    local,
                    self.want_system,
                    true,
                )?);
            } else {
                v5::stream_v5_chunk_frames(
                    h_slice,
                    None,
                    &self.idx,
                    lo..hi,
                    self.want_system,
                    false,
                    |ts, span, sys, _rows, _progs, _pcount, _ok| {
                        decoded.push(v5::V5DecodedFrame {
                            ts,
                            span,
                            values: sys.to_vec(),
                            processes: Vec::new(),
                            programs: Vec::new(),
                            program_count: 0,
                        });
                        true
                    },
                )?;
            }
            *cache = Some((c_idx, lo, decoded));
        }
        let (_, start_local, list) = cache.as_ref()?;
        list.get(local - *start_local).map(f)
    }

    fn ensure_v6_block(&self, b_idx: usize) -> std::cell::Ref<'_, V6BlockCache> {
        let needs_load = self
            .v6_cache
            .borrow()
            .as_ref()
            .is_none_or(|(cached_b, _, _)| *cached_b != b_idx);
        if needs_load {
            let mut loaded = (b_idx, None, None);
            if let Some(block) = self.idx.v6_blocks.get(b_idx)
                && let Some(s_off) = (block.sys_offset as usize).checked_sub(self.base)
                && let Some(s_slice) = self
                    .bytes
                    .get(s_off..s_off.saturating_add(block.sys_len as usize))
            {
                // Decoded minutes are kept with the index for later queries.
                let slot = self.idx.v6_sys_cache.get(b_idx);
                let cached = slot.and_then(|s| s.get()).map(|c| Arc::clone(&c.data));
                let sys_mins = cached.or_else(|| {
                    let decoded =
                        minute_v6::decode_v6_sys_block(s_slice, self.idx.day, block, &self.idx)?;
                    let byte_est = decoded
                        .iter()
                        .map(|m| {
                            std::mem::size_of::<minute_v6::V6DecodedSysMinute>()
                                + m.bands.len() * std::mem::size_of::<Band>()
                                + m.coverage.len() * 16
                                + m.programs.len() * 4
                        })
                        .sum::<usize>();
                    let minutes: Arc<[minute_v6::V6DecodedSysMinute]> =
                        Arc::from(decoded.into_boxed_slice());
                    if let Some(slot) = slot
                        && slot.get().is_none()
                        && let Some(entry) =
                            index::CachedDecodedSys::try_new(Arc::clone(&minutes), byte_est)
                    {
                        let _ = slot.set(entry);
                    }
                    Some(minutes)
                });
                let proc_mins = sys_mins
                    .as_ref()
                    .filter(|_| self.want_processes)
                    .and_then(|sm| {
                        let p_off = s_off.saturating_add(block.sys_len as usize);
                        let p_end = p_off.saturating_add(block.proc_len as usize);
                        minute_v6::decode_v6_proc_block(
                            self.bytes.get(p_off..p_end)?,
                            sm,
                            &self.idx,
                        )
                    });
                loaded = (b_idx, sys_mins, proc_mins);
            }
            *self.v6_cache.borrow_mut() = Some(loaded);
        }
        self.v6_cache.borrow()
    }

    /// What `f` gives of the system part of merged minute `i`.
    fn with_v6_sys_minute<R>(
        &self,
        i: usize,
        f: impl FnOnce(&minute_v6::V6DecodedSysMinute) -> R,
    ) -> Option<R> {
        let (b_idx, sub) = self.idx.v6_minute(i)?;
        let cache = self.ensure_v6_block(b_idx);
        let (_, sys, _) = cache.as_ref()?;
        sys.as_ref()?.get(sub).map(f)
    }

    pub(super) fn v6_minute_intervals_overlap(&self, i: usize, start: i64, end: i64) -> bool {
        self.with_v6_sys_minute(i, |m| m.coverage.iter().any(|&(a, b)| a < end && b > start))
            .unwrap_or(false)
    }

    pub(super) fn v6_table_minute(
        &self,
        i: usize,
        q: &mut TableQuery<'_>,
        day_map: &mut [u32],
        start: i64,
        end: i64,
    ) {
        let binning = q.binning();
        let added_rec = self.v6_table_minute_with(i, binning, start, end, |id, totals, bin| {
            q.add_indexed(id, &self.idx.ids, day_map, totals, bin);
            !q.exhausted
        });
        q.recorded += added_rec;
    }

    pub(super) fn v6_table_minute_with(
        &self,
        i: usize,
        binning: table::TableBinning,
        start: i64,
        end: i64,
        mut emit_row: impl FnMut(usize, Totals, usize) -> bool,
    ) -> i64 {
        let Some((b_idx, sub)) = self.idx.v6_minute(i) else {
            return 0;
        };
        let cache = self.ensure_v6_block(b_idx);
        let Some((_, Some(sys_list), proc_opt)) = cache.as_ref() else {
            return 0;
        };
        let Some(sm) = sys_list.get(sub) else {
            return 0;
        };
        let empty_rows: &[(usize, minute_v6::V6MinuteProcess)] = &[];
        let rows = proc_opt
            .as_ref()
            .and_then(|pl| pl.get(sub))
            .map_or(empty_rows, |pm| pm.rows.as_slice());

        let recorded: i64 = sm.coverage.iter().map(|(a, b)| b - a).sum();
        if recorded <= 0 {
            return 0;
        }
        // A whole minute within one trend bin is added as it is.
        if sm.ts >= start
            && sm.ts + MINUTE_MS <= end
            && binning.bin(sm.ts) == binning.bin(sm.ts + MINUTE_MS - 1)
        {
            let bin = binning.bin(sm.ts);
            for &(id, p) in rows {
                if !emit_row(id, p.totals, bin) {
                    return recorded;
                }
            }
            return recorded;
        }

        let mut added_recorded = 0i64;
        let mut covered = 0;
        for &(a, b) in &sm.coverage {
            let mut t = a.max(start);
            let finish = b.min(end);
            while t < finish {
                let bin = binning.bin(t);
                let next = binning.bin_end(bin, finish);
                let offset = covered + t - a;
                added_recorded += next - t;
                for &(id, p) in rows {
                    let totals = minute::minute_part(p.totals, recorded, offset, next - t);
                    if totals.seen > 0 && !emit_row(id, totals, bin) {
                        return added_recorded;
                    }
                }
                t = next;
            }
            covered += b - a;
        }
        added_recorded
    }

    fn bytes(&self, i: usize) -> Option<&[u8]> {
        self.bytes
            .get((self.idx.frames.get(i)?.1 as usize).checked_sub(self.base)?..)
    }
    fn stored(&self, i: usize) -> Option<Stored<'_>> {
        let (tag, payload) = next_packet(self.bytes(i)?)?;
        let f = Stored::parse(payload)?;
        (tag == FRAME
            && f.ts.div_euclid(DAY_MS) == self.idx.day
            && f.ts.rem_euclid(DAY_MS) == i64::from(self.idx.frames.get(i)?.0)
            && f.values.len() <= self.idx.catalog.bytes)
            .then_some(f)
    }
    pub(super) fn metrics(&self, f: &Stored<'_>) -> Option<Vec<(usize, Metrics)>> {
        let single;
        let raw = if let Some(path) = &self.proc_path {
            single = read_slice(path, f.offset, f.len)?;
            &single[..]
        } else {
            let offset = usize::try_from(f.offset.checked_sub(self.proc_base)?).ok()?;
            self.proc.get(offset..offset.checked_add(f.len)?)?
        };
        let mut rows = Vec::new();
        decode_rows(raw, |id, m| rows.push((id, m)))?;
        rows.iter()
            .all(|(id, _)| *id < self.idx.ids.len())
            .then_some(rows)
    }

    pub(super) fn v5_metrics(&self, i: usize) -> Vec<(usize, Metrics)> {
        self.with_v5_frame(i, |f| f.processes.clone())
            .unwrap_or_default()
    }

    /// Visits the frames in the range with the values of channels `want`
    /// (catalog numbers; `usize::MAX` or past the catalog: `-inf`), in
    /// that order. Keeps the wanted channels of settled chunks it decodes
    /// (`index::V5DecodedSysChunk`).
    /// The first and last chunks of a v5 day the range has frames in.
    fn v5_chunk_span(&self) -> Option<std::ops::RangeInclusive<usize>> {
        if self.range.is_empty() || self.idx.version != VERSION {
            return None;
        }
        let (first, _) = self.idx.v5_chunk_of_frame(self.range.start)?;
        let (last, _) = self.idx.v5_chunk_of_frame(self.range.end - 1)?;
        Some(first..=last)
    }

    /// The `.hist` bytes of `chunk`.
    fn v5_hist(&self, chunk: &v5::V5ChunkRef) -> Option<&[u8]> {
        let off = (chunk.hist_offset as usize).checked_sub(self.base)?;
        let len = (chunk.hist_end as usize).checked_sub(chunk.hist_offset as usize)?;
        self.bytes.get(off..off.checked_add(len)?)
    }

    /// The frames of the range in `chunk`, numbered within it.
    fn v5_local(&self, chunk: &v5::V5ChunkRef) -> std::ops::Range<usize> {
        let first = chunk.first_frame as usize;
        let end = self.range.end.saturating_sub(first);
        self.range.start.saturating_sub(first)..end.min(usize::from(chunk.count))
    }

    pub(super) fn visit_v5_system_frames(
        &self,
        want: &[usize],
        cache_frames: bool,
        mut visit: impl FnMut(i64, &[f64]),
    ) {
        let Some(chunks) = self.v5_chunk_span() else {
            return;
        };
        let want = self.idx.sys_columns(want);
        let plan = v5::ChannelPlan::build(&self.idx.catalog);
        let mut pred = v5::ChunkPredictor::default();
        let mut sys_dec = lz::CausalLzDecoder::default();
        let mut scratch = index::SysRowScratch::default();
        for c_idx in chunks {
            let Some(chunk) = self.idx.v5_chunks.get(c_idx) else {
                continue;
            };
            let local = self.v5_local(chunk);
            let (lo, hi) = (local.start, local.end);
            let slot = self.idx.v5_sys_cache.get(c_idx);
            let kept = slot.and_then(|s| index::cached_sys_chunk(s, chunk));
            if let Some(cached) = &kept
                && cached.data.visit(local, &want, &mut scratch, &mut visit)
            {
                continue;
            }
            let Some(h_slice) = self.v5_hist(chunk) else {
                continue;
            };
            let row = &mut scratch.row;
            let project = |vals: &[f64], row: &mut Vec<f64>| {
                row.clear();
                row.extend(
                    want.iter()
                        .map(|&j| vals.get(j).copied().unwrap_or(f64::NEG_INFINITY)),
                );
            };
            let cols = slot.filter(|_| cache_frames).and_then(|_| {
                index::cached_sys_columns(kept.as_ref().map(|d| &d.data.cols[..]), &want)
            });
            let Some((slot, cols)) = slot.zip(cols) else {
                let _ = v5::visit_v5_chunk_sys_frames(
                    h_slice,
                    &plan,
                    &mut pred,
                    &mut sys_dec,
                    lo..hi,
                    &mut |ts: i64, vals: &[f64]| {
                        project(vals, row);
                        visit(ts, row);
                    },
                );
                continue;
            };
            // Settled: decode every frame and keep the wanted channels.
            let n_frames = usize::from(chunk.count);
            let mut ts_vec = Vec::with_capacity(n_frames);
            let mut vals_vec = Vec::with_capacity(n_frames * cols.len());
            let ok = v5::visit_v5_chunk_sys_frames(
                h_slice,
                &plan,
                &mut pred,
                &mut sys_dec,
                0..n_frames,
                &mut |ts: i64, vals: &[f64]| {
                    let k = ts_vec.len();
                    ts_vec.push(ts);
                    vals_vec.extend(
                        cols.iter()
                            .map(|&j| vals.get(j).copied().unwrap_or(f64::NEG_INFINITY)),
                    );
                    if (lo..hi).contains(&k) {
                        project(vals, row);
                        visit(ts, row);
                    }
                },
            )
            .is_some();
            if ok && ts_vec.len() == n_frames {
                let byte_est = (ts_vec.len() + vals_vec.len() + cols.len()) * 8 + 64;
                if let Some(entry) = index::CachedDecodedSys::try_new(
                    index::V5DecodedSysChunk {
                        ts: ts_vec.into_boxed_slice(),
                        cols: cols.into_boxed_slice(),
                        values: vals_vec.into_boxed_slice(),
                        hist_offset: chunk.hist_offset,
                        hist_end: chunk.hist_end,
                    },
                    byte_est,
                ) {
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(entry);
                }
            }
        }
    }

    pub(super) fn visit_v6_system_minutes(&self, mut visit: impl FnMut(i64, &[Band])) {
        for i in self.range.clone() {
            self.with_v6_sys_minute(i, |m| visit(m.ts, &m.bands));
        }
    }

    pub(super) fn visit_v5_table_frames(
        &self,
        mut visit: impl FnMut(i64, i64, &[(usize, Metrics)]) -> bool,
    ) {
        let Some(chunks) = self.v5_chunk_span() else {
            return;
        };
        let mut pred = v5::ChunkPredictor::default();
        let mut proc_dec = lz::CausalLzDecoder::default();
        let mut rows_buf = Vec::new();
        let mut keep_going = true;
        let mut open_proc: Option<File> = None;
        for c_idx in chunks {
            if !keep_going {
                break;
            }
            let Some(chunk) = self.idx.v5_chunks.get(c_idx) else {
                continue;
            };
            let Some(h_slice) = self.v5_hist(chunk) else {
                continue;
            };
            let mut owned_proc = None;
            let p_slice = self.v5_chunk_proc_bytes(chunk, &mut owned_proc, &mut open_proc);
            let _ = v5::visit_v5_chunk_proc_frames(
                h_slice,
                p_slice,
                &self.idx,
                &mut pred,
                &mut proc_dec,
                &mut rows_buf,
                self.v5_local(chunk),
                |ts, span, rows| {
                    if keep_going && !visit(ts, span, rows) {
                        keep_going = false;
                    }
                },
            );
        }
    }

    /// The program counts recorded with frame (or minute) `i`.
    fn programs(&self, i: usize) -> (Vec<ProgramCount>, u32) {
        let named = |list: &[(u16, u16)], total: u32| {
            let list = list
                .iter()
                .filter_map(|&(pid, cnt)| {
                    Some(ProgramCount {
                        name: self.idx.programs.get(usize::from(pid))?.clone(),
                        count: u32::from(cnt),
                    })
                })
                .collect();
            (list, total)
        };
        if self.idx.version == VERSION {
            return self
                .with_v5_frame(i, |f| named(&f.programs, f.program_count))
                .unwrap_or_default();
        }
        if self.idx.version == MINUTE_VERSION {
            return self
                .with_v6_sys_minute(i, |m| named(&m.programs, m.program_count))
                .unwrap_or_default();
        }
        self.programs_packet(i)
            .and_then(|p| decode_programs(p, &self.idx.programs))
            .unwrap_or_default()
    }
    pub(super) fn programs_packet(&self, i: usize) -> Option<&[u8]> {
        let bytes = self.bytes(i)?;
        let (_, first) = next_packet(bytes)?;
        let (tag, p) = next_packet(bytes.get(5 + first.len()..)?)?;
        (tag == PROGRAMS).then_some(p)
    }
    pub(super) fn minute(&self, i: usize) -> Option<Minute<'_>> {
        let (tag, p) = next_packet(self.bytes(i)?)?;
        let m = Minute::parse(p, self.idx.day)?;
        (tag == minute::MINUTE && m.ts.rem_euclid(DAY_MS) == i64::from(self.idx.frames.get(i)?.0))
            .then_some(m)
    }
    pub(super) fn row(&self, i: usize) -> Option<Reading<'_>> {
        match self.idx.version {
            VERSION => self.with_v5_frame(i, |f| Reading::V5 {
                ts: f.ts,
                span: f.span,
                values: f.values.clone(),
            }),
            MINUTE_VERSION => {
                self.with_v6_sys_minute(i, |m| Reading::Minute(m.ts, m.bands.clone()))
            }
            V4_VERSION => {
                let m = self.minute(i)?;
                Some(Reading::Minute(m.ts, m.bands(self.idx.catalog.rows.len())?))
            }
            _ => Some(Reading::New(self.stored(i)?, &self.idx.catalog)),
        }
    }
    fn processes(&self, i: usize) -> Vec<FrameProcess> {
        let adapters = adapter_ids(&self.idx.catalog);
        match self.idx.version {
            VERSION => self
                .v5_metrics(i)
                .into_iter()
                .map(|(j, m)| m.process(&self.idx.ids[j], &adapters))
                .collect(),
            MINUTE_VERSION => {
                let Some((b_idx, sub)) = self.idx.v6_minute(i) else {
                    return Vec::new();
                };
                let cache = self.ensure_v6_block(b_idx);
                cache
                    .as_ref()
                    .and_then(|(_, _, proc_opt)| proc_opt.as_ref()?.get(sub))
                    .map(|pm| {
                        pm.rows
                            .iter()
                            .map(|&(id, p)| p.metrics().process(&self.idx.ids[id], &adapters))
                            .collect()
                    })
                    .unwrap_or_default()
            }
            V4_VERSION => self
                .minute(i)
                .map(|m| m.processes(&self.idx))
                .unwrap_or_default(),
            _ => self
                .stored(i)
                .and_then(|f| self.metrics(&f))
                .unwrap_or_default()
                .into_iter()
                .map(|(j, m)| m.process(&self.idx.ids[j], &adapters))
                .collect(),
        }
    }
}

pub(super) enum Reading<'a> {
    Minute(i64, Vec<Band>),
    V5 {
        ts: i64,
        span: i64,
        values: Vec<f64>,
    },
    New(Stored<'a>, &'a Catalog),
}
impl Reading<'_> {
    pub(super) fn ts(&self) -> i64 {
        match self {
            Self::Minute(ts, _) => *ts,
            Self::V5 { ts, .. } => *ts,
            Self::New(f, _) => f.ts,
        }
    }
    pub(super) fn span(&self) -> i64 {
        match self {
            Self::Minute(_, _) => MINUTE_MS,
            Self::V5 { span, .. } => *span,
            Self::New(f, _) => f.span,
        }
    }
    pub(super) fn get(&self, i: usize) -> f64 {
        match self {
            Self::Minute(_, bands) => bands.get(i).map_or(f64::NEG_INFINITY, Band::value),
            Self::V5 { values, .. } => values.get(i).copied().unwrap_or(f64::NEG_INFINITY),
            Self::New(f, c) => f.value(i, c),
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static V5_CHUNK_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn frame(dir: &Path, ts: i64) -> Option<HistoryFrame> {
    let _read = publication::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let lo = ts.saturating_sub(60_000);
    let hi = ts.saturating_add(60_000);
    let mut days_open: Vec<DayRead> = Vec::new();
    let mut candidates: Vec<(u64, usize, usize, usize)> = Vec::new();
    let mut seq = 0usize;
    for entry in day_entries_in(dir, lo.div_euclid(DAY_MS), hi.div_euclid(DAY_MS)) {
        let Some(idx) = index_entry(&entry) else {
            continue;
        };
        let Some(d) = DayRead::open(&entry.path, entry.day, idx, lo, hi, true) else {
            continue;
        };
        let d_slot = days_open.len();
        for i in d.range.clone() {
            let Some(ms) = d.idx.frame_day_ms(i) else {
                continue;
            };
            let f_ts = d.idx.day * DAY_MS + i64::from(ms);
            let diff = f_ts.abs_diff(ts);
            if diff <= 60_000 {
                candidates.push((diff, seq, d_slot, i));
                seq += 1;
            }
        }
        days_open.push(d);
    }
    // Nearest first (by the index's times, earlier days first on a tie), so
    // that only the frame returned is decoded.
    candidates.sort_unstable_by_key(|&(diff, s, _, _)| (diff, s));
    for &(_diff, _s, d_slot, i) in &candidates {
        let d = &days_open[d_slot];
        let Some(row) = d.row(i) else { continue };
        let (programs, program_count) = d.programs(i);
        return Some(HistoryFrame {
            ts: row.ts(),
            span: row.span(),
            system: d
                .idx
                .catalog
                .rows
                .iter()
                .enumerate()
                .filter_map(|(j, c)| {
                    let v = row.get(j);
                    (v != f64::NEG_INFINITY).then(|| (c.key.clone(), finite(v)))
                })
                .collect(),
            processes: d.processes(i),
            programs,
            program_count,
        });
    }
    None
}

pub fn range(dir: &Path) -> Option<(i64, i64)> {
    let _read = publication::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let days = days(dir);
    let edge = |day: &i64| index(&day_path(dir, *day));
    Some((
        days.iter().find_map(|d| edge(d)?.first.map(|s| s.ts))?,
        days.iter()
            .rev()
            .find_map(|d| edge(d)?.last.map(|s| s.ts))?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn frames_keep_program_counts_of_every_process_in_their_last_sample() {
        let dir = temp_dir("programs");
        let day = 20_737;
        let base = day * DAY_MS;
        let path = day_path(&dir, day);
        let mut processes = Vec::new();
        let mut pid = 100;
        let mut add = |name: &str, n: u32| {
            for _ in 0..n {
                pid += 1;
                processes.push(proc(pid, name, 0., 1024));
            }
        };
        // Two spellings are one program, under the first seen.
        add("svchost.exe", 5);
        add("Chrome.exe", 3);
        add("chrome.exe", 2);
        for name in [
            "i.exe", "b.exe", "a.exe", "h.exe", "c.exe", "g.exe", "d.exe", "f.exe", "e.exe",
        ] {
            add(name, 1);
        }
        let mut rec = HistoryRecorder::new(dir.clone());
        // Only the frame's last sample counts.
        rec.record(&snapshot(base, 1., vec![proc(1, "early.exe", 0., 1024)]));
        rec.record(&snapshot(base + 1000, 1., processes.clone()));
        rec.record(&snapshot(base + FRAME_MS, 1., processes[..5].to_vec()));
        rec.record(&snapshot(base + 2 * FRAME_MS, 1., Vec::new()));
        drop(rec);
        let counts = |list: &[(&str, u32)]| {
            list.iter()
                .map(|&(name, count)| ProgramCount {
                    name: name.into(),
                    count,
                })
                .collect::<Vec<_>>()
        };
        let check = |dir: &Path| {
            let first = frame(dir, base).unwrap();
            assert_eq!(first.program_count, 11);
            assert_eq!(
                first.programs,
                counts(&[
                    ("Chrome.exe", 5),
                    ("svchost.exe", 5),
                    ("a.exe", 1),
                    ("b.exe", 1),
                    ("c.exe", 1),
                    ("d.exe", 1),
                    ("e.exe", 1),
                    ("f.exe", 1),
                ])
            );
            let second = frame(dir, base + FRAME_MS).unwrap();
            assert_eq!(second.programs, counts(&[("svchost.exe", 5)]));
            let json = serde_json::to_value(&second).unwrap();
            assert_eq!(json["programCount"], 1);
            assert_eq!(
                json["programs"],
                serde_json::json!([{"name": "svchost.exe", "count": 5}])
            );
            let empty = frame(dir, base + 2 * FRAME_MS).unwrap();
            assert!(empty.programs.is_empty());
            assert_eq!(empty.program_count, 0);
        };
        check(&dir);
        // Recording on in the same day keeps the dictionary.
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.record(&snapshot(
            base + 3 * FRAME_MS,
            1.,
            vec![
                proc(9, "SVCHOST.EXE", 0., 1024),
                proc(10, "new.exe", 0., 1024),
            ],
        ));
        rec.record(&snapshot(base + 4 * FRAME_MS, 1., Vec::new()));
        drop(rec);
        let later = counts(&[("new.exe", 1), ("svchost.exe", 1)]);
        assert_eq!(frame(&dir, base + 3 * FRAME_MS).unwrap().programs, later);
        // The checkpoints hold the dictionary but not the counts of every
        // frame, whose runs they mark; read through them and without them.
        let mut tags = Vec::new();
        let idx_bytes = fs::read(path.with_extension("idx")).unwrap();
        assert!(idx_bytes.starts_with(v5::V5_IDX_MAGIC));
        let mut outer = &idx_bytes[5..];
        while let Some((otag, p, step)) = v5::next_v5_packet(outer) {
            outer = &outer[step..];
            let body = p.get(8..).unwrap_or_default();
            let inflated;
            let mut inner: &[u8] = if otag == 2 {
                inflated = lz::deflate_decompress_bounded(body, v5::MAX_IDX_BLOCK_BYTES).unwrap();
                &inflated
            } else {
                body
            };
            while let Some((tag, _, istep)) = v5::next_v5_packet(inner) {
                inner = &inner[istep..];
                tags.push(tag);
            }
        }
        assert!(tags.contains(&v5::V5_PROGRAM) && tags.contains(&9));
        assert!(!tags.contains(&PROGRAMS));
        forget(&dir);
        check(&dir);
        let through = index(&path).unwrap().process_bytes;
        fs::remove_file(path.with_extension("idx")).unwrap();
        forget(&dir);
        check(&dir);
        assert_eq!(index(&path).unwrap().process_bytes, through);
        // A merged minute keeps the counts of its last frame that had some.
        minute::merge(&dir, day, 0).unwrap();
        forget(&dir);
        let merged = frame(&dir, base).unwrap();
        assert_eq!((merged.programs, merged.program_count), (later, 2));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_moments_across_midnight() {
        let dir = temp_dir("midnight");
        let midnight = 20_738 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        // One sample per frame: 23:59:50, 23:59:55, 00:00:00, 00:00:05 (UTC).
        for i in -2..=2 {
            rec.record(&snapshot(
                midnight + i * 5_000,
                1.0,
                vec![proc(1, "a.exe", 1.0, 1 << 20)],
            ));
        }
        drop(rec);
        assert_eq!(days(&dir), vec![20_737, 20_738]);
        // The closest frame is in the other day's file.
        assert_eq!(frame(&dir, midnight - 2_000).unwrap().ts, midnight);
        assert_eq!(
            frame(&dir, midnight + 30_000).unwrap().ts,
            midnight + 10_000
        );
        assert_eq!(
            frame(&dir, midnight - 60_000).unwrap().ts,
            midnight - 10_000
        );
        assert!(frame(&dir, midnight + 70_001).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
