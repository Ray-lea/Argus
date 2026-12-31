//! Task Manager replacement is opt-in. Status is read-only. All persistent
//! writes live behind explicit maintenance actions, with a durable journal.
mod entrypoints;
mod errors;
mod follow;
pub(crate) mod launch;
mod probe;
pub mod ready;
mod registry;
mod state;
mod status;

use argus_core::command_line::quote;
use errors::TaskmgrError;
use state::{Result, Value};
use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::System::Com::CoCreateGuid;

pub(crate) use entrypoints::launcher_asset;
pub use entrypoints::{launcher_main, manage, open_native, recover_main, restore, run_mode};
use entrypoints::{log_fixed, log_line};
pub(crate) use entrypoints::{reconcile, restore_for_cleanup, restore_registration};
pub use errors::{
    ConflictDebugger, ConflictFound, ConflictKind, ManageTaskmgrAction, TaskmgrDetail,
    TaskmgrError as Error, TaskmgrState,
};
pub(crate) use follow::{
    follow_update, maintenance_error, recovery_files_unused, restore_for_maintenance, sweep,
};
pub use status::{Cause, Failure, Status, Step, status};
pub(crate) use status::{image_version, older};

pub const LAUNCHER: &str = "argus-taskmgr-launcher.exe";
pub const RECOVER: &str = "argus-taskmgr-recover.exe";
/// The interface copy the replacement starts. Argus 0.5 and earlier gave each
/// copy a name of its own (`legacy_image`). Versions up to 0.9.2 renamed it in
/// the record of an enabled replacement only, so the record of one turned off
/// since may still name it.
pub const INTERFACE: &str = "argus-taskmgr-ui.exe";
const INTERFACE_STEM: &str = "argus-taskmgr-ui";
const RECOVERY_TEXT: &str = "taskmgr-recovery.txt";
/// Removal keeps the journal until the other recovery files are gone.
pub(crate) const RECOVERY_FILES: [&str; 4] = [LAUNCHER, RECOVER, RECOVERY_TEXT, registry::JOURNAL];
const MANAGE: &str = "--argus-taskmgr-manage";
pub type Assets = (&'static [u8], &'static [u8]);

pub fn id() -> Result<String> {
    Ok(format!(
        "{:?}",
        unsafe { CoCreateGuid() }.map_err(TaskmgrError::win)?
    )
    .trim_matches(['{', '}'])
    .to_ascii_lowercase())
}

/// What a recovery record may name: `INTERFACE`, or a copy of Argus 0.5 or
/// earlier.
fn valid_image(name: &str) -> bool {
    name.eq_ignore_ascii_case(INTERFACE) || legacy_image(name)
}

/// `argus-taskmgr-ui-<GUID>.exe`, as Argus 0.5 and earlier named its copies.
fn legacy_image(name: &str) -> bool {
    name.to_ascii_lowercase()
        .strip_prefix("argus-taskmgr-ui-")
        .and_then(|s| s.strip_suffix(".exe"))
        .is_some_and(|s| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// Whether `name` is an interface copy's: one a record may name, or the name
/// a replaced copy keeps while it still runs.
pub fn is_interface_name(name: &str) -> bool {
    valid_image(name) || crate::layout::is_aside(INTERFACE_STEM, name)
}

/// Whether `path` is one of the replacement's interface copies in this
/// build's protected folder. An Argus opened by the replacement runs one, and
/// the uninstaller's Restart Manager check knows only the installed argus.exe.
pub fn is_interface_copy(path: &Path) -> bool {
    let Ok(dir) = crate::layout::root() else {
        return false;
    };
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_interface_name)
        && path.parent().is_some_and(|parent| {
            parent
                .to_string_lossy()
                .eq_ignore_ascii_case(&dir.to_string_lossy())
        })
}

fn replacement(dir: &Path) -> Value {
    Value::string(&format!(
        "{} --task-manager",
        quote(&dir.join(LAUNCHER).to_string_lossy())
    ))
}

fn machine() -> Result<registry::Machine> {
    Ok(registry::Machine::new(
        crate::layout::root().map_err(|code| TaskmgrError::service_code(code, None))?,
    ))
}

fn parent(dir: &Path) -> Result<&Path> {
    dir.parent().ok_or(TaskmgrError::InvalidDirectory)
}

fn lock(dir: &Path) -> Result<fs::File> {
    Ok(OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join("install.lock"))?)
}

#[cfg(test)]
mod tests {
    use super::entrypoints::{ERROR_FILE, recovery_text};
    use super::errors::{
        ConflictDebugger, ConflictFound, TaskmgrDetail, TaskmgrError, TaskmgrState,
    };
    use super::follow::{Files, can_discard_recovery, follow, remove_images, settle_record};
    use super::state::{Journal, Observation, Phase, Store};
    use super::status::{
        conflict_found, found_log, held_by_other, journal_state, make_failure, make_status,
        older_interface, pin_folder, read_failure_at, whole,
    };
    use super::*;
    use argus_core::i18n::{Locale, text_in};
    use std::time::{Duration, SystemTime};

    #[test]
    fn recovery_text_has_every_locale_and_the_exact_names() {
        let text = recovery_text();
        let key = format!(r"HKLM\{}", registry::KEY);
        for locale in Locale::ALL {
            let part = text_in(locale, "taskManager.recoveryFile");
            assert!(text.contains(&part), "{}", locale.tag());
            for name in [key.as_str(), RECOVER, LAUNCHER, registry::JOURNAL] {
                assert!(part.contains(name), "{}: {name}", locale.tag());
            }
        }
        assert!(!text.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn a_conflict_is_described_for_the_window_and_classified_for_the_log() {
        let ours = replacement(Path::new(r"C:\Program Files\Argus Privileged"));
        let other = r"C:\Users\Someone Private\tools\procexp64.exe";
        let found = registry::Found {
            debugger: Some(Value::string(other)),
            use_filter: true,
            subkeys: vec!["PerfOptions".into()],
            subkey_count: 1,
        };
        let structured = conflict_found(&found, &ours).unwrap();
        assert_eq!(
            structured.debugger,
            Some(ConflictDebugger::Value {
                value: other.into(),
            })
        );
        assert!(structured.use_filter);
        assert_eq!(structured.subkey_count, 1);
        assert_eq!(
            found_log(&found, &ours),
            "Debugger differs from the current Argus configuration; UseFilter value; 1 subkey, PerfOptions among them"
        );
        for (debugger, class, expected) in [
            (ours.clone(), "Debugger names the Argus launcher", None),
            (
                Value::string(""),
                "Debugger is empty",
                Some(ConflictDebugger::Empty),
            ),
            (
                Value {
                    kind: 4,
                    bytes: vec![1, 0, 0, 0],
                },
                "Debugger is not text",
                Some(ConflictDebugger::NonText),
            ),
        ] {
            let found = registry::Found {
                debugger: Some(debugger),
                ..Default::default()
            };
            assert_eq!(found_log(&found, &ours), class);
            assert_eq!(
                conflict_found(&found, &ours).and_then(|c| c.debugger),
                expected
            );
        }
        // Only the first names are listed; the count says how many there are.
        let many = registry::Found {
            subkeys: ["a", "b", "c", "d"].map(String::from).into(),
            subkey_count: 6,
            ..Default::default()
        };
        assert_eq!(found_log(&many, &ours), "6 subkeys");
        assert_eq!(
            conflict_found(&many, &ours),
            Some(ConflictFound {
                debugger: None,
                use_filter: false,
                subkey_count: 6,
                subkeys: ["a", "b", "c", "d"].map(String::from).into(),
            })
        );
    }

    #[test]
    fn the_status_summary_never_holds_the_detail() {
        let status = make_status(
            TaskmgrState::Conflict,
            TaskmgrDetail::Text {
                message: r"C:\Users\Someone Private".into(),
            },
            Some("UseFilter value".into()),
            true,
            None,
        );
        assert_eq!(
            status.summary(),
            "conflict (UseFilter value); self-test leftovers present"
        );
        let status = make_status(
            TaskmgrState::Enabled,
            TaskmgrDetail::Text {
                message: r"C:\Users\Someone Private".into(),
            },
            None,
            false,
            Some("0.1.0".into()),
        );
        assert_eq!(
            status.summary(),
            "enabled; the interface copy is version 0.1.0"
        );
    }

    #[test]
    fn terminated_helpers_keep_the_observed_exit_code_without_losing_a_report() {
        let failed = Failure::exited(0x40000015, None);
        assert!(matches!(failed.step, Step::Helper));
        assert_eq!(failed.exit_code, Some(0x40000015));
        assert_eq!(
            failed.error,
            TaskmgrError::HelperExited { code: 0x40000015 }
        );
        assert!(failed.log().contains("helper_exit=0x40000015"));

        let reported = Failure::new(
            Step::Check,
            TaskmgrError::Text {
                message: "private-detail".into(),
            },
        );
        let result = Failure::exited(1, Some(reported));
        assert!(matches!(result.step, Step::Check));
        assert_eq!(
            result.error,
            TaskmgrError::Text {
                message: "private-detail".into()
            }
        );
        assert_eq!(result.exit_code, Some(1));
        assert!(!result.log().contains("private-detail"));
        let serialized = serde_json::to_value(&result).unwrap();
        assert!(serialized.get("exitCode").is_none());
        let loaded: Failure = serde_json::from_value(serialized).unwrap();
        assert_eq!(loaded.exit_code, None);
    }

    #[test]
    fn an_older_interface_copy_is_told_by_its_version() {
        assert!(older((0, 1, 0), "0.2.0"));
        assert!(older((0, 2, 0), "0.2.1-beta.1"));
        assert!(older((0, 9, 9), "1.0.0"));
        assert!(!older((0, 2, 0), "0.2.0"));
        assert!(!older((0, 2, 0), "0.2.0-beta.1"));
        assert!(!older((0, 3, 0), "0.2.0"));
        assert!(!older((0, 1, 0), "0.2"));
        assert!(!older((0, 1, 0), "0.2.0.1"));
        assert!(!older((0, 1, 0), "next"));
        // A real version resource; a missing file has none.
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("kernel32.dll");
        assert!(image_version(&system).is_some_and(|(major, ..)| major >= 6));
        let missing = std::env::temp_dir().join(format!("argus-taskmgr-ui-{}.exe", id().unwrap()));
        assert_eq!(image_version(&missing), None);
        // Only a file named as a copy counts.
        assert_eq!(
            older_interface(system.parent().unwrap(), "kernel32.dll"),
            None
        );
        assert_eq!(
            older_interface(
                missing.parent().unwrap(),
                &missing.file_name().unwrap().to_string_lossy()
            ),
            None
        );
    }

    #[test]
    fn only_interface_copies_no_record_names_are_removed() {
        let dir = std::env::temp_dir().join(format!("argus-taskmgr-{}", id().unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let others = [
            LAUNCHER,
            RECOVER,
            registry::JOURNAL,
            "argus-taskmgr-ui-x.exe",
            "argus-taskmgr-ui.exe.tmp",
        ];
        let replaced = ["argus-taskmgr-ui.old.exe", LEGACY];
        let running = "argus-taskmgr-ui.old-3.exe";
        for name in others
            .into_iter()
            .chain(replaced)
            .chain([running, INTERFACE])
        {
            fs::write(dir.join(name), b"x").unwrap();
        }
        // Open without FILE_SHARE_DELETE, as a running copy is.
        let busy = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(dir.join(running))
            .unwrap();
        // The copy is kept as the record names it, in any case.
        remove_images(&dir, Some("ARGUS-TASKMGR-UI.EXE"));
        drop(busy);
        assert!(replaced.iter().all(|name| !dir.join(name).exists()));
        assert!(dir.join(INTERFACE).exists() && dir.join(running).exists());
        assert!(others.iter().all(|name| dir.join(name).exists()));

        // With no record left, every copy goes.
        remove_images(&dir, None);
        assert!(!dir.join(INTERFACE).exists() && !dir.join(running).exists());
        assert!(others.iter().all(|name| dir.join(name).exists()));
        fs::remove_dir_all(dir).unwrap();
    }

    /// A copy of Argus 0.5 or earlier.
    const LEGACY: &str = "argus-taskmgr-ui-01234567-89ab-cdef-0123-456789abcdef.exe";

    fn journal(phase: Phase) -> Journal {
        Journal {
            version: 1,
            owner: "S-1-5-21-1-2-3-1001".into(),
            image: INTERFACE.into(),
            before: Observation::default(),
            replacement: Value::string("launcher.exe --task-manager"),
            phase,
        }
    }

    #[test]
    fn interface_copies_are_named_ones_in_the_protected_folder() {
        let dir = crate::layout::root().unwrap();
        for copy in [
            INTERFACE,
            LEGACY,
            "argus-taskmgr-ui.old.exe",
            "argus-taskmgr-ui.old-3.exe",
        ] {
            assert!(is_interface_copy(&dir.join(copy)), "{copy}");
            // Paths read back from Windows may differ in case.
            let upper = dir.to_string_lossy().to_uppercase();
            assert!(
                is_interface_copy(&Path::new(&upper).join(copy.to_uppercase())),
                "{copy}"
            );
            assert!(
                !is_interface_copy(&Path::new(r"C:\Program Files\Argus").join(copy)),
                "{copy}"
            );
            assert!(!is_interface_copy(&dir.join("sub").join(copy)), "{copy}");
        }
        assert!(!is_interface_copy(&dir.join(LAUNCHER)));
        assert!(!is_interface_copy(&dir.join(probe::PROGRAM)));
        assert!(!is_interface_copy(&dir.join("argus-taskmgr-ui-x.exe")));
        assert!(!is_interface_copy(&dir.join("argus.exe")));
        // Only the fixed name and an earlier version's copy are what a record
        // may name; a replaced copy is not.
        assert!(valid_image(INTERFACE) && valid_image("ARGUS-TASKMGR-UI.EXE"));
        assert!(valid_image(LEGACY));
        assert!(!valid_image("argus-taskmgr-ui.old.exe"));
    }

    #[test]
    fn only_a_finished_enable_argus_still_holds_is_whole() {
        let ours = Value::string("launcher.exe --task-manager");
        let foreign = Observation {
            debugger: Some(Value::string("procexp64.exe")),
            filtered: false,
        };
        let filtered = Observation {
            debugger: Some(ours.clone()),
            filtered: true,
        };
        let argus = Observation {
            debugger: Some(ours.clone()),
            filtered: false,
        };
        let clean = Observation::default();
        // A service update keeps it on only then; anything else is restored first.
        assert!(whole(&journal(Phase::Active), &argus));
        for live in [&clean, &foreign, &filtered] {
            assert!(!whole(&journal(Phase::Active), live));
        }
        for phase in [Phase::Prepared, Phase::Restoring, Phase::Restored] {
            for live in [&clean, &foreign, &filtered, &argus] {
                assert!(!whole(&journal(phase), live));
            }
        }
        // What a held up service update or removal blames.
        let filtered = Observation {
            debugger: None,
            filtered: true,
        };
        assert!(held_by_other(&foreign, &ours) && held_by_other(&filtered, &ours));
        assert!(!held_by_other(&argus, &ours) && !held_by_other(&clean, &ours));
    }

    #[test]
    fn an_absent_service_folder_is_logged_only_where_one_is_expected() {
        use argus_core::diagnostics::{capture_helper_failures, captured_failures};
        capture_helper_failures();
        // A folder of its own each time: repeated warnings are not logged.
        let folder = || std::env::temp_dir().join(format!("argus-taskmgr-{}", id().unwrap()));
        let logged = |dir: &Path| {
            let name = dir.file_name().unwrap().to_str().unwrap();
            captured_failures().iter().any(|failure| {
                failure.message.contains("protected path rejected")
                    && failure.message.contains(name)
            })
        };
        let clean = Observation::default();
        let redirected = Observation {
            debugger: Some(Value::string("launcher.exe --task-manager")),
            filtered: false,
        };
        let filtered = Observation {
            debugger: None,
            filtered: true,
        };
        for (live, registered, expected) in [
            (&clean, false, false),
            (&clean, true, true),
            (&redirected, false, true),
            (&filtered, false, true),
        ] {
            let dir = folder();
            let code = pin_folder(&dir, live, || registered).err();
            assert!(matches!(code, Some(2 | 3)), "{code:?}");
            assert_eq!(logged(&dir), expected, "{live:?}, registered={registered}");
        }

        // One that is there but unsafe is always logged.
        let dir = folder();
        fs::create_dir(&dir).unwrap();
        let code = pin_folder(&dir, &clean, || false).err();
        fs::remove_dir(&dir).unwrap();
        assert!(code.is_some_and(|code| !matches!(code, 2 | 3)), "{code:?}");
        assert!(logged(&dir));
    }

    #[test]
    fn uninstall_discards_recovery_only_with_a_settled_journal_and_an_empty_entry() {
        let empty = Observation::default();
        let restored = journal(Phase::Restored);
        assert!(can_discard_recovery(Ok(None), Ok(empty.clone())));
        assert!(can_discard_recovery(
            Ok(Some(restored.clone())),
            Ok(empty.clone())
        ));
        for phase in [Phase::Prepared, Phase::Active, Phase::Restoring] {
            assert!(!can_discard_recovery(
                Ok(Some(journal(phase))),
                Ok(empty.clone())
            ));
        }
        for entry in [
            Observation {
                debugger: Some(restored.replacement.clone()),
                filtered: false,
            },
            Observation {
                debugger: Some(Value::string("other.exe")),
                filtered: false,
            },
            Observation {
                debugger: None,
                filtered: true,
            },
        ] {
            for journal in [None, Some(restored.clone())] {
                assert!(!can_discard_recovery(Ok(journal), Ok(entry.clone())));
            }
        }
        assert!(!can_discard_recovery(
            Err(TaskmgrError::RecordCorrupt),
            Ok(empty)
        ));
        assert!(!can_discard_recovery(
            Ok(Some(restored)),
            Err(TaskmgrError::NotAllowed)
        ));
    }

    #[test]
    fn external_restore_is_distinct_from_an_explicit_restore() {
        let (mut record, mut disk, mut journal) = enabled();
        assert_eq!(journal_state(&journal, &record.live), TaskmgrState::Enabled);

        // A security product or another tool removes the entry after enable.
        record.live = journal.before.clone();
        let saved = serde_json::to_value(&record.saved).unwrap();
        let files = disk.clone();
        assert_eq!(journal_state(&journal, &record.live), TaskmgrState::Revoked);
        assert!(!follow(&mut record, &mut disk, &mut journal, b"ui 2", NEW).unwrap());
        assert_eq!(record.live, journal.before);
        assert_eq!(serde_json::to_value(&record.saved).unwrap(), saved);
        assert_eq!(disk, files);

        // Explicit restoration acknowledges the already restored entry.
        state::restore(&mut record, &mut journal).unwrap();
        assert_eq!(journal.phase, Phase::Restored);
        assert_eq!(
            journal_state(&journal, &record.live),
            TaskmgrState::Disabled
        );
    }

    #[test]
    fn missing_registration_preserves_interruption_and_conflict_states() {
        let clean = Observation::default();
        for phase in [Phase::Prepared, Phase::Restoring, Phase::Restored] {
            let journal = journal(phase);
            assert_eq!(journal_state(&journal, &clean), TaskmgrState::Disabled);
            let live = Observation {
                debugger: Some(journal.replacement.clone()),
                filtered: false,
            };
            assert_eq!(journal_state(&journal, &live), TaskmgrState::RecoveryNeeded);
        }
        let journal = journal(Phase::Active);
        for live in [
            Observation {
                debugger: Some(Value::string("other.exe")),
                filtered: false,
            },
            Observation {
                debugger: None,
                filtered: true,
            },
        ] {
            assert_eq!(journal_state(&journal, &live), TaskmgrState::Conflict);
        }
    }

    /// The record and taskmgr.exe's entry in memory.
    #[derive(Default)]
    struct Record {
        live: Observation,
        saved: Option<Journal>,
        fail_save: bool,
        discarded: bool,
    }

    impl Store for Record {
        fn observe(&mut self) -> Result<Observation> {
            Ok(self.live.clone())
        }
        fn write_debugger(&mut self, _: Option<&Value>) -> Result<()> {
            panic!("following an update never writes the entry")
        }
        fn save(&mut self, journal: &Journal) -> Result<()> {
            if self.fail_save {
                return Err(TaskmgrError::Text {
                    message: "disk failure".into(),
                });
            }
            self.saved = Some(journal.clone());
            Ok(())
        }
        fn discard(&mut self) -> Result<()> {
            self.discarded = true;
            Ok(())
        }
    }

    /// The protected folder in memory. Files are numbered so that two names
    /// can name one, as a hard link does. The last name of a running
    /// program's file can be neither replaced nor deleted; another can.
    #[derive(Clone, Default, PartialEq, Debug)]
    struct Disk {
        names: std::collections::BTreeMap<String, u32>,
        contents: std::collections::BTreeMap<u32, Vec<u8>>,
        running: std::collections::BTreeSet<u32>,
        next: u32,
    }

    impl Disk {
        fn insert(&mut self, name: &str, bytes: &[u8]) {
            self.next += 1;
            self.contents.insert(self.next, bytes.into());
            self.names.insert(name.into(), self.next);
        }
        fn read(&self, name: &str) -> Option<&[u8]> {
            Some(&self.contents[self.names.get(name)?])
        }
        /// Starts the program `name` names.
        fn run(&mut self, name: &str) {
            self.running.insert(self.names[name]);
        }
        fn names(&self) -> Vec<&str> {
            self.names.keys().map(String::as_str).collect()
        }
        /// Whether the name may go: not the last one of a running program.
        fn may_unlink(&self, name: &str) -> bool {
            let Some(file) = self.names.get(name) else {
                return true;
            };
            !self.running.contains(file) || self.names.values().filter(|f| *f == file).count() > 1
        }
    }

    impl Files for Disk {
        fn holds(&mut self, name: &str, bytes: &[u8]) -> bool {
            self.read(name) == Some(bytes)
        }
        fn put(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
            if !self.may_unlink(name) {
                return Err(TaskmgrError::Text {
                    message: "in use".into(),
                });
            }
            self.insert(name, bytes);
            Ok(())
        }
        fn swap_in(&mut self, name: &str, bytes: &[u8]) -> Result<Option<String>> {
            let Some(&file) = self.names.get(name) else {
                self.insert(name, bytes);
                return Ok(None);
            };
            let stem = name.strip_suffix(".exe").unwrap();
            let aside = (1..=9)
                .map(|nth| crate::layout::aside(stem, nth))
                .find(|aside| self.may_unlink(aside))
                .ok_or_else(|| TaskmgrError::Text {
                    message: "every aside name runs".into(),
                })?;
            self.names.insert(aside.clone(), file);
            self.insert(name, bytes);
            Ok(Some(aside))
        }
        fn swap_back(&mut self, aside: &str, name: &str) -> Result<()> {
            if !self.may_unlink(name) {
                return Err(TaskmgrError::Text {
                    message: "in use".into(),
                });
            }
            let file = self.names.remove(aside).ok_or_else(|| TaskmgrError::Text {
                message: "no such file".into(),
            })?;
            self.names.insert(name.into(), file);
            Ok(())
        }
        fn remove(&mut self, name: &str) {
            if self.may_unlink(name) {
                self.names.remove(name);
            }
        }
    }

    const NEW: Assets = (b"launcher 2", b"recover 2");

    /// A replacement enabled by the last build.
    fn enabled() -> (Record, Disk, Journal) {
        let j = journal(Phase::Active);
        let record = Record {
            live: Observation {
                debugger: Some(j.replacement.clone()),
                filtered: false,
            },
            saved: Some(j.clone()),
            ..Default::default()
        };
        let mut disk = Disk::default();
        for (name, bytes) in [
            (INTERFACE, b"ui 1".as_slice()),
            (LAUNCHER, b"launcher 1"),
            (RECOVER, b"recover 1"),
            (RECOVERY_TEXT, b"text 1"),
        ] {
            disk.insert(name, bytes);
        }
        (record, disk, j)
    }

    /// `enabled` by Argus 0.5 or earlier, and never updated since: the record
    /// names a copy of its own.
    fn enabled_by_0_5() -> (Record, Disk, Journal) {
        let (mut record, mut disk, mut j) = enabled();
        j.image = LEGACY.into();
        record.saved = Some(j.clone());
        disk.remove(INTERFACE);
        disk.insert(LEGACY, b"ui 1");
        (record, disk, j)
    }

    #[test]
    fn a_record_of_argus_0_5_holds_up_nothing_and_names_the_fixed_copy_from_then_on() {
        // Turned off since, which versions up to 0.9.2 left as it was.
        let old = Journal {
            image: LEGACY.into(),
            ..journal(Phase::Restored)
        };
        let settle =
            |record: &mut Record| settle_record(record, Ok(Some(old.clone())), &old.replacement);
        let mut record = Record::default();
        assert_eq!(settle(&mut record), Ok(()));
        let saved = record.saved.unwrap();
        assert_eq!(saved.image, INTERFACE);
        assert_eq!(saved.phase, Phase::Restored);
        assert_eq!(saved.owner, old.owner);
        // The name is no reason to refuse a service: either one can be read.
        let mut record = Record {
            fail_save: true,
            ..Default::default()
        };
        assert_eq!(settle(&mut record), Ok(()));

        // One already naming it is not written again.
        let mut record = Record::default();
        let current = journal(Phase::Restored);
        let ours = current.replacement.clone();
        assert_eq!(settle_record(&mut record, Ok(Some(current)), &ours), Ok(()));
        assert!(record.saved.is_none());

        // On still: the new copy takes the fixed name, and the record with it.
        let (mut record, mut disk, mut j) = enabled_by_0_5();
        let entry = record.live.clone();
        assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).unwrap());
        assert_eq!(j.image, INTERFACE);
        assert_eq!(record.saved.unwrap().image, INTERFACE);
        assert_eq!(record.live, entry);
        assert_eq!(disk.read(INTERFACE), Some(b"ui 2".as_slice()));
        // The old one waits for the sweep.
        assert_eq!(disk.read(LEGACY), Some(b"ui 1".as_slice()));
        assert_eq!(disk.read(LAUNCHER), Some(NEW.0));

        // The launcher runs, or the record cannot be written: it names the
        // old copy as before, and the new one does not stay.
        for fail_save in [false, true] {
            let (mut record, mut disk, mut j) = enabled_by_0_5();
            record.fail_save = fail_save;
            if !fail_save {
                disk.run(LAUNCHER);
            }
            assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).is_err());
            assert_eq!(j.image, LEGACY, "{fail_save}");
            assert_eq!(record.saved.unwrap().image, LEGACY, "{fail_save}");
            assert_eq!(disk.read(LEGACY), Some(b"ui 1".as_slice()), "{fail_save}");
            assert_eq!(disk.read(INTERFACE), None, "{fail_save}");
        }
    }

    #[test]
    fn an_unusable_record_holds_up_nothing_while_the_entry_is_empty() {
        let ours = journal(Phase::Active).replacement;
        let holding = |debugger: Option<Value>, filtered| Observation { debugger, filtered };
        let unusable = [
            TaskmgrError::RecordTooLong,
            TaskmgrError::RecordCorrupt,
            TaskmgrError::RecordMismatch,
        ];
        for error in &unusable {
            let mut record = Record::default();
            assert_eq!(
                settle_record(&mut record, Err(error.clone()), &ours),
                Ok(()),
                "{error:?}"
            );
            assert!(record.discarded, "{error:?}");

            // Argus's value, another program's, or a filter: all still there.
            for live in [
                holding(Some(ours.clone()), false),
                holding(Some(Value::string("procexp64.exe")), false),
                holding(None, true),
            ] {
                let mut record = Record {
                    live,
                    ..Default::default()
                };
                assert_eq!(
                    settle_record(&mut record, Err(error.clone()), &ours),
                    Err(error.clone())
                );
                assert!(!record.discarded);
            }
        }

        // A file that is not safe or possible to read says nothing about what
        // it holds.
        for error in [
            TaskmgrError::service_code(crate::util::UNSAFE_PATH, None),
            TaskmgrError::service_code(5, None),
        ] {
            let mut record = Record::default();
            assert_eq!(
                settle_record(&mut record, Err(error.clone()), &ours),
                Err(error)
            );
            assert!(!record.discarded);
        }

        // No record, though the entry is Argus's.
        let mut record = Record {
            live: holding(Some(ours.clone()), false),
            ..Default::default()
        };
        assert_eq!(
            settle_record(&mut record, Ok(None), &ours),
            Err(TaskmgrError::LauncherKept)
        );
    }

    #[test]
    fn an_enabled_replacement_follows_a_new_build_in_place() {
        let (mut record, mut disk, mut j) = enabled();
        let entry = record.live.clone();
        let saved = serde_json::to_value(&record.saved).unwrap();
        assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).unwrap());
        // The record already names the copy: it is not written again.
        assert_eq!(serde_json::to_value(&record.saved).unwrap(), saved);
        assert_eq!(record.live, entry);
        assert_eq!(disk.read(INTERFACE), Some(b"ui 2".as_slice()));
        assert_eq!(disk.read(LAUNCHER), Some(NEW.0));
        assert_eq!(disk.read(RECOVER), Some(NEW.1));
        assert_eq!(disk.read(RECOVERY_TEXT), Some(recovery_text().as_bytes()));
        // The replaced copy is gone with nothing running it.
        assert_eq!(disk.names(), [LAUNCHER, RECOVER, INTERFACE, RECOVERY_TEXT]);
        // Already this build: nothing is written again.
        let before = disk.clone();
        assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).unwrap());
        assert_eq!(disk, before);

        // An Argus the replacement opened still runs: its file stays under
        // another name until it exits, and the copy in place is the new one.
        let (mut record, mut disk, mut j) = enabled();
        disk.run(INTERFACE);
        assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).unwrap());
        assert_eq!(disk.read(INTERFACE), Some(b"ui 2".as_slice()));
        assert_eq!(
            disk.read("argus-taskmgr-ui.old.exe"),
            Some(b"ui 1".as_slice())
        );
    }

    #[test]
    fn a_replacement_that_is_not_on_is_left_alone() {
        let clean = Observation::default();
        let foreign = Observation {
            debugger: Some(Value::string("procexp64.exe")),
            filtered: false,
        };
        for (phase, live) in [
            (Phase::Restored, Some(clean.clone())),
            (Phase::Restored, None),
            (Phase::Prepared, None),
            (Phase::Restoring, None),
            (Phase::Active, Some(foreign)),
            (Phase::Active, Some(clean)),
            (Phase::Active, None),
        ] {
            let (mut record, mut disk, mut j) = enabled();
            j.phase = phase;
            match live {
                Some(live) => record.live = live,
                // Argus's value; filtered as well when the record is on.
                None => record.live.filtered = phase == Phase::Active,
            }
            let before = disk.clone();
            assert!(
                !follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).unwrap(),
                "{phase:?}"
            );
            assert_eq!(disk, before, "{phase:?}");
        }
    }

    #[test]
    fn a_failed_follow_keeps_the_copy_the_record_names() {
        // Whether an Argus the replacement opened runs the copy meanwhile.
        for running in [false, true] {
            // The launcher is running: the copy the record names stays.
            let (mut record, mut disk, mut j) = enabled();
            disk.run(LAUNCHER);
            if running {
                disk.run(INTERFACE);
            }
            let names: Vec<String> = disk.names().iter().map(|name| name.to_string()).collect();
            assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).is_err());
            assert_eq!(disk.names(), names, "{running}");
            assert_eq!(disk.read(INTERFACE), Some(b"ui 1".as_slice()), "{running}");
            assert_eq!(disk.read(LAUNCHER), Some(b"launcher 1".as_slice()));
        }

        // The copy was gone before: the new one does not stay either.
        let (mut record, mut disk, mut j) = enabled();
        disk.remove(INTERFACE);
        disk.run(LAUNCHER);
        assert!(follow(&mut record, &mut disk, &mut j, b"ui 2", NEW).is_err());
        assert_eq!(disk.names(), [LAUNCHER, RECOVER, RECOVERY_TEXT]);
    }

    #[test]
    fn helper_failures_reach_the_window_but_stale_or_foreign_files_do_not() {
        let dir = std::env::temp_dir().join(format!("argus-taskmgr-{}", id().unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(ERROR_FILE);
        let failure = make_failure(
            Step::Commit,
            TaskmgrError::Service {
                issue: crate::util::ServiceIssue::Os { code: 5 },
            },
            Some(Cause::Blocked),
            Some(registry::OsError {
                call: registry::Call::Create(3),
                code: 5,
            }),
        );
        fs::write(&path, serde_json::to_vec(&failure).unwrap()).unwrap();
        let read = read_failure_at(&path, SystemTime::now()).unwrap();
        assert_eq!(
            (read.step, read.cause),
            (Step::Commit, Some(Cause::Blocked))
        );
        assert_eq!(read.error, failure.error);
        assert_eq!(read.registry, failure.registry);
        // From an earlier run, or not written by this version's helper.
        let later = SystemTime::now() + Duration::from_secs(60);
        assert!(read_failure_at(&path, later).is_none());
        fs::write(&path, "plain text").unwrap();
        assert!(read_failure_at(&path, SystemTime::now()).is_none());
        fs::write(&path, vec![b' '; 9 * 1024]).unwrap();
        assert!(read_failure_at(&path, SystemTime::now()).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_log_line_names_the_step_cause_and_code_but_never_the_text() {
        let private = TaskmgrError::Io {
            code: Some(5),
            message: r"C:\Users\Someone Private\x: access denied".into(),
        };
        let failure = make_failure(
            Step::ProbeFiles,
            private.clone(),
            Some(Cause::Blocked),
            Some(registry::OsError {
                call: registry::Call::Open(3),
                code: 5,
            }),
        )
        .kept(make_failure(
            Step::ProbeCleanup,
            private,
            Some(Cause::Permissions),
            Some(registry::OsError {
                call: registry::Call::DeleteKey,
                code: 5,
            }),
        ));
        let failure: Failure =
            serde_json::from_slice(&serde_json::to_vec(&failure).unwrap()).unwrap();
        let line = failure.log();
        assert!(line.starts_with(&format!("at {}:", Step::ProbeFiles.name())));
        assert!(line.contains(&argus_core::diagnostics::code(5)), "{line}");
        assert!(line.contains(Cause::Blocked.log()), "{line}");
        assert!(line.contains("self-test artifacts kept"), "{line}");
        let (original, cleanup) = line.split_once("; self-test artifacts kept").unwrap();
        assert!(
            original.contains("RegOpenKeyExW (access 0x00000003, os error 5)"),
            "{line}"
        );
        assert!(!original.contains(Cause::Permissions.log()), "{line}");
        assert!(
            cleanup.contains("RegDeleteKeyW (access 0x00010000, os error 5)"),
            "{line}"
        );
        assert!(cleanup.contains(Cause::Permissions.log()), "{line}");
        assert!(!line.contains("Someone") && !line.contains('\\'), "{line}");
        let mut refused = Failure::new(Step::Check, TaskmgrError::NotAllowed);
        refused.state = Some(TaskmgrState::Conflict);
        assert!(refused.log().contains("not allowed while conflict"));
    }
}
