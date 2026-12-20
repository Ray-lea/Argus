//! Seal and sampler timings for the `history` example (feature `seal-breakdown`). In other
//! builds every call here compiles to nothing.
#[cfg(feature = "seal-breakdown")]
use std::sync::LazyLock;
#[cfg(feature = "seal-breakdown")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "seal-breakdown")]
use std::time::Instant;

/// Seal and sampler counters read by `seal_breakdown`.
#[derive(Clone, Copy)]
pub(super) enum Diag {
    Chunks,
    PackNs,
    CompressNs,
    WriteNs,
    SyncNs,
    TailRotateNs,
    RollCompactNs,
    RollsWritten,
    HourCompactions,
    SamplerMaxEncodeNs,
    SamplerMaxTailOpenNs,
    SamplerMaxTailWriteNs,
    SamplerMaxSealSubmitNs,
    MaxLzArena,
    MaxPackedProc,
}

#[cfg(feature = "seal-breakdown")]
const DIAG_COUNT: usize = Diag::MaxPackedProc as usize + 1;
#[cfg(feature = "seal-breakdown")]
static DIAG: [AtomicU64; DIAG_COUNT] = [const { AtomicU64::new(0) }; DIAG_COUNT];

#[inline]
pub(super) fn diag_add(d: Diag, val: u64) {
    #[cfg(feature = "seal-breakdown")]
    DIAG[d as usize].fetch_add(val, Ordering::Relaxed);
    #[cfg(not(feature = "seal-breakdown"))]
    let _ = (d, val);
}

#[inline]
pub(super) fn diag_max(d: Diag, val: u64) {
    #[cfg(feature = "seal-breakdown")]
    DIAG[d as usize].fetch_max(val, Ordering::Relaxed);
    #[cfg(not(feature = "seal-breakdown"))]
    let _ = (d, val);
}

/// A stopwatch for the `Diag` timings: it reads the clock only where the counters exist.
#[derive(Clone, Copy)]
pub(in crate::history) struct DiagClock {
    #[cfg(feature = "seal-breakdown")]
    at: Instant,
}

impl DiagClock {
    #[inline]
    pub(in crate::history) fn start() -> Self {
        Self {
            #[cfg(feature = "seal-breakdown")]
            at: Instant::now(),
        }
    }

    /// Nanoseconds since `start` (0 where the counters do not exist).
    #[inline]
    pub(in crate::history) fn ns(self) -> u64 {
        #[cfg(feature = "seal-breakdown")]
        let ns = self.at.elapsed().as_nanos() as u64;
        #[cfg(not(feature = "seal-breakdown"))]
        let ns = 0;
        ns
    }
}

#[cfg(feature = "seal-breakdown")]
static STAGE_EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
#[cfg(feature = "seal-breakdown")]
static STAGE_MARKS: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

/// Marks the time a sampler stage ended (`stage_marks`).
#[inline]
pub(super) fn stage_mark(slot: usize) {
    #[cfg(feature = "seal-breakdown")]
    STAGE_MARKS[slot].store(
        STAGE_EPOCH.elapsed().as_nanos() as u64 + 1,
        Ordering::Relaxed,
    );
    #[cfg(not(feature = "seal-breakdown"))]
    let _ = slot;
}

// Sampler stages (`stage_mark`): the slot of each marks when that part of a frame ended.
/// The quarter's system summary was handed over.
pub(super) const STAGE_SYS_ROLL: usize = 6;
/// The open chunk was sealed ahead of the frame (a discontinuity or new channels).
pub(super) const STAGE_FRAME_SEAL: usize = 7;
/// Process rows were registered and quantized.
pub(super) const STAGE_PROCESS_ROWS: usize = 8;
/// System and process rows were encoded.
pub(super) const STAGE_ENCODE: usize = 9;
/// `.tail` metadata and the system and process summaries were updated.
pub(super) const STAGE_SUMMARIES: usize = 10;
/// The frame was LZ-encoded for the `.tail` and staged.
pub(super) const STAGE_TAIL_ENCODE: usize = 11;
/// The frame was written to the `.tail`.
pub(super) const STAGE_TAIL_WRITE: usize = 12;
/// The chunk was handed to the worker to seal.
pub(super) const STAGE_SEAL_SUBMIT: usize = 13;
/// Scratch buffers were trimmed.
pub(super) const STAGE_SCRATCH: usize = 14;
/// The worker started a command.
pub(super) const STAGE_WORKER_START: usize = 15;
/// The worker finished a command.
pub(super) const STAGE_WORKER_END: usize = 16;

// Worker phases (`worker_phase_set`).
pub(super) const WORKER_IDLE: u64 = 0;
/// The chunk's metadata packets.
pub(super) const WORKER_SEAL_META: u64 = 1;
/// Packing the chunk's frames.
pub(super) const WORKER_PACK: u64 = 2;
/// Compressing and writing the process blob.
pub(super) const WORKER_PROC_BLOB: u64 = 3;
/// Compressing the system payload.
pub(super) const WORKER_SYS_PAYLOAD: u64 = 4;
/// Writing and syncing `.hist`.
pub(super) const WORKER_WRITE: u64 = 5;
/// Writing a process summary to `.roll`.
pub(super) const WORKER_ROLL_FLUSH: u64 = 6;
/// Compacting an hour of process summaries.
pub(super) const WORKER_HOUR_COMPACTION: u64 = 7;
/// Any other command.
pub(super) const WORKER_OTHER_CMD: u64 = 8;
/// Compressing a process summary packet.
pub(super) const WORKER_ROLL_PACKET: u64 = 9;
/// After the summary packet.
pub(super) const WORKER_ROLL_DONE: u64 = 10;
/// Turning the quarter's process summary into packet rows.
pub(super) const WORKER_ROLL_ROWS: u64 = 11;

#[cfg(feature = "seal-breakdown")]
static WORKER_PHASE: AtomicU64 = AtomicU64::new(0);

/// Names what the worker is doing now, one of the `WORKER_*` phases (`worker_phase`).
#[inline]
pub(super) fn worker_phase_set(phase: u64) {
    #[cfg(feature = "seal-breakdown")]
    WORKER_PHASE.store(phase, Ordering::Relaxed);
    #[cfg(not(feature = "seal-breakdown"))]
    let _ = phase;
}

/// What the worker is doing now (`worker_phase_set`).
#[cfg(feature = "seal-breakdown")]
#[doc(hidden)]
#[inline]
pub fn worker_phase() -> u64 {
    WORKER_PHASE.load(Ordering::Relaxed)
}

/// The current stage clock and the last time each sampler stage ended (`stage_mark`).
#[cfg(feature = "seal-breakdown")]
#[doc(hidden)]
pub fn stage_marks() -> (u64, [u64; 32]) {
    let now = STAGE_EPOCH.elapsed().as_nanos() as u64 + 1;
    (
        now,
        std::array::from_fn(|i| STAGE_MARKS[i].load(Ordering::Relaxed)),
    )
}

/// Resets the seal stage counters (`seal_breakdown`). Not part of the crate's API.
#[cfg(feature = "seal-breakdown")]
#[doc(hidden)]
pub fn reset_seal_breakdown() {
    for c in &DIAG {
        c.store(0, Ordering::Relaxed);
    }
}

/// Time spent in each seal stage and the sampler's worst stalls since the last reset.
#[cfg(feature = "seal-breakdown")]
#[doc(hidden)]
pub fn seal_breakdown() -> serde_json::Value {
    let get = |d: Diag| DIAG[d as usize].load(Ordering::Relaxed);
    let ms = |d: Diag| get(d) as f64 / 1e6;
    let us = |d: Diag| get(d) as f64 / 1e3;
    serde_json::json!({
        "chunks": get(Diag::Chunks),
        "packMs": ms(Diag::PackNs),
        "compressMs": ms(Diag::CompressNs),
        "writeMs": ms(Diag::WriteNs),
        "syncDataMs": ms(Diag::SyncNs),
        "tailRotateMs": ms(Diag::TailRotateNs),
        "rollCompactMs": ms(Diag::RollCompactNs),
        "rolls15m": get(Diag::RollsWritten),
        "hourCompactions": get(Diag::HourCompactions),
        "samplerMaxEncodeUs": us(Diag::SamplerMaxEncodeNs),
        "samplerMaxTailOpenUs": us(Diag::SamplerMaxTailOpenNs),
        "samplerMaxTailWriteUs": us(Diag::SamplerMaxTailWriteNs),
        "samplerMaxSealSubmitUs": us(Diag::SamplerMaxSealSubmitNs),
        "maxLzArena": get(Diag::MaxLzArena),
        "maxPackedProc": get(Diag::MaxPackedProc),
    })
}
