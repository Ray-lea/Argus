//! Legacy `0.8.0` (`ARGWCH01` / `program-watch.v1.bin`) parser and crash-safe v2 upgrade.

#[cfg(test)]
use super::super::v2::state_to_byte;
use super::{
    super::{
        WatchError, WatchState,
        chunks::{CompactPoint, PRESENT_MASK},
        v2::{SEG_POINTS, WatchEntryRing, WatchSegment, byte_to_state, canonicalize_compact_point},
    },
    ACK_SLOT_BYTES, CAPACITY, Entry, LEGACY_MAGIC, Metadata, RETENTION_MS, Store, UPGRADE_TMP_NAME,
    arena::SegSlot,
    encode_ack_slot, validate_meta,
};
use crate::history::publication::{RenameMode, rename_file};
#[cfg(test)]
use std::fs::OpenOptions;
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};

pub(super) const LEGACY_HEADER: u64 = 1 << 20;
pub(super) const LEGACY_RECORD: u64 = 144;
const LEGACY_MAX_BYTES: u64 = LEGACY_HEADER + CAPACITY as u64 * LEGACY_RECORD;

// Legacy FNV-1a checksum used by `ARGWCH01`.
fn legacy_checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2166136261, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(16777619)
    })
}

pub(super) struct LegacyParsedStore {
    pub meta: Metadata,
    pub entries: Vec<Entry>,
    pub next: u64,
    pub damaged: bool,
}

impl Entry {
    #[cfg(test)]
    pub(crate) fn encode_legacy_v1(&self) -> [u8; LEGACY_RECORD as usize] {
        let p = &self.point;
        let mut bytes = [0; LEGACY_RECORD as usize];
        bytes[0..8].copy_from_slice(&self.seq.to_le_bytes());
        bytes[8..16].copy_from_slice(&p.ts.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.pid.to_le_bytes());
        bytes[20..28].copy_from_slice(&self.created.to_le_bytes());
        bytes[28..36].copy_from_slice(&p.memory.to_le_bytes());
        bytes[36..44].copy_from_slice(&p.commit.to_le_bytes());
        bytes[44..52].copy_from_slice(&p.working_set.to_le_bytes());
        bytes[52..56].copy_from_slice(&p.cpu.to_le_bytes());
        bytes[56..60].copy_from_slice(&p.gpu.to_le_bytes());
        bytes[60..68].copy_from_slice(&p.gpu_memory.to_le_bytes());
        bytes[68..76].copy_from_slice(&p.disk_read.to_le_bytes());
        bytes[76..84].copy_from_slice(&p.disk_write.to_le_bytes());
        bytes[84..92].copy_from_slice(&p.io_read.to_le_bytes());
        bytes[92..100].copy_from_slice(&p.io_write.to_le_bytes());
        bytes[100..108].copy_from_slice(&p.net_received.to_le_bytes());
        bytes[108..116].copy_from_slice(&p.net_sent.to_le_bytes());
        bytes[116..120].copy_from_slice(&p.threads.to_le_bytes());
        bytes[120..124].copy_from_slice(&p.handles.to_le_bytes());
        bytes[124] = state_to_byte(p.state);
        bytes[126..128].copy_from_slice(&p.present.to_le_bytes());
        let sum = legacy_checksum(&bytes[..128]);
        bytes[128..132].copy_from_slice(&sum.to_le_bytes());
        bytes[136..144].copy_from_slice(&(!self.seq).to_le_bytes());
        bytes
    }

    fn decode_legacy_v1(bytes: &[u8; LEGACY_RECORD as usize], slot: usize) -> Option<Self> {
        let seq = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
        let ts = i64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let pid = u32::from_le_bytes(bytes[16..20].try_into().ok()?);
        let created = i64::from_le_bytes(bytes[20..28].try_into().ok()?);
        let present = u16::from_le_bytes(bytes[126..128].try_into().ok()?);
        if seq == 0
            || (seq - 1) % CAPACITY as u64 != slot as u64
            || !seq != u64::from_le_bytes(bytes[136..144].try_into().ok()?)
            || legacy_checksum(&bytes[..128])
                != u32::from_le_bytes(bytes[128..132].try_into().ok()?)
            || pid == 0
            || created <= 0
            || ts <= 0
            || bytes[125] != 0
            || bytes[132..136] != [0; 4]
            || present & !(PRESENT_MASK & !(1 << 14)) != 0
        {
            return None;
        }
        let state = byte_to_state(bytes[124])?;
        if state != WatchState::Recording && present != 0 {
            return None;
        }
        let u64_at = |bit: u16, range: std::ops::Range<usize>| {
            if present & (1 << bit) != 0 {
                u64::from_le_bytes(bytes[range].try_into().unwrap())
            } else {
                0
            }
        };
        let u32_at = |bit: u16, range: std::ops::Range<usize>| {
            if present & (1 << bit) != 0 {
                u32::from_le_bytes(bytes[range].try_into().unwrap())
            } else {
                0
            }
        };
        let f32_at = |bit: u16, range: std::ops::Range<usize>| -> Option<f32> {
            if present & (1 << bit) == 0 {
                return Some(0.);
            }
            let value = f32::from_le_bytes(bytes[range].try_into().unwrap());
            (value.is_finite() && value >= 0.).then_some(value)
        };
        let cpu = f32_at(3, 52..56)?;
        let gpu = f32_at(4, 56..60)?;
        Some(Self {
            seq,
            pid,
            created,
            point: CompactPoint {
                ts,
                state,
                present,
                memory: u64_at(0, 28..36),
                commit: u64_at(1, 36..44),
                working_set: u64_at(2, 44..52),
                cpu,
                gpu,
                npu: 0.,
                gpu_memory: u64_at(5, 60..68),
                disk_read: u64_at(6, 68..76),
                disk_write: u64_at(7, 76..84),
                io_read: u64_at(8, 84..92),
                io_write: u64_at(9, 92..100),
                net_received: u64_at(10, 100..108),
                net_sent: u64_at(11, 108..116),
                threads: u32_at(12, 116..120),
                handles: u32_at(13, 120..124),
            },
        })
    }
}

impl Store {
    pub(super) fn upgrade_legacy_to_path(
        mut legacy: LegacyParsedStore,
        dest_path: &Path,
        now: i64,
    ) -> Result<bool, WatchError> {
        let legacy_damaged = legacy.damaged;
        let cutoff = now.saturating_sub(RETENTION_MS);
        legacy.entries.retain(|e| e.point.ts >= cutoff);
        for e in &mut legacy.entries {
            e.point = canonicalize_compact_point(e.point);
        }
        let tmp_path = dest_path.with_file_name(UPGRADE_TMP_NAME);
        let _ = std::fs::remove_file(&tmp_path);
        let mut store = Self::create(&tmp_path, legacy.meta)?;
        let write_res = (|| -> Result<(), WatchError> {
            let full = legacy.entries.len() / SEG_POINTS;
            let mut seg_deq = VecDeque::with_capacity(full);
            let hard_max = store.arena_hard_max();
            for chunk in legacy.entries[..full * SEG_POINTS]
                .as_chunks::<SEG_POINTS>()
                .0
            {
                let seg = Arc::new(WatchSegment::encode_into(
                    chunk,
                    &mut store.seg_scratch,
                    &mut store.col_scratch,
                ));
                let Some(loc) = store.write_wseg_to_new_slot(&seg.data, hard_max)? else {
                    return Err(WatchError::Storage);
                };
                store.seg_locs.push_back(SegSlot::OnDisk(loc));
                seg_deq.push_back(seg);
            }
            let mut tail = Vec::with_capacity(legacy.entries.len() - full * SEG_POINTS);
            for entry in legacy.entries.into_iter().skip(full * SEG_POINTS) {
                store.append_wal_entry_for_upgrade(&entry)?;
                tail.push(entry);
            }
            store.entries = WatchEntryRing::from_segments_and_tail(seg_deq, 0, tail);
            store.next = legacy.next;
            if !legacy_damaged && legacy.next > 1 {
                // Any historical gap in a clean `v1` store was already reported and zeroed by
                // `0.8.0` before upgrade; pre-acknowledge up to `legacy.next` so `v2` does not
                // re-report historical `v1` gaps.
                let ack_start = store.wal_start - (2 * ACK_SLOT_BYTES) as u64;
                let ack_bytes = encode_ack_slot(1, legacy.next, 0);
                store
                    .file
                    .seek(SeekFrom::Start(ack_start))
                    .and_then(|_| store.file.write_all(&ack_bytes))
                    .map_err(|_| WatchError::Storage)?;
            }
            store.file.sync_all().map_err(|_| WatchError::Storage)
        })();
        drop(store);
        if let Err(e) = write_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        if rename_file(&tmp_path, dest_path, RenameMode::Replace).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(WatchError::Storage);
        }
        Ok(legacy_damaged)
    }

    pub(super) fn parse_legacy_v1(file: &mut File) -> Result<LegacyParsedStore, WatchError> {
        let size = file.metadata().map_err(|_| WatchError::Storage)?.len();
        if !(LEGACY_HEADER..=LEGACY_MAX_BYTES).contains(&size) {
            return Err(WatchError::Invalid);
        }
        file.seek(SeekFrom::Start(0))
            .map_err(|_| WatchError::Storage)?;
        let mut header = [0u8; 16];
        file.read_exact(&mut header)
            .map_err(|_| WatchError::Storage)?;
        let len = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
        if &header[..8] != LEGACY_MAGIC || len as u64 > LEGACY_HEADER - 16 {
            return Err(WatchError::Invalid);
        }
        let mut data = vec![0; len];
        file.read_exact(&mut data)
            .map_err(|_| WatchError::Storage)?;
        if legacy_checksum(&data) != u32::from_le_bytes(header[12..16].try_into().unwrap()) {
            return Err(WatchError::Invalid);
        }
        let meta: Metadata = serde_json::from_slice(&data).map_err(|_| WatchError::Invalid)?;
        validate_meta(&meta)?;
        file.seek(SeekFrom::Start(LEGACY_HEADER))
            .map_err(|_| WatchError::Storage)?;
        let tail_len = size.saturating_sub(LEGACY_HEADER);
        if tail_len > CAPACITY as u64 * LEGACY_RECORD {
            return Err(WatchError::Invalid);
        }
        let mut raw = Vec::new();
        raw.try_reserve_exact(tail_len as usize)
            .map_err(|_| WatchError::Storage)?;
        raw.resize(tail_len as usize, 0);
        file.read_exact(&mut raw).map_err(|_| WatchError::Storage)?;
        let mut entries = Vec::new();
        let mut damaged = !raw.len().is_multiple_of(LEGACY_RECORD as usize);
        for (slot, bytes) in raw
            .as_chunks::<{ LEGACY_RECORD as usize }>()
            .0
            .iter()
            .enumerate()
        {
            if bytes.iter().all(|b| *b == 0) {
                continue;
            }
            match Entry::decode_legacy_v1(bytes, slot) {
                Some(entry) => entries.push(entry),
                None => damaged = true,
            }
        }
        entries.sort_unstable_by_key(|entry| entry.seq);
        let next = entries
            .last()
            .map_or(Some(1), |entry| entry.seq.checked_add(1))
            .ok_or(WatchError::Invalid)?;
        entries.retain(|entry| next - entry.seq <= CAPACITY as u64);
        if entries.windows(2).any(|p| p[0].point.ts > p[1].point.ts) {
            return Err(WatchError::Invalid);
        }
        Ok(LegacyParsedStore {
            meta,
            entries,
            next,
            damaged,
        })
    }
}

#[cfg(test)]
pub(crate) fn write_legacy_v1_file_for_test(
    path: &Path,
    meta: &Metadata,
    entries: &[Entry],
) -> std::io::Result<()> {
    let encoded = serde_json::to_vec(meta).unwrap();
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(LEGACY_MAGIC)?;
    file.write_all(&(encoded.len() as u32).to_le_bytes())?;
    file.write_all(&legacy_checksum(&encoded).to_le_bytes())?;
    file.write_all(&encoded)?;
    file.set_len(LEGACY_MAX_BYTES)?;
    for entry in entries {
        let slot = (entry.seq - 1) % CAPACITY as u64;
        file.seek(SeekFrom::Start(LEGACY_HEADER + slot * LEGACY_RECORD))?;
        file.write_all(&entry.encode_legacy_v1())?;
    }
    file.flush()
}
