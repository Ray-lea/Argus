//! Merged day files (`ARGH\x06`).
//!
//! After the dictionaries (`V5_CHANNEL`, `V5_PROGRAM`, `V5_INSTANCE`), each
//! `V6_BLOCK` holds up to five minutes of one five-minute slot: a header
//! packet with its own checksum, then `sys_blob` and `proc_blob`, each
//! deflated and followed by a CRC-32C. Damage to a `proc_blob` leaves the
//! system curves and events of its minutes; damage to a `sys_blob` loses
//! only that block, and the blocks after it still read. Presence masks
//! (`V5_PRESENCE`) and quarter-hour summaries (`V6_SYS_ROLL`) sit between
//! the blocks, so that long ranges and the channel list need not open them.
//!
//! Children: `merge` writes and checks the file, `aggregate` folds raw
//! frames into minutes, `canonical` gives the values as stored,
//! `sys_block` and `proc_block` code the two planes of a block, and `roll`
//! the quarter-hour summaries.

use super::lz::{deflate_compress_vec, deflate_decompress_bounded};
use super::quant::*;
use super::v5::*;
use super::*;

mod aggregate;
mod canonical;
mod merge;
mod proc_block;
mod roll;
mod sys_block;

pub(super) use merge::merge_day_v6;
#[cfg(test)]
pub(super) use merge::verify_merged_v6_file;
pub(super) use proc_block::decode_v6_proc_block;
pub(super) use roll::parse_v6_sys_roll;
pub(super) use sys_block::decode_v6_sys_block;

use aggregate::PendingMinute;

pub(super) const MINUTE_V6_MAGIC: &[u8; 5] = b"ARGH\x06";
/// The most a block's process plane may hold uncompressed, writing and
/// reading: room for one minute of 65,536 processes. A block of several
/// minutes over it is split into blocks of fewer minutes.
const MAX_V6_PROC_RAW_BYTES: usize = 12 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    pub(super) static TEST_V6_PROC_RAW_CAP: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

pub(super) const V6_BLOCK: u8 = 10;
pub(super) const V6_GAP: u8 = 11;
pub(super) const V6_SEALED: u8 = 12;
pub(super) const V6_EDGES: u8 = 13;
pub(super) const V6_SYS_ROLL: u8 = 14;
/// UTC `[from, to)` ranges (`i64` LE pairs) whose v5 chunks failed signature
/// verification before the day was merged. Carried into v6 so merging does
/// not lose the tamper flag.
pub(super) const V6_UNTRUSTED: u8 = 15;
pub(super) const V6_SEAL: &[u8] = b"minute-v6";

/// Where a `V6_BLOCK` of the day file is.
#[derive(Clone, Copy, Debug)]
pub(super) struct V6BlockRef {
    /// Offset of `sys_blob` in the file (right after the block's header packet).
    pub(super) sys_offset: u32,
    /// Length of `sys_blob` (deflated, then 4 bytes of CRC-32C).
    pub(super) sys_len: u32,
    /// Length of `proc_blob`, which follows `sys_blob`.
    pub(super) proc_len: u32,
    /// Start of the block's five-minute slot, in ms of the day.
    pub(super) start_ms: u32,
    /// The minutes of the slot the block holds (bits 0 to 4).
    pub(super) minute_mask: u16,
}

impl V6BlockRef {
    #[inline]
    pub(super) fn proc_offset(&self) -> u32 {
        self.sys_offset + self.sys_len
    }

    #[inline]
    pub(super) fn end_offset(&self) -> u32 {
        self.sys_offset + self.sys_len + self.proc_len
    }
}

/// A process's minute: its totals, and the time its disk read and write
/// rates were measured over.
#[derive(Clone, Copy, Default)]
pub(super) struct V6MinuteProcess {
    pub(super) totals: Totals,
    pub(super) read_ms: i64,
    pub(super) write_ms: i64,
}

impl V6MinuteProcess {
    pub(super) fn metrics(self) -> Metrics {
        let t = self.totals;
        let n = t.seen as f64;
        let mut gpu_shares = t.gpu_shares;
        gpu_shares.scale(1.0 / n);
        Metrics {
            cpu: t.cpu / n,
            gpu: t.gpu / n,
            gpu_shares,
            mem: t.mem,
            io: t.io / n,
            net: t.net / t.net_ms as f64,
            gpu_mem: t.gpu_mem,
            threads: t.threads,
            handles: t.handles,
            power: (t.power_ms > 0).then_some(t.power / t.power_ms as f64),
            disk_read: t.read.map(|v| v / self.read_ms as f64),
            disk_write: t.write.map(|v| v / self.write_ms as f64),
        }
    }
}

/// A minute of a block's system plane.
pub(super) struct V6DecodedSysMinute {
    pub(super) ts: i64,
    pub(super) coverage: Vec<(i64, i64)>,
    pub(super) bands: Vec<Band>,
    pub(super) programs: Vec<(u16, u16)>,
    pub(super) program_count: u32,
}

/// A minute of a block's process plane: its processes, by instance.
pub(super) struct V6DecodedProcMinute {
    pub(super) rows: Vec<(usize, V6MinuteProcess)>,
}

fn wrap_crc_blob(zlib_bytes: Vec<u8>) -> Vec<u8> {
    let mut out = zlib_bytes;
    let crc = crc32c(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

fn unwrap_crc_blob(blob: &[u8]) -> Option<&[u8]> {
    let body_len = blob.len().checked_sub(4)?;
    let (body, tail) = blob.split_at(body_len);
    let expected = u32::from_le_bytes(tail.try_into().ok()?);
    (crc32c(body) == expected).then_some(body)
}

/// The slot start, minute mask and blob lengths of a `V6_BLOCK` header.
pub(super) fn parse_v6_block_header(mut p: &[u8]) -> Option<(u32, u16, u32, u32)> {
    let (fixed, rest) = p.split_at_checked(6)?;
    p = rest;
    let start_ms = u32::from_le_bytes(fixed[0..4].try_into().ok()?);
    let mask = u16::from_le_bytes([fixed[4], fixed[5]]);
    if mask == 0
        || mask >= 32
        || i64::from(start_ms) >= DAY_MS
        || !start_ms.is_multiple_of((5 * MINUTE_MS) as u32)
    {
        return None;
    }
    let sys_len = u32::try_from(get_uvar(&mut p)?).ok()?;
    let proc_len = u32::try_from(get_uvar(&mut p)?).ok()?;
    if !p.is_empty() || sys_len < 4 || proc_len < 4 {
        return None;
    }
    Some((start_ms, mask, sys_len, proc_len))
}

/// The day's first and last frame (`V6_EDGES`).
fn encode_v6_edges(edges: [Stamp; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity(40);
    for s in edges {
        out.extend_from_slice(&s.ts.to_le_bytes());
        out.extend_from_slice(&s.boot.to_le_bytes());
        out.extend_from_slice(&s.awake.to_le_bytes());
        put_uvar(&mut out, s.span as u64);
        out.push(s.stop);
    }
    out
}

pub(super) fn decode_v6_edges(mut p: &[u8], day: i64) -> Option<[Stamp; 2]> {
    let read_one = |raw: &mut &[u8]| -> Option<Stamp> {
        let (b, rest) = raw.split_at_checked(24)?;
        *raw = rest;
        let ts = i64::from_le_bytes(b[0..8].try_into().ok()?);
        let boot = i64::from_le_bytes(b[8..16].try_into().ok()?);
        let awake = i64::from_le_bytes(b[16..24].try_into().ok()?);
        let span = i64::try_from(get_uvar(raw)?).ok()?;
        let (&stop, rest) = raw.split_first()?;
        *raw = rest;
        if ts.div_euclid(DAY_MS) != day || !(1..=FRAME_MS).contains(&span) || stop > 3 {
            return None;
        }
        Some(Stamp {
            ts,
            span,
            boot,
            awake,
            stop,
        })
    };
    let a = read_one(&mut p)?;
    let b = read_one(&mut p)?;
    (p.is_empty() && b.ts >= a.ts).then_some([a, b])
}
