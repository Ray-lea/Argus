//! Compact columnar segment ring and self-framed WAL records for Process Watch v2 (`ARGWCH02`).
//!
//! In-memory and on-disk observations share `WatchSegment` blocks of up to 128 points:
//! - Timestamps, sequence numbers, process `(pid, created)` identities, states, presence
//!   bitmaps, memory (`memory`, `commit`, `working_set`, `gpu_memory`), and thread/handle
//!   counts are 100% bit-exact lossless.
//! - `cpu` and `gpu` percentages are quantized at `0.0025%` (`1 / 400%`, max error `0.00125%`,
//!   8x tighter than one-tenth of the `0.1%` UI display step), preserving `0.0` exactly.
//! - Byte-rate fields (`disk_read`, `disk_write`, `io_read`, `io_write`, `net_received`,
//!   `net_sent`) preserve `0`, all integers `<= 262_144` (`256 KiB/s`), and all `4096`-byte
//!   page multiples 100% bit-exact losslessly, and use unbiased round-to-nearest-even 13-bit
//!   log-mantissa quantization (`max relative error <= 2^-14 = 6.10e-5 < 1e-4`) above `256 KiB/s`.
//! - Each of the 15 metric columns is stored in its own addressable sub-slice inside
//!   `WatchSegment`, allowing `query_series` to binary-search segments by timestamp, skip
//!   non-matching single-run segments in `O(1)`, and decode only the requested metric columns.

mod columns;
mod ring;
mod segment;
mod wal;

pub(crate) use ring::WatchEntryRing;
pub(super) use segment::WatchSegment;
pub(super) use wal::{decode_wal_slot, encode_wal_slot};

use super::{WatchState, chunks::CompactPoint, store::Entry};

pub(super) const SEG_POINTS: usize = 128;
pub(super) const WAL_BANKS: usize = 2;
pub(super) const WAL_SLOTS: usize = WAL_BANKS * SEG_POINTS;
pub(super) const WAL_SLOT_BYTES: usize = 122;

const FLAG_SINGLE_RUN: u8 = 1 << 0;
const FLAG_CONTIG_SEQ: u8 = 1 << 1;
const FLAG_UNIFORM_TS: u8 = 1 << 2;
const FLAG_UNIFORM_STATE_PRESENT: u8 = 1 << 3;

pub(super) fn state_to_byte(state: WatchState) -> u8 {
    match state {
        WatchState::Recording => 1,
        WatchState::Gap => 2,
        WatchState::Exited => 3,
        WatchState::Stopped => 4,
        WatchState::Interrupted => 5,
        WatchState::Limit => 6,
    }
}

pub(super) fn byte_to_state(b: u8) -> Option<WatchState> {
    Some(match b {
        1 => WatchState::Recording,
        2 => WatchState::Gap,
        3 => WatchState::Exited,
        4 => WatchState::Stopped,
        5 => WatchState::Interrupted,
        6 => WatchState::Limit,
        _ => return None,
    })
}

/// Canonicalizes a watch percentage (`cpu` / `gpu`) to the unbiased `0.0025%` (`1/400`) grid.
#[inline]
pub(super) fn canonicalize_watch_pct(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v <= 10_000.0 {
        let q = (f64::from(v) * 400.0).round_ties_even() as u32;
        ((f64::from(q)) / 400.0) as f32
    } else {
        v
    }
}

/// Canonicalizes a watch byte-rate (`u64` bytes/s):
/// - `0..=262_144` and all `4096`-byte multiples are 100% bit-exact lossless.
/// - Unaligned values `> 262_144` round-to-nearest-even on a 13-bit binary mantissa
///   (`max relative error <= 2^-14 = 6.10e-5 < 1e-4`, zero systematic bias).
#[inline]
pub(super) fn canonicalize_watch_rate_u64(v: u64) -> u64 {
    if v <= 262_144 || v.is_multiple_of(4096) {
        return v;
    }
    let k = 63 - v.leading_zeros();
    debug_assert!(k >= 18);
    let shift = k - 13;
    let mask = (1u64 << shift) - 1;
    let rem = v & mask;
    let half = 1u64 << (shift - 1);
    let q_base = v >> shift;
    let round_up = rem > half || (rem == half && (q_base & 1) == 1);
    if k == 63 && q_base == 0x3FFF && round_up {
        return q_base << shift;
    }
    (q_base + u64::from(round_up)) << shift
}

/// Applies the exact on-disk canonicalization to a `CompactPoint` so active in-memory
/// points and reopened on-disk points produce bit-identical `WatchPoint`s and series.
pub(super) fn canonicalize_compact_point(mut p: CompactPoint) -> CompactPoint {
    if p.present == 0 {
        return p;
    }
    if p.present & (1 << 3) != 0 {
        p.cpu = canonicalize_watch_pct(p.cpu);
    }
    if p.present & (1 << 4) != 0 {
        p.gpu = canonicalize_watch_pct(p.gpu);
    }
    if p.present & (1 << 14) != 0 {
        p.npu = canonicalize_watch_pct(p.npu);
    }
    if p.present & (1 << 6) != 0 {
        p.disk_read = canonicalize_watch_rate_u64(p.disk_read);
    }
    if p.present & (1 << 7) != 0 {
        p.disk_write = canonicalize_watch_rate_u64(p.disk_write);
    }
    if p.present & (1 << 8) != 0 {
        p.io_read = canonicalize_watch_rate_u64(p.io_read);
    }
    if p.present & (1 << 9) != 0 {
        p.io_write = canonicalize_watch_rate_u64(p.io_write);
    }
    if p.present & (1 << 10) != 0 {
        p.net_received = canonicalize_watch_rate_u64(p.net_received);
    }
    if p.present & (1 << 11) != 0 {
        p.net_sent = canonicalize_watch_rate_u64(p.net_sent);
    }
    p
}

pub(super) fn empty_entry() -> Entry {
    Entry {
        seq: 0,
        created: 0,
        pid: 0,
        point: CompactPoint {
            ts: 0,
            memory: 0,
            commit: 0,
            working_set: 0,
            gpu_memory: 0,
            disk_read: 0,
            disk_write: 0,
            io_read: 0,
            io_write: 0,
            net_received: 0,
            net_sent: 0,
            cpu: 0.0,
            gpu: 0.0,
            npu: 0.,
            threads: 0,
            handles: 0,
            present: 0,
            state: WatchState::Recording,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::WatchPoint;
    use super::*;

    #[test]
    fn rate_and_pct_quantizers_are_idempotent_unbiased_and_within_bounds() {
        assert_eq!(canonicalize_watch_rate_u64(0), 0);
        for exact in [1, 17, 4096, 131_085, 262_144, 4096 * 99_999] {
            assert_eq!(canonicalize_watch_rate_u64(exact), exact);
        }
        let mut signed_rel_sum = 0.0f64;
        let mut count = 0usize;
        for step in 0..20_000u64 {
            let v = 262_145 + step * 313;
            let c = canonicalize_watch_rate_u64(v);
            assert_eq!(canonicalize_watch_rate_u64(c), c);
            let rel = (c as f64 - v as f64) / (v as f64);
            assert!(rel.abs() <= 1e-4, "v={v} c={c} rel={rel}");
            signed_rel_sum += rel;
            count += 1;
        }
        let mean_bias = (signed_rel_sum / count as f64).abs();
        assert!(mean_bias < 5e-6, "unexpected systematic bias: {mean_bias}");

        assert_eq!(canonicalize_watch_pct(0.0), 0.0);
        assert_eq!(canonicalize_watch_pct(12.5), 12.5);
        assert_eq!(canonicalize_watch_pct(4.25), 4.25);
        for k in 1..65_000u32 {
            let v = k as f32 / 1_000.0;
            let c = canonicalize_watch_pct(v);
            assert_eq!(canonicalize_watch_pct(c), c);
            assert!((c - v).abs() <= 0.0013, "v={v} c={c}");
        }
    }

    #[test]
    fn segment_and_wal_round_trip_mixed_runs_markers_and_partial_metrics() {
        let mut entries = Vec::with_capacity(SEG_POINTS);
        for i in 0..SEG_POINTS {
            let point = if i % 17 == 5 {
                WatchPoint::marker(1_000_000 + i as i64 * 4500, WatchState::Gap)
            } else if i == SEG_POINTS - 1 {
                WatchPoint::marker(1_000_000 + i as i64 * 4500, WatchState::Exited)
            } else {
                WatchPoint {
                    ts: 1_000_000 + i as i64 * 4500 + (i as i64 % 7) * 13,
                    memory: Some(180_000 * 4096 + (i as u64 % 5) * 4096 + (i as u64 % 3)),
                    commit: Some(220_000 * 4096 + (i as u64 % 5) * 4096),
                    working_set: (i % 4 != 0).then_some(200_000 * 4096),
                    cpu: Some(canonicalize_watch_pct((i as f32) * 0.333)),
                    gpu: (i % 3 == 0).then_some(canonicalize_watch_pct(12.75)),
                    npu: (i % 7 == 0).then_some(canonicalize_watch_pct(47.12)),
                    gpu_memory: Some((i as u64) * 4096),
                    disk_read: Some((i as u64 % 9) * 4096),
                    disk_write: Some(0),
                    io_read: Some(canonicalize_watch_rate_u64(500_000 + i as u64 * 17_777)),
                    io_write: Some(canonicalize_watch_rate_u64(i as u64 * 1000)),
                    net_received: (i % 2 == 0)
                        .then_some(canonicalize_watch_rate_u64(1_234_567 + i as u64 * 999)),
                    net_sent: None,
                    threads: Some(24 + (i as u32 % 4)),
                    handles: Some(600 + (i as u32 % 11)),
                    state: WatchState::Recording,
                }
            };
            entries.push(Entry {
                seq: 100 + i as u64 * if i == 40 { 3 } else { 1 },
                pid: if i < 90 { 42 } else { 99 },
                created: if i < 90 { 500_000 } else { 700_000 },
                point: canonicalize_compact_point(CompactPoint::from_watch_point(&point)),
            });
        }
        // Fix monotonic seq for index > 40.
        for i in 1..entries.len() {
            if entries[i].seq <= entries[i - 1].seq {
                entries[i].seq = entries[i - 1].seq + if i == 40 { 3 } else { 1 };
            }
        }

        // Test fixed-slot WAL round-trip for every entry.
        for e in &entries {
            let slot = encode_wal_slot(e);
            let dec = decode_wal_slot(&slot).unwrap();
            assert_eq!(dec.seq, e.seq);
            assert_eq!(dec.pid, e.pid);
            assert_eq!(dec.created, e.created);
            assert_eq!(dec.point, e.point);
        }

        // Test WatchSegment round-trip and seq/timestamp fast decode.
        let seg = WatchSegment::encode(&entries);
        let parsed = WatchSegment::from_validated_bytes(&seg.data).unwrap();
        let mut fast_seqs = [0u64; SEG_POINTS];
        let mut fast_ts = [0i64; SEG_POINTS];
        assert!(parsed.decode_seqs_and_timestamps(&mut fast_seqs, &mut fast_ts));
        let mut decoded = std::array::from_fn(|_| empty_entry());
        let n = parsed.decode_entries_into(0, &mut decoded);
        assert_eq!(n, SEG_POINTS);
        for i in 0..SEG_POINTS {
            assert_eq!(fast_seqs[i], entries[i].seq);
            assert_eq!(fast_ts[i], entries[i].point.ts);
            assert_eq!(decoded[i].seq, entries[i].seq);
            assert_eq!(decoded[i].pid, entries[i].pid);
            assert_eq!(decoded[i].created, entries[i].created);
            assert_eq!(decoded[i].point, entries[i].point);
        }
    }

    #[test]
    fn rate_quantizer_handles_u64_max_extremes_without_wraparound() {
        for v in [
            (1u64 << 63) + 1,
            u64::MAX - (1u64 << 50),
            u64::MAX - (1u64 << 49),
            u64::MAX - (1u64 << 49) + 1,
            u64::MAX - 4095,
            u64::MAX - 1,
            u64::MAX,
        ] {
            let c = canonicalize_watch_rate_u64(v);
            assert!(c > 0, "rate {v} wrapped to 0");
            assert_eq!(canonicalize_watch_rate_u64(c), c, "not idempotent for {v}");
            let rel = ((c as f64) - (v as f64)).abs() / (v as f64);
            assert!(rel <= 1e-4, "v={v} c={c} rel={rel}");

            let entry = Entry {
                seq: u64::MAX - 10,
                pid: u32::MAX,
                created: i64::MAX,
                point: canonicalize_compact_point(CompactPoint::from_watch_point(&WatchPoint {
                    ts: i64::MAX,
                    memory: Some(u64::MAX),
                    commit: Some(u64::MAX - 7),
                    working_set: Some(1),
                    cpu: Some(99_999.5),
                    gpu: Some(0.0025),
                    npu: Some(33.375),
                    gpu_memory: Some(u64::MAX),
                    disk_read: Some(v),
                    disk_write: Some(!4095u64),
                    io_read: Some(262_143),
                    io_write: Some(33_554_431),
                    net_received: Some(v),
                    net_sent: Some(1),
                    threads: Some(u32::MAX),
                    handles: Some(u32::MAX),
                    state: WatchState::Recording,
                })),
            };
            let slot = encode_wal_slot(&entry);
            let dec = decode_wal_slot(&slot).unwrap();
            assert_eq!(dec.point, entry.point);
            let seg = WatchSegment::encode(&[entry]);
            let parsed = WatchSegment::from_validated_bytes(&seg.data).unwrap();
            assert_eq!(parsed.entry_at(0).unwrap().point, entry.point);
        }
    }
}
