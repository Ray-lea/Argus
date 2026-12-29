//! Fixed-slot 122-byte CRC-32C write-ahead log single-point codec for Process Watch v2.

use super::{
    super::{
        WatchState,
        chunks::{CompactPoint, PRESENT_MASK},
        store::Entry,
    },
    WAL_SLOT_BYTES, byte_to_state, state_to_byte,
};
use crate::history::quant::crc32c;

const WAL_PAYLOAD_BYTES: usize = WAL_SLOT_BYTES - 4;
const WAL_CRC_XOR: u32 = 0xA757_414C;

#[inline]
fn encode_rate_53(v: u64) -> u64 {
    if v.is_multiple_of(4096) {
        (v >> 12) << 1
    } else {
        debug_assert!(v < (1 << 25));
        (v << 1) | 1
    }
}

#[inline]
fn decode_rate_53(code: u64) -> Option<u64> {
    if code >= (1u64 << 53) {
        return None;
    }
    if code & 1 == 0 {
        Some((code >> 1) << 12)
    } else {
        let v = code >> 1;
        (v < (1u64 << 25) && !v.is_multiple_of(4096)).then_some(v)
    }
}

fn pack_rate_triple(r0: u64, r1: u64, r2: u64, out: &mut [u8]) {
    let c0 = encode_rate_53(r0);
    let c1 = encode_rate_53(r1);
    let c2 = encode_rate_53(r2);
    let lo: u128 = u128::from(c0) | (u128::from(c1) << 53) | (u128::from(c2 & 0x3F_FFFF) << 106);
    let hi: u32 = (c2 >> 22) as u32;
    out[0..16].copy_from_slice(&lo.to_le_bytes());
    out[16..20].copy_from_slice(&hi.to_le_bytes());
}

fn unpack_rate_triple(raw: &[u8]) -> Option<(u64, u64, u64)> {
    let lo = u128::from_le_bytes(raw[0..16].try_into().ok()?);
    let hi = u32::from_le_bytes(raw[16..20].try_into().ok()?);
    if (hi >> 31) != 0 {
        return None;
    }
    const MASK53: u64 = (1u64 << 53) - 1;
    let c0 = (lo as u64) & MASK53;
    let c1 = ((lo >> 53) as u64) & MASK53;
    let c2 = ((lo >> 106) as u64) | (u64::from(hi) << 22);
    Some((
        decode_rate_53(c0)?,
        decode_rate_53(c1)?,
        decode_rate_53(c2)?,
    ))
}

pub(in crate::history::watch) fn encode_wal_slot(entry: &Entry) -> [u8; WAL_SLOT_BYTES] {
    let p = &entry.point;
    let present = p.present & PRESENT_MASK;
    let has = |bit: u16| present & (1 << bit) != 0;
    let sp: u16 = if p.state == WatchState::Recording {
        present
    } else {
        0x8000 | u16::from(state_to_byte(p.state))
    };

    let mut out = [0u8; WAL_SLOT_BYTES];
    out[0..8].copy_from_slice(&entry.seq.to_le_bytes());
    out[8..16].copy_from_slice(&p.ts.to_le_bytes());
    out[16..20].copy_from_slice(&entry.pid.to_le_bytes());
    out[20..28].copy_from_slice(&entry.created.to_le_bytes());
    out[28..30].copy_from_slice(&sp.to_le_bytes());

    let u64_if = |bit: u16, v: u64| if has(bit) { v } else { 0 };
    out[30..38].copy_from_slice(&u64_if(0, p.memory).to_le_bytes());
    out[38..46].copy_from_slice(&u64_if(1, p.commit).to_le_bytes());
    out[46..54].copy_from_slice(&u64_if(2, p.working_set).to_le_bytes());
    out[54..62].copy_from_slice(&u64_if(5, p.gpu_memory).to_le_bytes());

    pack_rate_triple(
        u64_if(6, p.disk_read),
        u64_if(7, p.disk_write),
        u64_if(8, p.io_read),
        &mut out[62..82],
    );
    pack_rate_triple(
        u64_if(9, p.io_write),
        u64_if(10, p.net_received),
        u64_if(11, p.net_sent),
        &mut out[82..102],
    );

    let cpu = if has(3) && p.cpu > 0.0 { p.cpu } else { 0.0 };
    let gpu = if has(4) && p.gpu > 0.0 { p.gpu } else { 0.0 };
    out[102..106].copy_from_slice(&cpu.to_le_bytes());
    // Presence bit 14 opts into two canonical 1/400 percent readings in
    // the legacy GPU word. Slots without NPU data retain the exact v2 bytes.
    if has(14) {
        let pct = |v: f32| (f64::from(v) * 400.).round_ties_even() as u16;
        out[106..108].copy_from_slice(&pct(gpu).to_le_bytes());
        out[108..110].copy_from_slice(&pct(p.npu).to_le_bytes());
    } else {
        out[106..110].copy_from_slice(&gpu.to_le_bytes());
    }

    let threads = if has(12) { p.threads } else { 0 };
    let handles = if has(13) { p.handles } else { 0 };
    out[110..114].copy_from_slice(&threads.to_le_bytes());
    out[114..118].copy_from_slice(&handles.to_le_bytes());

    let sum = crc32c(&out[..WAL_PAYLOAD_BYTES]) ^ WAL_CRC_XOR;
    out[118..122].copy_from_slice(&sum.to_le_bytes());
    out
}

pub(in crate::history::watch) fn decode_wal_slot(raw: &[u8; WAL_SLOT_BYTES]) -> Option<Entry> {
    let expected_crc = u32::from_le_bytes(raw[118..122].try_into().ok()?);
    let actual_crc = crc32c(&raw[..WAL_PAYLOAD_BYTES]) ^ WAL_CRC_XOR;
    if expected_crc != actual_crc {
        return None;
    }
    let seq = u64::from_le_bytes(raw[0..8].try_into().ok()?);
    let ts = i64::from_le_bytes(raw[8..16].try_into().ok()?);
    let pid = u32::from_le_bytes(raw[16..20].try_into().ok()?);
    let created = i64::from_le_bytes(raw[20..28].try_into().ok()?);
    if seq == 0 || ts <= 0 || pid == 0 || created <= 0 {
        return None;
    }
    let sp = u16::from_le_bytes(raw[28..30].try_into().ok()?);
    let (state, present) = if sp & 0x8000 == 0 {
        if sp & !PRESENT_MASK != 0 {
            return None;
        }
        (WatchState::Recording, sp)
    } else {
        if sp & 0x7FF0 != 0 {
            return None;
        }
        let sb = (sp & 0x000F) as u8;
        if sb <= 1 {
            return None;
        }
        (byte_to_state(sb)?, 0u16)
    };
    let has = |bit: u16| present & (1 << bit) != 0;

    let memory = u64::from_le_bytes(raw[30..38].try_into().ok()?);
    let commit = u64::from_le_bytes(raw[38..46].try_into().ok()?);
    let working_set = u64::from_le_bytes(raw[46..54].try_into().ok()?);
    let gpu_memory = u64::from_le_bytes(raw[54..62].try_into().ok()?);
    if (!has(0) && memory != 0)
        || (!has(1) && commit != 0)
        || (!has(2) && working_set != 0)
        || (!has(5) && gpu_memory != 0)
    {
        return None;
    }

    let (disk_read, disk_write, io_read) = unpack_rate_triple(&raw[62..82])?;
    let (io_write, net_received, net_sent) = unpack_rate_triple(&raw[82..102])?;
    if (!has(6) && disk_read != 0)
        || (!has(7) && disk_write != 0)
        || (!has(8) && io_read != 0)
        || (!has(9) && io_write != 0)
        || (!has(10) && net_received != 0)
        || (!has(11) && net_sent != 0)
    {
        return None;
    }

    let cpu_bits = u32::from_le_bytes(raw[102..106].try_into().ok()?);
    let gpu_bits = u32::from_le_bytes(raw[106..110].try_into().ok()?);
    let cpu = f32::from_bits(cpu_bits);
    let (gpu, npu) = if has(14) {
        let gpu = gpu_bits as u16;
        let npu = (gpu_bits >> 16) as u16;
        if gpu > 40000 || npu > 40000 {
            return None;
        }
        (f32::from(gpu) / 400., f32::from(npu) / 400.)
    } else {
        (f32::from_bits(gpu_bits), 0.)
    };
    let check_pct = |bit: u16, v: f32, bits: u32| -> bool {
        if !has(bit) {
            bits == 0
        } else {
            v.is_finite() && v >= 0.0 && (v > 0.0 || bits == 0)
        }
    };
    if !check_pct(3, cpu, cpu_bits) || !check_pct(4, gpu, gpu.to_bits()) {
        return None;
    }

    let threads = u32::from_le_bytes(raw[110..114].try_into().ok()?);
    let handles = u32::from_le_bytes(raw[114..118].try_into().ok()?);
    if (!has(12) && threads != 0) || (!has(13) && handles != 0) {
        return None;
    }

    Some(Entry {
        seq,
        created,
        pid,
        point: CompactPoint {
            ts,
            memory,
            commit,
            working_set,
            gpu_memory,
            disk_read,
            disk_write,
            io_read,
            io_write,
            net_received,
            net_sent,
            cpu,
            gpu,
            npu,
            threads,
            handles,
            present,
            state,
        },
    })
}
