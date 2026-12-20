//! Payloads of live frames: the `.hist` frame packet and its `.proc` slice.

use super::*;

/// Encodes one frame's process slice for `.proc`: `[proc_lz..., crc15_le: [u8; 2]]`.
pub(in crate::history) fn encode_v5_proc_slice(
    keyframe: bool,
    proc_lz: &mut CausalLzEncoder,
    proc_raw: &[u8],
    out: &mut Vec<u8>,
) {
    if keyframe {
        proc_lz.reset();
    }
    let start = out.len();
    proc_lz.encode_frame(proc_raw, out);
    put_proc_slice_crc(out, start);
}

/// A frame in the causal LZ format that stores `raw` as it is, without matches.
#[inline]
pub(super) fn put_verbatim_lz_frame(raw: &[u8], out: &mut Vec<u8>) {
    if raw.is_empty() {
        out.push(0);
    } else {
        put_uvar(out, ((raw.len() as u64) << 2) | 1);
        out.extend_from_slice(raw);
    }
}

/// `encode_v5_proc_slice` with the process frame stored verbatim.
#[inline]
pub(super) fn encode_v5_proc_slice_verbatim(proc_raw: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    put_verbatim_lz_frame(proc_raw, out);
    put_proc_slice_crc(out, start);
}

/// Closes the `.proc` slice that starts at `out[start]` with its 15-bit checksum.
fn put_proc_slice_crc(out: &mut Vec<u8>, start: usize) {
    let crc15 = (crc32c(&out[start..]) as u16) & 0x7fff;
    out.extend_from_slice(&crc15.to_le_bytes());
}

/// Verifies a `.proc` frame slice and returns its `proc_lz` body.
pub(in crate::history) fn verify_v5_proc_slice(slice: &[u8]) -> Option<&[u8]> {
    let body_len = slice.len().checked_sub(2)?;
    let (body, tail) = slice.split_at(body_len);
    if tail[1] & 0x80 != 0 {
        return None;
    }
    let expected = u16::from_le_bytes([tail[0], tail[1]]);
    let actual = (crc32c(body) as u16) & 0x7fff;
    (actual == expected).then_some(body)
}

/// Writes the payload of a live frame packet to `out` and returns its tag: the frame's
/// clock, the length of its `.proc` slice and its system frame, compressed by `sys_lz`.
#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn build_v5_hist_frame_payload(
    keyframe: bool,
    ts: i64,
    awake: i64,
    span: i64,
    prev_ts: i64,
    prev_awake: i64,
    proc_slice_len: usize,
    sys_lz: &mut CausalLzEncoder,
    sys_raw: &[u8],
    out: &mut Vec<u8>,
) -> u8 {
    if keyframe {
        sys_lz.reset();
    }
    let tag = put_v5_hist_frame_head(
        keyframe,
        ts,
        awake,
        span,
        prev_ts,
        prev_awake,
        proc_slice_len,
        out,
    );
    sys_lz.encode_frame(sys_raw, out);
    tag
}

/// `build_v5_hist_frame_payload` with the system frame stored verbatim.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_v5_hist_frame_payload_verbatim(
    keyframe: bool,
    ts: i64,
    awake: i64,
    span: i64,
    prev_ts: i64,
    prev_awake: i64,
    proc_slice_len: usize,
    sys_raw: &[u8],
    out: &mut Vec<u8>,
) -> u8 {
    let tag = put_v5_hist_frame_head(
        keyframe,
        ts,
        awake,
        span,
        prev_ts,
        prev_awake,
        proc_slice_len,
        out,
    );
    put_verbatim_lz_frame(sys_raw, out);
    tag
}

/// The part of a live frame payload before its system frame. A delta frame exactly one
/// frame after the last becomes a `V5_STD_DELTA`, which needs no clock but the awake time.
#[allow(clippy::too_many_arguments)]
fn put_v5_hist_frame_head(
    keyframe: bool,
    ts: i64,
    awake: i64,
    span: i64,
    prev_ts: i64,
    prev_awake: i64,
    proc_slice_len: usize,
    out: &mut Vec<u8>,
) -> u8 {
    if !keyframe && ts.checked_sub(prev_ts) == Some(FRAME_MS) && span == FRAME_MS {
        let da = awake.wrapping_sub(prev_awake);
        let cmode = match da {
            FRAME_MS => 0,
            0 => 1,
            _ => 2,
        };
        put_uvar(out, ((proc_slice_len as u64) << 2) | cmode);
        if cmode == 2 {
            put_svar(out, da);
        }
        return V5_STD_DELTA;
    }
    put_clock_header(out, keyframe, ts, awake, span, prev_ts, prev_awake);
    put_uvar(out, proc_slice_len as u64);
    if keyframe {
        V5_KEYFRAME
    } else {
        V5_DELTA_FRAME
    }
}

pub(in crate::history) fn split_v5_hist_frame_payload(
    mut payload: &[u8],
    tag: u8,
    prev_ts: i64,
    prev_awake: i64,
) -> Option<(i64, i64, i64, usize, &[u8])> {
    if tag == V5_STD_DELTA {
        let head = get_uvar(&mut payload)?;
        let proc_len = usize::try_from(head >> 2).ok()?;
        let awake = match head & 3 {
            0 => prev_awake.wrapping_add(FRAME_MS),
            1 => prev_awake,
            2 => prev_awake.wrapping_add(get_svar(&mut payload)?),
            _ => return None,
        };
        let ts = prev_ts.checked_add(FRAME_MS)?;
        return Some((ts, awake, FRAME_MS, proc_len, payload));
    }
    let (ts, awake, span) = match tag {
        V5_KEYFRAME | V5_DELTA_FRAME => {
            get_clock_header(&mut payload, tag == V5_KEYFRAME, prev_ts, prev_awake)?
        }
        _ => return None,
    };
    let proc_len = usize::try_from(get_uvar(&mut payload)?).ok()?;
    Some((ts, awake, span, proc_len, payload))
}
