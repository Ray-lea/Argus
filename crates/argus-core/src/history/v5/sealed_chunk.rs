//! The sealed chunk packet (`V5_SEALED_CHUNK`): frame clocks, the length of the process
//! blob and the compressed system frames.

use super::*;

/// Appends a whole `V5_SEALED_CHUNK` packet to `out` for the frames with these `clocks`:
/// the length of their `.proc` blob, and their system frames as `pack_v5_sealed_sys`
/// packed them. The compressed frames go straight into `out`, and `packed_sys` is dropped
/// as soon as Deflate is done with it. Returns the compression time.
pub(in crate::history) fn write_v5_sealed_chunk_packet(
    out: &mut Vec<u8>,
    clocks: &[(i64, i64, i64)],
    proc_blob_len: usize,
    packed_sys: Vec<u8>,
    level: i32,
) -> u64 {
    debug_assert!(!clocks.is_empty());
    let start = begin_v5_packet_in_place(out);
    put_v5_sealed_hist_head(clocks, proc_blob_len, out);
    let t1 = DiagClock::start();
    let mut z = DeflateFeed::new(level, out);
    z.feed(&packed_sys);
    drop(packed_sys);
    z.finish();
    let compress_ns = t1.ns();
    end_v5_packet_in_place(out, start, V5_SEALED_CHUNK);
    compress_ns
}

/// The head of a sealed chunk's payload: its clocks and the length of its process blob.
pub(super) fn put_v5_sealed_hist_head(
    clocks: &[(i64, i64, i64)],
    proc_blob_len: usize,
    out: &mut Vec<u8>,
) {
    let (first_ts, first_awake, first_span) = clocks[0];
    let count = clocks.len() as u16;
    out.extend_from_slice(&first_ts.to_le_bytes());
    out.extend_from_slice(&first_awake.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    put_uvar(out, proc_blob_len as u64);

    let all_live_5s = first_span == FRAME_MS
        && clocks.iter().enumerate().all(|(k, &(ts, aw, sp))| {
            sp == FRAME_MS
                && first_ts.checked_add((k as i64) * FRAME_MS) == Some(ts)
                && aw == first_awake.wrapping_add((k as i64) * FRAME_MS)
        });
    let all_const_awake_5s = !all_live_5s
        && first_span == FRAME_MS
        && clocks.iter().enumerate().all(|(k, &(ts, aw, sp))| {
            sp == FRAME_MS
                && first_ts.checked_add((k as i64) * FRAME_MS) == Some(ts)
                && aw == first_awake
        });

    if all_live_5s {
        out.push(0);
    } else if all_const_awake_5s {
        out.push(1);
    } else {
        out.push(2);
        put_uvar(out, first_span as u64);
        for k in 1..clocks.len() {
            put_clock_header(
                out,
                false,
                clocks[k].0,
                clocks[k].1,
                clocks[k].2,
                clocks[k - 1].0,
                clocks[k - 1].1,
            );
        }
    }
}

/// The frame clocks, the length of the `.proc` blob and the compressed system frames of
/// a `V5_SEALED_CHUNK` payload.
#[allow(clippy::type_complexity)]
pub(in crate::history) fn parse_v5_sealed_chunk_header(
    mut p: &[u8],
) -> Option<(Vec<(i64, i64, i64)>, usize, &[u8])> {
    let (fixed, rest) = p.split_at_checked(18)?;
    p = rest;
    let first_ts = i64::from_le_bytes(fixed[0..8].try_into().ok()?);
    let first_awake = i64::from_le_bytes(fixed[8..16].try_into().ok()?);
    let count = u16::from_le_bytes([fixed[16], fixed[17]]);
    if count == 0 || count > MAX_CHUNK_FRAMES {
        return None;
    }
    let proc_blob_len = usize::try_from(get_uvar(&mut p)?).ok()?;
    let (&cmode, rest) = p.split_first()?;
    p = rest;
    let n = usize::from(count);
    let mut clocks = Vec::with_capacity(n);
    match cmode {
        0 => {
            for k in 0..n {
                let off = (k as i64) * FRAME_MS;
                clocks.push((
                    first_ts.checked_add(off)?,
                    first_awake.wrapping_add(off),
                    FRAME_MS,
                ));
            }
        }
        1 => {
            for k in 0..n {
                let off = (k as i64) * FRAME_MS;
                clocks.push((first_ts.checked_add(off)?, first_awake, FRAME_MS));
            }
        }
        2 => {
            let sp0 = i64::try_from(get_uvar(&mut p)?).ok()?;
            if !(1..=FRAME_MS).contains(&sp0) {
                return None;
            }
            clocks.push((first_ts, first_awake, sp0));
            let mut prev_ts = first_ts;
            let mut prev_awake = first_awake;
            for _ in 1..n {
                let (ts, aw, sp) = get_clock_header(&mut p, false, prev_ts, prev_awake)?;
                if ts <= prev_ts {
                    return None;
                }
                clocks.push((ts, aw, sp));
                prev_ts = ts;
                prev_awake = aw;
            }
        }
        _ => return None,
    }
    if p.is_empty() {
        return None;
    }
    Some((clocks, proc_blob_len, p))
}
