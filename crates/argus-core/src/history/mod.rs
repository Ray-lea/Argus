//! Append-only system and process history, partitioned by UTC day. The live
//! sampler publishes ten minutes of unrounded system samples independently of
//! the five-second frames. Times and spans are milliseconds. System readings
//! average finite samples independently; CPU peak is their maximum. Process
//! working set, dedicated GPU memory, threads and handles are frame maxima.
//!
//! Raw days use `ARGH\x05` (v5) and sealed minute-merged days use `ARGH\x06`
//! (v6). Legacy `0.8` raw days (`ARGH\x03`) and sealed days (`ARGH\x04`) remain
//! readable in place with unchanged semantics; an active UTC day already opened
//! in v3 before upgrade continues in v3 until UTC midnight. Pre-0.6 v1/v2 files
//! are not read, and a day begun in one restarts in v5.
//!
//! # Version 5 (Raw Days)
//!
//! `YYYY-MM-DD.hist` begins with `ARGH\x05`. Every record is self-framing and
//! integrity-checked: `head: u8` (`(tag << 4) | len.min(15)`), optional ULEB128
//! `len - 15` when the low nibble is `15`, `len` payload bytes, and a trailing
//! little-endian `u32` Castagnoli CRC-32C over header and payload.
//!
//! * `1` (`V5_CHANNEL`): compact binary channel definition or label update
//!   (ULEB128 index, service/device flags, `first` timestamp `i64`, and
//!   length-prefixed UTF-8 `key`, `unit`, `group`, `label`, optional `device`).
//! * `2` (`V5_PROGRAM`): batched program-name dictionary entries (`first_id`,
//!   `count`, length-prefixed UTF-8 names).
//! * `3` (`V5_INSTANCE`): batched process identities (`first_id`, `count`,
//!   program-id reference or inline name, ULEB128 `pid`, delta-coded `created`).
//! * `4` (`V5_MARKER`): 25-byte session evidence (`kind: u8` — 1 start,
//!   2 disabled, 3 exit — plus wall, boot estimate and unbiased awake `i64` ms).
//! * `5` (`V5_PRESENCE`): channel presence bitmap in catalog order, low bit first.
//! * `6` (`V5_KEYFRAME`): opens an independent causal chunk (up to 180 contiguous
//!   frames, reset at any timestamp discontinuity). Resets `ChunkPredictor` and
//!   both `CausalLzEncoder` windows; stores clock header, `.proc` slice length
//!   and `sys_lz` system token slice.
//! * `7` (`V5_DELTA_FRAME`): appends one frame with explicit 1-byte awake-jitter
//!   or general delta clock header, `.proc` slice length and `sys_lz` slice.
//! * `15` (`V5_STD_DELTA`): appends one regular `+5,000 ms` frame (`span = 5,000`,
//!   `awake` step `5,000` or `0`), packing `(proc_slice_len << 1) | zero_awake`
//!   and `sys_lz`.
//! * `8` (`V5_SYS_ROLL`): quarter-hour (`ROLL_MS`) system summary storing frame
//!   range, timestamps, CPU peak frame/value, active-channel bitmap and lossless
//!   excess-coded `(n, low, high, sum)` bands.
//! * `10` (`V5_SEALED_CHUNK`): seals up to 180 contiguous frames (15 minutes)
//!   into columnar Deflate planes for system channels in `.hist` and a matching
//!   CRC-32C columnar Deflate blob in `.proc`. While a chunk is still open,
//!   each committed 5-second frame is appended as a CRC-32C `V5_TAIL_FRAME`
//!   record to `YYYY-MM-DD.tail` (`ARGT\x01`); reopening after an unclean stop
//!   unpacks intact `.tail` frames into `.hist` and `.proc` before truncating
//!   any torn tail.
//!
//! System channels in `sys_lz` encode a changed-channel bitmap followed by
//! unit-aware deltas; aggregate totals (`diskRead`, `diskWrite`, `netReceive`,
//! `netSend`, `gpu`, `cpuPeak`) predict from the same frame's component device
//! channels before encoding any residual. `CausalLzEncoder` references only
//! strictly earlier bytes in the same open chunk (or sets its verbatim bit when
//! incompressible), so committed frames are never rewritten and remain 100%
//! decodable if a later append is torn.
//!
//! `YYYY-MM-DD.proc` begins without a header and holds per-frame `proc_lz`
//! slices committed by tags `6`, `7` and `15`. Each slice ends with a 2-byte
//! trailer `(crc32c & 0x7fff)` whose top bit is fixed to `0`. Inside `proc_lz`,
//! frames delta-code sorted roster keep-masks, top-8 program counts, changed-row
//! masks and per-metric deltas (with CPU-proportional power prediction and
//! multi-adapter `gpu_shares`). The writer flushes `.proc` before `.hist`;
//! Curve and event scans never read or decompress `.proc`.
//!
//! `YYYY-MM-DD.roll` begins with `ARGR\x01` and stores CRC-32C packets of
//! flag-compressed lossless `Totals` (`tag = 1` for 15-minute windows, `tag = 2`
//! for 1-hour super-rolls). `YYYY-MM-DD.idx` begins with `ARGI\x01` and records
//! append-only checkpoint spans (`[start_u32, end_u32, inner_packets...]`)
//! summarizing each chunk in a single `V5_IDX_CHUNK` (`tag = 9`) descriptor.
//! Missing or damaged `.idx` and `.roll` sidecars fall back cleanly to `.hist`
//! and `.proc`.
//!
//! # Version 6 (Sealed Minute Days)
//!
//! `ARGH\x06` replaces a raw day atomically during background maintenance while
//! preserving tags `1`, `2`, `3` and `5`, quarter-hour compressed system rolls
//! (`tag = 8`), `V6_BLOCK` (`tag = 10`, up to five UTC minutes with separated
//! `sys_blob` and `proc_blob` payloads so curves and event detection skip
//! process bytes), `V6_GAP` (`tag = 11`), `V6_EDGES` (`tag = 12`), `V6_SEALED`
//! (`tag = 13`, payload `END6`) and `V6_HOUR_ROLL` (`tag = 14`, 1-hour process
//! summaries).
//!
//! # Quantization and Error Bounds
//!
//! Every channel and process quantizer uses unbiased round-to-nearest-even
//! (`f64::round_ties_even` / dyadic tie-to-even), preserves `-inf` (device
//! absent), `NaN` (no reading) and `0.0` (nonzero finite readings never collapse
//! to zero), canonicalizes values before accumulating summaries so saved rollups
//! agree with frame-by-frame aggregation, and strictly preserves `<` / `>=`
//! ordering across all event detection thresholds (`75 / 85 / 90` for percent,
//! celsius and `memUsed / memTotal`; `1 B/s` and integer `MiB/s` rate thresholds;
//! `0.1 / 0.3 / 0.8 / 2.0` process power tiers):
//!
//! * `"bytes"`: `memTotal` is stored bit-exact (`f64`); other system and process
//!   byte quantities use 14-bit dyadic below `0.125 B`, `0.0625 B` up to
//!   `1,024 B`, `128 B` on `1 KiB..1 MiB` (exact on all `4 KiB` pages),
//!   `16 KiB` / 13-bit dyadic below `1 GiB`, `1 MiB` on `1..10 GiB`, `4 MiB` on
//!   `10..64 GiB` and 14-bit dyadic above `64 GiB`; error
//!   `<= max(ui_min_display_step / 10, |v| * 1e-4)`.
//! * `"bytesPerSecond"`: 14-bit dyadic below `1 B/s`, `0.1 B/s` (`<= 16 B/s`),
//!   network rates `1..64 B/s` up to `1 MiB/s` and 14-bit dyadic above `1 MiB/s`;
//!   process disk/I/O rates `1..64 B/s` up to `1 MiB/s` and 14-bit dyadic above
//!   `1 MiB/s` (`v6` stores minute rate sums without second-stage coarse rounding);
//!   error `<= max(ui_min_display_step / 10, |v| * 1e-4)`.
//! * `"percent"`: 14-bit dyadic below `2^-6 %`, `1/128 %` (`<= 10%`), `1/64 %`
//!   (`<= 25%`), `1/32 %` (`<= 128%`) and 14-bit dyadic above `128%`, error
//!   `<= max(0.01..0.1%, |v| * 1e-4)` with exact threshold guards at `75 / 85 / 90`.
//! * `"celsius"`: 14-bit dyadic below `0.125 °C`, `0.125 °C` (`<= 1,024 °C`) and
//!   14-bit dyadic above `1,024 °C`, with exact threshold guards at `75 / 85 / 90`.
//! * `"watts"`: 14-bit dyadic below `2^-6 W`, `1/128 W` (`<= 10 W`), `0.125 W`
//!   (`<= 1,024 W`) and 14-bit dyadic above `1,024 W`.
//! * `"volts"`: 14-bit dyadic below `2^-10 V`, `2^-13 V` (`<= 1 V`) and 13-bit
//!   dyadic above `1 V`, error `<= max(0.0001 V, |v| * 1e-4)`.
//! * `"milliwatts"`: 14-bit dyadic below `1 mW`, `0.25 mW` (`<= 128 mW`), `8 mW`
//!   (`<= 65,536 mW`) and 14-bit dyadic above `65,536 mW`.
//! * `"megahertz"`: 14-bit dyadic below `1 MHz`, `1.5 MHz` (`<= 16,384 MHz`) and
//!   14-bit dyadic above `16,384 MHz`.
//! * `"rpm"`, `"count"`: 14-bit dyadic below `0.25`, `0.125` (`<= 1,024`) and
//!   13-bit dyadic above `1,024`. Process `threads` and `handles` are exact `u32`.
//! * `"milliseconds"`: 14-bit dyadic below `2^-6 ms`, `1/64 ms` (`<= 128 ms`) and
//!   13-bit dyadic above `128 ms`.
//! * Process `"power"`: 14-bit dyadic below `2^-6`, `0.000625..0.01` (`<= 16`)
//!   and 14-bit dyadic above `16`, preserving exact power tiers.
//!
//! # Legacy Version 3 and Version 4
//!
//! `YYYY-MM-DD.hist` in v3 begins with `ARGH\x03`. Each record is a `u8` tag,
//! little-endian `u32` payload length and payload:
//!
//! * `3`, channel definition: UTF-8 JSON pair `[local index, HistoryChannel]`.
//!   A new index appends a channel; a repeated index changes its display label.
//! * `4`, process identity: UTF-8 JSON pair `[local index, {name, pid, created}]`.
//!   Creation time is Unix ms; nonpositive denotes unavailable.
//! * `5`, session: `kind: u8` (`1` start, `2` disabled, `3` exit), wall time,
//!   estimated boot time and unbiased interrupt time, each `i64` ms.
//! * `6`, frame: timestamp and unbiased clock `i64`, span `u32`, process offset
//!   `u64`, process length `u32`, then channel values in index order (`f64` for
//!   `"bytes"`, `f32` for other units; `NaN` = no reading, `-inf` = absent).
//! * `7`, quarter-hour system acceleration record: first, last and CPU peak
//!   frame `i64`, frame count `u32` and highest peak `f64`, followed per channel
//!   by count `u32` and sum, minimum and maximum `f64`.
//! * `8`, channel presence: bitmap in catalog order, low bit first.
//! * `16`, `PROGRAMS`: 34-byte top-8 active program count table (`total: u16`
//!   plus eight `(identity_id: u16, count: u16)` pairs).
//!
//! Legacy `YYYY-MM-DD.proc` contains byte ranges committed by tag `6`: ULEB128
//! identity index (bit 16 omits network, bit 17 omits threads and handles, bit
//! 18 appends multi-adapter `gpu_shares`), `flags: u8`, nonzero CPU/GPU `f32`
//! (bits `0..=1`), page-coded working set, I/O rate, network rate, threads and
//! handles, optional disk read/write, GPU memory and power (bits `2..=6`), and
//! optional four-rate fractional divisor mask (bit `7`). Legacy `YYYY-MM-DD.roll`
//! stores `[tag = 1, len: u32]` 5-minute `(identity_id, Totals)` summaries, and
//! legacy `YYYY-MM-DD.idx` stores `[tag = 1, len: u32]` checkpoint spans of
//! copied metadata and tag-9 `FRAME_RUN` descriptors (`checkpoints.rs`). Sealed
//! legacy days use `ARGH\x04` (`minute.rs`).
//!
//! Device keys use the Windows interface GUID for NICs and case-folded FNV-1a 64
//! over PnP/PCI/serial or unambiguous model identifiers for disks and GPUs;
//! board fans use controller channels and batteries aggregate across packs.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::OsStr;
use std::fs;
#[cfg(not(test))]
use std::fs::{File, metadata};
#[cfg(test)]
mod test_files;
use std::fs::OpenOptions;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(test)]
use test_files::{File, metadata};

use arc_swap::ArcSwap;
use serde::Serialize;

use crate::collector::Snapshot;

/// Length of one frame.
pub const FRAME_MS: i64 = 5_000;
/// Slowest background cadence plus one frame of slot alignment jitter.
pub const MAX_CADENCE_MS: i64 = 30_000 + FRAME_MS;
mod events;
pub use events::{HistoryEvent, HistoryEvents, HistoryTop, ResourceKind, events};
mod options;
pub use options::*;
mod directory;
pub(crate) use directory::owned_directory;
pub use directory::{prepare_directory, select_directory, validate_directory};
mod maintenance;
pub use maintenance::{maintain, maintain_at, maintain_until};
mod migration;
pub use migration::{Moved, move_records};
mod standard_access;
pub use standard_access::{StandardRightsDenied, denied_to_standard_rights};
mod health;
pub use health::{
    WriteFailure, latest_write_failure, write_failure, write_failures_begun, write_failures_changed,
};
mod minute;
mod minute_v6;
use minute::{MINUTE_MAGIC, MINUTE_MS, MINUTE_VERSION, Minute, V4_MAGIC, V4_VERSION};

mod catalog;
mod checkpoints;
mod encoding;
mod files;
mod gpu_shares;
mod index;
mod lz;
mod quant;
mod reading;
mod recorder;
mod series;
mod summaries;
mod table;
mod usage;
mod v5;
/// The observation of chosen programs. Its file lives in the history folder
/// and falls under that folder's lease, retention and moves, so it is kept
/// here; other code names it as `crate::watch`.
pub mod watch;
mod writer;

pub use catalog::{HistoryChannel, channels};
pub use files::clear;
pub use gpu_shares::GpuAdapterUse;
pub use index::{Gap, index_memory, sweep_index_cache};
pub use reading::{FrameProcess, HistoryFrame, ProgramCount, frame, range};
pub use recorder::{HistoryRecorder, recent_memory, recent_size};
pub use series::{Column, HistorySeries, SERIES_BUCKETS_MS, series};
pub use table::{HistoryTable, TableProcess, TableSort, table, table_sorted};
pub use usage::{Breakdown, HistoryEstimate, HistoryUsage, usage, usage_with};
#[cfg(feature = "seal-breakdown")]
#[doc(hidden)]
pub use writer::{reset_seal_breakdown, seal_breakdown, stage_marks, worker_phase};

// The parts share their items with one another and with the modules above
// (`use super::*`) through this module.
use catalog::*;
use checkpoints::*;
use encoding::*;
use files::*;
use gpu_shares::*;
use index::*;
use reading::*;
use recorder::*;
use series::*;
use summaries::*;
use table::*;
use usage::*;
use writer::*;

/// The live adapter index for a recorded `gpu.<id>.<metric>` device id.
/// Only a unique match in the current hardware snapshot has a number.
pub fn gpu_index(hw: &crate::hardware::Hardware, id: &str) -> Option<usize> {
    let mut matches = hw
        .gpus
        .iter()
        .enumerate()
        .filter_map(|(index, gpu)| (gpu_id(hw, gpu)? == id.as_bytes()).then_some(index));
    let index = matches.next()?;
    matches.next().is_none().then_some(index)
}

/// Legacy v3 raw day format (`0.8.0`), read seamlessly and continued if today's
/// file was already opened in v3 before upgrade.
const V3_MAGIC: &[u8; 5] = b"ARGH\x03";
const V3_VERSION: u8 = V3_MAGIC[4];
/// Current v5 raw day format (`ARGH\x05`, causal LZ77 + columnar sealed chunks
/// with process payloads in `.proc`, pre-seal frame WAL in `ARGT\x01` `.tail`,
/// checkpoints in `ARGI\x01` `.idx`, and quarter-hour / one-hour summaries in
/// `ARGR\x01` `.roll`).
/// Sealed days may be v6 (`minute::MINUTE_MAGIC`) or legacy v4 (`minute::V4_MAGIC`).
const MAGIC: &[u8; 5] = v5::V5_MAGIC;
/// The version byte of `MAGIC`, which also tells a current raw day (`Index::version`)
/// from legacy raw (`V3_VERSION`) or sealed days (`MINUTE_VERSION`, `V4_VERSION`).
const VERSION: u8 = MAGIC[4];
const DAY_MS: i64 = 86_400_000;
// A normal day holds 17,280 frames. Reject oversized files before allocating or repairing.
const MAX_FILE_BYTES: usize = 128 << 20;
const MAX_METADATA_BYTES: usize = 16 << 10;
const MAX_CHANNELS: usize = 512;
const MAX_INSTANCES: usize = 65_536;
const MAX_FRAME_ROWS: usize = MAX_INSTANCES;
// Ten minutes at the sampler's shortest supported cadence (250 ms), inclusive.
pub(crate) const MAX_RECENT: usize = 2401;
pub const RECENT_MS: i64 = 10 * 60_000;
const MAX_FRAMES: usize = 100_000;
const MAX_POINTS: usize = 4096;
const MAX_BUCKETS: usize = 100_000;
const MAX_QUERY_CELLS: usize = 2_000_000;

#[cfg(test)]
mod tests;
