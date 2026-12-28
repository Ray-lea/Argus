//! Immutable columnar 128-point segment (`WatchSegment`) for Process Watch v2.

use super::{
    super::{
        WatchState,
        chunks::{CompactPoint, MetricField},
        store::Entry,
    },
    FLAG_CONTIG_SEQ, FLAG_SINGLE_RUN, FLAG_UNIFORM_STATE_PRESENT, FLAG_UNIFORM_TS, SEG_POINTS,
    columns::{
        decode_count_col, decode_mem_col, decode_pct_col, decode_rate_col, decode_runs,
        decode_seqs, decode_states_presents, decode_timestamps, encode_metric_column, parse_layout,
    },
    empty_entry, state_to_byte,
};
use crate::history::quant::{put_svar, put_uvar};

#[derive(Debug)]
pub(in crate::history::watch) struct WatchSegment {
    pub first_seq: u64,
    pub last_seq: u64,
    pub first_ts: i64,
    pub last_ts: i64,
    pub single_created: i64,
    pub single_pid: u32,
    pub count: u8,
    pub flags: u8,
    pub last_state: WatchState,
    pub data: Box<[u8]>,
}

impl WatchSegment {
    #[inline]
    pub(in crate::history::watch) fn len(&self) -> usize {
        usize::from(self.count)
    }

    #[inline]
    pub(in crate::history::watch) fn single_run(&self) -> Option<(u32, i64)> {
        (self.flags & FLAG_SINGLE_RUN != 0).then_some((self.single_pid, self.single_created))
    }

    /// Encodes `1..=128` canonical `Entry` items into a `WatchSegment`.
    #[cfg(test)]
    pub(in crate::history::watch) fn encode(entries: &[Entry]) -> Self {
        let mut scratch = Vec::with_capacity(1600);
        let mut col_scratch = Vec::with_capacity(1400);
        Self::encode_into(entries, &mut scratch, &mut col_scratch)
    }

    pub(in crate::history::watch) fn encode_into(
        entries: &[Entry],
        out: &mut Vec<u8>,
        col_buf: &mut Vec<u8>,
    ) -> Self {
        assert!(!entries.is_empty() && entries.len() <= SEG_POINTS);
        out.clear();
        col_buf.clear();
        let count = entries.len();
        let first = &entries[0];
        let last = &entries[count - 1];
        let first_seq = first.seq;
        let last_seq = last.seq;
        let first_ts = first.point.ts;
        let last_ts = last.point.ts;
        let last_state = last.point.state;

        let single_run = entries
            .iter()
            .all(|e| e.pid == first.pid && e.created == first.created);
        let contig_seq = entries
            .iter()
            .enumerate()
            .all(|(i, e)| e.seq == first_seq.wrapping_add(i as u64));
        let median_dt = if count > 1 {
            (last_ts - first_ts) / ((count - 1) as i64)
        } else {
            0
        };
        let uniform_ts = count <= 1
            || (last_ts - first_ts == median_dt * ((count - 1) as i64)
                && entries
                    .windows(2)
                    .all(|w| w[1].point.ts - w[0].point.ts == median_dt));
        let uniform_state_present = entries
            .iter()
            .all(|e| e.point.state == last_state && e.point.present == first.point.present);
        let common_present = if uniform_state_present {
            first.point.present
        } else {
            entries.iter().fold(0u16, |acc, e| acc | e.point.present)
        };

        let mut flags = 0u8;
        if single_run {
            flags |= FLAG_SINGLE_RUN;
        }
        if contig_seq {
            flags |= FLAG_CONTIG_SEQ;
        }
        if uniform_ts {
            flags |= FLAG_UNIFORM_TS;
        }
        if uniform_state_present {
            flags |= FLAG_UNIFORM_STATE_PRESENT;
        }

        // Fixed/varint segment prefix.
        out.push(flags);
        out.push((count - 1) as u8);
        out.push(state_to_byte(last_state));
        out.extend_from_slice(&common_present.to_le_bytes());
        put_uvar(out, first_seq);
        out.extend_from_slice(&first_ts.to_le_bytes());
        out.extend_from_slice(&last_ts.to_le_bytes());

        // Run identity section.
        if single_run {
            put_uvar(out, u64::from(first.pid));
            out.extend_from_slice(&first.created.to_le_bytes());
        } else {
            let mut runs = [(0u32, 0i64); SEG_POINTS];
            let mut num_runs = 0usize;
            let mut idxs = [0u8; SEG_POINTS];
            for (i, e) in entries.iter().enumerate() {
                let key = (e.pid, e.created);
                let pos = runs[..num_runs]
                    .iter()
                    .position(|&r| r == key)
                    .unwrap_or_else(|| {
                        let p = num_runs;
                        runs[num_runs] = key;
                        num_runs += 1;
                        p
                    });
                idxs[i] = pos as u8;
            }
            out.push((num_runs - 1) as u8);
            for &(pid, created) in &runs[..num_runs] {
                put_uvar(out, u64::from(pid));
                out.extend_from_slice(&created.to_le_bytes());
            }
            out.extend_from_slice(&idxs[..count]);
        }

        // Sequence section (only when non-contiguous).
        if !contig_seq {
            for w in entries.windows(2) {
                put_uvar(out, w[1].seq.saturating_sub(w[0].seq));
            }
        }

        // Timestamp section (`count - 2` residuals around `median_dt`; `last_ts` is exact in header).
        if !uniform_ts && count > 2 {
            for i in 1..count - 1 {
                let dt = entries[i].point.ts - entries[i - 1].point.ts;
                let r = dt - median_dt;
                if (-127..=127).contains(&r) {
                    out.push((r as i8) as u8);
                } else {
                    out.push(0x80);
                    put_svar(out, r);
                }
            }
        }

        // State & present section (only when non-uniform).
        if !uniform_state_present {
            let mut prev_present = common_present;
            for e in entries {
                let sb = state_to_byte(e.point.state);
                let same = e.point.present == prev_present;
                out.push(sb | (u8::from(same) << 3));
                if !same {
                    out.extend_from_slice(&e.point.present.to_le_bytes());
                    prev_present = e.point.present;
                }
            }
        }

        // Encode active metric columns into reused unbounded `col_buf` so lengths precede payloads.
        let active_cols = common_present.count_ones() as usize;
        if active_cols > 0 {
            let mut col_lens = [0usize; 15];
            let mut active_idx = 0usize;
            for bit in 0..15u16 {
                if common_present & (1 << bit) == 0 {
                    continue;
                }
                let start = col_buf.len();
                encode_metric_column(bit, entries, common_present, col_buf);
                col_lens[active_idx] = col_buf.len() - start;
                active_idx += 1;
            }
            for &len in &col_lens[..active_cols.saturating_sub(1)] {
                put_uvar(out, len as u64);
            }
            out.extend_from_slice(col_buf);
        }

        Self {
            first_seq,
            last_seq,
            first_ts,
            last_ts,
            single_created: if single_run { first.created } else { 0 },
            single_pid: if single_run { first.pid } else { 0 },
            count: count as u8,
            flags,
            last_state,
            data: out.as_slice().into(),
        }
    }

    /// Decodes only the sequence and timestamp columns (skipping all 15 metric columns,
    /// run tables, and state/presence columns) for `O(1)` front-segment boundary caching.
    pub(in crate::history::watch) fn decode_seqs_and_timestamps(
        &self,
        seqs: &mut [u64; SEG_POINTS],
        ts: &mut [i64; SEG_POINTS],
    ) -> bool {
        let count = self.len();
        if count == 0 || count > SEG_POINTS {
            return false;
        }
        if (self.flags & FLAG_CONTIG_SEQ != 0) && (self.flags & FLAG_UNIFORM_TS != 0) {
            for (i, slot) in seqs[..count].iter_mut().enumerate() {
                *slot = self.first_seq + i as u64;
            }
            ts[0] = self.first_ts;
            if count > 1 {
                let median_dt = (self.last_ts - self.first_ts) / ((count - 1) as i64);
                for (i, slot) in ts.iter_mut().enumerate().take(count - 1).skip(1) {
                    *slot = self.first_ts + median_dt * (i as i64);
                }
                ts[count - 1] = self.last_ts;
            }
            return true;
        }
        let Some(layout) = parse_layout(&self.data) else {
            return false;
        };
        decode_seqs(&self.data, &layout, seqs).is_some()
            && decode_timestamps(&self.data, &layout, ts).is_some()
    }

    /// Validates raw `WSEG` payload bytes and constructs a `WatchSegment` without decoding
    /// all 15 metric columns (lazy O(1) per-segment open!).
    pub(in crate::history::watch) fn from_validated_bytes(bytes: &[u8]) -> Option<Self> {
        let layout = parse_layout(bytes)?;
        // Also validate timestamp monotonicity if `!FLAG_UNIFORM_TS`.
        let mut ts_buf = [0i64; SEG_POINTS];
        decode_timestamps(bytes, &layout, &mut ts_buf)?;
        // Validate state/present invariants if `!FLAG_UNIFORM_STATE_PRESENT`.
        if layout.flags & FLAG_UNIFORM_STATE_PRESENT == 0 {
            let mut states = [WatchState::Recording; SEG_POINTS];
            let mut presents = [0u16; SEG_POINTS];
            decode_states_presents(bytes, &layout, &mut states, &mut presents)?;
        }
        let (single_pid, single_created) = layout.single_run.unwrap_or((0, 0));
        Some(Self {
            first_seq: layout.first_seq,
            last_seq: layout.last_seq,
            first_ts: layout.first_ts,
            last_ts: layout.last_ts,
            single_created,
            single_pid,
            count: layout.count as u8,
            flags: layout.flags,
            last_state: layout.last_state,
            data: bytes.into(),
        })
    }

    /// Decodes all entries in `[start_offset .. count]` onto a stack array (`0` heap allocations!).
    /// Returns the number of entries written to `out[0..n]`.
    pub(in crate::history::watch) fn decode_entries_into(
        &self,
        start_offset: usize,
        out: &mut [Entry; SEG_POINTS],
    ) -> usize {
        let count = self.len();
        if start_offset >= count {
            return 0;
        }
        let Some(layout) = parse_layout(&self.data) else {
            return 0;
        };
        let mut seqs = [0u64; SEG_POINTS];
        let mut pids = [0u32; SEG_POINTS];
        let mut createds = [0i64; SEG_POINTS];
        let mut ts = [0i64; SEG_POINTS];
        let mut states = [WatchState::Recording; SEG_POINTS];
        let mut presents = [0u16; SEG_POINTS];

        if decode_seqs(&self.data, &layout, &mut seqs).is_none()
            || decode_runs(&self.data, &layout, &mut pids, &mut createds).is_none()
            || decode_timestamps(&self.data, &layout, &mut ts).is_none()
            || decode_states_presents(&self.data, &layout, &mut states, &mut presents).is_none()
        {
            return 0;
        }

        let mut mem = [0u64; SEG_POINTS];
        let mut commit = [0u64; SEG_POINTS];
        let mut ws = [0u64; SEG_POINTS];
        let mut cpu = [0.0f32; SEG_POINTS];
        let mut gpu = [0.0f32; SEG_POINTS];
        let mut npu = [0.0f32; SEG_POINTS];
        let mut gpu_mem = [0u64; SEG_POINTS];
        let mut disk_r = [0u64; SEG_POINTS];
        let mut disk_w = [0u64; SEG_POINTS];
        let mut io_r = [0u64; SEG_POINTS];
        let mut io_w = [0u64; SEG_POINTS];
        let mut net_rx = [0u64; SEG_POINTS];
        let mut net_tx = [0u64; SEG_POINTS];
        let mut threads = [0u32; SEG_POINTS];
        let mut handles = [0u32; SEG_POINTS];

        let zero_anchor = [0u64; SEG_POINTS];
        let has_col = |bit: u16| layout.common_present & (1 << bit) != 0;
        let slice_of = |bit: usize| -> &[u8] {
            let (s, e) = layout.col_ranges[bit];
            &self.data[usize::from(s)..usize::from(e)]
        };

        if has_col(0)
            && decode_mem_col(slice_of(0), 0, &presents[..count], &zero_anchor, &mut mem).is_none()
        {
            return 0;
        }
        let anchor_ref = if has_col(0) { &mem } else { &zero_anchor };
        if has_col(1)
            && decode_mem_col(slice_of(1), 1, &presents[..count], anchor_ref, &mut commit).is_none()
        {
            return 0;
        }
        if has_col(2)
            && decode_mem_col(slice_of(2), 2, &presents[..count], anchor_ref, &mut ws).is_none()
        {
            return 0;
        }
        if has_col(3) && decode_pct_col(slice_of(3), 3, &presents[..count], &mut cpu).is_none() {
            return 0;
        }
        if has_col(4) && decode_pct_col(slice_of(4), 4, &presents[..count], &mut gpu).is_none() {
            return 0;
        }
        if has_col(14) && decode_pct_col(slice_of(14), 14, &presents[..count], &mut npu).is_none() {
            return 0;
        }
        if has_col(5)
            && decode_mem_col(
                slice_of(5),
                5,
                &presents[..count],
                &zero_anchor,
                &mut gpu_mem,
            )
            .is_none()
        {
            return 0;
        }
        if has_col(6) && decode_rate_col(slice_of(6), 6, &presents[..count], &mut disk_r).is_none()
        {
            return 0;
        }
        if has_col(7) && decode_rate_col(slice_of(7), 7, &presents[..count], &mut disk_w).is_none()
        {
            return 0;
        }
        if has_col(8) && decode_rate_col(slice_of(8), 8, &presents[..count], &mut io_r).is_none() {
            return 0;
        }
        if has_col(9) && decode_rate_col(slice_of(9), 9, &presents[..count], &mut io_w).is_none() {
            return 0;
        }
        if has_col(10)
            && decode_rate_col(slice_of(10), 10, &presents[..count], &mut net_rx).is_none()
        {
            return 0;
        }
        if has_col(11)
            && decode_rate_col(slice_of(11), 11, &presents[..count], &mut net_tx).is_none()
        {
            return 0;
        }
        if has_col(12)
            && decode_count_col(slice_of(12), 12, &presents[..count], &mut threads).is_none()
        {
            return 0;
        }
        if has_col(13)
            && decode_count_col(slice_of(13), 13, &presents[..count], &mut handles).is_none()
        {
            return 0;
        }

        let n = count - start_offset;
        for (idx, slot) in out.iter_mut().enumerate().take(n) {
            let i = start_offset + idx;
            *slot = Entry {
                seq: seqs[i],
                created: createds[i],
                pid: pids[i],
                point: CompactPoint {
                    ts: ts[i],
                    memory: mem[i],
                    commit: commit[i],
                    working_set: ws[i],
                    gpu_memory: gpu_mem[i],
                    disk_read: disk_r[i],
                    disk_write: disk_w[i],
                    io_read: io_r[i],
                    io_write: io_w[i],
                    net_received: net_rx[i],
                    net_sent: net_tx[i],
                    cpu: cpu[i],
                    gpu: gpu[i],
                    npu: npu[i],
                    threads: threads[i],
                    handles: handles[i],
                    present: presents[i],
                    state: states[i],
                },
            };
        }
        n
    }

    /// Decodes a single `Entry` at `offset` (`0..count`) using only stack memory (`0` heap allocs).
    pub(in crate::history::watch) fn entry_at(&self, offset: usize) -> Option<Entry> {
        if offset >= self.len() {
            return None;
        }
        let mut buf = std::array::from_fn(|_| empty_entry());
        let n = self.decode_entries_into(0, &mut buf);
        (offset < n).then(|| buf[offset])
    }

    /// Selective columnar visitor for `query_series`: decodes ONLY timestamps, states/presents,
    /// and the requested `fields` (`MetricField`s) for points matching `target_run` in `[start_offset..count]`.
    pub(in crate::history::watch) fn visit_run_series(
        &self,
        start_offset: usize,
        target_run: (u32, i64),
        fields: &[Option<MetricField>],
        mut on_point: impl FnMut(i64, WatchState, bool, &[Option<f64>]) -> bool,
    ) -> bool {
        if let Some(sr) = self.single_run()
            && sr != target_run
        {
            return true;
        }
        let count = self.len();
        if start_offset >= count {
            return true;
        }
        let Some(layout) = parse_layout(&self.data) else {
            return true;
        };
        let mut pids = [0u32; SEG_POINTS];
        let mut createds = [0i64; SEG_POINTS];
        if layout.single_run.is_none() {
            if decode_runs(&self.data, &layout, &mut pids, &mut createds).is_none() {
                return true;
            }
            let any_match = (start_offset..count).any(|i| (pids[i], createds[i]) == target_run);
            if !any_match {
                return true;
            }
        }

        let mut ts = [0i64; SEG_POINTS];
        let mut states = [WatchState::Recording; SEG_POINTS];
        let mut presents = [0u16; SEG_POINTS];
        if decode_timestamps(&self.data, &layout, &mut ts).is_none()
            || decode_states_presents(&self.data, &layout, &mut states, &mut presents).is_none()
        {
            return true;
        }

        // Determine the bitmask of columns we actually need to decode.
        let mut wanted_mask = 0u16;
        for f in fields.iter().flatten() {
            wanted_mask |= 1u16 << (*f as u16);
        }
        wanted_mask &= layout.common_present;
        let need_mem_anchor =
            (wanted_mask & ((1 << 1) | (1 << 2)) != 0) && (layout.common_present & 1 != 0);

        let mut decoded_cols = [[0.0f64; SEG_POINTS]; 15];
        let mut mem_u64 = [0u64; SEG_POINTS];
        let zero_anchor = [0u64; SEG_POINTS];
        let slice_of = |bit: usize| -> &[u8] {
            let (s, e) = layout.col_ranges[bit];
            &self.data[usize::from(s)..usize::from(e)]
        };

        if (wanted_mask & 1 != 0) || need_mem_anchor {
            if decode_mem_col(
                slice_of(0),
                0,
                &presents[..count],
                &zero_anchor,
                &mut mem_u64,
            )
            .is_none()
            {
                return true;
            }
            if wanted_mask & 1 != 0 {
                for i in start_offset..count {
                    decoded_cols[0][i] = mem_u64[i] as f64;
                }
            }
        }
        let anchor_ref = if layout.common_present & 1 != 0 {
            &mem_u64
        } else {
            &zero_anchor
        };

        for bit in 1..15usize {
            if wanted_mask & (1 << bit) == 0 {
                continue;
            }
            match bit {
                1 | 2 => {
                    let mut tmp = [0u64; SEG_POINTS];
                    if decode_mem_col(
                        slice_of(bit),
                        bit as u16,
                        &presents[..count],
                        anchor_ref,
                        &mut tmp,
                    )
                    .is_none()
                    {
                        return true;
                    }
                    for i in start_offset..count {
                        decoded_cols[bit][i] = tmp[i] as f64;
                    }
                }
                5 => {
                    let mut tmp = [0u64; SEG_POINTS];
                    if decode_mem_col(slice_of(5), 5, &presents[..count], &zero_anchor, &mut tmp)
                        .is_none()
                    {
                        return true;
                    }
                    for i in start_offset..count {
                        decoded_cols[5][i] = tmp[i] as f64;
                    }
                }
                3 | 4 | 14 => {
                    let mut tmp = [0.0f32; SEG_POINTS];
                    if decode_pct_col(slice_of(bit), bit as u16, &presents[..count], &mut tmp)
                        .is_none()
                    {
                        return true;
                    }
                    for i in start_offset..count {
                        decoded_cols[bit][i] = f64::from(tmp[i]);
                    }
                }
                6..=11 => {
                    let mut tmp = [0u64; SEG_POINTS];
                    if decode_rate_col(slice_of(bit), bit as u16, &presents[..count], &mut tmp)
                        .is_none()
                    {
                        return true;
                    }
                    for i in start_offset..count {
                        decoded_cols[bit][i] = tmp[i] as f64;
                    }
                }
                12 | 13 => {
                    let mut tmp = [0u32; SEG_POINTS];
                    if decode_count_col(slice_of(bit), bit as u16, &presents[..count], &mut tmp)
                        .is_none()
                    {
                        return true;
                    }
                    for i in start_offset..count {
                        decoded_cols[bit][i] = f64::from(tmp[i]);
                    }
                }
                _ => unreachable!(),
            }
        }

        let mut vals_buf = [None; 32];
        let n_keys = fields.len();
        for i in start_offset..count {
            if layout.single_run.is_none() && (pids[i], createds[i]) != target_run {
                continue;
            }
            let pres = presents[i];
            let has_any = pres != 0;
            if has_any {
                for (k, field_opt) in fields.iter().enumerate() {
                    vals_buf[k] = field_opt.and_then(|f| {
                        let bit = f as usize;
                        (pres & (1 << bit) != 0).then_some(decoded_cols[bit][i])
                    });
                }
            }
            if !on_point(ts[i], states[i], has_any, &vals_buf[..n_keys]) {
                return false;
            }
        }
        true
    }
}
