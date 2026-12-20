//! Hardware probes that the machine did not outlive are not repeated.
//!
//! A probe of a shared bus can hang a machine outright, as leaving
//! configuration mode on some ITE Super I/O chips does (see `cpu::board`):
//! nothing reaches the disk, and the next start, at logon, probes and hangs
//! again. So each guarded probe is recorded on disk before its first run in
//! a service process, and the record is cleared once the machine has run on
//! for `SETTLE` after it, or the service stops cleanly. A record that a later
//! start finds means that process ended soon after the probe without a clean
//! stop, as when the machine hangs or loses power: this release then skips
//! the probe on this machine. Another release, or reinstalling the service,
//! tries it again.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the machine runs on after a probe before the probe counts as
/// survived. A probe that hangs the machine does so at once; the margin
/// covers a probe put off by a busy bus lock after it was recorded.
const SETTLE: Duration = Duration::from_secs(180);
/// The record in the service folder, and the copy written before it
/// replaces the record.
pub(crate) const FILES: [&str; 2] = ["sensor-probes.json", "sensor-probes.new"];
/// More than any record this writes.
const LIMIT: u64 = 4096;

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
    fn save(&mut self, bytes: &[u8]);
}

/// The record in the service folder, which only administrators and SYSTEM
/// can change. A new record reaches the disk before it replaces the old one.
struct Disk(PathBuf);

impl Store for Disk {
    fn load(&self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        std::fs::File::open(&self.0)
            .ok()?
            .take(LIMIT)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    }

    fn save(&mut self, bytes: &[u8]) {
        let staged = self.0.with_file_name(FILES[1]);
        let result = (|| {
            crate::layout::remove(&staged)?;
            let mut file = crate::layout::new_protected_file(&staged)?;
            file.write_all(bytes).map_err(crate::util::io)?;
            file.sync_all().map_err(crate::util::io)?;
            drop(file);
            crate::layout::rename(&staged, &self.0)
        })();
        // Without the record a probe still runs, as before this guard.
        if let Err(code) = result {
            argus_core::diagnostics::warn(
                "sensor probe record",
                format!(
                    "{}; path={}",
                    argus_core::diagnostics::code(code),
                    argus_core::diagnostics::path(&self.0)
                ),
            );
        }
    }
}

/// What `Guard::admit` decided.
#[derive(Debug, PartialEq, Eq)]
enum Admission {
    Skip,
    /// The probe's first run in this process, now recorded.
    First,
    /// The probe ran in this process already.
    Again,
}

struct Guard {
    store: Option<Box<dyn Store>>,
    release: &'static str,
    skipped: Vec<Probe>,
    /// The probes run in this process that have not settled yet, and when
    /// they first ran.
    armed: Vec<(Probe, Instant)>,
    admitted: Vec<Probe>,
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
            armed: Vec::new(),
            admitted: Vec::new(),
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
        if !unsettled.is_empty() {
            guard.save();
        }
        guard
    }

    fn admit(&mut self, probe: Probe, now: Instant) -> Admission {
        self.settle(now);
        if self.skipped.contains(&probe) {
            argus_core::diagnostics::warn(
                "sensor probe skipped",
                format!("probe={}", probe.name()),
            );
            return Admission::Skip;
        }
        if self.admitted.contains(&probe) {
            return Admission::Again;
        }
        self.admitted.push(probe);
        self.armed.push((probe, now));
        self.save();
        Admission::First
    }

    fn settle(&mut self, now: Instant) {
        let armed = self.armed.len();
        self.armed
            .retain(|&(_, at)| now.saturating_duration_since(at) < SETTLE);
        if self.armed.len() != armed {
            self.save();
        }
    }

    fn stop(&mut self) {
        if !self.armed.is_empty() {
            self.armed.clear();
            self.save();
        }
    }

    fn save(&mut self) {
        let names = |probes: &mut dyn Iterator<Item = Probe>| -> Vec<String> {
            probes.map(|probe| probe.name().to_owned()).collect()
        };
        let record = Record {
            release: self.release.to_owned(),
            armed: names(&mut self.armed.iter().map(|&(probe, _)| probe)),
            skipped: names(&mut self.skipped.iter().copied()),
        };
        if let (Some(store), Ok(bytes)) = (self.store.as_mut(), serde_json::to_vec(&record)) {
            store.save(&bytes);
        }
    }
}

static GUARD: Mutex<Option<Guard>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Guard) -> R) -> R {
    let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| Guard::load(disk(), env!("CARGO_PKG_VERSION"))))
}

fn disk() -> Option<Box<dyn Store>> {
    // Tests never write to the service folder.
    if cfg!(test) {
        return None;
    }
    Some(Box::new(Disk(crate::layout::root().ok()?.join(FILES[0]))))
}

/// Whether to run `probe` now; its first run in this process is recorded on
/// disk first. The caller runs the probe right away.
pub(crate) fn admit(probe: Probe) -> bool {
    let admission = with(|guard| guard.admit(probe, Instant::now()));
    if admission == Admission::First {
        // Settles the record once the machine has outlived the probe, even
        // if no sensor is read in the meantime.
        let _ = std::thread::Builder::new()
            .name("argus-probe-guard".into())
            .spawn(|| {
                std::thread::sleep(SETTLE + Duration::from_secs(1));
                with(|guard| guard.settle(Instant::now()));
            });
    }
    admission != Admission::Skip
}

/// The service stops cleanly: what ran in this process did not end it.
pub(crate) fn stopped() {
    if let Some(guard) = GUARD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        guard.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A record shared by the processes of one test.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Option<Vec<u8>>>>);

    impl Store for Memory {
        fn load(&self) -> Option<Vec<u8>> {
            self.0.lock().unwrap().clone()
        }
        fn save(&mut self, bytes: &[u8]) {
            *self.0.lock().unwrap() = Some(bytes.to_vec());
        }
    }

    fn start(store: &Memory, release: &'static str) -> Guard {
        Guard::load(Some(Box::new(store.clone())), release)
    }

    #[test]
    fn a_probe_the_process_did_not_outlive_is_skipped_by_the_same_release() {
        let store = Memory::default();
        let now = Instant::now();
        let mut first = start(&store, "1.0.0");
        assert_eq!(first.admit(Probe::SuperIo, now), Admission::First);
        assert_eq!(first.admit(Probe::SuperIo, now), Admission::Again);
        assert_eq!(first.admit(Probe::MemoryBus, now), Admission::First);
        // The machine hangs: no settle, no stop.
        drop(first);
        let mut second = start(&store, "1.0.0");
        assert_eq!(second.admit(Probe::SuperIo, now), Admission::Skip);
        assert_eq!(second.admit(Probe::MemoryBus, now), Admission::Skip);
        assert_eq!(second.admit(Probe::ChipsetThermal, now), Admission::First);
        second.stop();
        // Skipped for good by this release; another release tries again.
        let mut third = start(&store, "1.0.0");
        assert_eq!(third.admit(Probe::SuperIo, now), Admission::Skip);
        assert_eq!(third.admit(Probe::ChipsetThermal, now), Admission::First);
        let mut next = start(&store, "1.0.1");
        assert_eq!(next.admit(Probe::SuperIo, now), Admission::First);
    }

    #[test]
    fn a_clean_stop_or_a_settled_probe_keeps_it() {
        let store = Memory::default();
        let now = Instant::now();
        let mut stopped = start(&store, "1.0.0");
        stopped.admit(Probe::SuperIo, now);
        stopped.stop();
        let mut settled = start(&store, "1.0.0");
        assert_eq!(settled.admit(Probe::SuperIo, now), Admission::First);
        // Not yet settled at the end of the window; settled after it.
        settled.settle(now + SETTLE - Duration::from_secs(1));
        assert_eq!(settled.armed.len(), 1);
        settled.settle(now + SETTLE);
        assert!(settled.armed.is_empty());
        drop(settled);
        let mut later = start(&store, "1.0.0");
        assert_eq!(later.admit(Probe::SuperIo, now), Admission::First);
    }

    #[test]
    fn an_unreadable_or_foreign_record_skips_nothing() {
        for bytes in [
            &b"not json"[..],
            br#"{"release":"1.0.0","armed":["a-later-probe"],"skipped":[7]}"#,
            br#"{"release":"1.0.0","armed":["a-later-probe"],"skipped":["another"]}"#,
        ] {
            let store = Memory::default();
            *store.0.lock().unwrap() = Some(bytes.to_vec());
            let mut guard = start(&store, "1.0.0");
            assert_eq!(
                guard.admit(Probe::SuperIo, Instant::now()),
                Admission::First
            );
        }
        // Without a store, as in tests, every probe runs.
        let mut guard = Guard::load(None, "1.0.0");
        assert_eq!(
            guard.admit(Probe::SuperIo, Instant::now()),
            Admission::First
        );
    }
}
