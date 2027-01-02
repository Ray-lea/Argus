//! Time with recording switched off is told as such, whatever happened to the
//! computer meanwhile; restarts and sleep before and after it keep their own
//! reasons.
use super::*;

const DAY: i64 = 20_737;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

/// A computer whose clocks the test sets, and the records it keeps.
struct Computer {
    dir: PathBuf,
    now: i64,
    boot: i64,
    slept: i64,
}

impl Computer {
    /// Started an hour before `hour` of the day.
    fn new(tag: &str, hour: i64) -> Self {
        let now = DAY * DAY_MS + hour * HOUR;
        Self {
            dir: temp_dir(&format!("off-{tag}")),
            now,
            boot: now - HOUR,
            slept: 0,
        }
    }
    fn clock(&self) -> Clock {
        Clock {
            ts: self.now,
            boot: self.boot,
            awake: self.now - self.boot - self.slept,
        }
    }
    fn sleep(&mut self, ms: i64) {
        self.now += ms;
        self.slept += ms;
    }
    /// Switched off for `ms`; Argus starts a minute after Windows.
    fn restart(&mut self, ms: i64) {
        self.now += ms;
        self.boot = self.now;
        self.slept = 0;
        self.now += MINUTE;
    }
    fn start(&self) -> HistoryRecorder {
        HistoryRecorder::start_at(self.dir.clone(), None, self.clock())
    }
    fn start_again(&self, off: RecordingOff) -> HistoryRecorder {
        HistoryRecorder::start_at(self.dir.clone(), Some(off), self.clock())
    }
    /// Ten seconds of samples; the end of the last frame and the start of the first.
    fn record(&mut self, rec: &mut HistoryRecorder) -> (i64, i64) {
        let first = self.now;
        for _ in 0..10 {
            let awake = self.clock().awake;
            rec.record_with_clock(&snapshot(self.now, 1., vec![]), || awake);
            self.now += 1000;
        }
        (first, self.now)
    }
    fn stop(&self, mut rec: HistoryRecorder, disabled: bool) {
        rec.stop_at(disabled, self.clock());
    }
    /// The gaps up to now, as the page and as the events tell them.
    fn gaps(&self) -> Vec<(&'static str, i64, i64)> {
        let from = DAY * DAY_MS;
        let told =
            |gaps: Vec<Gap>| -> Vec<_> { gaps.iter().map(|g| (g.reason, g.from, g.to)).collect() };
        let found = told(gaps(&self.dir, from, self.now));
        let drawn = series(&self.dir, from, self.now, 5 * MINUTE, 0, &["cpu".into()]);
        assert_eq!(told(drawn.gaps), found);
        found
    }
    /// The same gaps are told once the days are merged into minutes.
    fn gaps_raw_and_merged(&self) -> Vec<(&'static str, i64, i64)> {
        let raw = self.gaps();
        for day in days(&self.dir) {
            let path = day_path(&self.dir, day);
            if index(&path).is_some_and(|idx| idx.first.is_some()) {
                minute::merge(&self.dir, day, 0).unwrap();
            }
        }
        assert_eq!(self.gaps(), raw, "merged");
        raw
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn recording_switched_off_is_told_at_once_and_after_a_restart() {
    let mut pc = Computer::new("at-once", 9);
    let mut rec = pc.start();
    let (_, end) = pc.record(&mut rec);
    pc.stop(rec, true);
    pc.now += 2 * MINUTE;
    assert_eq!(pc.gaps(), [("off", end, pc.now)]);
    // Argus starts again without recording: it writes nothing.
    pc.restart(HOUR);
    assert_eq!(pc.gaps(), [("off", end, pc.now)]);
    pc.restart(DAY_MS);
    assert_eq!(pc.gaps_raw_and_merged(), [("off", end, pc.now)]);
}

#[test]
fn recording_switched_on_after_a_restart_was_off_until_then() {
    for off in [HOUR, DAY_MS] {
        let mut pc = Computer::new("on-again", 9);
        let mut rec = pc.start();
        let (_, end) = pc.record(&mut rec);
        pc.stop(rec, true);
        pc.restart(off);
        pc.now += MINUTE;
        let mut rec = pc.start();
        pc.now += 800;
        let (first, _) = pc.record(&mut rec);
        assert_eq!(pc.gaps(), [("off", end, first)], "recording, {off}");
        pc.stop(rec, false);
        assert_eq!(pc.gaps_raw_and_merged(), [("off", end, first)], "{off}");
    }
}

#[test]
fn a_restart_after_recording_was_switched_on_keeps_its_reason() {
    for off in [HOUR, DAY_MS] {
        for crashed in [false, true] {
            let mut pc = Computer::new("on-then-restart", 9);
            let mut rec = pc.start();
            let (_, end) = pc.record(&mut rec);
            pc.stop(rec, true);
            pc.restart(off);
            // Argus leaves before the first sample is recorded.
            let on = pc.now;
            let rec = pc.start();
            if crashed {
                rec.crash();
            } else {
                pc.stop(rec, false);
            }
            pc.restart(HOUR);
            let mut rec = pc.start();
            let (first, _) = pc.record(&mut rec);
            pc.stop(rec, false);
            assert_eq!(
                pc.gaps_raw_and_merged(),
                [("off", end, on), ("shutdown", on, first)],
                "{off} crashed={crashed}"
            );
        }
    }
}

#[test]
fn a_restart_before_recording_was_switched_off_keeps_its_reason() {
    for down in [HOUR, DAY_MS] {
        let mut pc = Computer::new("restart-then-off", 9);
        let mut rec = pc.start();
        let (_, end) = pc.record(&mut rec);
        pc.stop(rec, false);
        pc.restart(down);
        // Switched off before the first sample is recorded.
        let off = pc.now;
        let rec = pc.start();
        pc.stop(rec, true);
        pc.now += MINUTE;
        assert_eq!(
            pc.gaps(),
            [("shutdown", end, off), ("off", off, pc.now)],
            "{down}"
        );
        pc.restart(HOUR);
        let mut rec = pc.start();
        let (first, _) = pc.record(&mut rec);
        pc.stop(rec, false);
        assert_eq!(
            pc.gaps_raw_and_merged(),
            [("shutdown", end, off), ("off", off, first)],
            "{down}"
        );
    }
}

#[test]
fn sleep_around_recording_switched_off_keeps_its_reason() {
    let mut pc = Computer::new("sleep", 9);
    let mut rec = pc.start();
    let (_, end) = pc.record(&mut rec);
    // Slept while recording, switched off before the next sample.
    pc.sleep(HOUR);
    let off = pc.now;
    pc.stop(rec, true);
    pc.sleep(HOUR);
    let on = pc.now;
    let mut rec = pc.start();
    pc.sleep(HOUR);
    let (first, _) = pc.record(&mut rec);
    pc.stop(rec, false);
    assert_eq!(
        pc.gaps_raw_and_merged(),
        [("sleep", end, off), ("off", off, on), ("sleep", on, first)]
    );
}

#[test]
fn recording_off_since_argus_started_is_told_without_its_marker() {
    for down in [HOUR, DAY_MS] {
        let mut pc = Computer::new("no-marker", 9);
        let mut rec = pc.start();
        let (_, end) = pc.record(&mut rec);
        // Imported settings switch recording off while Argus restarts.
        pc.stop(rec, false);
        pc.restart(down);
        let launched = pc.now;
        let off = RecordingOff(pc.clock());
        pc.now += HOUR;
        let mut rec = pc.start_again(off);
        pc.now += 800;
        let (first, _) = pc.record(&mut rec);
        let told = [("shutdown", end, launched), ("off", launched, first)];
        assert_eq!(pc.gaps(), told, "recording, {down}");
        pc.stop(rec, false);
        assert_eq!(pc.gaps_raw_and_merged(), told, "{down}");
    }
}

#[test]
fn a_second_marker_of_the_same_time_off_changes_nothing() {
    for (off_for, launched_for) in [(HOUR, MINUTE), (DAY_MS, MINUTE), (DAY_MS, DAY_MS)] {
        let mut pc = Computer::new("marker-twice", 9);
        let mut rec = pc.start();
        let (_, end) = pc.record(&mut rec);
        pc.stop(rec, true);
        pc.restart(off_for);
        let off = RecordingOff(pc.clock());
        pc.now += launched_for;
        let mut rec = pc.start_again(off);
        let (first, _) = pc.record(&mut rec);
        pc.stop(rec, false);
        assert_eq!(
            pc.gaps_raw_and_merged(),
            [("off", end, first)],
            "{off_for} {launched_for}"
        );
    }
}
