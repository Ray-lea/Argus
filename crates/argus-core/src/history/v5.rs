//! Version 5 raw day storage (`ARGH\x05`), pre-seal frame write-ahead log
//! (`ARGT\x01`), compressed incremental checkpoints (`ARGI\x01`), and
//! deflate-packed quarter-hour and one-hour process summaries (`ARGR\x01`).
//!
//! Layout of `YYYY-MM-DD.hist` (`ARGH\x05`):
//! - 5-byte header `ARGH\x05`.
//! - Self-framing CRC-32C records: `[head: u8, (len_ext: uvar), payload..., crc32c: u32]`
//!   where `head = (tag << 4) | len.min(15)` and `crc32c` covers `head`, `len_ext`,
//!   and `payload`.
//! - Tags:
//!   - `1` (`V5_CHANNEL`): compact binary channel definition (single or deflated batch).
//!   - `2` (`V5_PROGRAM`): compact program-name dictionary batch (plain or deflated).
//!   - `3` (`V5_INSTANCE`): compact process identity batch (plain or deflated).
//!   - `4` (`V5_MARKER`): 25-byte session / stop clock evidence.
//!   - `5` (`V5_PRESENCE`): channel presence bitmap.
//!   - `6` (`V5_KEYFRAME`): opens an independent causal chunk (up to 180 frames / 15 minutes
//!     written, bounded to `MAX_CHUNK_FRAMES = 240` on read).
//!   - `7` (`V5_DELTA_FRAME`): appends one 5-second frame with explicit clock jitter header.
//!   - `8` (`V5_SYS_ROLL`): quarter-hour (`ROLL_MS`) lossless system summary.
//!   - `10` (`V5_SEALED_CHUNK`): seals up to 180 contiguous frames in columnar Deflate planes
//!     with a matching CRC-32C sealed process blob in `.proc`.
//!   - `15` (`V5_STD_DELTA`): appends one regular `+5,000 ms` frame.
//!
//! The sidecars use the same packets: `.tail` holds dictionary records and
//! `V5_TAIL_FRAME` (`11`) frames, `.idx` holds `V5_IDX_CHUNK` (`9`) checkpoints.
//!
//! Submodules, by part of the format: `packet` (framing), `dictionary`
//! (channel, program and instance records), `predictor`, `sys_frame`,
//! `proc_state` and `proc_frame` (the frame codecs), `frame_payload` (live
//! frame packets), `sealed_chunk`, `sealed_sys`, `sealed_proc` and
//! `proc_columns` (sealed chunks), `chunk_read` (visiting a chunk's frames),
//! `tail` and `tail_incremental` (`.tail`), `checkpoints` (`.idx`),
//! `sys_roll` and `totals` (summaries in `.hist` and `.roll`).

use super::lz::{
    CausalLzDecoder, CausalLzEncoder, DeflateFeed, deflate_compress_to_sink, deflate_compress_vec,
    deflate_decompress_bounded,
};
use super::quant::*;
use super::*;
use std::ops::Range;

pub(super) const V5_MAGIC: &[u8; 5] = b"ARGH\x05";
pub(super) const V5_VERSION: u8 = V5_MAGIC[4];
pub(super) const V5_IDX_MAGIC: &[u8; 5] = b"ARGI\x01";
pub(super) const V5_ROLL_MAGIC: &[u8; 5] = b"ARGR\x01";
pub(super) const V5_TAIL_MAGIC: &[u8; 5] = b"ARGT\x01";
pub(super) const HOUR_ROLL_MS: i64 = 3_600_000;

/// Maximum frames permitted inside one `V5ChunkRef` (`V5DayWriter` emits `<= 180`).
pub(super) const MAX_CHUNK_FRAMES: u16 = 240;
/// Maximum quarter-hour system summaries accepted per day; a normal day has 96.
pub(super) const MAX_DAY_SUMMARIES: usize = 512;
/// Maximum `.idx` checkpoint inflate output size (`1 MiB`).
pub(super) const MAX_IDX_BLOCK_BYTES: usize = 1 << 20;

pub(super) const V5_CHANNEL: u8 = 1;
pub(super) const V5_PROGRAM: u8 = 2;
pub(super) const V5_INSTANCE: u8 = 3;
pub(super) const V5_MARKER: u8 = 4;
pub(super) const V5_PRESENCE: u8 = 5;
pub(super) const V5_KEYFRAME: u8 = 6;
pub(super) const V5_DELTA_FRAME: u8 = 7;
pub(super) const V5_SYS_ROLL: u8 = 8;
/// Checkpoint-only compact chunk descriptor inside `ARGI\x01`.
const V5_IDX_CHUNK: u8 = 9;
/// Sealed multi-frame chunk (`1..=180` frames) inside `ARGH\x05`.
pub(super) const V5_SEALED_CHUNK: u8 = 10;
/// Live rolling tail frame inside `ARGT\x01` (`YYYY-MM-DD.tail`).
pub(super) const V5_TAIL_FRAME: u8 = 11;
/// Delta frame with implicit regular 5-second step (`ts += 5000, span == 5000`, 2-byte CRC-16).
pub(super) const V5_STD_DELTA: u8 = 15;

pub(super) const NONE_U32: u32 = u32::MAX;

mod checkpoints;
mod chunk_read;
mod dictionary;
mod frame_payload;
mod packet;
mod predictor;
mod proc_columns;
mod proc_frame;
mod proc_state;
mod sealed_chunk;
mod sealed_proc;
mod sealed_sys;
mod sys_frame;
mod sys_roll;
mod tail;
mod tail_incremental;
#[cfg(test)]
mod test_support;
mod totals;

pub(super) use checkpoints::*;
pub(super) use chunk_read::*;
pub(super) use dictionary::*;
pub(super) use frame_payload::*;
pub(super) use packet::*;
pub(super) use predictor::*;
pub(super) use proc_columns::*;
pub(super) use proc_frame::*;
pub(super) use proc_state::*;
pub(super) use sealed_chunk::*;
pub(super) use sealed_proc::*;
pub(super) use sealed_sys::*;
pub(super) use sys_frame::*;
pub(super) use sys_roll::*;
pub(super) use tail::*;
pub(super) use tail_incremental::*;
#[cfg(test)]
pub(super) use test_support::*;
pub(super) use totals::*;
