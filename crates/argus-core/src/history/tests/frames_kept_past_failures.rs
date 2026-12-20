//! Frames and markers on their way to the `.tail` while the day meets a failure: a seal that
//! failed on the worker, a close while the worker still creates the first `.tail`, a `.tail`
//! name still being deleted when the day reopens. Each committed frame (and the stop marker)
//! stays in `.hist` or a `.tail`, and the reopen replays it. The worker is held with gates
//! (`writer::set_test_bg_gate`), never with timed stalls.

use super::*;
use writer::GatePoint;

/// Starts a day whose first `.tail` the worker is still creating: two samples in the first
/// frame ask for it, and the worker is held half-way. The sampler takes the production path
/// (`writer::set_test_tail_no_wait`): frames wait in memory instead of the sampler waiting.
fn start_with_first_tail_held(dir: &Path, pid: u32) -> (HistoryRecorder, writer::TestBgGate) {
    let hist = day_path(dir, SEG_DAY);
    writer::set_test_tail_no_wait(hist.clone());
    let gate = writer::set_test_bg_gate(hist, GatePoint::Standby);
    let mut rec = HistoryRecorder::new(dir.to_path_buf());
    rec.record(&sample(SEG_BASE, pid));
    rec.record(&sample(SEG_BASE + 1000, pid));
    gate.wait_entered(1);
    (rec, gate)
}

#[test]
fn frame_written_after_a_failed_seal_is_kept() {
    let dir = temp_dir("kt-after-failed-seal");
    let hist = day_path(&dir, SEG_DAY);
    // The recorder backs off past the end of the test after the day closes, so the stop does
    // not write the frame left open.
    recorder::set_test_retry_backoff(&dir, std::time::Duration::from_secs(3600));
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 100);
    rec.wait_background_idle_for_test();
    writer::fail_test_hist_writes(hist.clone(), 1);
    // seg(1) frame 0 is flushed by the second sample: the seal of segment 0 is queued first.
    rec.record(&sample(seg(1), 101));
    rec.record(&sample(seg(1) + FRAME_MS, 101));
    rec.wait_background_idle_for_test(); // the seal fails here
    // Flushes seg(1) frame 1, the frame that learns of the failure.
    rec.record(&sample(seg(1) + 2 * FRAME_MS, 101));
    assert_eq!(rec.active_day(), None, "the day closes after the failure");
    drop(rec);
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(1) + 2 * FRAME_MS),
        14,
        "segment 0 (12) and seg(1) frames 0 and 1, the one that learned of the failure among them"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn open_frame_and_stop_marker_after_a_failed_seal_are_kept() {
    let dir = temp_dir("kt-stop-after-failed-seal");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 110);
    rec.wait_background_idle_for_test();
    writer::fail_test_hist_writes(hist.clone(), 1);
    rec.record(&sample(seg(1), 111));
    rec.record(&sample(seg(1) + FRAME_MS, 111));
    rec.wait_background_idle_for_test(); // the seal fails here
    drop(rec); // stop(): flushes seg(1) frame 1, then writes the stop marker
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(1) + 2 * FRAME_MS),
        14,
        "the frame open at the stop is kept"
    );
    assert_ne!(last_stop(&dir), 0, "the stop marker is kept");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn frames_wait_in_memory_while_the_worker_creates_the_first_tail() {
    let dir = temp_dir("kt-first-tail-held");
    let (mut rec, gate) = start_with_first_tail_held(&dir, 400);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, SEG_BASE + FRAME_MS, 4, 400); // frames 0 to 3 wait for the file
    assert!(!dog.fired(), "the sampler waited for the held worker");
    assert_eq!(rec.tail_disabled_for_test(), Some(false));

    gate.open();
    rec.wait_background_idle_for_test();
    // Frame 4 opens the file and writes the waiting frames before itself.
    segment(&mut rec, SEG_BASE + 5 * FRAME_MS, 2, 400);
    assert_eq!(
        crash_frames(
            &dir,
            "kt-first-tail-held-crash",
            SEG_BASE,
            SEG_BASE + 6 * FRAME_MS
        ),
        6,
        "the frames that waited reach the .tail in order"
    );
    drop(rec);
    assert_eq!(frames(&dir, SEG_BASE, SEG_BASE + 7 * FRAME_MS), 7);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn frames_waiting_for_the_first_tail_survive_a_failed_close() {
    let dir = temp_dir("kt-first-tail-close");
    let hist = day_path(&dir, SEG_DAY);
    let (mut rec, gate) = start_with_first_tail_held(&dir, 500);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, SEG_BASE + FRAME_MS, 4, 500); // frames 0 to 3 wait for the file
    // The final seal of the close fails: the `.tail` is then the only copy of the day.
    writer::fail_test_hist_writes(hist.clone(), 1);
    writer::set_close_wait_for_test(Some(GIVE_UP));
    drop(rec); // frame 4 and the stop marker wait as well; the close gives up on the worker
    writer::set_close_wait_for_test(None);
    assert!(!dog.fired(), "the close waited for the held worker");

    gate.open();
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, SEG_BASE + 5 * FRAME_MS),
        5,
        "frames that waited for the first .tail are written to it by the close"
    );
    assert_ne!(last_stop(&dir), 0, "the stop marker that waited is kept");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn reopen_while_the_replayed_tail_is_still_being_deleted_records_into_the_other_generation() {
    // A day that crashed with five frames in `.tail` only.
    let src = temp_dir("kt-tail-delete-pending-src");
    let mut rec = HistoryRecorder::new(src.clone());
    segment(&mut rec, seg(0), 6, 600);
    let dir = temp_dir("kt-tail-delete-pending");
    copy_day(&src, &dir, &["tail", "hist", "proc"]);
    assert!(day_path(&dir, SEG_DAY).with_extension("tail").exists());
    drop(rec);
    let _ = fs::remove_dir_all(&src);

    // Something else (a scanner) holds the `.tail` open while the reopen replays and deletes
    // it, on a volume that deletes without POSIX semantics: the name stays taken.
    let tail = day_path(&dir, SEG_DAY).with_extension("tail");
    let holder = fs::File::open(&tail).unwrap();
    maintenance::delete_without_posix_semantics_for_test(tail.clone());
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(1), 6, 601);
    assert!(
        fs::File::open(&tail).is_err(),
        "the replayed .tail is still being deleted"
    );
    assert_eq!(
        rec.tail_disabled_for_test(),
        Some(false),
        "a .tail name still being deleted must not disable the .tail"
    );
    assert_eq!(rec.tail_generation_for_test(), Some(1));
    assert_eq!(
        crash_frames(
            &dir,
            "kt-tail-delete-pending-crash",
            SEG_BASE,
            seg(1) + 6 * FRAME_MS
        ),
        10,
        "a crash now keeps the replayed frames and the committed frames since"
    );

    drop(holder);
    drop(rec);
    assert_eq!(frames(&dir, SEG_BASE, seg(1) + 6 * FRAME_MS), 11);
    let _ = fs::remove_dir_all(&dir);
}

/// The frame starts the segment day holds from `from` to `to`, read afresh, once every byte of
/// `.hist` has been checked to read (the scan stops at a chunk older than the frame before it)
/// and every frame to be there once.
fn frame_starts(dir: &Path, from: i64, to: i64) -> Vec<i64> {
    forget(dir);
    let hist = day_path(dir, SEG_DAY);
    let idx = index(&hist).expect("index the day");
    assert_eq!(
        idx.valid as u64,
        fs::metadata(&hist).unwrap().len(),
        "all of .hist reads"
    );
    let ts = series(dir, from, to, FRAME_MS, from, &["cpu".into()]).ts;
    assert_eq!(idx.frame_len(), ts.len(), "each frame is there once");
    ts
}

/// `n` frame starts 5 s apart from `start`.
fn starts(start: i64, n: i64) -> Vec<i64> {
    (0..n).map(|k| start + k * FRAME_MS).collect()
}

fn tails_present(dir: &Path) -> [bool; 2] {
    let hist = day_path(dir, SEG_DAY);
    ["tail", "tail1"].map(|ext| fs::symlink_metadata(hist.with_extension(ext)).is_ok())
}

/// `write_marker` is given one marker only: the start marker, which the recorder writes right
/// after it opens a day (`HistoryRecorder::open`); the stop marker goes with the close. A day
/// opens with no frame staged, nothing waiting for a `.tail` and no `.tail` touched, whatever
/// state it opens in (which `write_marker` asserts), so the start marker goes straight to
/// `.hist` and no frame can be left behind it.
#[test]
fn the_start_marker_goes_straight_to_hist_in_every_state_a_day_opens_in() {
    const BOOT: i64 = SEG_BASE - 7_200_000;
    let open_and_mark = |dir: &Path, tag: &str| {
        let hist = day_path(dir, SEG_DAY);
        let mut day = open_day(dir, SEG_DAY).expect("open the day");
        let opened_len = fs::metadata(&hist).unwrap().len();
        let tails = tails_present(dir);
        let degraded = day.tail_disabled();
        day.marker(1, seg(1), BOOT, 1)
            .expect("write the start marker");
        forget(dir);
        let idx = index(&hist).expect("index the day");
        assert_eq!(idx.boot, BOOT, "{tag}: the marker is in .hist at once");
        let len = fs::metadata(&hist).unwrap().len();
        assert!(len > opened_len, "{tag}: appended to .hist");
        assert_eq!(idx.valid as u64, len, "{tag}: all of .hist reads");
        assert_eq!(tails_present(dir), tails, "{tag}: no .tail created");
        assert_eq!(day.tail_disabled(), degraded, "{tag}");
        drop(day);
    };

    // A new day.
    let dir = temp_dir("kt-start-marker-new");
    open_and_mark(&dir, "new day");
    assert_eq!(tails_present(&dir), [false, false]);
    let _ = fs::remove_dir_all(&dir);

    // A day reopened after a crash that left five frames in its `.tail` only.
    let src = temp_dir("kt-start-marker-crash-src");
    let mut rec = HistoryRecorder::new(src.clone());
    segment(&mut rec, seg(0), 6, 900);
    let dir = temp_dir("kt-start-marker-crash");
    copy_day(&src, &dir, &["tail", "hist", "proc"]);
    drop(rec);
    let _ = fs::remove_dir_all(&src);
    assert!(tails_present(&dir)[0]);
    open_and_mark(&dir, "replayed day");
    assert_eq!(
        tails_present(&dir),
        [false, false],
        "the replayed .tail is gone"
    );
    assert_eq!(frame_starts(&dir, SEG_BASE, seg(1)), starts(seg(0), 5));
    let _ = fs::remove_dir_all(&dir);

    // A day that records without a `.tail`: something other than a file holds a tail name.
    let dir = temp_dir("kt-start-marker-degraded");
    fs::create_dir_all(day_path(&dir, SEG_DAY).with_extension("tail1")).unwrap();
    open_and_mark(&dir, "day without a .tail");
    let _ = fs::remove_dir_all(&dir);
}

/// A worker failure that arrives after the last frame looked for one and before a change of the
/// recording settings looks reaches the recorder with that change: the day closes as after a
/// failed frame and reopens, replaying its `.tail` files, and the frames after it are written.
/// Left unheard, the day would stay open with every later seal refused, its `.tail` growing to
/// its size limit and the frames past it dropped without a word.
#[test]
fn a_worker_failure_learned_at_a_recording_change_closes_the_day_and_keeps_later_frames() {
    let dir = temp_dir("kt-failure-at-recording-change");
    let hist = day_path(&dir, SEG_DAY);
    recorder::set_test_retry_backoff(&dir, std::time::Duration::ZERO);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 120);
    rec.wait_background_idle_for_test();
    writer::fail_test_hist_writes(hist.clone(), 1);
    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Seal);
    rec.record(&sample(seg(1), 120)); // flushes segment 0's last frame
    rec.record(&sample(seg(1) + FRAME_MS, 120)); // seg(1) frame 0; segment 0's seal is held
    gate.wait_entered(1);
    // The held seal fails once seg(1) frame 1 is written, before the change looks.
    writer::set_test_before_recording_change(hist.clone(), move || gate.open());
    rec.configure(Recording {
        processes: 40,
        ..Recording::default()
    });
    rec.record(&sample(seg(1) + 2 * FRAME_MS, 120));
    segment(&mut rec, seg(1) + 3 * FRAME_MS, 3, 120);
    // Frame 5 meets a `.tail` at its size limit; the frames after it go straight to `.hist`.
    writer::fail_test_tail_write(hist.clone(), 0);
    segment(&mut rec, seg(1) + 6 * FRAME_MS, 3, 120);
    drop(rec);
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    let mut expected = starts(seg(0), 12);
    expected.extend(starts(seg(1), 9));
    assert_eq!(
        frame_starts(&dir, SEG_BASE, seg(1) + 9 * FRAME_MS),
        expected,
        "every frame after the failure is kept"
    );
    assert_ne!(last_stop(&dir), 0, "the stop marker is kept");
    let _ = fs::remove_dir_all(&dir);
}

/// The first `.tail` write of a day may append to a `.tail` left at the name (one the reopen
/// could not delete; planted here once the day is open). Counted from that file's length, a
/// frame that would take it past what a replay reads (`MAX_TAIL_FILE_BYTES`) goes to `.hist`
/// instead of into a `.tail` that the reopen sets aside unread.
#[test]
fn the_first_tail_write_counts_the_length_of_a_tail_left_at_the_name() {
    let dir = temp_dir("kt-first-tail-leftover");
    let tail = day_path(&dir, SEG_DAY).with_extension("tail");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&sample(SEG_BASE, 130)); // opens the day; no `.tail` yet
    let mut leftover = v5::V5_TAIL_MAGIC.to_vec();
    leftover.resize(lz::MAX_TAIL_FILE_BYTES - 16, 0);
    fs::write(&tail, &leftover).unwrap();
    rec.record(&sample(SEG_BASE + FRAME_MS, 130)); // frame 0 meets the leftover
    rec.wait_background_idle_for_test();
    assert!(
        fs::metadata(&tail).unwrap().len() <= lz::MAX_TAIL_FILE_BYTES as u64,
        "the .tail stays within what a replay reads"
    );
    assert_eq!(
        crash_frames(
            &dir,
            "kt-first-tail-leftover-crash",
            SEG_BASE,
            SEG_BASE + FRAME_MS
        ),
        1,
        "a crash now keeps frame 0"
    );
    segment(&mut rec, SEG_BASE + 2 * FRAME_MS, 2, 130);
    drop(rec);
    assert_eq!(
        frame_starts(&dir, SEG_BASE, SEG_BASE + 4 * FRAME_MS),
        starts(SEG_BASE, 4)
    );
    let _ = fs::remove_dir_all(&dir);
}

/// The stop marker is the one marker written to a `.tail`. When that write fails while frames
/// still wait for the worker's first `.tail`, the close neither gives up on that `.tail` nor
/// lets the marker pass the frames: the waiting frames go to the `.tail` ahead of the final
/// seal, and the stop marker to `.hist` after the frames.
#[test]
fn a_stop_marker_the_tail_refuses_while_frames_wait_for_it_follows_them() {
    let dir = temp_dir("kt-stop-marker-refused");
    let hist = day_path(&dir, SEG_DAY);
    let (mut rec, gate) = start_with_first_tail_held(&dir, 700);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, SEG_BASE + FRAME_MS, 4, 700); // frames 0 to 3 wait for the file
    // The stop flushes frame 4, which waits as well; the stop marker after it is refused.
    writer::fail_test_tail_write(hist.clone(), 1);
    writer::set_close_wait_for_test(Some(GIVE_UP));
    drop(rec); // the close gives up on the held worker
    writer::set_close_wait_for_test(None);
    assert!(!dog.fired(), "the close waited for the held worker");
    assert!(
        !writer::test_tail_write_failure_pending(&hist),
        "the stop marker's .tail write failed"
    );

    gate.open();
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();
    let closed_len = fs::metadata(&hist).unwrap().len();
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        fs::metadata(&hist).unwrap().len(),
        closed_len,
        "the reopen neither cuts .hist back nor replays a frame twice"
    );
    assert_eq!(tails_present(&dir), [false, false], "no .tail is left");
    assert_eq!(
        frame_starts(&dir, SEG_BASE, SEG_BASE + 5 * FRAME_MS),
        starts(SEG_BASE, 5)
    );
    assert_ne!(last_stop(&dir), 0, "the stop marker follows the frames");
    let _ = fs::remove_dir_all(&dir);
}

/// A change of the recording settings seals the open chunk while its frames still wait for the
/// worker's first `.tail`: the seal keeps its place ahead of the frames after it, and the frames
/// that waited reach the `.tail` once the file is there.
#[test]
fn a_recording_change_while_frames_wait_for_the_first_tail_keeps_them_in_order() {
    let dir = temp_dir("kt-first-tail-reconfigure");
    let (mut rec, gate) = start_with_first_tail_held(&dir, 800);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, SEG_BASE + FRAME_MS, 4, 800); // frames 0 to 3 wait for the file
    rec.configure(Recording {
        processes: 40,
        ..Recording::default()
    });
    // Flushes frame 4 and seals frames 0 to 4; frames 5 and 6 wait for the file as well.
    segment(&mut rec, SEG_BASE + 5 * FRAME_MS, 3, 800);
    assert!(!dog.fired(), "the sampler waited for the held worker");

    gate.open();
    rec.wait_background_idle_for_test();
    // Frame 7 opens the file and writes the frames that waited before itself.
    segment(&mut rec, SEG_BASE + 8 * FRAME_MS, 1, 800);
    assert_eq!(
        crash_frames(
            &dir,
            "kt-first-tail-reconfigure-crash",
            SEG_BASE,
            SEG_BASE + 8 * FRAME_MS
        ),
        8,
        "a crash now keeps every committed frame"
    );
    drop(rec);
    assert_eq!(
        frame_starts(&dir, SEG_BASE, SEG_BASE + 9 * FRAME_MS),
        starts(SEG_BASE, 9)
    );
    assert_ne!(last_stop(&dir), 0);
    let _ = fs::remove_dir_all(&dir);
}
