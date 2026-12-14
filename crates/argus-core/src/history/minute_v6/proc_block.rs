//! The process plane of a block (`proc_blob`): per minute, the processes
//! present (roster), which of them changed since their previous minute, and
//! the changed values, coded against the previous ones in five sub-planes.
use super::canonical::canonicalize_v6_minute_proc;
use super::*;

fn encode_v6_gpu_shares(shares: &GpuShares, out: &mut Vec<u8>) {
    let items: Vec<(u16, f64)> = shares.iter().collect();
    put_uvar(out, items.len() as u64);
    for (ch, sum) in items {
        put_uvar(out, u64::from(ch));
        put_roll_sum(out, sum);
    }
    put_roll_sum(out, shares.untold);
}

fn decode_v6_gpu_shares(raw: &mut &[u8]) -> Option<GpuShares> {
    let n = usize::try_from(get_uvar(raw)?).ok()?;
    if n > SHARE_ADAPTERS {
        return None;
    }
    let mut s = GpuShares::default();
    for _ in 0..n {
        let ch = u16::try_from(get_uvar(raw)?).ok()?;
        if s.iter().any(|(known, _)| known == ch) {
            return None;
        }
        let sum = get_roll_sum(raw)?;
        if sum < 0.0 {
            return None;
        }
        s.add(ch, sum);
    }
    let untold = get_roll_sum(raw)?;
    if untold < 0.0 {
        return None;
    }
    s.untold = untold;
    Some(s)
}

/// A process's previous minute in the block, which its next minute is
/// coded against: times as offsets from that minute's start.
#[derive(Clone, Copy)]
struct PrevV6Proc {
    first_off: i64,
    last_off: i64,
    mp: V6MinuteProcess,
}

/// A quantized memory size, or the anchor that stands for none.
fn mem_anchor(q: u32) -> u32 {
    if q == 0 { PROC_MEM_ZERO_ANCHOR } else { q }
}

/// The previous minute's quantized values that deltas start from (`0`:
/// none, coded against the value's anchor).
fn prev_mem_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(PROC_MEM_ZERO_ANCHOR, |s| {
        mem_anchor(quantize_mem_u64(s.mp.totals.mem))
    })
}

fn prev_gpu_mem_q(p: Option<PrevV6Proc>) -> u32 {
    p.and_then(|s| s.mp.totals.gpu_mem)
        .map_or(PROC_MEM_ZERO_ANCHOR, |gm| mem_anchor(quantize_mem_u64(gm)))
}

fn prev_cpu_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| {
        quantize_v6_pct(s.mp.totals.cpu / (s.mp.totals.seen.max(1) as f64))
    })
}

fn prev_cpu_max_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| quantize_v6_pct(s.mp.totals.cpu_max))
}

fn prev_gpu_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| {
        quantize_v6_pct(s.mp.totals.gpu / (s.mp.totals.seen.max(1) as f64))
    })
}

fn prev_io_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| {
        quantize_v6_proc_byte_rate_u32(s.mp.totals.io / (s.mp.totals.seen.max(1) as f64))
    })
}

fn prev_net_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| {
        if s.mp.totals.net.is_finite() && s.mp.totals.net_ms > 0 {
            quantize_v6_proc_net_rate_u32(s.mp.totals.net / (s.mp.totals.net_ms as f64))
        } else {
            0
        }
    })
}

fn prev_power_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| {
        if s.mp.totals.power_ms <= 0 {
            0
        } else {
            quantize_v6_proc_power(s.mp.totals.power / (s.mp.totals.power_ms as f64))
        }
    })
}

/// A disk rate of the previous minute: its total over `ms`.
fn prev_disk_q(total: Option<f64>, ms: i64) -> u32 {
    match total {
        Some(v) if ms > 0 => quantize_v6_proc_byte_rate_u32(v / ms as f64),
        _ => 0,
    }
}

fn prev_read_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| prev_disk_q(s.mp.totals.read, s.mp.read_ms))
}

fn prev_write_q(p: Option<PrevV6Proc>) -> u32 {
    p.map_or(0, |s| prev_disk_q(s.mp.totals.write, s.mp.write_ms))
}

#[inline]
fn opt_f64_same_bits(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.to_bits() == y.to_bits(),
        _ => false,
    }
}

fn same_v6_gpu_shares(a: &GpuShares, b: &GpuShares) -> bool {
    if a.untold.to_bits() != b.untold.to_bits() {
        return false;
    }
    let mut ia = a.iter();
    let mut ib = b.iter();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return true,
            (Some((ca, sa)), Some((cb, sb))) if ca == cb && sa.to_bits() == sb.to_bits() => {}
            _ => return false,
        }
    }
}

/// Whether a process's minute equals its previous one to the bit, at the
/// same offsets from its minute's start `cur_ts`: it is then left out.
fn same_v6_minute_proc(
    prev: &PrevV6Proc,
    cur_ts: i64,
    recorded: i64,
    cur: &V6MinuteProcess,
) -> bool {
    let (pt, ct) = (&prev.mp.totals, &cur.totals);
    (ct.first - cur_ts) == prev.first_off
        && (ct.last - cur_ts) == prev.last_off
        && (1..=recorded).contains(&ct.seen)
        && ct.last < cur_ts + MINUTE_MS
        && ct.seen == pt.seen
        && cur.read_ms == prev.mp.read_ms
        && cur.write_ms == prev.mp.write_ms
        && ct.mem == pt.mem
        && ct.mem_sum.to_bits() == pt.mem_sum.to_bits()
        && ct.gpu_mem == pt.gpu_mem
        && ct.threads == pt.threads
        && ct.handles == pt.handles
        && ct.cpu.to_bits() == pt.cpu.to_bits()
        && ct.cpu_max.to_bits() == pt.cpu_max.to_bits()
        && ct.gpu.to_bits() == pt.gpu.to_bits()
        && same_v6_gpu_shares(&ct.gpu_shares, &pt.gpu_shares)
        && ct.io.to_bits() == pt.io.to_bits()
        && ct.net.to_bits() == pt.net.to_bits()
        && ct.net_ms == pt.net_ms
        && opt_f64_same_bits(ct.read, pt.read)
        && opt_f64_same_bits(ct.write, pt.write)
        && ct.disk.to_bits() == pt.disk.to_bits()
        && ct.disk_ms == pt.disk_ms
        && ct.power.to_bits() == pt.power.to_bits()
        && ct.power_ms == pt.power_ms
}

/// Ascending `ids`: their count, the first, then the gaps between them.
fn put_ids(out: &mut Vec<u8>, ids: &[usize]) {
    put_uvar(out, ids.len() as u64);
    let mut prev = None;
    for &id in ids {
        put_uvar(out, prev.map_or(id, |p| id - p - 1) as u64);
        prev = Some(id);
    }
}

/// `count` ascending ids written by `put_ids`, each below `max_ids`.
fn get_ids(raw: &mut &[u8], count: usize, max_ids: usize) -> Option<Vec<usize>> {
    let mut ids = Vec::with_capacity(count);
    let mut prev: Option<usize> = None;
    for _ in 0..count {
        let d = usize::try_from(get_uvar(raw)?).ok()?;
        let id = match prev {
            None => d,
            Some(p) => p.checked_add(d)?.checked_add(1)?,
        };
        if id >= max_ids {
            return None;
        }
        prev = Some(id);
        ids.push(id);
    }
    Some(ids)
}

/// The processes of a minute (`cur_ids`, ascending): the previous minute's
/// (0), none (1), the previous ones kept and those added (2), or all listed
/// (3), whichever is shorter.
fn encode_v6_roster(cur_ids: &[usize], prev_roster: &[usize], out: &mut Vec<u8>) {
    if cur_ids.is_empty() {
        out.push(1);
        return;
    }
    if cur_ids == prev_roster {
        out.push(0);
        return;
    }
    if prev_roster.is_empty() {
        out.push(3);
        put_ids(out, cur_ids);
        return;
    }
    let mut keep_mask = vec![0u8; prev_roster.len().div_ceil(8)];
    let mut added = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < prev_roster.len() && j < cur_ids.len() {
        match prev_roster[i].cmp(&cur_ids[j]) {
            std::cmp::Ordering::Equal => {
                keep_mask[i / 8] |= 1 << (i % 8);
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => {
                added.push(cur_ids[j]);
                j += 1;
            }
        }
    }
    added.extend_from_slice(&cur_ids[j..]);
    let mut delta_buf = Vec::with_capacity(1 + keep_mask.len() + 2 + added.len() * 2);
    delta_buf.push(2);
    put_bitmask(&mut delta_buf, &keep_mask, prev_roster.len());
    put_ids(&mut delta_buf, &added);

    let mut fresh_buf = Vec::with_capacity(3 + cur_ids.len() * 2);
    fresh_buf.push(3);
    put_ids(&mut fresh_buf, cur_ids);

    if delta_buf.len() <= fresh_buf.len() {
        out.extend_from_slice(&delta_buf);
    } else {
        out.extend_from_slice(&fresh_buf);
    }
}

fn decode_v6_roster(raw: &mut &[u8], prev_roster: &[usize], max_ids: usize) -> Option<Vec<usize>> {
    let (&rmode, rest) = raw.split_first()?;
    *raw = rest;
    match rmode {
        0 => {
            if prev_roster.is_empty() {
                return None;
            }
            Some(prev_roster.to_vec())
        }
        1 => Some(Vec::new()),
        2 => {
            if prev_roster.is_empty() {
                return None;
            }
            let mut mask = Vec::new();
            get_bitmask(raw, prev_roster.len(), &mut mask)?;
            let mut kept = Vec::with_capacity(prev_roster.len());
            for (i, &id) in prev_roster.iter().enumerate() {
                if mask[i / 8] & (1 << (i % 8)) != 0 {
                    kept.push(id);
                }
            }
            let add_count = usize::try_from(get_uvar(raw)?).ok()?;
            if kept.len().checked_add(add_count)? > max_ids {
                return None;
            }
            let added = get_ids(raw, add_count, max_ids)?;
            let mut merged = Vec::with_capacity(kept.len() + added.len());
            let mut i = 0usize;
            let mut j = 0usize;
            while i < kept.len() && j < added.len() {
                match kept[i].cmp(&added[j]) {
                    std::cmp::Ordering::Less => {
                        merged.push(kept[i]);
                        i += 1;
                    }
                    std::cmp::Ordering::Greater => {
                        merged.push(added[j]);
                        j += 1;
                    }
                    std::cmp::Ordering::Equal => return None,
                }
            }
            merged.extend_from_slice(&kept[i..]);
            merged.extend_from_slice(&added[j..]);
            if merged.is_empty() {
                return None;
            }
            Some(merged)
        }
        3 => {
            let count = usize::try_from(get_uvar(raw)?).ok()?;
            if count == 0 || count > max_ids {
                return None;
            }
            get_ids(raw, count, max_ids)
        }
        _ => None,
    }
}

/// Builds `proc_raw` across `minutes` using 5 columnar sub-planes, returning
/// `None` as soon as it exceeds `max_proc_raw_bytes`: the caller then
/// splits the block.
pub(super) fn build_v6_proc_raw_bounded(
    minutes: &[PendingMinute],
    max_proc_raw_bytes: usize,
) -> Option<Vec<u8>> {
    let est_rows: usize = minutes.iter().map(|m| m.rows.len()).sum();
    let mut flags_plane = Vec::with_capacity(est_rows * 2);
    let mut roster_plane = Vec::with_capacity(est_rows / 2 + 32);
    let mut mem_counts_plane = Vec::with_capacity(est_rows * 2 + 16);
    let mut cpu_pwr_plane = Vec::with_capacity(est_rows * 2 + 16);
    let mut rates_ext_plane = Vec::with_capacity(est_rows * 2 + 16);
    let mut prev_proc: FastMap<usize, PrevV6Proc> = FastMap::default();
    let mut prev_roster: Vec<usize> = Vec::new();
    let mut cur_ids: Vec<usize> = Vec::new();
    let put_qdelta = |buf: &mut Vec<u8>, cur_q: u32, prev_q: u32, anchor: u32| {
        let base = if prev_q == 0 { anchor } else { prev_q };
        put_svar(buf, i64::from(cur_q) - i64::from(base));
    };

    for m in minutes.iter() {
        let recorded: i64 = m.coverage.iter().map(|(a, b)| b - a).sum();
        let std_last = (m.ts + recorded).saturating_sub(FRAME_MS);
        cur_ids.clear();
        cur_ids.extend(m.rows.iter().map(|&(id, _)| id));
        encode_v6_roster(&cur_ids, &prev_roster, &mut roster_plane);
        prev_roster.clone_from(&cur_ids);

        if m.rows.is_empty() {
            continue;
        }
        let mut changed_mask = vec![0u8; m.rows.len().div_ceil(8)];
        let mut timing_body = Vec::new();

        for (k, &(id, raw_mp)) in m.rows.iter().enumerate() {
            let mp = canonicalize_v6_minute_proc(raw_mp);
            let t = &mp.totals;
            let prev_state = prev_proc.get(&id).copied();

            if let Some(p) = &prev_state
                && same_v6_minute_proc(p, m.ts, recorded, &mp)
            {
                continue;
            }

            changed_mask[k / 8] |= 1 << (k % 8);
            let full_min = t.first == m.ts && t.last == std_last && t.seen == recorded;
            let const_mem = (t.mem as f64 * t.seen as f64).to_bits() == t.mem_sum.to_bits();
            let net_nan = t.net.is_nan();
            let net_nonzero = !net_nan && t.net != 0.0;
            let told = raw_mp.totals.gpu_shares.told(raw_mp.totals.gpu);

            let prev_counts =
                prev_state.map_or((None, None), |s| (s.mp.totals.threads, s.mp.totals.handles));
            let same_counts = prev_state.is_some() && prev_counts == (t.threads, t.handles);

            let idle_zero_disk = t.seen > 0
                && t.disk_ms == t.seen
                && t.read == Some(0.0)
                && t.write == Some(0.0)
                && mp.read_ms == t.seen
                && mp.write_ms == t.seen
                && t.disk == 0.0;
            let disk_all = idle_zero_disk || t.disk_ms == t.seen;
            let disk_zero = idle_zero_disk || t.disk_ms == 0;
            let power_all = t.power_ms == t.seen;
            let power_zero = t.power_ms == 0;

            let f0 = u8::from(full_min)
                | (u8::from(disk_all) << 1)
                | (u8::from(disk_zero) << 2)
                | (u8::from(power_all) << 3)
                | (u8::from(power_zero) << 4)
                | (u8::from(const_mem) << 5)
                | (u8::from(net_nan) << 6)
                | (u8::from(net_nonzero) << 7);

            let cpu_nz = t.cpu != 0.0;
            let cpu_max_nz = t.cpu_max != 0.0;
            let gpu_nz = t.gpu != 0.0 || told;
            let io_nz = t.io != 0.0;
            let power_nz = t.power != 0.0;
            let gpu_mem_some = t.gpu_mem.is_some();
            let counts_diff = !same_counts
                && (prev_state.is_some() || t.threads.is_some() || t.handles.is_some());
            let rw_or_netms = (!idle_zero_disk && (t.read.is_some() || t.write.is_some()))
                || (!net_nan && t.net_ms != t.seen);

            let f1 = u8::from(cpu_nz)
                | (u8::from(cpu_max_nz) << 1)
                | (u8::from(gpu_nz) << 2)
                | (u8::from(io_nz) << 3)
                | (u8::from(power_nz) << 4)
                | (u8::from(gpu_mem_some) << 5)
                | (u8::from(counts_diff) << 6)
                | (u8::from(rw_or_netms) << 7);

            flags_plane.push(f0);
            flags_plane.push(f1);

            if !full_min {
                let fo = t.first - m.ts;
                let lo = t.last - m.ts;
                if fo % FRAME_MS == 0
                    && lo % FRAME_MS == 0
                    && t.seen % FRAME_MS == 0
                    && (0..12).contains(&(fo / FRAME_MS))
                    && ((fo / FRAME_MS)..12).contains(&(lo / FRAME_MS))
                    && (1..=12).contains(&(t.seen / FRAME_MS))
                {
                    let f0_slot = (fo / FRAME_MS) as u8;
                    let f1_slot = (lo / FRAME_MS) as u8;
                    timing_body.push((f0_slot << 4) | f1_slot);
                    timing_body.push((t.seen / FRAME_MS) as u8);
                } else {
                    timing_body.push(0xff);
                    put_uvar(&mut timing_body, fo as u64);
                    put_uvar(&mut timing_body, (t.last - t.first) as u64);
                    put_uvar(&mut timing_body, t.seen as u64);
                }
            }
            if !disk_all && !disk_zero {
                put_uvar(&mut timing_body, t.disk_ms as u64);
            }
            if !power_all && !power_zero {
                put_uvar(&mut timing_body, t.power_ms as u64);
            }

            let cur_qmem = quantize_mem_u64(t.mem);
            put_svar(
                &mut mem_counts_plane,
                i64::from(cur_qmem) - i64::from(prev_mem_q(prev_state)),
            );
            if let Some(gpu_mem) = t.gpu_mem {
                let cgm = quantize_mem_u64(gpu_mem);
                put_svar(
                    &mut mem_counts_plane,
                    i64::from(cgm) - i64::from(prev_gpu_mem_q(prev_state)),
                );
            }
            if counts_diff {
                put_counts_delta(&mut mem_counts_plane, (t.threads, t.handles), prev_counts);
            }

            let seen_f = (t.seen.max(1)) as f64;
            if cpu_nz {
                put_qdelta(
                    &mut cpu_pwr_plane,
                    quantize_v6_pct(t.cpu / seen_f),
                    prev_cpu_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                );
            }
            if cpu_max_nz {
                put_qdelta(
                    &mut cpu_pwr_plane,
                    quantize_v6_pct(t.cpu_max),
                    prev_cpu_max_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                );
            }
            if gpu_nz {
                cpu_pwr_plane.push(u8::from(told));
                put_qdelta(
                    &mut cpu_pwr_plane,
                    quantize_v6_pct(t.gpu / seen_f),
                    prev_gpu_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                );
            }
            if !const_mem {
                let mean_u64 = (t.mem_sum / seen_f).round_ties_even() as u64;
                let q_mean = quantize_mem_u64(mean_u64).min(cur_qmem);
                put_uvar(&mut mem_counts_plane, u64::from(cur_qmem - q_mean));
            }
            if io_nz {
                put_qdelta(
                    &mut rates_ext_plane,
                    quantize_v6_proc_byte_rate_u32(t.io / seen_f),
                    prev_io_q(prev_state),
                    PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                );
            }
            if net_nonzero {
                let nf = (t.net_ms.max(1)) as f64;
                put_qdelta(
                    &mut rates_ext_plane,
                    quantize_v6_proc_net_rate_u32(t.net / nf),
                    prev_net_q(prev_state),
                    PROC_V6_NET_RATE_ZERO_ANCHOR,
                );
            }
            if power_nz {
                let pf = (t.power_ms.max(1)) as f64;
                put_qdelta(
                    &mut cpu_pwr_plane,
                    quantize_v6_proc_power(t.power / pf),
                    prev_power_q(prev_state),
                    PROC_V6_POWER_ZERO_ANCHOR,
                );
            }
            if rw_or_netms {
                let rate_mode = |v: Option<f64>| match v {
                    None => 0u8,
                    Some(0.0) => 1,
                    Some(_) => 2,
                };
                let r_mode = rate_mode(t.read);
                let w_mode = rate_mode(t.write);
                let expected_disk = match (t.read, t.write) {
                    (Some(r), Some(w)) => r + w,
                    _ => 0.0,
                };
                let disk_explicit = t.disk.to_bits() != expected_disk.to_bits();
                let r_ms_diff = t.read.is_some() && mp.read_ms != t.seen;
                let w_ms_diff = t.write.is_some() && mp.write_ms != t.seen;
                let n_ms_diff = !net_nan && t.net_ms != t.seen;

                let ext = r_mode
                    | (w_mode << 2)
                    | (u8::from(disk_explicit) << 4)
                    | (u8::from(r_ms_diff) << 5)
                    | (u8::from(w_ms_diff) << 6)
                    | (u8::from(n_ms_diff) << 7);
                rates_ext_plane.push(ext);
                if let (2, Some(read)) = (r_mode, t.read) {
                    put_qdelta(
                        &mut rates_ext_plane,
                        quantize_v6_proc_byte_rate_u32(read / (mp.read_ms.max(1)) as f64),
                        prev_read_q(prev_state),
                        PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                    );
                }
                if let (2, Some(write)) = (w_mode, t.write) {
                    put_qdelta(
                        &mut rates_ext_plane,
                        quantize_v6_proc_byte_rate_u32(write / (mp.write_ms.max(1)) as f64),
                        prev_write_q(prev_state),
                        PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                    );
                }
                if disk_explicit {
                    let df = (t.disk_ms.max(1)) as f64;
                    put_qdelta(
                        &mut rates_ext_plane,
                        quantize_v6_proc_byte_rate_u32(t.disk / df),
                        0,
                        PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                    );
                }
                if r_ms_diff {
                    put_uvar(&mut rates_ext_plane, mp.read_ms as u64);
                }
                if w_ms_diff {
                    put_uvar(&mut rates_ext_plane, mp.write_ms as u64);
                }
                if n_ms_diff {
                    put_uvar(&mut rates_ext_plane, t.net_ms as u64);
                }
            }
            if told {
                encode_v6_gpu_shares(&t.gpu_shares, &mut rates_ext_plane);
            }

            prev_proc.insert(
                id,
                PrevV6Proc {
                    first_off: t.first - m.ts,
                    last_off: t.last - m.ts,
                    mp,
                },
            );
        }
        put_bitmask(&mut roster_plane, &changed_mask, m.rows.len());
        roster_plane.extend_from_slice(&timing_body);
    }
    let planes_sum = flags_plane
        .len()
        .saturating_add(roster_plane.len())
        .saturating_add(mem_counts_plane.len())
        .saturating_add(cpu_pwr_plane.len())
        .saturating_add(rates_ext_plane.len());
    if planes_sum > max_proc_raw_bytes {
        return None;
    }
    let mut proc_raw = Vec::with_capacity(24 + planes_sum);
    put_uvar(&mut proc_raw, flags_plane.len() as u64);
    put_uvar(&mut proc_raw, roster_plane.len() as u64);
    put_uvar(&mut proc_raw, mem_counts_plane.len() as u64);
    put_uvar(&mut proc_raw, cpu_pwr_plane.len() as u64);
    if proc_raw.len().saturating_add(planes_sum) > max_proc_raw_bytes {
        return None;
    }
    proc_raw.extend_from_slice(&flags_plane);
    proc_raw.extend_from_slice(&roster_plane);
    proc_raw.extend_from_slice(&mem_counts_plane);
    proc_raw.extend_from_slice(&cpu_pwr_plane);
    proc_raw.extend_from_slice(&rates_ext_plane);
    (proc_raw.len() <= max_proc_raw_bytes).then_some(proc_raw)
}

/// Whether `ms`, the time a value was measured over, disagrees with the
/// value being `present` and with the `seen` time of its minute.
#[inline]
fn r_ms_invalid(present: bool, ms: i64, seen: i64) -> bool {
    if present {
        !(1..=seen).contains(&ms)
    } else {
        ms != 0
    }
}

/// The process rows of the minutes `sys_mins` of a block, from its
/// `proc_blob`.
pub(in crate::history) fn decode_v6_proc_block(
    proc_blob: &[u8],
    sys_mins: &[V6DecodedSysMinute],
    idx: &Index,
) -> Option<Vec<V6DecodedProcMinute>> {
    let deflate_bytes = unwrap_crc_blob(proc_blob)?;
    let max_ids = idx.ids.len();
    let bytes = deflate_decompress_bounded(deflate_bytes, MAX_V6_PROC_RAW_BYTES)?;
    let mut cursor = bytes.as_slice();
    let flags_len = usize::try_from(get_uvar(&mut cursor)?).ok()?;
    let roster_len = usize::try_from(get_uvar(&mut cursor)?).ok()?;
    let mem_counts_len = usize::try_from(get_uvar(&mut cursor)?).ok()?;
    let cpu_pwr_len = usize::try_from(get_uvar(&mut cursor)?).ok()?;
    if !flags_len.is_multiple_of(2) {
        return None;
    }
    let (mut flags_raw, rest1) = cursor.split_at_checked(flags_len)?;
    let (mut roster_raw, rest2) = rest1.split_at_checked(roster_len)?;
    let (mut mem_counts_raw, rest3) = rest2.split_at_checked(mem_counts_len)?;
    let (mut cpu_pwr_raw, mut rates_raw) = rest3.split_at_checked(cpu_pwr_len)?;

    let mut prev_proc: FastMap<usize, PrevV6Proc> = FastMap::default();
    let mut prev_roster: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(sys_mins.len());
    let get_qdelta = |r: &mut &[u8], prev_q: u32, anchor: u32| -> Option<u32> {
        let base = if prev_q == 0 { anchor } else { prev_q };
        u32::try_from(i64::from(base).checked_add(get_svar(r)?)?).ok()
    };

    for sm in sys_mins {
        let recorded: i64 = sm.coverage.iter().map(|(a, b)| b - a).sum();
        if recorded <= 0 || recorded > MINUTE_MS {
            return None;
        }
        let std_last = (sm.ts + recorded).saturating_sub(FRAME_MS);
        let cur_ids = decode_v6_roster(&mut roster_raw, &prev_roster, max_ids)?;
        prev_roster.clone_from(&cur_ids);

        if cur_ids.is_empty() {
            out.push(V6DecodedProcMinute { rows: Vec::new() });
            continue;
        }
        let mut changed_mask = Vec::new();
        get_bitmask(&mut roster_raw, cur_ids.len(), &mut changed_mask)?;

        let mut rows = Vec::with_capacity(cur_ids.len());

        for (k, &id) in cur_ids.iter().enumerate() {
            if changed_mask[k / 8] & (1 << (k % 8)) == 0 {
                let p = prev_proc.get(&id).copied()?;
                let mut mp = p.mp;
                mp.totals.first = sm.ts.checked_add(p.first_off)?;
                mp.totals.last = sm.ts.checked_add(p.last_off)?;
                let seen = mp.totals.seen;
                let net_nan = mp.totals.net.is_nan();
                if !(1..=recorded).contains(&seen)
                    || mp.totals.first < sm.ts
                    || mp.totals.last < mp.totals.first
                    || mp.totals.last >= sm.ts + MINUTE_MS
                    || r_ms_invalid(mp.totals.read.is_some(), mp.read_ms, seen)
                    || r_ms_invalid(mp.totals.write.is_some(), mp.write_ms, seen)
                    || r_ms_invalid(!net_nan, mp.totals.net_ms, seen)
                    || !(0..=seen).contains(&mp.totals.disk_ms)
                    || !(0..=seen).contains(&mp.totals.power_ms)
                {
                    return None;
                }
                rows.push((id, mp));
                continue;
            }

            let prev_state = prev_proc.get(&id).copied();
            let prev_counts =
                prev_state.map_or((None, None), |s| (s.mp.totals.threads, s.mp.totals.handles));

            let (flags, ftail) = flags_raw.split_at_checked(2)?;
            flags_raw = ftail;
            let (f0, f1) = (flags[0], flags[1]);
            let idle_zero_disk = (f0 & 6) == 6;

            let (t_first, t_last, seen) = if f0 & 1 != 0 {
                (sm.ts, std_last, recorded)
            } else {
                let (&slot_b, tail) = roster_raw.split_first()?;
                roster_raw = tail;
                if slot_b != 0xff {
                    let (&seen_b, tail) = roster_raw.split_first()?;
                    roster_raw = tail;
                    let f0_slot = i64::from(slot_b >> 4);
                    let f1_slot = i64::from(slot_b & 0x0f);
                    let s_slot = i64::from(seen_b);
                    if f0_slot >= 12
                        || f1_slot < f0_slot
                        || f1_slot >= 12
                        || !(1..=12).contains(&s_slot)
                    {
                        return None;
                    }
                    (
                        sm.ts + f0_slot * FRAME_MS,
                        sm.ts + f1_slot * FRAME_MS,
                        s_slot * FRAME_MS,
                    )
                } else {
                    let df = i64::try_from(get_uvar(&mut roster_raw)?).ok()?;
                    let dl = i64::try_from(get_uvar(&mut roster_raw)?).ok()?;
                    let s = i64::try_from(get_uvar(&mut roster_raw)?).ok()?;
                    let tf = sm.ts.checked_add(df)?;
                    let tl = tf.checked_add(dl)?;
                    (tf, tl, s)
                }
            };
            if !(1..=recorded).contains(&seen)
                || t_first < sm.ts
                || t_last < t_first
                || t_last >= sm.ts + MINUTE_MS
            {
                return None;
            }
            let disk_ms = if f0 & 2 != 0 {
                seen
            } else if f0 & 4 != 0 {
                0
            } else {
                i64::try_from(get_uvar(&mut roster_raw)?).ok()?
            };
            let power_ms = if f0 & 8 != 0 {
                seen
            } else if f0 & 16 != 0 {
                0
            } else {
                i64::try_from(get_uvar(&mut roster_raw)?).ok()?
            };

            let q_mem = u32::try_from(
                i64::from(prev_mem_q(prev_state)).checked_add(get_svar(&mut mem_counts_raw)?)?,
            )
            .ok()?;
            let mem = dequantize_mem_u64(q_mem)?;
            let gpu_mem = if f1 & 32 != 0 {
                let q_gm = u32::try_from(
                    i64::from(prev_gpu_mem_q(prev_state))
                        .checked_add(get_svar(&mut mem_counts_raw)?)?,
                )
                .ok()?;
                Some(dequantize_mem_u64(q_gm)?)
            } else {
                None
            };
            let (threads, handles) = if f1 & 64 != 0 {
                get_counts_delta(&mut mem_counts_raw, prev_counts)?
            } else {
                prev_counts
            };

            let seen_f = seen as f64;
            let cpu = if f1 & 1 != 0 {
                let q = get_qdelta(
                    &mut cpu_pwr_raw,
                    prev_cpu_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                )?;
                dequantize_v6_pct(q) * seen_f
            } else {
                0.0
            };
            let cpu_max = if f1 & 2 != 0 {
                let q = get_qdelta(
                    &mut cpu_pwr_raw,
                    prev_cpu_max_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                )?;
                dequantize_v6_pct(q)
            } else {
                0.0
            };
            let (told, gpu) = if f1 & 4 != 0 {
                let (&tflag, tail) = cpu_pwr_raw.split_first()?;
                cpu_pwr_raw = tail;
                if tflag > 1 {
                    return None;
                }
                let q = get_qdelta(
                    &mut cpu_pwr_raw,
                    prev_gpu_q(prev_state),
                    PROC_V6_PCT_ZERO_ANCHOR,
                )?;
                (tflag != 0, dequantize_v6_pct(q) * seen_f)
            } else {
                (false, 0.0)
            };
            let mem_sum = if f0 & 32 != 0 {
                mem as f64 * seen_f
            } else {
                let dq = u32::try_from(get_uvar(&mut mem_counts_raw)?).ok()?;
                let q_mean = q_mem.checked_sub(dq)?;
                let mean_mem = dequantize_mem_u64(q_mean)?;
                (mean_mem as f64) * seen_f
            };
            let io = if f1 & 8 != 0 {
                let q = get_qdelta(
                    &mut rates_raw,
                    prev_io_q(prev_state),
                    PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                )?;
                dequantize_v6_proc_byte_rate_u32(q)? * seen_f
            } else {
                0.0
            };
            let net_nan = f0 & 64 != 0;
            let net_rate_opt = if net_nan || (f0 & 128 == 0) {
                None
            } else {
                let q = get_qdelta(
                    &mut rates_raw,
                    prev_net_q(prev_state),
                    PROC_V6_NET_RATE_ZERO_ANCHOR,
                )?;
                Some(dequantize_v6_proc_net_rate_u32(q)?)
            };
            let power = if f1 & 16 != 0 {
                if power_ms <= 0 {
                    return None;
                }
                let q = get_qdelta(
                    &mut cpu_pwr_raw,
                    prev_power_q(prev_state),
                    PROC_V6_POWER_ZERO_ANCHOR,
                )?;
                dequantize_v6_proc_power(q)? * (power_ms as f64)
            } else {
                0.0
            };

            let (read, write, disk, read_ms, write_ms, net_ms) = if f1 & 128 != 0 {
                let (&ext, tail) = rates_raw.split_first()?;
                rates_raw = tail;
                let mut rate = |mode: u8, prev_q: fn(Option<PrevV6Proc>) -> u32| match mode {
                    0 => Some(None),
                    1 => Some(Some(0.0)),
                    2 => {
                        let q = get_qdelta(
                            &mut rates_raw,
                            prev_q(prev_state),
                            PROC_V6_BYTE_RATE_ZERO_ANCHOR,
                        )?;
                        Some(Some(dequantize_v6_proc_byte_rate_u32(q)?))
                    }
                    _ => None,
                };
                let r_rate = rate(ext & 3, prev_read_q)?;
                let w_rate = rate((ext >> 2) & 3, prev_write_q)?;
                let d_rate = if ext & 16 != 0 {
                    let q = get_qdelta(&mut rates_raw, 0, PROC_V6_BYTE_RATE_ZERO_ANCHOR)?;
                    Some(dequantize_v6_proc_byte_rate_u32(q)?)
                } else {
                    None
                };
                let mut window = |known: bool, explicit: u8| {
                    if !known {
                        Some(0)
                    } else if ext & explicit != 0 {
                        i64::try_from(get_uvar(&mut rates_raw)?).ok()
                    } else {
                        Some(seen)
                    }
                };
                let r_ms = window(r_rate.is_some(), 32)?;
                let w_ms = window(w_rate.is_some(), 64)?;
                let n_ms = window(!net_nan, 128)?;
                let over = |rate: f64, ms: i64| if ms <= 0 { 0.0 } else { rate * ms as f64 };
                let r_opt = r_rate.map(|rt| over(rt, r_ms));
                let w_opt = w_rate.map(|wt| over(wt, w_ms));
                let d = match d_rate {
                    Some(dr) => over(dr, disk_ms),
                    None => match (r_opt, w_opt) {
                        (Some(rv), Some(wv)) => rv + wv,
                        _ => 0.0,
                    },
                };
                (r_opt, w_opt, d, r_ms, w_ms, n_ms)
            } else if idle_zero_disk {
                (
                    Some(0.0),
                    Some(0.0),
                    0.0,
                    seen,
                    seen,
                    if net_nan { 0 } else { seen },
                )
            } else {
                (None, None, 0.0, 0, 0, if net_nan { 0 } else { seen })
            };

            if r_ms_invalid(read.is_some(), read_ms, seen)
                || r_ms_invalid(write.is_some(), write_ms, seen)
                || r_ms_invalid(!net_nan, net_ms, seen)
                || !(0..=seen).contains(&disk_ms)
                || !(0..=seen).contains(&power_ms)
            {
                return None;
            }
            let net = if net_nan {
                f64::NAN
            } else if let Some(nr) = net_rate_opt {
                if net_ms <= 0 {
                    return None;
                }
                nr * (net_ms as f64)
            } else {
                0.0
            };

            let gpu_shares = if told {
                decode_v6_gpu_shares(&mut rates_raw)?
            } else {
                GpuShares::untold(gpu)
            };

            let mp = V6MinuteProcess {
                totals: Totals {
                    first: t_first,
                    last: t_last,
                    seen,
                    cpu,
                    gpu,
                    gpu_shares,
                    cpu_max,
                    mem,
                    mem_sum,
                    io,
                    net,
                    net_ms,
                    read,
                    write,
                    disk,
                    disk_ms,
                    gpu_mem,
                    power,
                    power_ms,
                    threads,
                    handles,
                },
                read_ms,
                write_ms,
            };
            prev_proc.insert(
                id,
                PrevV6Proc {
                    first_off: t_first - sm.ts,
                    last_off: t_last - sm.ts,
                    mp,
                },
            );
            rows.push((id, mp));
        }
        out.push(V6DecodedProcMinute { rows });
    }

    (flags_raw.is_empty()
        && roster_raw.is_empty()
        && mem_counts_raw.is_empty()
        && cpu_pwr_raw.is_empty()
        && rates_raw.is_empty())
    .then_some(out)
}
