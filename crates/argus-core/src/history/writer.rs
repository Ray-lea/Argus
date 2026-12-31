//! Writing a day: frames, their process rows and summaries appended to the day's files, and a
//! day opened again after a torn write.
//!
//! A v5 day is written in two places. The sampler (`V5DayWriter`) encodes each frame, writes it
//! to the active `.tail` and stages it in the open chunk; the background worker
//! (`argus-hist-seal`, `V5DayWorkerState`) seals full chunks into `.hist` and `.proc`, writes
//! the process summaries to `.roll`, and deletes a `.tail` once its frames are durable. The
//! sampler never waits for the disk: a stalled worker only grows its queue, up to a cap past
//! which the day stops recording.
use super::*;
use crate::history::v5::HOUR_ROLL_MS;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Condvar, MutexGuard};
use std::time::{Duration, Instant};

mod close;
mod day;
mod frame;
#[cfg(test)]
mod hooks;
mod open;
mod queue;
mod recovery;
mod roll;
mod seal;
mod staged;
mod tail;
mod v3;
mod worker;

use close::*;
use day::*;
use frame::*;
use queue::*;
use recovery::*;
use roll::*;
use seal::*;
use staged::*;
use tail::*;
use v3::*;
use worker::*;

#[cfg(test)]
pub(super) use hooks::{
    GatePoint, TestBgGate, fail_test_hist_writes, fail_test_proc_writes, fail_test_tail_write,
    set_close_wait_for_test, set_test_before_recording_change, set_test_bg_gate,
    set_test_pending_caps, set_test_tail_no_wait, test_tail_write_failure_pending,
};
#[cfg(test)]
pub(super) use open::open_day;
pub(super) use open::open_day_with_worker;
pub(super) use queue::V5RecorderWorker;

/// Frames in a full chunk: 15 minutes at the 5-second cadence.
const V5_SEAL_FRAMES: usize = 180;
/// Fewer frames than this are written frame by frame instead of as a sealed chunk.
const V5_MIN_SEAL_ON_CLOSE: usize = 12;
/// The longest gap between frames (`prev_end .. w.start`) that stays inside one chunk, so the
/// 10 s and 30 s background cadences still fill multi-frame chunks.
const MAX_CONTINUOUS_GAP_MS: i64 = 60_000;
/// How long a close (a stop, or midnight) waits for the worker: a second of the two the window
/// gives the stop.
#[cfg(not(test))]
const CLOSE_WAIT_BUDGET: Duration = Duration::from_millis(1000);
/// Upper bound on the heap held by commands queued for the background worker (a wedged disk).
/// Past it the day stops recording (the queued commands are kept and still written) instead of
/// growing, so it never exceeds what one `.tail` may hold either.
const MAX_PENDING_WORKER_BYTES: usize = lz::MAX_TAIL_FILE_BYTES;
/// Upper bound on the uncompressed frame bytes queued for sealing whose only copy on disk is a
/// `.tail`. Together with the open chunk (at most `WRITER_CHUNK_RAW_BUDGET`) this stays within
/// what one `.tail` replay unpacks (`MAX_TAIL_UNPACK_BYTES`), so a reopen recovers all of it.
const MAX_PENDING_TAIL_RAW_BYTES: usize = lz::MAX_TAIL_UNPACK_BYTES - lz::WRITER_CHUNK_RAW_BUDGET;

fn close_wait_budget() -> Duration {
    #[cfg(test)]
    let budget = hooks::close_wait();
    #[cfg(not(test))]
    let budget = CLOSE_WAIT_BUDGET;
    budget
}

/// The backlog caps (`heap bytes`, `tail raw bytes`) for days recorded into `dir`.
fn pending_caps(dir: &Path) -> (usize, usize) {
    #[cfg(test)]
    if let Some(caps) = hooks::pending_caps(dir) {
        return caps;
    }
    let _ = dir;
    (MAX_PENDING_WORKER_BYTES, MAX_PENDING_TAIL_RAW_BYTES)
}

/// Locks `m`; a panic on another thread while holding it does not poison the day.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The sampler's old `.tail` handle and the generation a seal supersedes (deleted and released
/// by the worker once the chunk is durable in `.hist`).
type RotatedTail = (Option<File>, Option<(usize, PathBuf)>);

/// The name of a deleted `.tail` can be used again: it is gone, not merely pending deletion
/// (a delete-pending file reports access denied, not "not found").
fn tail_name_free(path: &Path) -> bool {
    matches!(metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

fn frames_blocked_error() -> io::Error {
    io::Error::other("history day stopped writing frames after a failed write")
}

fn io_err_clone(e: &io::Error) -> io::Error {
    if let Some(code) = e.raw_os_error() {
        io::Error::from_raw_os_error(code)
    } else {
        io::Error::from(e.kind())
    }
}

/// The day the recorder is writing.
pub(super) struct DayFile {
    pub(super) recorded_until: Option<i64>,
    pub(super) day: i64,
    writer: DayWriter,
    _owner: fs::File,
}

enum DayWriter {
    V5(Box<V5DayWriter>),
    V3(Box<V3DayWriter>),
}

impl DayFile {
    pub(super) fn version(&self) -> u8 {
        match self.writer {
            DayWriter::V3(_) => V3_VERSION,
            DayWriter::V5(_) => VERSION,
        }
    }

    pub(super) fn frame(
        &mut self,
        catalog: &Catalog,
        w: &Window,
        picked: &[&ProcAcc],
        groups: RecordGroups,
    ) -> io::Result<u64> {
        match &mut self.writer {
            DayWriter::V5(writer) => writer.frame(catalog, w, picked, groups),
            DayWriter::V3(writer) => writer.frame(catalog, w, picked, groups),
        }
    }

    /// A stop is coming before the worker took the day: the stop seals the open chunk itself.
    pub(super) fn prepare_for_stop(&mut self) {
        if let DayWriter::V5(w) = &mut self.writer
            && !w.tail_touched
            && matches!(w.backend, V5Backend::Deferred { .. } | V5Backend::Inline(_))
        {
            w.closing_inline = true;
        }
    }

    pub(super) fn warm_background_tail(&mut self) {
        if let DayWriter::V5(w) = &mut self.writer {
            w.warm_background_tail();
        }
    }

    /// Whether the day records without a `.tail` (degraded mode); `None` for v3 days.
    #[cfg(test)]
    pub(super) fn tail_disabled(&self) -> Option<bool> {
        match &self.writer {
            DayWriter::V5(w) => Some(w.tail_disabled),
            DayWriter::V3(_) => None,
        }
    }

    /// The `.tail` generation frames go to (0: `.tail`, 1: `.tail1`); `None` for v3 days.
    #[cfg(test)]
    pub(super) fn tail_generation(&self) -> Option<usize> {
        match &self.writer {
            DayWriter::V5(w) => Some(w.tail_gen & 1),
            DayWriter::V3(_) => None,
        }
    }

    /// Whether the day still takes its stop marker after a frame write failed: a v5 day writes
    /// it to the `.tail` that kept the frame (or queues it behind the frame); a v3 day writes
    /// nothing after a failed write.
    pub(super) fn takes_stop_marker_after_error(&self) -> bool {
        matches!(self.writer, DayWriter::V5(_))
    }

    pub(super) fn last_error_path(&self) -> Option<PathBuf> {
        match &self.writer {
            DayWriter::V5(w) => w.last_err_path.clone(),
            DayWriter::V3(w) => w.last_err_path.clone(),
        }
    }

    /// `clean_close`: closes the day (a stop); otherwise seals what is open under the recording
    /// settings that are ending.
    pub(super) fn flush_pending(&mut self, clean_close: bool) -> io::Result<u64> {
        match &mut self.writer {
            DayWriter::V5(w) if clean_close => {
                w.close_with_budget(Vec::new(), true, close_wait_budget())
            }
            DayWriter::V5(w) => w.on_recording_changed(),
            DayWriter::V3(_) => Ok(0),
        }
    }

    pub(super) fn close_for_clear(&mut self) {
        if let DayWriter::V5(w) = &mut self.writer {
            w.close_for_clear();
        }
    }

    pub(super) fn marker(&mut self, kind: u8, ts: i64, boot: i64, awake: i64) -> io::Result<u64> {
        match &mut self.writer {
            DayWriter::V5(w) => w.write_marker(kind, ts, boot, awake),
            DayWriter::V3(w) => w.marker(kind, ts, boot, awake),
        }
    }

    pub(super) fn close_with_stop_marker(
        &mut self,
        kind: u8,
        ts: i64,
        boot: i64,
        awake: i64,
    ) -> io::Result<u64> {
        match &mut self.writer {
            DayWriter::V5(w) => w.close_with_budget(
                marker_packet(kind, ts, boot, awake),
                true,
                close_wait_budget(),
            ),
            DayWriter::V3(w) => w.marker(kind, ts, boot, awake),
        }
    }
}

impl Drop for DayFile {
    fn drop(&mut self) {
        if let DayWriter::V5(w) = &mut self.writer
            && !w.closed
            && let Err(e) = w.close_with_budget(Vec::new(), true, close_wait_budget())
        {
            crate::diagnostics::warn(
                "history close flush",
                format!("win32={:?}", e.raw_os_error()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn days_of_other_versions_are_neither_read_nor_recorded_into() {
        let base = 20_737 * DAY_MS;
        for version in [1u8, 2] {
            let dir = temp_dir(&format!("other-version-{version}"));
            fs::create_dir_all(&dir).unwrap();
            let path = day_path(&dir, 20_737);
            let mut old = b"ARGH".to_vec();
            old.push(version);
            old.extend([2, 0, 0, 0, 0, 1, 2, 3]);
            fs::write(&path, &old).unwrap();
            fs::write(path.with_extension("idx"), [1, 2, 3]).unwrap();
            assert!(frame(&dir, base).is_none());
            assert!(range(&dir).is_none());
            assert!(channels(&dir, base, base + DAY_MS).is_empty());
            assert!(
                series(&dir, base, base + DAY_MS, 60_000, base, &["cpu".into()])
                    .ts
                    .is_empty()
            );
            let mut rec = HistoryRecorder::new(dir.clone());
            rec.record(&snapshot(base, 3., vec![proc(7, "a.exe", 1., 1024)]));
            rec.record(&snapshot(base + FRAME_MS, 1., Vec::new()));
            drop(rec);
            assert_eq!(fs::read(&path).unwrap(), old);
            assert_eq!(fs::read(path.with_extension("idx")).unwrap(), [1, 2, 3]);
            assert!(frame(&dir, base).is_none());
            // The next day is recorded beside it.
            let next = base + DAY_MS;
            let mut rec = HistoryRecorder::new(dir.clone());
            rec.record(&snapshot(next, 3., vec![proc(7, "a.exe", 1., 1024)]));
            rec.record(&snapshot(next + FRAME_MS, 1., Vec::new()));
            drop(rec);
            assert_eq!(frame(&dir, next).unwrap().processes[0].name, "a.exe");
            assert_eq!(fs::read(&path).unwrap(), old);
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn cuts_a_torn_record_and_keeps_appending() {
        let dir = temp_dir("torn");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..11 {
            rec.record(&snapshot(
                base + i * 1000,
                5.0,
                vec![proc(1, "a.exe", 1.0, 1 << 20)],
            ));
        }
        drop(rec);
        let path = day_path(&dir, 20_737);
        let len = fs::metadata(&path).unwrap().len();
        // A crash mid-write leaves half a frame behind.
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[FRAME, 1, 2, 3])
            .unwrap();
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 20..26 {
            rec.record(&snapshot(
                base + i * 1000,
                6.0,
                vec![proc(1, "a.exe", 1.0, 1 << 20)],
            ));
        }
        drop(rec);
        assert!(fs::metadata(&path).unwrap().len() > len);
        let points = series(&dir, base, base + 60_000, 5_000, base, &["cpu".into()]);
        assert_eq!(
            points.ts,
            vec![
                base,
                base + 5_000,
                base + 10_000,
                base + 20_000,
                base + 25_000
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovery_matches_process_tail_and_discards_incomplete_rollup() {
        let dir = temp_dir("torn-pair");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..3 {
            rec.record(&snapshot(
                base + i * FRAME_MS,
                2.,
                vec![proc(7, "task", 3., 12345)],
            ));
        }
        drop(rec);
        let p = day_path(&dir, 20_737).with_extension("proc");
        let file = OpenOptions::new().write(true).open(&p).unwrap();
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        drop(file);
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.record(&snapshot(base + 30_000, 7., vec![proc(8, "new", 2., 999)]));
        drop(rec);
        assert_eq!(
            series(&dir, base, base + 30_000, 5_000, base, &["cpu".into()]).ts,
            [base, base + 5000, base + 30_000]
        );
        assert_eq!(frame(&dir, base + 30_000).unwrap().processes[0].mem, 999);
        let expected = table(&dir, base, base + ROLL_MS, "cpu", 1);
        fs::remove_file(day_path(&dir, 20_737).with_extension("roll")).unwrap();
        assert_eq!(
            serde_json::to_value(expected).unwrap(),
            serde_json::to_value(table(&dir, base, base + ROLL_MS, "cpu", 1)).unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
