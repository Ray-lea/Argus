# History and process observation

This page describes the history file format, writing, background maintenance, queries, and history events, as well as the process observation module and observation file.

## History

`history/` aggregates system readings and the top resource-using processes into 5-second frames stored by UTC day. Daily files are v3, and minute-merged files are v4; pre-0.6 v1/v2 daily files are not read. By default, history keeps 30 days with a 2 GiB cap, and daily files older than 7 days are merged to one frame per minute.

At each 5-second window commit boundary (`flush_window`), each frame also summarizes the top 8 programs by process count and the total program count from the window's last sampled process-name list, avoiding per-second sorting and counting; programs are grouped by name case-insensitively. After minute merging, each minute retains the counts from its last frame. Changes to recorded groups and the process limit take effect on the next sample.

History supports finding the nearest frame by time, computing usage summaries, clearing records, and expiring old data. Sampling gaps appear as breaks in charts.

### Files and modules

The responsibilities of each file under `history/` are:

| File | Responsibility |
| --- | --- |
| `mod.rs` | Documents the file format |
| `options.rs` | Recording options: retention limits, minute-merge threshold, recorded groups and process count, and per-frame byte estimates when samples are missing |
| `recorder.rs` | Recording |
| `catalog.rs` | Readings and channel catalog |
| `encoding.rs` | Encoding of records and process rows |
| `gpu_shares.rs` | Per-process GPU usage per adapter: saved with process rows, summaries, and minute records on days with two or more GPUs; unattributed usage is recorded as unknown |
| `writer.rs` | Writing and recovery on reopen |
| `summaries.rs` | System and process summaries |
| `index.rs` | Daily index |
| `checkpoints.rs` | Checkpoints |
| `reading.rs` | Frame queries |
| `series.rs` | Curve and gap queries |
| `table.rs` | Range process table queries |
| `usage.rs` | Usage queries |
| `files.rs` | Daily file naming, reading, and clearing |
| `minute.rs` | Minute merging |
| `maintenance.rs` | Retention and cleanup |
| `directory.rs` | History directory management |
| `migration.rs` | Migration |
| `events.rs` | Events |

### Writing and exit

On reopen, the commit boundaries of the main file and process detail file are checked and any partial tail is truncated.

> [!NOTE]
> If collection blocks for more than 2 seconds on exit, the host proceeds with shutdown and the uncommitted final frame may be lost.

Both normal exits and exits triggered after launching an update installer give the sampling thread 2 seconds to flush the final frame.

### Background maintenance

Background maintenance runs at startup, on UTC day rollover, on settings updates, and roughly once per hour while recording. Maintenance first removes whole sets of files from the oldest days to enforce the day count and total byte caps; the current UTC day and any daily file still being written are always kept.

Minute merging writes each day to a separate temporary file, flushes and atomically replaces the main file, and then removes the original detail and index files. Minute frames store per-channel averages and extrema, peak CPU, and process summaries. Sub-minute queries detect minute resolution from the 60,000 ms frame span.

Daily storage usage is estimated by multiplying actual 5-second frame bytes written by 17,280; when no sample with the same configuration is available, it is estimated from the enabled groups and process count.

### Queries

Curves and range process tables read from valid summaries and fall back to raw frames if summaries are missing or damaged. The last 10 minutes of samples are exposed to the query thread through an immutable snapshot.

A single history curve query returns at most 100,000 time buckets, and each row in the range process table carries at most 4,096 trend points.

### History events

History events aggregate flushed frames by UTC calendar minute. CPU, temperature, memory usage, GPU, receive rate, and combined disk read/write each trigger by sustained duration, with thresholds centralized in `RULES` in `history/events.rs`.

Two qualifying segments separated by at most 3 minutes are merged, with peak values and process attribution spanning the merged interval. Recording gaps of 10 minutes or longer follow session markers and are returned as separate segments.

Scanning reuses daily indexes, and minute evaluations for completed days are stored in a bounded in-memory cache. Daily indexes are kept within 24 MiB on a least-recently-used basis, evicting the least-recently-read day first so short-range queries still hit recent days after a long-range query. Daily indexes unread for more than 45 seconds are evicted and their table capacity shrunk by `history::sweep_index_cache` so viewing the **History** page does not leave memory resident indefinitely.

Once the latest 500 events are determined, process summaries or detail records for those intervals are loaded on demand and instances are merged by process name.

## Process observation

`history/watch.rs` and `history/watch/` implement [Process observation](../../guide/history.md#process-observation): continuously recording a user-selected program and any instances launched afterward without being bounded by the history top-process limit. Because the observation file shares the history directory's lease, retention policy, and migration, it is a submodule of history; other code references it via `argus_core::watch`. Observation records on the sampling thread alongside sampling, using a fixed file `program-watch.v1.bin` (`ARGWCH01` v1 format) in the history directory.

`WatchRecorder` registers active directories in an `ArcSwap` table and publishes generation-stamped observation snapshots backed by `ChunkedRing` to a shared `RwLock`. `WatchRecorder::query_series` clones a chunk-refcounted snapshot handle to perform read-only curve queries without blocking the sampling thread, falling back to read-only file reads when observation is not open on the sampling thread.

The responsibilities of each file are:

| File | Responsibility |
| --- | --- |
| `history/watch.rs` | Observation actions (start, select instance, paginate, stop, delete), generation snapshot publishing, and UI views |
| `history/watch/chunks.rs` | `CompactPoint` bitmask-packed sample points and `ChunkedRing` chunk-refcounted ring container that avoids full-ring copies |
| `history/watch/identity.rs` | Reads the native image path from a verified process handle to identify the observed program |
| `history/watch/program.rs` | Observed program state: keeps one verified handle per running instance and updates recent readings only in the small tail chunk |
| `history/watch/series.rs` | Assembles a run's readings from shared chunks and recent samples in the **History** page curve layout |
| `history/watch/store.rs` | Observation file: fixed-size circular records retaining up to 7 days and 131,072 points, amortizing old-record eviction across chunk boundaries |
