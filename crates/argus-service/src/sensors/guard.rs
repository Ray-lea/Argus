//! Hardware probes that the machine did not outlive are not repeated.
//!
//! A probe of a shared bus can hang a machine outright, as leaving
//! configuration mode on some ITE Super I/O chips does (see `cpu::board`):
//! nothing reaches the disk, and the next start, at logon, probes and hangs
//! again. So each guarded probe is recorded on disk before its first run in
//! a service process, and does not run unless the record reached the disk.
//! The record is cleared once the machine has run on for `SETTLE` after the
//! probe began, or the service stops cleanly. A record that a later start
//! finds means that process ended soon after the probe without a clean stop,
//! as when the machine hangs or loses power: this release then skips the
//! probe on this machine. Another release, or reinstalling the service, tries
//! it again.
//!
//! The record is written before the caller waits for the bus (`admit`), so
//! that no file is written while the bus is held, and its time runs from when
//! the bus is taken and the probe begins (`begin`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argus_core::hardware::SkippedProbe;

use crate::layout::SENSOR_PROBE_FILES;

/// How long the machine runs on after a probe began before the probe counts
/// as survived; a probe that hangs the machine does so at once. A probe
/// whose caller stopped waiting for the bus as long ago is no longer
/// recorded either.
const SETTLE: Duration = Duration::from_secs(180);
/// How often the record is settled while it holds probes.
const WATCH: Duration = Duration::from_secs(15);
/// More than any record this writes.
const LIMIT: u64 = 4096;
/// `ERROR_PATH_NOT_FOUND`: there is no service folder to record in.
const NOWHERE: u32 = 3;
/// `ERROR_INVALID_DATA`.
const INVALID: u32 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probe {
    /// Super I/O chip detection on the LPC bus.
    SuperIo,
    /// The memory module temperature scan on the chipset SMBus.
    MemoryBus,
    /// The chipset thermal module.
    ChipsetThermal,
}

impl Probe {
    const ALL: [Self; 3] = [Self::SuperIo, Self::MemoryBus, Self::ChipsetThermal];

    fn name(self) -> &'static str {
        match self {
            Self::SuperIo => "super-io",
            Self::MemoryBus => "memory-bus",
            Self::ChipsetThermal => "chipset-thermal",
        }
    }

    fn told(self) -> SkippedProbe {
        match self {
            Self::SuperIo => SkippedProbe::Board,
            Self::MemoryBus => SkippedProbe::Memory,
            Self::ChipsetThermal => SkippedProbe::Chipset,
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|probe| probe.name() == name)
    }
}

/// The record on disk. Names it does not know, as from a later release,
/// are left out.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Record {
    release: String,
    armed: Vec<String>,
    skipped: Vec<String>,
}

trait Store: Send {
    fn load(&self) -> Option<Vec<u8>>;
    /// Replaces the record; an error code when the new one did not reach
    /// the disk.
    fn save(&mut self, bytes: &[u8]) -> Result<(), u32>;
}

/// What the record is written with: the file system, or a stand-in in tests.
trait Files: Send {
    fn read(&self, path: &Path) -> Option<Vec<u8>>;
    /// A new file at `path` holding `bytes`, in place of one left there, on
    /// the disk when this returns.
    fn create(&self, path: &Path, bytes: &[u8]) -> Result<(), u32>;
    /// Puts the file at `from` in place of the one at `to`.
    fn rename(&self, from: &Path, to: &Path) -> Result<(), u32>;
}

/// The service folder, which only administrators and SYSTEM can change.
struct System;

impl Files for System {
    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(LIMIT)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    }

    fn create(&self, path: &Path, bytes: &[u8]) -> Result<(), u32> {
        crate::layout::remove(path)?;
        let mut file = crate::layout::new_protected_file(path)?;
        file.write_all(bytes).map_err(crate::util::io)?;
        file.sync_all().map_err(crate::util::io)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), u32> {
        crate::layout::rename(from, to)
    }
}

/// The record at `path`. A new record reaches the disk before it replaces
/// the old one.
struct Disk<F> {
    path: PathBuf,
    files: F,
}

impl<F: Files> Store for Disk<F> {
    fn load(&self) -> Option<Vec<u8>> {
        self.files.read(&self.path)
    }

    fn save(&mut self, bytes: &[u8]) -> Result<(), u32> {
        let staged = self.path.with_file_name(SENSOR_PROBE_FILES[1]);
        let result = self
            .files
            .create(&staged, bytes)
            .and_then(|()| self.files.rename(&staged, &self.path));
        if let Err(code) = result {
            argus_core::diagnostics::warn(
                "sensor probe record",
                format!(
                    "{}; path={}",
                    argus_core::diagnostics::code(code),
                    argus_core::diagnostics::path(&self.path)
                ),
            );
        }
        result
    }
}

/// Where a probe of this process stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Recorded; its caller waits for the bus, and last asked at this time.
    Waiting(Instant),
    /// Recorded, and began at this time.
    Running(Instant),
    /// Outlived, or the service stopped cleanly: no longer recorded.
    Settled,
}

impl Phase {
    fn recorded(self) -> bool {
        self != Self::Settled
    }
}

/// What `Guard::admit` decided.
#[derive(Debug, PartialEq, Eq)]
enum Admission {
    Skip,
    /// Its record did not reach the disk: it does not run for now.
    Unrecorded,
    /// The probe's first run in this process, now recorded.
    First,
    /// The probe is recorded or ran in this process already.
    Again,
    /// The service stops: nothing more is recorded, so nothing is probed.
    Stopped,
}

/// What `Guard::begin` decided.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// It is not recorded (any more): it is admitted again first. Once the
    /// service stops, nothing begins.
    Refused,
    /// Its first run in this process begins.
    First,
    /// It began in this process before.
    Again,
}

struct Guard {
    store: Option<Box<dyn Store>>,
    release: &'static str,
    skipped: Vec<Probe>,
    /// The probes admitted in this process.
    probes: Vec<(Probe, Phase)>,
    /// A thread settles the record (`watch`).
    watched: bool,
    /// The service stops. A reader told to stop may still be in the middle of
    /// a read when the record is cleared: a probe it recorded afterwards would
    /// look like an unclean stop to the next start.
    stopped: bool,
}

impl Guard {
    /// Reads the record. A probe still armed in it did not settle before its
    /// process ended without a clean stop, and is skipped from now on.
    fn load(store: Option<Box<dyn Store>>, release: &'static str) -> Self {
        let record = store
            .as_ref()
            .and_then(|store| store.load())
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
            .filter(|record| record.release == release)
            .unwrap_or_default();
        let probes = |names: &[String]| -> Vec<Probe> {
            names.iter().filter_map(|name| Probe::named(name)).collect()
        };
        let mut guard = Self {
            store,
            release,
            skipped: probes(&record.skipped),
            probes: Vec::new(),
            watched: false,
            stopped: false,
        };
        let unsettled = probes(&record.armed);
        for &probe in &unsettled {
            argus_core::diagnostics::warn(
                "sensor probe preceded an unclean stop",
                format!("probe={}", probe.name()),
            );
            if !guard.skipped.contains(&probe) {
                guard.skipped.push(probe);
            }
        }
        // Unwritten, the record still names them as armed: skipped again.
        if !unsettled.is_empty() {
            let _ = guard.save();
        }
        guard
    }

    fn phase(&mut self, probe: Probe) -> Option<&mut Phase> {
        self.probes
            .iter_mut()
            .find(|(admitted, _)| *admitted == probe)
            .map(|(_, phase)| phase)
    }

    /// Before the caller waits for the bus: the probe is recorded on disk,
    /// or was already.
    fn admit(&mut self, probe: Probe, now: Instant) -> Admission {
        if self.stopped {
            return Admission::Stopped;
        }
        self.settle(now);
        if self.skipped.contains(&probe) {
            argus_core::diagnostics::warn(
                "sensor probe skipped",
                format!(
                    "probe={}; reason=unclean-stop-protection; release={}; retry=next-release",
                    probe.name(),
                    self.release
                ),
            );
            return Admission::Skip;
        }
        match self.phase(probe) {
            Some(Phase::Waiting(asked)) => {
                *asked = now;
                return Admission::Again;
            }
            Some(_) => return Admission::Again,
            None => {}
        }
        self.probes.push((probe, Phase::Waiting(now)));
        if self.save().is_err() {
            self.probes.pop();
            argus_core::diagnostics::warn(
                "sensor probe not recorded",
                format!("probe={}", probe.name()),
            );
            return Admission::Unrecorded;
        }
        Admission::First
    }

    /// With the bus taken, right before the probe: its time starts now.
    fn begin(&mut self, probe: Probe, now: Instant) -> Start {
        if self.stopped {
            return Start::Refused;
        }
        self.settle(now);
        let Some(phase) = self.phase(probe) else {
            return Start::Refused;
        };
        if let Phase::Waiting(_) = phase {
            *phase = Phase::Running(now);
            return Start::First;
        }
        Start::Again
    }

    /// Clears the record of the probes that ran for `SETTLE`, and of those
    /// whose callers stopped waiting for the bus as long ago.
    fn settle(&mut self, now: Instant) {
        let mut changed = false;
        self.probes.retain_mut(|(_, phase)| match *phase {
            Phase::Waiting(asked) if now.saturating_duration_since(asked) >= SETTLE => {
                changed = true;
                false
            }
            Phase::Running(began) if now.saturating_duration_since(began) >= SETTLE => {
                *phase = Phase::Settled;
                changed = true;
                true
            }
            _ => true,
        });
        // Unwritten, the record names them for longer, which is safe.
        if changed {
            let _ = self.save();
        }
    }

    fn recorded(&self) -> bool {
        self.probes.iter().any(|&(_, phase)| phase.recorded())
    }

    /// Clears the record; nothing is admitted or begins afterwards.
    fn stop(&mut self) {
        self.stopped = true;
        if self.recorded() {
            self.probes
                .retain(|&(_, phase)| !matches!(phase, Phase::Waiting(_)));
            for (_, phase) in &mut self.probes {
                *phase = Phase::Settled;
            }
            let _ = self.save();
        }
    }

    fn save(&mut self) -> Result<(), u32> {
        let names = |probes: &mut dyn Iterator<Item = Probe>| -> Vec<String> {
            probes.map(|probe| probe.name().to_owned()).collect()
        };
        let record = Record {
            release: self.release.to_owned(),
            armed: names(
                &mut self
                    .probes
                    .iter()
                    .filter(|(_, phase)| phase.recorded())
                    .map(|&(probe, _)| probe),
            ),
            skipped: names(&mut self.skipped.iter().copied()),
        };
        let bytes = serde_json::to_vec(&record).map_err(|_| INVALID)?;
        match self.store.as_mut() {
            Some(store) => store.save(&bytes),
            None => Err(NOWHERE),
        }
    }

    /// Has a thread settle the record while it holds probes, even if no
    /// sensor is read meanwhile.
    fn watch(&mut self) {
        if self.watched || !self.recorded() {
            return;
        }
        self.watched = std::thread::Builder::new()
            .name("argus-probe-guard".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(WATCH);
                    let done = with(|guard| {
                        guard.settle(Instant::now());
                        guard.watched = guard.recorded();
                        !guard.watched
                    });
                    if done {
                        return;
                    }
                }
            })
            .is_ok();
    }
}

static GUARD: Mutex<Option<Guard>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Guard) -> R) -> R {
    let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| Guard::load(disk(), env!("CARGO_PKG_VERSION"))))
}

fn disk() -> Option<Box<dyn Store>> {
    // Tests never write to the service folder: nothing is recorded there,
    // so nothing is probed.
    if cfg!(test) {
        return None;
    }
    Some(Box::new(Disk {
        path: crate::layout::root().ok()?.join(SENSOR_PROBE_FILES[0]),
        files: System,
    }))
}

/// Whether `probe` may run. Its first run in this process is recorded on
/// disk first, before the caller waits for the bus; it does not run when it
/// is skipped on this machine or the record could not be written. With the
/// bus taken, the caller then asks `begin`.
pub(crate) fn admit(probe: Probe) -> bool {
    with(|guard| {
        let admission = guard.admit(probe, Instant::now());
        guard.watch();
        matches!(admission, Admission::First | Admission::Again)
    })
}

/// Whether `probe`, admitted and with the bus taken, still may run; the
/// caller runs it right away. Its record stands for `SETTLE` from its first
/// run. False when the record was cleared while the bus was waited for: it
/// is admitted again with a later sample.
pub(crate) fn begin(probe: Probe) -> bool {
    with(|guard| {
        let start = guard.begin(probe, Instant::now());
        guard.watch();
        start != Start::Refused
    })
}

/// The probes left out on this machine, for the interface to say so.
pub(crate) fn skipped() -> Vec<SkippedProbe> {
    with(|guard| guard.skipped.iter().map(|probe| probe.told()).collect())
}

/// The service stops cleanly: what ran in this process did not end it. A read
/// still under way probes nothing new from here on, also when none asked
/// before.
pub(crate) fn stopped() {
    with(Guard::stop);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// A service folder shared by the processes of one test, whose writes
    /// can be made to fail.
    #[derive(Clone, Default)]
    struct Folder(Arc<Mutex<Contents>>);

    #[derive(Default)]
    struct Contents {
        files: HashMap<PathBuf, Vec<u8>>,
        /// The staged copy cannot be written, as on a full disk.
        full: bool,
        /// It cannot replace the record, as when another program holds it.
        held: bool,
    }

    impl Files for Folder {
        fn read(&self, path: &Path) -> Option<Vec<u8>> {
            self.0.lock().unwrap().files.get(path).cloned()
        }
        fn create(&self, path: &Path, bytes: &[u8]) -> Result<(), u32> {
            let mut contents = self.0.lock().unwrap();
            if contents.full {
                return Err(112);
            }
            contents.files.insert(path.into(), bytes.to_vec());
            Ok(())
        }
        fn rename(&self, from: &Path, to: &Path) -> Result<(), u32> {
            let mut contents = self.0.lock().unwrap();
            if contents.held {
                return Err(32);
            }
            let bytes = contents.files.remove(from).ok_or(2u32)?;
            contents.files.insert(to.into(), bytes);
            Ok(())
        }
    }

    impl Folder {
        fn record(&self) -> PathBuf {
            PathBuf::from(r"C:\Program Files\Argus Privileged").join(SENSOR_PROBE_FILES[0])
        }

        fn start(&self, release: &'static str) -> Guard {
            let disk = Disk {
                path: self.record(),
                files: self.clone(),
            };
            Guard::load(Some(Box::new(disk)), release)
        }

        /// The probes the record on disk names as armed.
        fn armed(&self) -> Vec<String> {
            self.read(&self.record())
                .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
                .map(|record| record.armed)
                .unwrap_or_default()
        }

        fn set(&self, full: bool, held: bool) {
            let mut contents = self.0.lock().unwrap();
            contents.full = full;
            contents.held = held;
        }
    }

    /// Admits and begins a probe at `now`, as a caller that gets the bus.
    fn run(guard: &mut Guard, probe: Probe, now: Instant) -> Admission {
        let admission = guard.admit(probe, now);
        if matches!(admission, Admission::First | Admission::Again) {
            assert_ne!(guard.begin(probe, now), Start::Refused);
        }
        admission
    }

    #[test]
    fn a_probe_the_process_did_not_outlive_is_skipped_by_the_same_release() {
        let folder = Folder::default();
        let now = Instant::now();
        let mut first = folder.start("1.0.0");
        assert_eq!(run(&mut first, Probe::SuperIo, now), Admission::First);
        assert_eq!(run(&mut first, Probe::SuperIo, now), Admission::Again);
        assert_eq!(run(&mut first, Probe::MemoryBus, now), Admission::First);
        // The machine hangs: no settle, no stop.
        drop(first);
        let mut second = folder.start("1.0.0");
        assert_eq!(second.admit(Probe::SuperIo, now), Admission::Skip);
        assert_eq!(second.begin(Probe::SuperIo, now), Start::Refused);
        assert_eq!(second.admit(Probe::MemoryBus, now), Admission::Skip);
        assert_eq!(
            run(&mut second, Probe::ChipsetThermal, now),
            Admission::First
        );
        assert_eq!(
            second.skipped.iter().map(|p| p.told()).collect::<Vec<_>>(),
            [SkippedProbe::Board, SkippedProbe::Memory]
        );
        second.stop();
        // Skipped for good by this release; another release tries again.
        let mut third = folder.start("1.0.0");
        assert_eq!(third.admit(Probe::SuperIo, now), Admission::Skip);
        assert_eq!(
            run(&mut third, Probe::ChipsetThermal, now),
            Admission::First
        );
        let mut next = folder.start("1.0.1");
        assert_eq!(run(&mut next, Probe::SuperIo, now), Admission::First);
    }

    #[test]
    fn a_clean_stop_or_a_settled_probe_keeps_it() {
        let folder = Folder::default();
        let now = Instant::now();
        let mut stopped = folder.start("1.0.0");
        run(&mut stopped, Probe::SuperIo, now);
        stopped.stop();
        assert!(folder.armed().is_empty());
        let mut settled = folder.start("1.0.0");
        assert_eq!(run(&mut settled, Probe::SuperIo, now), Admission::First);
        // Not yet settled at the end of the window; settled after it.
        settled.settle(now + SETTLE - Duration::from_secs(1));
        assert_eq!(folder.armed(), ["super-io"]);
        settled.settle(now + SETTLE);
        assert!(folder.armed().is_empty());
        drop(settled);
        let mut later = folder.start("1.0.0");
        assert_eq!(run(&mut later, Probe::SuperIo, now), Admission::First);
    }

    /// The snapshot readers are only told to stop: one may ask for its next
    /// probe after the record was cleared, before the process ends.
    #[test]
    fn a_read_that_outlives_the_stop_records_and_probes_nothing() {
        let folder = Folder::default();
        let now = Instant::now();
        let mut guard = folder.start("1.0.0");
        assert_eq!(run(&mut guard, Probe::SuperIo, now), Admission::First);
        // Its caller waits for the bus while the service stops.
        assert_eq!(guard.admit(Probe::MemoryBus, now), Admission::First);
        guard.stop();
        assert_eq!(guard.begin(Probe::MemoryBus, now), Start::Refused);
        assert_eq!(guard.begin(Probe::SuperIo, now), Start::Refused);
        for probe in Probe::ALL {
            assert_eq!(guard.admit(probe, now), Admission::Stopped);
        }
        assert!(folder.armed().is_empty());
        drop(guard);
        let mut next = folder.start("1.0.0");
        for probe in Probe::ALL {
            assert_eq!(run(&mut next, probe, now), Admission::First);
        }

        // Stopped before the first read asked.
        let folder = Folder::default();
        let mut idle = folder.start("1.0.0");
        idle.stop();
        assert_eq!(idle.admit(Probe::ChipsetThermal, now), Admission::Stopped);
        assert_eq!(folder.read(&folder.record()), None);
    }

    #[test]
    fn a_probe_whose_record_did_not_reach_the_disk_does_not_run() {
        let folder = Folder::default();
        let now = Instant::now();
        let mut guard = folder.start("1.0.0");
        assert_eq!(
            run(&mut guard, Probe::ChipsetThermal, now),
            Admission::First
        );

        // The staged copy cannot be written.
        folder.set(true, false);
        assert_eq!(guard.admit(Probe::SuperIo, now), Admission::Unrecorded);
        assert_eq!(guard.begin(Probe::SuperIo, now), Start::Refused);
        // It cannot replace the record.
        folder.set(false, true);
        assert_eq!(guard.admit(Probe::MemoryBus, now), Admission::Unrecorded);
        assert_eq!(guard.begin(Probe::MemoryBus, now), Start::Refused);
        // The record is as before, and the probe that ran goes on.
        assert_eq!(folder.armed(), ["chipset-thermal"]);
        assert_eq!(
            run(&mut guard, Probe::ChipsetThermal, now),
            Admission::Again
        );

        // Asked again once the record can be written, it runs.
        folder.set(false, false);
        assert_eq!(run(&mut guard, Probe::MemoryBus, now), Admission::First);
        assert_eq!(folder.armed(), ["chipset-thermal", "memory-bus"]);
        // The machine hangs: what was never recorded never ran either.
        drop(guard);
        let mut next = folder.start("1.0.0");
        assert_eq!(next.admit(Probe::MemoryBus, now), Admission::Skip);
        assert_eq!(next.admit(Probe::ChipsetThermal, now), Admission::Skip);
        assert_eq!(run(&mut next, Probe::SuperIo, now), Admission::First);

        // Without a place to record in, nothing runs.
        let mut nowhere = Guard::load(None, "1.0.0");
        assert_eq!(nowhere.admit(Probe::SuperIo, now), Admission::Unrecorded);
        assert_eq!(nowhere.begin(Probe::SuperIo, now), Start::Refused);
    }

    #[test]
    fn the_time_runs_from_when_the_bus_is_taken() {
        let folder = Folder::default();
        let start = Instant::now();
        let minute = Duration::from_secs(60);
        let mut guard = folder.start("1.0.0");
        // Another monitor holds the bus for ten minutes; each sample asks
        // again, and the record stands throughout.
        assert_eq!(guard.admit(Probe::SuperIo, start), Admission::First);
        for minutes in 1..=10 {
            let now = start + minute * minutes;
            assert_eq!(guard.admit(Probe::SuperIo, now), Admission::Again);
            assert_eq!(folder.armed(), ["super-io"], "{minutes} min");
        }
        let began = start + minute * 10;
        assert_eq!(guard.begin(Probe::SuperIo, began), Start::First);
        guard.settle(began + SETTLE - Duration::from_secs(1));
        assert_eq!(folder.armed(), ["super-io"]);
        guard.settle(began + SETTLE);
        assert!(folder.armed().is_empty());
        assert_eq!(guard.begin(Probe::SuperIo, began + SETTLE), Start::Again);

        // A caller that stopped asking no longer keeps its probe recorded;
        // if it gets the bus after all, the probe is recorded again first.
        assert_eq!(guard.admit(Probe::MemoryBus, start), Admission::First);
        assert_eq!(
            guard.begin(Probe::MemoryBus, start + SETTLE),
            Start::Refused
        );
        assert!(folder.armed().is_empty());
        let now = start + SETTLE + minute;
        assert_eq!(guard.admit(Probe::MemoryBus, now), Admission::First);
        assert_eq!(folder.armed(), ["memory-bus"]);
        assert_eq!(guard.begin(Probe::MemoryBus, now), Start::First);
    }

    #[test]
    fn an_unreadable_or_foreign_record_skips_nothing() {
        for bytes in [
            &b"not json"[..],
            br#"{"release":"1.0.0","armed":["a-later-probe"],"skipped":[7]}"#,
            br#"{"release":"1.0.0","armed":["a-later-probe"],"skipped":["another"]}"#,
        ] {
            let folder = Folder::default();
            folder
                .0
                .lock()
                .unwrap()
                .files
                .insert(folder.record(), bytes.to_vec());
            let mut guard = folder.start("1.0.0");
            assert_eq!(
                run(&mut guard, Probe::SuperIo, Instant::now()),
                Admission::First
            );
        }
    }
}
