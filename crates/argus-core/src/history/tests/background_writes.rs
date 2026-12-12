//! The background worker's queue, `.tail` rotation and failure handling: what the sampler
//! hands to the worker is written in order and never dropped, the sampler never waits for the
//! disk, and every committed frame stays in `.hist` or a `.tail` until a reopen replays it.
//! The worker is held with gates (`writer::set_test_bg_gate`), never with timed stalls.

use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use writer::GatePoint;

#[test]
fn queued_seals_reach_disk_while_sampling_pauses() {
    let dir = temp_dir("bw-queued-seals");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 100);
    rec.wait_background_idle_for_test();

    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, seg(1), 12, 101); // seal A (segment 0): the worker holds in it
    gate.wait_entered(1);
    segment(&mut rec, seg(2), 12, 102); // seal B queued behind A
    segment(&mut rec, seg(3), 2, 103); // seal C queued behind B
    assert!(!dog.fired(), "the sampler waited for the held worker");
    assert_eq!(
        sealed_frames(&dir, "bw-queued-seals-held", SEG_BASE, seg(3)),
        0
    );

    // No further samples: the worker alone must take B and C once A is through.
    gate.open();
    rec.wait_background_idle_for_test();
    assert_eq!(
        sealed_frames(&dir, "bw-queued-seals-idle", SEG_BASE, seg(3)),
        36,
        "every queued seal is written without further frames arriving"
    );
    drop(rec);
    assert_eq!(frames(&dir, SEG_BASE, seg(3) + 2 * FRAME_MS), 38);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn degraded_frames_queued_when_close_gives_up_are_still_written() {
    let dir = temp_dir("bw-degraded-close");
    let hist = day_path(&dir, SEG_DAY);
    // A directory where `.tail` goes: the day records without a write-ahead log.
    fs::create_dir_all(hist.with_extension("tail")).unwrap();
    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Degraded);
    let dog = gate.watchdog(WATCHDOG);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, SEG_BASE, 30, 200);
    gate.wait_entered(1);
    assert_eq!(rec.tail_disabled_for_test(), Some(true));
    // The close waits for at most its budget, then leaves the worker to finish alone.
    writer::set_close_wait_for_test(Some(GIVE_UP));
    drop(rec);
    writer::set_close_wait_for_test(None);
    assert!(!dog.fired(), "the close waited for the held worker");

    gate.open();
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();
    assert_eq!(
        frames(&dir, SEG_BASE, SEG_BASE + 30 * FRAME_MS),
        30,
        "frames queued without a .tail copy must not be dropped when the close gives up"
    );
    let _ = fs::remove_dir_all(hist.with_extension("tail"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rotation_while_the_worker_creates_the_standby_tail_keeps_the_tail() {
    let dir = temp_dir("bw-standby-race");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 300);
    rec.wait_background_idle_for_test();

    // Seal A releases `.tail` and the worker starts its standby: hold it half-way.
    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Standby);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, seg(1), 12, 301);
    gate.wait_entered(1);
    // Seal B wants to rotate back into `.tail` while its file is being created.
    segment(&mut rec, seg(2), 12, 302);
    assert!(!dog.fired(), "the sampler waited for the held worker");
    assert_eq!(
        rec.tail_disabled_for_test(),
        Some(false),
        "a rotation that cannot happen yet must not disable the .tail"
    );
    assert_eq!(
        crash_frames(
            &dir,
            "bw-standby-race-crash",
            SEG_BASE,
            seg(2) + 11 * FRAME_MS
        ),
        35,
        "a crash now keeps every committed frame"
    );

    gate.open();
    rec.wait_background_idle_for_test();
    segment(&mut rec, seg(3), 2, 303);
    rec.wait_background_idle_for_test();
    assert_eq!(rec.tail_disabled_for_test(), Some(false));
    drop(rec);
    assert_eq!(frames(&dir, SEG_BASE, seg(3) + 2 * FRAME_MS), 38);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rotation_into_an_occupied_tail_name_is_retried_and_keeps_the_tail() {
    let dir = temp_dir("bw-occupied-tail1");
    let hist = day_path(&dir, SEG_DAY);
    let blocker = hist.with_extension("tail1");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&sample(seg(0), 400));
    // The day is open (and the alternate name was free then); `.tail1` cannot be created from
    // now on. Nothing asks for it before the 8th frame of a chunk.
    fs::create_dir_all(&blocker).unwrap();
    segment(&mut rec, seg(0) + FRAME_MS, 11, 400);
    for k in 1..4 {
        segment(&mut rec, seg(k), 12, 400 + k as u32);
    }
    rec.wait_background_idle_for_test();
    assert_eq!(
        rec.tail_disabled_for_test(),
        Some(false),
        "a failed rotation keeps writing the current .tail"
    );
    assert_eq!(rec.tail_generation_for_test(), Some(0));
    assert_eq!(
        crash_frames(
            &dir,
            "bw-occupied-tail1-crash",
            SEG_BASE,
            seg(3) + 11 * FRAME_MS
        ),
        47
    );

    // The name frees up: the next seal rotates into it, and the one after rotates back.
    fs::remove_dir_all(&blocker).unwrap();
    segment(&mut rec, seg(4), 12, 404);
    assert_eq!(rec.tail_generation_for_test(), Some(1), "rotation resumes");
    // `.tail` is released once its last chunk is sealed.
    rec.wait_background_idle_for_test();
    segment(&mut rec, seg(5), 2, 405);
    rec.wait_background_idle_for_test();
    assert_eq!(rec.tail_generation_for_test(), Some(0));
    assert_eq!(rec.tail_disabled_for_test(), Some(false));
    drop(rec);
    assert_eq!(frames(&dir, SEG_BASE, seg(5) + 2 * FRAME_MS), 62);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn every_committed_frame_is_in_hist_or_a_tail_while_seals_rotate() {
    let dir = temp_dir("bw-committed-on-disk");
    let committed = Arc::new(Mutex::new((0usize, SEG_BASE)));
    let done = Arc::new(AtomicBool::new(false));
    let checks = Arc::new(AtomicUsize::new(0));
    let mut rec = HistoryRecorder::new(dir.clone());
    // First segment and the first `.tail` open before the checker starts.
    rec.record(&sample(SEG_BASE, 500));
    rec.record(&sample(SEG_BASE + FRAME_MS, 500));
    rec.wait_background_idle_for_test();
    let mut count = 1usize;
    let mut last_ts = SEG_BASE;
    *committed.lock().unwrap() = (count, last_ts);

    let checker = {
        let (committed, done, checks, dir) =
            (committed.clone(), done.clone(), checks.clone(), dir.clone());
        std::thread::spawn(move || {
            let copy = temp_dir("bw-committed-on-disk-copy");
            let mut worst: Option<(usize, usize)> = None;
            while !done.load(Ordering::Acquire) {
                let (n, last) = *committed.lock().unwrap();
                copy_day(&dir, &copy, &WITH_TAILS);
                let got = frames(&copy, SEG_BASE, last + 1);
                checks.fetch_add(1, Ordering::Relaxed);
                if got < n && worst.is_none_or(|(wn, wg)| n - got > wn - wg) {
                    worst = Some((n, got));
                }
            }
            let _ = fs::remove_dir_all(&copy);
            worst
        })
    };
    // Two frames and a 70 s gap per segment: one seal and one rotation each.
    let mut prev = SEG_BASE + FRAME_MS;
    for s in 1..150i64 {
        let start = SEG_BASE + s * (2 * FRAME_MS + 70_000);
        for f in 0..2 {
            let ts = start + f * FRAME_MS;
            rec.record(&sample(ts, 500 + s as u32));
            count += 1;
            last_ts = prev;
            prev = ts;
            *committed.lock().unwrap() = (count, last_ts);
        }
        // Every few seals, let the checker finish a check while the worker is busy.
        if s % 5 == 0 {
            let seen = checks.load(Ordering::Acquire);
            while checks.load(Ordering::Acquire) == seen && !checker.is_finished() {
                std::thread::yield_now();
            }
        }
    }
    done.store(true, Ordering::Release);
    let worst = checker.join().unwrap();
    assert_eq!(rec.tail_disabled_for_test(), Some(false));
    drop(rec);
    assert!(checks.load(Ordering::Relaxed) >= 29);
    assert_eq!(
        worst, None,
        "a committed frame was in neither .hist nor a .tail: (committed, on disk)"
    );
    assert_eq!(frames(&dir, SEG_BASE, prev + 1), count + 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clear_returns_timed_out_instead_of_waiting_for_a_stuck_worker() {
    let dir = temp_dir("bw-clear-stuck");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 600);
    rec.wait_background_idle_for_test();
    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);
    segment(&mut rec, seg(1), 2, 601);
    gate.wait_entered(1);

    files::set_clear_wait_for_test(Some(Duration::from_millis(50)));
    let err = rec
        .clear()
        .expect_err("clear cannot delete files a stuck worker still holds");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert!(!dog.fired(), "clear waited for the held worker");
    assert!(!days(&dir).is_empty(), "a failed clear deletes nothing");

    files::set_clear_wait_for_test(None);
    gate.open();
    rec.clear()
        .expect("clear succeeds once the worker has let go");
    assert!(days(&dir).is_empty() && range(&dir).is_none());
    drop(rec);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn backlog_past_its_cap_closes_the_day_and_keeps_every_committed_frame() {
    let dir = temp_dir("bw-backlog-cap");
    let hist = day_path(&dir, SEG_DAY);
    // Any queued seal of `.tail`-backed frames passes the cap.
    writer::set_test_pending_caps(&dir, usize::MAX, 1);
    // The recorder backs off past the end of the test after the day closes.
    recorder::set_test_retry_backoff(&dir, Duration::from_secs(3600));
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 700);
    rec.wait_background_idle_for_test();
    let gate = writer::set_test_bg_gate(hist.clone(), GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);
    // Seal A is queued past the cap: the day closes (giving up on the held worker).
    writer::set_close_wait_for_test(Some(GIVE_UP));
    segment(&mut rec, seg(1), 2, 701);
    writer::set_close_wait_for_test(None);
    assert_eq!(
        rec.active_day(),
        None,
        "the day stops instead of growing the backlog"
    );
    assert!(!dog.fired(), "the sampler waited for the held worker");

    gate.open();
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();
    drop(rec);
    assert_eq!(
        sealed_frames(&dir, "bw-backlog-cap-sealed", SEG_BASE, seg(1)),
        13,
        "the seal queued past the cap is still written, then the close seals the frame after it"
    );
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(1) + FRAME_MS),
        13,
        "the frame whose seal passed the cap is kept, and the stop writes nothing while the \
         recorder backs off"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A `.tail` packet for frame `ts` (5 s span) with `raw_len` zero bytes of process data.
fn tail_frame(
    out: &mut Vec<u8>,
    lz: &mut lz::CausalLzEncoder,
    keyframe: bool,
    ts: i64,
    prev_ts: i64,
    raw_len: usize,
) -> usize {
    let mut scratch = Vec::new();
    let mut payload = Vec::new();
    let lz_offset = v5::encode_v5_tail_frame(
        keyframe,
        ts,
        ts,
        FRAME_MS,
        prev_ts,
        prev_ts,
        &[0u8; 8],
        &vec![0u8; raw_len],
        lz,
        &mut scratch,
        &mut payload,
    );
    v5::write_v5_packet(out, v5::V5_TAIL_FRAME, &payload);
    lz_offset
}

#[test]
fn tail_replay_bound_counts_only_frames_newer_than_hist() {
    let dir = temp_dir("bw-replay-bound");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 800);
    segment(&mut rec, seg(1), 6, 801);
    rec.wait_background_idle_for_test();
    let live_tail = fs::read(hist.with_extension("tail1")).expect("segment 1 is in .tail1");
    let copy = temp_dir("bw-replay-bound-copy");
    copy_day(&dir, &copy, &SEALED_ONLY);
    drop(rec);

    // Frames sealed long ago (before segment 0) that compress well but unpack to more than
    // `MAX_TAIL_UNPACK_BYTES`, followed by the real unsealed frames of segment 1.
    let mut tail = v5::V5_TAIL_MAGIC.to_vec();
    let mut lz = lz::CausalLzEncoder::with_window_log(11);
    let day_start = SEG_DAY * DAY_MS;
    tail_frame(&mut tail, &mut lz, true, day_start, 0, 8);
    let n_old = usize::from(v5::MAX_CHUNK_FRAMES) - 1;
    for k in 1..=n_old as i64 {
        let ts = day_start + k * FRAME_MS;
        tail_frame(&mut tail, &mut lz, false, ts, ts - FRAME_MS, 72_000);
    }
    assert!(n_old * 72_000 > lz::MAX_TAIL_UNPACK_BYTES);
    tail.extend_from_slice(&live_tail[v5::V5_TAIL_MAGIC.len()..]);
    assert!(tail.len() <= lz::MAX_TAIL_FILE_BYTES);
    fs::write(day_path(&copy, SEG_DAY).with_extension("tail1"), &tail).unwrap();

    drop(open_day(&copy, SEG_DAY).expect("reopen"));
    assert!(
        !day_path(&copy, SEG_DAY)
            .with_extension("tail1.bad")
            .exists()
    );
    assert_eq!(
        frames(&copy, SEG_BASE, seg(1) + 5 * FRAME_MS),
        17,
        "frames already in .hist must not use up the replay bound of the unsealed ones"
    );
    let _ = fs::remove_dir_all(&copy);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_seal_stops_later_seals_until_reopen_replays_the_tails() {
    let dir = temp_dir("bw-failed-seal");
    let hist = day_path(&dir, SEG_DAY);
    let proc_path = hist.with_extension("proc");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&sample(seg(0), 900));
    // `.proc` is opened at the first seal: make that seal fail.
    fs::create_dir_all(&proc_path).unwrap();
    segment(&mut rec, seg(0) + FRAME_MS, 11, 900);
    segment(&mut rec, seg(1), 2, 901); // seal A (segment 0) fails
    rec.wait_background_idle_for_test();
    fs::remove_dir_all(&proc_path).unwrap();
    // The next frame (segment 1's second) learns of the failure: it still reaches the `.tail`,
    // then the day closes, and its final chunk must not be sealed after the failed one.
    rec.record(&sample(seg(1) + 2 * FRAME_MS, 901));
    assert_eq!(rec.active_day(), None);
    drop(rec);
    assert_eq!(
        sealed_frames(
            &dir,
            "bw-failed-seal-sealed",
            SEG_BASE,
            seg(1) + 2 * FRAME_MS
        ),
        0,
        "no chunk may be sealed after a failed one"
    );

    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(1) + 2 * FRAME_MS),
        14,
        "the reopen replays every frame of the failed and the refused chunk"
    );
    assert_eq!(
        sealed_frames(
            &dir,
            "bw-failed-seal-replayed",
            SEG_BASE,
            seg(1) + 2 * FRAME_MS
        ),
        14
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_torn_hist_write_leaves_neither_torn_bytes_nor_an_orphan_proc_blob() {
    let dir = temp_dir("bw-torn-hist");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 12, 1000);
    segment(&mut rec, seg(1), 12, 1001);
    rec.wait_background_idle_for_test();
    let hist_len = fs::metadata(&hist).unwrap().len();
    let proc_len = fs::metadata(hist.with_extension("proc")).unwrap().len();

    writer::fail_test_hist_writes(hist.clone(), 1);
    segment(&mut rec, seg(2), 2, 1002); // seal B: `.proc` blob written, `.hist` write torn
    rec.wait_background_idle_for_test();
    assert_eq!(fs::metadata(&hist).unwrap().len(), hist_len);
    assert_eq!(
        fs::metadata(hist.with_extension("proc")).unwrap().len(),
        proc_len,
        "the failed chunk's .proc blob is cut off again"
    );
    drop(rec);

    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(2) + FRAME_MS),
        26,
        "two segments and both frames of the third, the one open at the stop among them"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_second_quarantine_keeps_the_first_quarantined_tail() {
    let dir = temp_dir("bw-quarantine-twice");
    let hist = day_path(&dir, SEG_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    segment(&mut rec, seg(0), 3, 1100);
    drop(rec);

    let first = unreplayable_tail(seg(0) + 60_000);
    fs::write(hist.with_extension("tail"), &first).unwrap();
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(fs::read(hist.with_extension("tail.bad")).unwrap(), first);

    let second = unreplayable_tail(seg(0) + 120_000);
    fs::write(hist.with_extension("tail"), &second).unwrap();
    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert!(!hist.with_extension("tail").exists());
    assert_eq!(
        fs::read(hist.with_extension("tail.bad")).unwrap(),
        [first, second].concat(),
        "both quarantined tails are kept"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_tail_frame_that_fails_to_decode_is_judged_by_its_own_clock() {
    // The last frame before midnight does not decode. Judged with its own clock it is a new
    // frame (the file is kept); with its time delta applied twice it would fall on the next
    // day and the file would be deleted.
    let day_end = (SEG_DAY + 1) * DAY_MS;
    let t0 = day_end - 7_000;
    let t1 = t0 + FRAME_MS;
    let mut tail = v5::V5_TAIL_MAGIC.to_vec();
    let mut lz = lz::CausalLzEncoder::with_window_log(11);
    tail_frame(&mut tail, &mut lz, true, t0, 0, 16);
    let mut damaged = Vec::new();
    let lz_offset = tail_frame(&mut damaged, &mut lz, false, t1, t0, 16);
    let (_, payload, _) = v5::next_v5_packet(&damaged).unwrap();
    let mut payload = payload[..lz_offset].to_vec();
    payload.extend_from_slice(&[0xff; 6]);
    v5::write_v5_packet(&mut tail, v5::V5_TAIL_FRAME, &payload);

    let idx = Index {
        day: SEG_DAY,
        last: Some(index::Stamp {
            ts: t0,
            span: FRAME_MS,
            boot: 0,
            awake: t0,
            stop: 0,
        }),
        ..Default::default()
    };
    let unpack = v5::unpack_v5_tail_to_streams(&tail, &idx, 1, 9);
    assert_eq!(unpack.replayed_frames, 0);
    assert!(unpack.discarded_bytes > 0);
    assert!(unpack.has_unreplayed_new_frame);
}

#[test]
fn a_tail_with_a_damaged_header_but_a_new_frame_is_kept() {
    let ts = SEG_BASE + 60_000;
    let mut tail = b"ARGX\x01".to_vec();
    let mut lz = lz::CausalLzEncoder::with_window_log(11);
    tail_frame(&mut tail, &mut lz, true, ts, 0, 16);
    let idx = Index {
        day: SEG_DAY,
        last: Some(index::Stamp {
            ts: SEG_BASE,
            span: FRAME_MS,
            boot: 0,
            awake: SEG_BASE,
            stop: 0,
        }),
        ..Default::default()
    };
    let unpack = v5::unpack_v5_tail_to_streams(&tail, &idx, 1, 9);
    assert!(unpack.bad_header);
    assert!(
        unpack.has_unreplayed_new_frame,
        "a frame past a damaged header keeps the file for inspection"
    );
    // Zero fill and a torn header alone are still deleted.
    for junk in [vec![0u8; 64], b"ARG".to_vec()] {
        let unpack = v5::unpack_v5_tail_to_streams(&junk, &idx, 1, 9);
        assert!(!unpack.has_unreplayed_new_frame);
    }
}
