# History and process observation

This page describes the history file format, writing, background maintenance, queries, and history events, as well as the process observation module and observation file.

## History

`history/` aggregates system readings and the top resource-using processes into 5-second frames stored by UTC day. New raw daily files use v5 (`ARGH\x05`), and minute-merged files use v6 (`ARGH\x06`). Argus also reads v3 raw and v4 minute-merged files written by v0.8.0. After an upgrade, it continues appending to the current day's v3 file until midnight UTC, then starts a v5 file. Argus skips daily files with other format versions and leaves their contents intact. By default, history keeps 30 days with a 2 GiB cap, and daily files older than 7 days are merged to one frame per minute.

Each frame calculates average disk read and write rates per process instance. If a process has not started yet or has already exited at the time of a sample, that sample counts as zero. If a process is running but its counters are missing, that sample is left out of the average. A direction with no valid reading in the whole frame stays unknown. The same averages are used to select the processes to keep and to write the history file.

At each 5-second window commit boundary (`flush_window`), each frame also summarizes the top 8 programs by process count and the total program count from the window's last sampled process-name list, avoiding per-second sorting and counting; programs are grouped by name case-insensitively. After minute merging, each minute retains the counts from its last frame. Changes to recorded groups and the process limit take effect on the next sample.

History supports finding the nearest frame by time, computing usage summaries, clearing records, and expiring old data. Sampling gaps appear as breaks in charts. When the first sample of a new frame arrives, the recorder reads the awake clock before writing the previous frame. This keeps disk wait time out of the sampling interval.

Live recording, raw daily indexes, and cross-day queries share `index::gap`, so the **History** page and MCP use identical gap evaluation. Stopping recording, system restarts, and sleep are checked first. When no exit marker is present and adjacent frame starts are at most 35 seconds apart, startup time, awake clock, and frame boundaries are combined to recognize 10-second or 30-second background sampling with a one-frame tolerance. When evidence for a short interval is insufficient, `unknown` is returned. Gap evaluation never backfills samples or alters a frame's covered duration. Merged days continue reading the gaps stored in the file.

For long gaps in v5 daily files, the recorder also checks recording sessions. When adjacent frames share a boot time, awake and system clock deltas differ by at most 2 seconds and no new session intervenes, the gap is `unknown`. Reopening a recording on the same day retains the start marker to distinguish an unexpected exit from a display-off pause. Normal UTC day rollover writes a marker too, so only a marker earlier than the first frame's start counts as evidence of a restart across midnight. Unmerged v3 files retain the earlier rules. Minute-merged v6 files keep gaps within each day and the first frame's session marker. Cross-day gaps are evaluated under v6 rules.

### Files and modules

`history/` is organized into submodules, with entry points and public interfaces in the parent file:

| Submodules | Responsibility |
| --- | --- |
| `options.rs`, `catalog.rs`, `recorder/` | Recording options, channel catalog, 5-second frame recording, per-program aggregation, and last-10-minute in-memory snapshots |
| `quant/`, `lz.rs` | Unbiased tiered quantization, variable-length and bitmask encoding, CRC-32C checksums, and open-block causal LZ77 with block compression |
| `v5/` | v5 raw daily file format: packet framing, dictionary, predictive coding, 15-minute columnar block sealing, `.tail` write-ahead log, `.idx` checkpoints, and `.roll` summaries |
| `minute_v6/` | v6 minute-merged daily files: per-minute aggregation, canonical rounding, 5-minute system/process blocks, and 15-minute summaries |
| `encoding.rs`, `minute.rs`, `checkpoints.rs`, `gpu_shares.rs` | 0.8-compatible v3/v4 reading and writing, legacy checkpoints, and multi-GPU per-process GPU share encoding |
| `writer/` | Opening and writing daily files: sampling-thread staging, two-generation `.tail` rotation, background `argus-hist-seal` sealing thread, and truncated-tail recovery |
| `index/`, `summaries.rs` | Daily index construction, bounded LRU cache with idle reclamation, decode cache, and `.tail` overlay |
| `reading.rs`, `series.rs`, `table/`, `events.rs` | Cross-day frame/curve/gap queries, parallel range process-table aggregation, and historical resource event scanning |
| `marker.rs`, `publication.rs` | History directory markers, read/write locks, directory leases, renaming, deletion and quarantine when replacing or deleting daily files |
| `files.rs`, `maintenance.rs`, `usage.rs`, `directory.rs`, `migration.rs`, `health.rs` | Daily file cleanup and retention, storage accounting, directory migration, write health, and cross-privilege verification (`standard_access.rs`) |

### Writing and exit

v5 seals columnar blocks every 15 minutes (up to 180 frames). Before sealing, each committed 5-second frame appends a CRC-32C-checked frame record to `YYYY-MM-DD.tail`, including the final frame that triggers a block seal. At each quarter-hour boundary, after 180 frames, after a gap exceeding 1 minute, or during clean shutdown, the background thread `argus-hist-seal` seals the block into `.hist` and `.proc` without blocking the sampling thread on disk I/O. `.tail` rotates across two generations (`.tail` and `.tail1`), deleting the covered generation only after the sealed block is written and flushed to disk.

If `.tail` cannot be opened or a write fails, Argus logs a rate-limited diagnostic and falls back to writing causal LZ frames directly into `.hist` and `.proc` without interrupting recording. On reopen, complete unsealed `.tail` frames are validated, deduplicated, and replayed onto a copy of the index first, before checking commit boundaries and tail checksums and truncating any partial tail. Unrecoverable corrupt `.tail` files are renamed to `.tail.bad` or `.tail1.bad` and left on disk rather than deleted.

> [!NOTE]
> If collection blocks for more than 2 seconds on exit, the host proceeds with shutdown and the uncommitted final frame may be lost.

Both normal exits and exits triggered after launching an update installer give the sampling thread 2 seconds to flush the final frame.

### Precision

Readings are quantized by unit before saving: each value's error does not exceed the larger of one-tenth of the display step for its unit tier or 1/10,000 of the value; zero stays zero, and values on either side of event thresholds do not cross the threshold. Per-process disk and I/O rates use separate process-rate tiers with an error of at most 100 B/s between 16 B/s and 1,000,000 B/s—wider than system byte-rate tiers. Unit tiers and error bounds are verified by `promised_bound` in the `quant.rs` tests.

The following items exceed that bound:

- Minute-merged per-process average memory reuses the raw daily file's memory grid, differing by at most one grid step—up to roughly 1.6× the bound between 1 MiB and 128 MiB.
- Combined disk read/write sums the separately quantized read and write values, reaching up to roughly 1.6× the bound in raw daily files plus merge rounding after minute merging.
- When readings within a single minute cross a tier boundary (for example, CPU usage crossing 10%), that minute inherits the coarser side's error bound.

### Background maintenance

Background maintenance runs at startup, on UTC day rollover, on settings updates, and roughly once per hour while recording. Maintenance first removes whole sets of files from the oldest days to enforce the day count and total byte caps; the current UTC day and any daily file still being written are always kept.

Minute merging writes each day to a separate temporary file, flushes and atomically replaces the main file, and then removes the original detail and index files. Minute frames store per-channel averages and extrema, peak CPU, and process summaries. Sub-minute queries detect minute resolution from the 60,000 ms frame span.

`.proc` is created only when process details are first sealed. A daily file that ended before any block was sealed and was not reopened afterward has no `.proc`, and merging reads those frames' details from `.tail`. When merging a daily file fails because of invalid records, later maintenance in the same process does not retry it while the main file's length and modification time stay unchanged, avoiding a full reread every hour; other failures (such as the file being in use) are retried as usual. Such daily files are left as they are and are removed by the retention period once they expire.

Daily storage usage is estimated by multiplying actual 5-second frame bytes written by 17,280; when no sample with the same configuration is available, it is estimated from the enabled groups and process count.

### Queries

Curves and range process tables read from valid summaries and fall back to raw frames if summaries are missing or damaged. The last 10 minutes of samples are exposed to the query thread through an immutable snapshot.

A single history curve query returns at most 100,000 time buckets, and each row in the range process table carries at most 4,096 trend points.

AI access queries by process ID (`tables_of_pid`) use the same accumulation logic as the range process table without its 500-row limit. One read produces all trends from the same records, filtering out other processes before accumulation. Each trend uses the requested bucket width. Totals and the final bucket end at the requested interval boundary.

The `npu` channel stores the busiest device's utilization and `npu.<id>.util` stores each device's utilization. The model and its ordinal among devices with that name determine the ID. Per-process NPU readings share the adapter records indexed by channel number. Queries separate GPU, NPU and per-device readings by channel category. Each process record stores details for up to four adapters. Additional adapters can lose process attribution, but device totals are stored separately.

In 5-second frames and merged minute records, GPU and NPU share the same process slots, ranked by the higher of the two utilization values. When several adapters fill all four detail entries, the total GPU and NPU utilization of the process takes priority, and GPU use that cannot be broken down counts as unattributed. Process records already dropped by an earlier merge cannot be recovered.

On the day of an upgrade from v0.8.0, the writer continues appending to the existing v3 file. It records per-process NPU use even while the GPU is idle. A measured zero remains distinct from a missing reading after merging into minutes.

### History events

History events aggregate flushed frames by UTC calendar minute. Sustained CPU, temperature, memory usage, GPU, NPU, receive rate and combined disk read/write values trigger events independently. `RULES` in `history/events.rs` defines their thresholds.

Two qualifying segments separated by at most 3 minutes are merged, with peak values and process attribution spanning the merged interval. Recording gaps of 10 minutes or longer follow session markers and are returned as separate segments.

Scanning reuses daily indexes, and minute evaluations for completed days are stored in a bounded in-memory cache. Daily indexes are kept within 24 MiB on a least-recently-used basis, evicting the least-recently-read day first so short-range queries still hit recent days after a long-range query. Daily indexes unread for more than 45 seconds are evicted and their table capacity shrunk by `history::sweep_index_cache` so viewing the **History** page does not leave memory resident indefinitely.

For curves spanning at least two days with at least one minute per point, `history::plot_series` reuses decoded values. It aggregates missing raw v5 frames during decoding without caching them afterward. The UI retains the aggregate and reads only the new tail on subsequent updates. Daily index memory estimates include shared decoded values.

Settings also reads daily indexes to estimate history disk usage. Two seconds after leaving History or Settings, the UI calls `history::release_indexes_before` to reclaim indexes last read before the page switch. Queries on the new page keep their indexes, and ongoing tasks retain their own references. Another page switch during the delay cancels the pending reclamation.

Once the latest 500 events are determined, process summaries or detail records for those intervals are loaded on demand and instances are merged by process name.

## Process observation

`history/watch.rs` and `history/watch/` implement [Process observation](../../guide/history.md#process-observation): continuously recording a user-selected program and any instances launched afterward without being bounded by the history top-process limit. Because the observation file shares the history directory's lease, retention policy, and migration, it is a submodule of history; other code references it via `argus_core::watch`. Observation records on the sampling thread alongside sampling.

On disk, records are stored in `program-watch.v2.bin` (`ARGWCH02` v2 format) inside the history directory. Version 0.8.0 `program-watch.v1.bin` (`ARGWCH01`) files are parsed directly during read-only queries; when opened for recording or maintenance, they are atomically upgraded to v2 via a temporary file `program-watch.v2.upgrade-tmp`, storing readings at v2 quantization precision.

A v2 file consists of a header, a write-ahead log, and a segment store. New sample points are written first into 256 fixed-size WAL slots (rotating across two groups) and sealed every 128 points into an immutable columnar compressed segment written to free space in the segment store. Superseded bytes (WAL slots of sealed points and old segments prior to eviction or compaction) are zeroed or reused only after the flush batch containing their replacement writes is confirmed on disk. Flushing runs on a dedicated background thread per file so the sampling thread never waits on disk flushes; if reclamation is held up by a slow flush, new samples buffer in memory. Shutdown waits up to 1 second before writing buffered in-memory data without waiting on the write barrier.

NPU utilization uses bit 14 of the presence bitmap (counting from zero) and a separate percentage column. When that bit is set, each WAL slot stores GPU and NPU utilization as two 16-bit integers with 0.0025 percentage point precision. A clear bit retains the original floating-point GPU layout. Older records have no NPU reading.

On reopen, a WAL entry is treated as already sealed only if its sequence number falls within the sequence range of an intact segment; remaining entries are recovered in sequence order. If a sequence gap is found between intact segments, corruption is reported once and the reported position is recorded in a dual-slot acknowledgement block in the header so it is not reported repeatedly.

`WatchRecorder` registers active directories in an `ArcSwap` table and publishes generation-stamped observation snapshots—composed of `WatchEntryRing` (sealed 128-point columnar segments) and `ChunkedRing` (the last 10 minutes of live samples)—to a shared `RwLock`. `WatchRecorder::query_series` clones a chunk-refcounted snapshot handle to run read-only curve queries, skipping segments outside the requested time window without blocking the sampling thread, and falling back to read-only file reads when observation is not open on the sampling thread.

Submodules under `history/watch/` are organized as follows:

| Submodules | Responsibility |
| --- | --- |
| `watch.rs`, `identity.rs`, `program.rs`, `chunks.rs`, `series.rs` | Observation action entry points, program identity verification, running-instance tracking, `ChunkedRing` recent samples, and curve view assembly |
| `v2/` | v2 format: 122-byte WAL slot codec, 14-column layout and 128-point columnar compressed segments, and `WatchEntryRing` copy-on-write ring |
| `store/` | Observation file storage (capped at 7 days / 131,072 points / 32 MiB), background flushing, batch-gated reclamation and segment compaction, truncated-tail recovery, and atomic v1 upgrades |
