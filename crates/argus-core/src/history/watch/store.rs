//! Rolling storage for process observation (`ARGWCH02` with seamless `ARGWCH01` upgrade).
//!
//! Layout of `program-watch.v2.bin` (`ARGWCH02`):
//! - Header (`0 .. wal_start`, 64-byte aligned, ~192–448 B):
//!   `[b"ARGWCH02": 8B, meta_len: u32, meta_crc32c: u32, meta_json, 0-pad]`
//! - Dual-bank fixed-slot write-ahead ring (`wal_start .. wal_start + WAL_BYTES`, 256 * 122 B = 31,232 B):
//!   Two rotating banks of 128 independent CRC-32C single-point slots (`WAL_SLOT_BYTES = 122`).
//!   Recovery determines whether a WAL record is superseded strictly by checking whether its `seq`
//!   falls inside `[first_seq, last_seq]` of any intact `WSEG` segment, recovering all
//!   uncovered records in sequence order.
//! - Segment arena (`arena_start .. file_end`):
//!   8-byte-aligned immutable `WSEG` frames, each wrapping a CRC-32C-verified columnar `1..=128`-point
//!   `WatchSegment`. Segments are never rewritten in place.
//! - Unified epoch-gated reclamation:
//!   Every superseded byte region (sealed WAL slots, compacted old front-segment slots, and
//!   capacity/budget-evicted segment slots) is queued behind the sync batch (`epoch`) of the write
//!   that superseded it, and is never zeroed or reused until background `File::sync_data` confirms
//!   that batch. WAL slots backing an in-memory deferred segment stay `Active` until that segment
//!   lands on disk. Close waits up to `1s`, detaching a hung worker thread and writing any
//!   remaining in-memory data without a barrier rather than hanging or losing points.

mod arena;
mod legacy;
mod reclaim;
mod recovery;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_budget_compaction;
#[cfg(test)]
mod tests_close;
#[cfg(test)]
mod tests_reclaim;
#[cfg(test)]
mod tests_recovery;
mod wal_sync;

use arena::SegSlot;
use legacy::LegacyParsedStore;
#[cfg(test)]
pub(crate) use legacy::write_legacy_v1_file_for_test;
use recovery::V2ParsedStore;
#[cfg(any(test, feature = "watch-bench"))]
pub(super) use wal_sync::set_bench_sync_delay_ms;
use wal_sync::{CloseWaitOutcome, PendingArenaReclaim, WalSlotState, WalSyncController};

use super::{
    ProgramIdentity, WatchError, WatchPoint, WatchState,
    chunks::CompactPoint,
    v2::{
        SEG_POINTS, WAL_SLOT_BYTES, WAL_SLOTS, WatchEntryRing, WatchSegment,
        canonicalize_compact_point,
    },
};
use crate::history::quant::crc32c;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

fn open_with_share(opts: &mut OpenOptions, mode: u32, path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(mode);
    }
    #[cfg(not(windows))]
    let _ = mode;
    opts.open(path)
}

pub const FILE_NAME: &str = "program-watch.v2.bin";
pub(crate) const LEGACY_FILE_NAME: &str = "program-watch.v1.bin";
pub(crate) const UPGRADE_TMP_NAME: &str = "program-watch.v2.upgrade-tmp";

const MAGIC: &[u8; 8] = b"ARGWCH02";
const LEGACY_MAGIC: &[u8; 8] = b"ARGWCH01";
const SEG_MAGIC: &[u8; 4] = b"WSEG";
const ACK_MAGIC: &[u8; 4] = b"WSTA";

const MAX_META_LEN: usize = 8192;
const ACK_SLOT_BYTES: usize = 32;
const ACK_BLOCK_BYTES: u64 = (2 * ACK_SLOT_BYTES) as u64;
const WAL_BYTES: u64 = (WAL_SLOTS * WAL_SLOT_BYTES) as u64;
const SEG_HEADER_BYTES: usize = 12;
const MAX_WSEG_SLOT_BYTES: u64 = 65_536;

pub const CAPACITY: usize = 131072;
pub const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Maximum grace period (1 hour) an expired prefix inside a sparse front segment may remain on
/// disk before copy-on-write front compaction rewrites the surviving suffix and queues the old
/// slot for post-sync zeroing.
pub(crate) const EXPIRY_COMPACT_GRACE_MS: i64 = 60 * 60 * 1000;
/// True upper bound covering 1,024 worst-case (~23.3 KB) high-entropy 128-point segments
/// plus header, dual-bank WAL, and arena free-span headroom.
pub const MAX_BYTES: u64 = 32 << 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Metadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<ProgramIdentity>,
    pub name: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub seq: u64,
    pub created: i64,
    pub pid: u32,
    pub point: CompactPoint,
}

pub(super) fn empty_store_entry() -> Entry {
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
            threads: 0,
            handles: 0,
            present: 0,
            state: WatchState::Recording,
        },
    }
}

pub(crate) struct Store {
    file: File,
    path: PathBuf,
    pub meta: Metadata,
    pub entries: WatchEntryRing,
    next: u64,
    pub damaged: bool,
    pub generation: u64,
    wal_start: u64,
    arena_start: u64,
    file_end: u64,
    wal_hand: u8,
    wal_slots: VecDeque<u8>,
    wal_state: Box<[WalSlotState; WAL_SLOTS]>,
    wal_sync: WalSyncController,
    next_sync_epoch: u64,
    open_batch_epoch: Option<u64>,
    applied_sync_epoch: u64,
    min_stale_wal_ts: i64,
    min_retained_seq_floor: u64,
    ack_gen: u64,
    ack_seq: u64,
    persisted_budget_floor: u64,
    next_ack_slot: u8,
    pending_arena_reclaims: VecDeque<PendingArenaReclaim>,
    seg_locs: VecDeque<SegSlot>,
    deferred_seg_count: usize,
    free_spans: Vec<(u64, u64)>,
    proj_scratch: Vec<(u64, u64)>,
    seg_scratch: Vec<u8>,
    col_scratch: Vec<u8>,
    frame_scratch: Vec<u8>,
    #[cfg(test)]
    fail_write_countdown: Option<usize>,
    #[cfg(test)]
    fail_write_once_at: Option<usize>,
    #[cfg(test)]
    partial_wal_write_bytes: Option<usize>,
    #[cfg(test)]
    fail_arena_writes: bool,
    #[cfg(test)]
    test_max_bytes: Option<u64>,
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.wal_sync.should_skip_close_drain() {
            return;
        }
        self.wal_sync.begin_close();
        if self.open_batch_epoch.is_some()
            || !self.pending_arena_reclaims.is_empty()
            || self.has_in_memory_only_data()
            || self.wal_sync.has_uncompleted_work()
        {
            let had_mem_only = self.has_in_memory_only_data();
            self.flush_open_batch_request();
            let outcome = self.wal_sync.finish_pending_on_close(&self.path);
            match outcome {
                CloseWaitOutcome::Synced => {
                    self.poll_reclaim();
                    if had_mem_only && self.wal_sync.has_close_time_remaining() {
                        let _ = self.file.flush();
                        self.flush_open_batch_request();
                        let _ = self.wal_sync.finish_pending_on_close(&self.path);
                    }
                    if self.has_in_memory_only_data() {
                        self.flush_in_memory_without_barrier_on_close();
                    }
                }
                CloseWaitOutcome::SyncFailed => {
                    if had_mem_only || self.has_in_memory_only_data() {
                        // Only if the 1s close budget has not timed out, run at most one
                        // deadline-bounded sync retry before falling back to barrierless writeout.
                        if self
                            .wal_sync
                            .try_sync_on_close_within_deadline(&self.file, &self.path)
                        {
                            let force_ep = self.next_sync_epoch.saturating_add(8);
                            self.wal_sync.force_advance_reclaim_epoch(force_ep);
                            self.poll_reclaim();
                            let _ = self.file.flush();
                            if self.wal_sync.has_close_time_remaining() {
                                self.flush_open_batch_request();
                                let _ = self.wal_sync.finish_pending_on_close(&self.path);
                            }
                        }
                        if self.has_in_memory_only_data() {
                            self.flush_in_memory_without_barrier_on_close();
                        }
                    }
                }
                CloseWaitOutcome::TimedOut => {
                    // Never call synchronous `sync_data` after timeout, and write out any
                    // remaining in-memory data without zeroing `pending_arena_reclaims`.
                    if self.has_in_memory_only_data() {
                        self.flush_in_memory_without_barrier_on_close();
                    }
                }
            }
            let _ = self.file.flush();
        }
    }
}

pub(super) fn encode_ack_slot(
    ack_gen: u64,
    ack_seq: u64,
    budget_floor: u64,
) -> [u8; ACK_SLOT_BYTES] {
    let mut out = [0u8; ACK_SLOT_BYTES];
    out[0..4].copy_from_slice(ACK_MAGIC);
    out[8..16].copy_from_slice(&ack_gen.to_le_bytes());
    out[16..24].copy_from_slice(&ack_seq.to_le_bytes());
    out[24..32].copy_from_slice(&budget_floor.to_le_bytes());
    let sum = crc32c(&out[8..32]);
    out[4..8].copy_from_slice(&sum.to_le_bytes());
    out
}

pub(super) fn decode_ack_slot(bytes: &[u8; ACK_SLOT_BYTES]) -> Option<(u64, u64, u64)> {
    if &bytes[0..4] != ACK_MAGIC {
        return None;
    }
    let expected_crc = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let ack_gen = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let ack_seq = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let budget_floor = u64::from_le_bytes(bytes[24..32].try_into().ok()?);
    if ack_gen == 0 || crc32c(&bytes[8..32]) != expected_crc {
        return None;
    }
    Some((ack_gen, ack_seq, budget_floor))
}

fn align_up_64(x: u64) -> u64 {
    (x + 63) & !63
}

fn align_up_8(x: usize) -> usize {
    (x + 7) & !7
}

fn validate_meta(meta: &Metadata) -> Result<(), WatchError> {
    if meta
        .program
        .as_ref()
        .is_some_and(|program| !program.valid())
        || meta.name.is_empty()
        || meta.name.len() > 1024
    {
        return Err(WatchError::Invalid);
    }
    Ok(())
}

/// Writes `len` zero bytes in a single `write_all` call so an interrupted process cannot
/// leave a half-zeroed slot split across 4 KiB chunks.
fn write_zeros_to<W: Write>(writer: &mut W, len: usize) -> std::io::Result<()> {
    if len == 0 {
        return Ok(());
    }
    static ZEROS: [u8; 65536] = [0u8; 65536];
    if len <= ZEROS.len() {
        writer.write_all(&ZEROS[..len])
    } else {
        let buf = vec![0u8; len];
        writer.write_all(&buf)
    }
}

fn write_zeros(file: &mut File, offset: u64, len: usize) -> std::io::Result<()> {
    if len == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::Start(offset))?;
    write_zeros_to(file, len)
}

enum AnyParsed {
    V2(V2ParsedStore),
    LegacyV1(LegacyParsedStore),
}

#[cfg(test)]
type ReadOnlyRaceHook = Box<dyn FnOnce() + Send>;
#[cfg(test)]
static READ_ONLY_RACE_HOOK: std::sync::Mutex<Option<ReadOnlyRaceHook>> =
    std::sync::Mutex::new(None);

// Opening a saved store also prunes/upgrades it. Let an in-process observer wait for
// that short-lived writer; an already open observer prunes its own records.
static OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Store {
    pub fn create(path: &Path, meta: Metadata) -> Result<Self, WatchError> {
        validate_meta(&meta)?;
        let encoded = serde_json::to_vec(&meta).map_err(|_| WatchError::Invalid)?;
        if encoded.len() > MAX_META_LEN {
            return Err(WatchError::Invalid);
        }
        let ack_start = align_up_64(16 + encoded.len() as u64);
        let wal_start = ack_start + ACK_BLOCK_BYTES;
        let arena_start = wal_start + WAL_BYTES;
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        let mut file = open_with_share(&mut opts, 1, path).map_err(|_| WatchError::Storage)?;
        let len_word = encoded.len() as u32;
        let result = (|| -> std::io::Result<()> {
            file.write_all(MAGIC)?;
            file.write_all(&len_word.to_le_bytes())?;
            file.write_all(&crc32c(&encoded).to_le_bytes())?;
            file.write_all(&encoded)?;
            file.set_len(arena_start)?;
            file.flush()
        })();
        if result.is_err() {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(WatchError::Storage);
        }
        Ok(Self {
            file,
            path: path.to_path_buf(),
            meta,
            entries: WatchEntryRing::new(),
            next: 1,
            damaged: false,
            generation: 0,
            wal_start,
            arena_start,
            file_end: arena_start,
            wal_hand: 0,
            wal_slots: VecDeque::with_capacity(SEG_POINTS),
            wal_state: Box::new([WalSlotState::FreeClean; WAL_SLOTS]),
            wal_sync: WalSyncController::new(),
            next_sync_epoch: 1,
            open_batch_epoch: None,
            applied_sync_epoch: 0,
            min_stale_wal_ts: i64::MAX,
            min_retained_seq_floor: 0,
            ack_gen: 0,
            ack_seq: 0,
            persisted_budget_floor: 0,
            next_ack_slot: 0,
            pending_arena_reclaims: VecDeque::with_capacity(8),
            seg_locs: VecDeque::new(),
            deferred_seg_count: 0,
            free_spans: Vec::with_capacity(16),
            proj_scratch: Vec::with_capacity(16),
            seg_scratch: Vec::with_capacity(2048),
            col_scratch: Vec::with_capacity(1600),
            frame_scratch: Vec::with_capacity(2048),
            #[cfg(test)]
            fail_write_countdown: None,
            #[cfg(test)]
            fail_write_once_at: None,
            #[cfg(test)]
            partial_wal_write_bytes: None,
            #[cfg(test)]
            fail_arena_writes: false,
            #[cfg(test)]
            test_max_bytes: None,
        })
    }

    #[cfg(test)]
    pub fn open(path: &Path, now: i64) -> Result<Self, WatchError> {
        let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        Self::open_locked(path, now)
    }

    fn open_locked(path: &Path, now: i64) -> Result<Self, WatchError> {
        let cutoff = now.saturating_sub(RETENTION_MS);
        let mut file = Self::open_writer(path).map_err(|_| WatchError::Storage)?;
        match Self::parse_any(&mut file, cutoff)? {
            AnyParsed::V2(parsed) => {
                Self::finish_open_v2(file, path.to_path_buf(), parsed, now, true)
            }
            AnyParsed::LegacyV1(legacy) => {
                drop(file);
                let legacy_damaged = Self::upgrade_legacy_to_path(legacy, path, now)?;
                let mut upgraded = Self::open_writer(path).map_err(|_| WatchError::Storage)?;
                match Self::parse_any(&mut upgraded, cutoff)? {
                    AnyParsed::V2(parsed) => {
                        let mut store =
                            Self::finish_open_v2(upgraded, path.to_path_buf(), parsed, now, true)?;
                        store.damaged |= legacy_damaged;
                        Ok(store)
                    }
                    AnyParsed::LegacyV1(_) => Err(WatchError::Storage),
                }
            }
        }
    }

    pub(super) fn open_dir(dir: &Path, now: i64) -> Result<Option<Self>, WatchError> {
        let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        Self::open_dir_locked(dir, now)
    }

    fn open_dir_locked(dir: &Path, now: i64) -> Result<Option<Self>, WatchError> {
        let v2_path = dir.join(FILE_NAME);
        let v1_path = dir.join(LEGACY_FILE_NAME);
        let tmp_path = dir.join(UPGRADE_TMP_NAME);
        let _ = std::fs::remove_file(&tmp_path);

        if v2_path.try_exists().map_err(|_| WatchError::Storage)? {
            let store = Self::open_locked(&v2_path, now)?;
            let _ = std::fs::remove_file(&v1_path);
            return Ok(Some(store));
        }
        if !v1_path.try_exists().map_err(|_| WatchError::Storage)? {
            return Ok(None);
        }
        let mut v1_file = Self::open_writer(&v1_path).map_err(|_| WatchError::Storage)?;
        let legacy = Self::parse_legacy_v1(&mut v1_file)?;
        drop(v1_file);
        let legacy_damaged = Self::upgrade_legacy_to_path(legacy, &v2_path, now)?;
        let _ = std::fs::remove_file(&v1_path);
        let mut store = Self::open_locked(&v2_path, now)?;
        store.damaged |= legacy_damaged;
        Ok(Some(store))
    }

    pub(super) fn read_only(path: &Path, now: i64) -> Result<WatchEntryRing, WatchError> {
        let mut opts = OpenOptions::new();
        opts.read(true);
        let mut file = open_with_share(&mut opts, 1 | 2 | 4, path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                WatchError::Missing
            } else {
                WatchError::Storage
            }
        })?;
        let cutoff = now.saturating_sub(RETENTION_MS);
        match Self::parse_any(&mut file, cutoff)? {
            AnyParsed::V2(parsed) => Ok(Self::build_ring_from_parsed_v2(parsed, cutoff)),
            AnyParsed::LegacyV1(mut legacy) => {
                legacy.entries.retain(|entry| entry.point.ts >= cutoff);
                for e in &mut legacy.entries {
                    e.point = canonicalize_compact_point(e.point);
                }
                Ok(WatchEntryRing::from_entries(legacy.entries))
            }
        }
    }

    pub(super) fn read_only_dir(dir: &Path, now: i64) -> Result<WatchEntryRing, WatchError> {
        let v2_path = dir.join(FILE_NAME);
        match Self::read_only(&v2_path, now) {
            Err(WatchError::Missing) => {
                #[cfg(test)]
                if let Some(hook) = READ_ONLY_RACE_HOOK
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                {
                    hook();
                }
                match Self::read_only(&dir.join(LEGACY_FILE_NAME), now) {
                    Err(WatchError::Missing) => Self::read_only(&v2_path, now),
                    other => other,
                }
            }
            other => other,
        }
    }

    pub(super) fn storage_bytes_dir(dir: &Path) -> u64 {
        [FILE_NAME, LEGACY_FILE_NAME, UPGRADE_TMP_NAME]
            .into_iter()
            .fold(0u64, |acc, name| {
                acc.saturating_add(std::fs::metadata(dir.join(name)).map_or(0, |m| m.len()))
            })
    }

    fn open_writer(path: &Path) -> std::io::Result<File> {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true);
        open_with_share(&mut opts, 1, path)
    }

    pub(super) fn delete_saved_dir(dir: &Path) -> Result<(), WatchError> {
        let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        for name in [UPGRADE_TMP_NAME, FILE_NAME, LEGACY_FILE_NAME] {
            match std::fs::remove_file(dir.join(name)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(WatchError::Storage),
            }
        }
        Ok(())
    }

    pub(super) fn prune_saved_dir(dir: &Path, now: i64) -> std::io::Result<()> {
        let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let v2_path = dir.join(FILE_NAME);
        let v1_path = dir.join(LEGACY_FILE_NAME);
        let _ = std::fs::remove_file(dir.join(UPGRADE_TMP_NAME));
        if v2_path.try_exists().unwrap_or(false) {
            let cutoff = now.saturating_sub(RETENTION_MS);
            return match Self::open_writer(&v2_path) {
                Ok(mut file) => match Self::parse_any(&mut file, cutoff) {
                    Ok(AnyParsed::V2(parsed)) => {
                        Self::finish_open_v2(file, v2_path.clone(), parsed, now, false)
                            .map(drop)
                            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
                        let _ = std::fs::remove_file(&v1_path);
                        Ok(())
                    }
                    Ok(AnyParsed::LegacyV1(legacy)) => {
                        drop(file);
                        Self::upgrade_legacy_to_path(legacy, &v2_path, now)
                            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
                        let _ = std::fs::remove_file(&v1_path);
                        Ok(())
                    }
                    Err(_) => Err(std::io::ErrorKind::InvalidData.into()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) if e.raw_os_error() == Some(32) => {
                    if v1_path.try_exists().unwrap_or(false)
                        && Self::read_only(&v2_path, now).is_ok()
                    {
                        let _ = std::fs::remove_file(&v1_path);
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            };
        }
        if v1_path.try_exists().unwrap_or(false) {
            return match Self::open_writer(&v1_path) {
                Ok(mut file) => match Self::parse_legacy_v1(&mut file) {
                    Ok(legacy) => {
                        drop(file);
                        Self::upgrade_legacy_to_path(legacy, &v2_path, now)
                            .map(|_| {
                                let _ = std::fs::remove_file(&v1_path);
                            })
                            .map_err(|_| std::io::ErrorKind::InvalidData.into())
                    }
                    Err(_) => Err(std::io::ErrorKind::InvalidData.into()),
                },
                Err(e)
                    if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(32) =>
                {
                    Ok(())
                }
                Err(e) => Err(e),
            };
        }
        Ok(())
    }

    fn parse_any(file: &mut File, cutoff: i64) -> Result<AnyParsed, WatchError> {
        let size = file.metadata().map_err(|_| WatchError::Storage)?.len();
        if size < 16 {
            return Err(WatchError::Invalid);
        }
        let mut magic = [0u8; 8];
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.read_exact(&mut magic))
            .map_err(|_| WatchError::Storage)?;
        file.seek(SeekFrom::Start(0))
            .map_err(|_| WatchError::Storage)?;
        if &magic == MAGIC {
            Self::parse_v2(file, size, cutoff).map(AnyParsed::V2)
        } else if &magic == LEGACY_MAGIC {
            Self::parse_legacy_v1(file).map(AnyParsed::LegacyV1)
        } else {
            Err(WatchError::Invalid)
        }
    }

    fn check_injected_io_fault(&mut self) -> std::io::Result<()> {
        #[cfg(test)]
        if let Some(rem) = self.fail_write_once_at.as_mut() {
            if *rem == 0 {
                self.fail_write_once_at = None;
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            *rem -= 1;
        }
        #[cfg(test)]
        if let Some(rem) = &mut self.fail_write_countdown {
            if *rem == 0 {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            *rem -= 1;
        }
        Ok(())
    }

    fn zero_at(&mut self, offset: u64, len: usize) -> Result<(), WatchError> {
        if len == 0 {
            return Ok(());
        }
        self.check_injected_io_fault()
            .map_err(|_| WatchError::Storage)?;
        write_zeros(&mut self.file, offset, len).map_err(|_| WatchError::Storage)
    }

    pub(super) fn persist_budget_floor_watermark(&mut self, floor: u64) {
        if floor <= self.persisted_budget_floor {
            return;
        }
        let new_gen = self.ack_gen.saturating_add(1);
        let slot_bytes = encode_ack_slot(new_gen, self.ack_seq, floor);
        let ack_start = self.wal_start - ACK_BLOCK_BYTES;
        let slot_off = ack_start + u64::from(self.next_ack_slot) * (ACK_SLOT_BYTES as u64);
        let res = self
            .check_injected_io_fault()
            .and_then(|()| self.file.seek(SeekFrom::Start(slot_off)))
            .and_then(|_| self.file.write_all(&slot_bytes));
        match res {
            Ok(()) => {
                self.ack_gen = new_gen;
                self.persisted_budget_floor = floor;
                self.next_ack_slot ^= 1;
                let _ = self.current_batch_epoch();
            }
            Err(err) => {
                crate::diagnostics::file_failure(
                    "watch store budget floor watermark write",
                    &self.path,
                    &err,
                );
            }
        }
    }

    pub(super) fn zero_at_post_commit(
        &mut self,
        event: &'static str,
        offset: u64,
        len: usize,
    ) -> bool {
        if len == 0 {
            return true;
        }
        let res = self
            .check_injected_io_fault()
            .and_then(|()| write_zeros(&mut self.file, offset, len));
        match res {
            Ok(()) => true,
            Err(err) => {
                crate::diagnostics::file_failure(event, &self.path, &err);
                false
            }
        }
    }

    fn seal_tail_with_entries(&mut self, new_entries: &[Entry]) -> Result<(), WatchError> {
        let active = self.entries.active_tail_slice();
        let n = active.len();
        let m = new_entries.len();
        if m == 0 || n >= SEG_POINTS || n + m > SEG_POINTS {
            return Err(WatchError::Storage);
        }
        let last_entry = new_entries[m - 1];
        let mut batch = [last_entry; SEG_POINTS];
        batch[..n].copy_from_slice(active);
        batch[n..n + m].copy_from_slice(new_entries);
        let seg = Arc::new(WatchSegment::encode_into(
            &batch[..n + m],
            &mut self.seg_scratch,
            &mut self.col_scratch,
        ));
        let pinned_wal_slots: Vec<u8> = self.wal_slots.iter().copied().collect();
        self.commit_new_segment_with_budget(seg, Some((last_entry, m)), pinned_wal_slots)?;
        // Only clear `self.wal_slots` after `commit_new_segment_with_budget` succeeds (either
        // retiring `pinned_wal_slots` on disk commit or transferring ownership into `SegSlot::Deferred`).
        self.wal_slots.clear();
        Ok(())
    }

    fn seal_tail_with_entry(&mut self, last_entry: Entry) -> Result<(), WatchError> {
        self.seal_tail_with_entries(std::slice::from_ref(&last_entry))
    }

    fn prune_inner(&mut self, now: i64) -> Result<(), WatchError> {
        self.poll_reclaim();
        let cutoff = now.saturating_sub(RETENTION_MS);
        let compact_before = cutoff.saturating_sub(EXPIRY_COMPACT_GRACE_MS);
        let has_expired_entries = self.entries.front_ts().is_some_and(|ts| ts < cutoff);
        let has_stale_front_prefix = self
            .entries
            .sealed_segments()
            .front()
            .is_some_and(|seg| seg.first_ts < compact_before);
        let has_expired_stale_wal = cutoff > self.min_stale_wal_ts;

        if !has_expired_entries && !has_stale_front_prefix && !has_expired_stale_wal {
            return Ok(());
        }
        let mut pruned = false;

        while self
            .entries
            .sealed_segments()
            .front()
            .is_some_and(|seg| seg.last_ts < cutoff)
        {
            self.evict_front_segment_strict()?;
            pruned = true;
        }
        while !self.entries.sealed_segments().is_empty()
            && self.entries.front_ts().is_some_and(|ts| ts < cutoff)
        {
            self.entries.pop_front_in_segment();
            pruned = true;
        }
        if self
            .entries
            .sealed_segments()
            .front()
            .is_some_and(|seg| seg.first_ts < compact_before)
        {
            self.compact_expired_front_segment()?;
        }

        if self.entries.sealed_segments().is_empty() {
            while self.entries.front_ts().is_some_and(|ts| ts < cutoff) {
                if let Some(&slot) = self.wal_slots.front() {
                    self.zero_at(
                        self.wal_start + (usize::from(slot) * WAL_SLOT_BYTES) as u64,
                        WAL_SLOT_BYTES,
                    )?;
                    self.wal_slots.pop_front();
                    self.wal_state[usize::from(slot)] = WalSlotState::FreeClean;
                }
                self.entries.pop_front_tail();
                pruned = true;
            }
        }

        let _ = self.scrub_expired_stale_wal_slots(cutoff);

        if pruned {
            self.generation = self.generation.wrapping_add(1);
        }
        self.file.flush().map_err(|_| WatchError::Storage)
    }

    pub fn prune(&mut self, now: i64) -> Result<(), WatchError> {
        let res = self.prune_inner(now);
        self.flush_open_batch_request();
        res
    }

    pub fn push(&mut self, pid: u32, created: i64, point: &WatchPoint) -> Result<(), WatchError> {
        if pid == 0
            || created <= 0
            || point.ts <= 0
            || self
                .entries
                .back()
                .is_some_and(|last| point.ts < last.point.ts)
            || (point.state != WatchState::Recording && point.has_any_metric())
            || point.cpu.is_some_and(|v| !v.is_finite() || v < 0.)
            || point.gpu.is_some_and(|v| !v.is_finite() || v < 0.)
        {
            return Err(WatchError::Invalid);
        }
        let next = self.next.checked_add(1).ok_or(WatchError::Invalid)?;
        if let Err(err) = self.prune_inner(point.ts) {
            self.flush_open_batch_request();
            return Err(err);
        }
        let entry = Entry {
            seq: self.next,
            pid,
            created,
            point: canonicalize_compact_point(CompactPoint::from_watch_point(point)),
        };

        let write_res = if self.entries.active_tail_slice().len() + 1 >= SEG_POINTS {
            self.seal_tail_with_entry(entry)
        } else {
            self.append_tail_entries_nonblocking(std::slice::from_ref(&entry))
        };
        if let Err(err) = write_res {
            self.flush_open_batch_request();
            return Err(err);
        }
        self.next = next;
        self.generation = self.generation.wrapping_add(1);

        self.enforce_capacity_after_commit();
        self.flush_open_batch_request();
        Ok(())
    }

    pub(super) fn push_batch(
        &mut self,
        items: &[(u32, i64, WatchPoint)],
    ) -> Result<(), WatchError> {
        if items.is_empty() {
            return Ok(());
        }
        if items.len() == 1 {
            let (pid, created, ref pt) = items[0];
            return self.push(pid, created, pt);
        }
        let mut prev_ts = self.entries.back().map(|e| e.point.ts);
        for &(pid, created, ref point) in items {
            if pid == 0
                || created <= 0
                || point.ts <= 0
                || prev_ts.is_some_and(|last_ts| point.ts < last_ts)
                || (point.state != WatchState::Recording && point.has_any_metric())
                || point.cpu.is_some_and(|v| !v.is_finite() || v < 0.)
                || point.gpu.is_some_and(|v| !v.is_finite() || v < 0.)
            {
                return Err(WatchError::Invalid);
            }
            prev_ts = Some(point.ts);
        }
        let _ = self
            .next
            .checked_add(items.len() as u64)
            .ok_or(WatchError::Invalid)?;
        if let Err(err) = self.prune_inner(items.last().unwrap().2.ts) {
            self.flush_open_batch_request();
            return Err(err);
        }

        let base_seq = self.next;
        let entries: Vec<Entry> = items
            .iter()
            .enumerate()
            .map(|(i, &(pid, created, ref point))| Entry {
                seq: base_seq + i as u64,
                pid,
                created,
                point: canonicalize_compact_point(CompactPoint::from_watch_point(point)),
            })
            .collect();

        let batch_res = (|| -> Result<(), WatchError> {
            let mut cur = entries.as_slice();
            if !self.entries.active_tail_slice().is_empty()
                && self.entries.active_tail_slice().len() + cur.len() >= SEG_POINTS
            {
                let need = SEG_POINTS - self.entries.active_tail_slice().len();
                self.seal_tail_with_entries(&cur[..need])?;
                self.next = cur[need - 1].seq + 1;
                self.generation = self.generation.wrapping_add(1);
                cur = &cur[need..];
            }

            while cur.len() >= SEG_POINTS {
                let chunk = &cur[..SEG_POINTS];
                let seg = Arc::new(WatchSegment::encode_into(
                    chunk,
                    &mut self.seg_scratch,
                    &mut self.col_scratch,
                ));
                self.commit_new_segment_with_budget(seg, None, Vec::new())?;
                self.next = chunk[SEG_POINTS - 1].seq + 1;
                self.generation = self.generation.wrapping_add(1);
                cur = &cur[SEG_POINTS..];
            }

            if !cur.is_empty() {
                self.append_tail_entries_nonblocking(cur)?;
                self.next = cur[cur.len() - 1].seq + 1;
                self.generation = self.generation.wrapping_add(1);
            }
            Ok(())
        })();

        self.enforce_capacity_after_commit();
        self.flush_open_batch_request();
        batch_res
    }

    fn enforce_capacity_after_commit(&mut self) {
        let min_keep_seq = self.next.saturating_sub(CAPACITY as u64);
        while self
            .entries
            .sealed_segments()
            .front()
            .is_some_and(|seg| seg.last_seq < min_keep_seq)
        {
            self.evict_front_segment_after_commit();
        }
        while !self.entries.sealed_segments().is_empty()
            && self
                .entries
                .front_seq()
                .is_some_and(|seq| seq < min_keep_seq)
        {
            self.entries.pop_front_in_segment();
        }
        if self.entries.sealed_segments().is_empty() {
            while self
                .entries
                .front_seq()
                .is_some_and(|seq| seq < min_keep_seq)
            {
                if let Some(slot) = self.wal_slots.pop_front() {
                    if self.zero_at_post_commit(
                        "watch store wal evict zero",
                        self.wal_start + (usize::from(slot) * WAL_SLOT_BYTES) as u64,
                        WAL_SLOT_BYTES,
                    ) {
                        self.wal_state[usize::from(slot)] = WalSlotState::FreeClean;
                    } else if let WalSlotState::Active { seq, ts } =
                        self.wal_state[usize::from(slot)]
                    {
                        self.wal_state[usize::from(slot)] = WalSlotState::FreeStale { seq, ts };
                        self.min_stale_wal_ts = self.min_stale_wal_ts.min(ts);
                    }
                }
                self.entries.pop_front_tail();
            }
        }
    }

    pub fn flush(&mut self) -> Result<(), WatchError> {
        self.poll_reclaim();
        self.flush_open_batch_request();
        self.file.flush().map_err(|_| WatchError::Storage)
    }
}
