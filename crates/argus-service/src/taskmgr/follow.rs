use std::fs;
use std::path::Path;

use super::entrypoints::{ASSETS, recovery_text};
use super::errors::TaskmgrError;
use super::registry;
use super::state::{self, Journal, Observation, Phase, Result, Store, Value};
use super::status::{held_by_other, nothing_to_restore, whole};
use super::{Assets, INTERFACE, LAUNCHER, RECOVER, RECOVERY_TEXT, is_interface_name, replacement};
use crate::util;

/// The service installer already holds install.lock when calling this.
pub(crate) fn restore_for_maintenance(dir: &Path) -> Result<()> {
    let mut machine = registry::Machine::new(dir.into());
    let record = machine.load();
    settle_record(&mut machine, record, &replacement(dir))
}

/// `restore_for_maintenance` for the `record` just read, where `ours` is the
/// value an enabled replacement has in taskmgr.exe's entry.
pub(super) fn settle_record(
    store: &mut impl Store,
    record: Result<Option<Journal>>,
    ours: &Value,
) -> Result<()> {
    match record {
        Ok(Some(mut journal)) => {
            state::settle(store, &mut journal)?;
            // Nothing starts the copy any more, and either name can be read:
            // a failure here holds up nothing.
            let _ = name_interface(store, &mut journal);
            Ok(())
        }
        Ok(None) if store.observe()?.debugger.as_ref() == Some(ours) => {
            Err(TaskmgrError::LauncherKept)
        }
        Ok(None) => Ok(()),
        Err(error) if nothing_to_restore(&error, &store.observe()?) => {
            argus_core::diagnostics::warn(
                "task manager recovery record discarded",
                error.diagnostic(),
            );
            // One that stays is passed over the same way next time.
            if let Err(error) = store.discard() {
                argus_core::diagnostics::warn(
                    "task manager recovery record deletion",
                    error.diagnostic(),
                );
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Has the record name `INTERFACE` when it still names a copy of Argus 0.5 or
/// earlier.
fn name_interface(store: &mut impl Store, journal: &mut Journal) -> Result<()> {
    if journal.image.eq_ignore_ascii_case(INTERFACE) {
        return Ok(());
    }
    let next = Journal {
        image: INTERFACE.into(),
        ..journal.clone()
    };
    store.save(&next)?;
    *journal = next;
    Ok(())
}

/// Recheck under install.lock in the protected directory just before deletion.
/// A registry-only restore can succeed with a pending journal or a foreign entry.
pub(crate) fn recovery_files_unused(dir: &Path) -> bool {
    let mut machine = registry::Machine::new(dir.into());
    can_discard_recovery(machine.load(), machine.observe())
}

pub(super) fn can_discard_recovery(
    journal: Result<Option<Journal>>,
    live: Result<Observation>,
) -> bool {
    // Enable saves Prepared before writing IFEO. Even without a journal, the
    // original empty entry must be observed before retiring the launcher.
    journal.is_ok_and(|journal| journal.is_none_or(|record| record.phase == Phase::Restored))
        && live.is_ok_and(|entry| entry == Observation::default())
}

/// Why `restore_for_maintenance` held up the service: another program's
/// configuration in taskmgr.exe's entry, which Argus leaves to that program,
/// or a restore of Argus's own value that did not finish.
pub(crate) fn maintenance_error(dir: &Path) -> u32 {
    if registry::observe(registry::KEY).is_ok_and(|live| held_by_other(&live, &replacement(dir))) {
        util::TASK_MANAGER_CONFLICT
    } else {
        util::TASK_MANAGER_ACTIVE
    }
}

/// What bringing an enabled replacement to a new build touches in the
/// protected folder. `follow` keeps it apart from the order and rollback,
/// which the tests check without the folder.
pub(super) trait Files {
    /// Whether `name` holds exactly `bytes`.
    fn holds(&mut self, name: &str, bytes: &[u8]) -> bool;
    /// Writes `name` in full beside the old one, then replaces it. A running
    /// program cannot be replaced so.
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<()>;
    /// `put` for a program that may be running: the file `name` named stays
    /// under the aside name returned (`layout::swap_in`).
    fn swap_in(&mut self, name: &str, bytes: &[u8]) -> Result<Option<String>>;
    /// Gives the file `aside` names its name `name` back.
    fn swap_back(&mut self, aside: &str, name: &str) -> Result<()>;
    /// Deletes `name`, unless it is the last name of a running program.
    fn remove(&mut self, name: &str);
}

struct Folder<'a>(&'a Path);

impl Files for Folder<'_> {
    fn holds(&mut self, name: &str, bytes: &[u8]) -> bool {
        fs::read(self.0.join(name)).is_ok_and(|old| old == bytes)
    }
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        registry::atomic_file(self.0, name, bytes)
    }
    fn swap_in(&mut self, name: &str, bytes: &[u8]) -> Result<Option<String>> {
        let swapped = registry::swap_file(self.0, name, bytes)?;
        Ok(swapped
            .aside
            .as_deref()
            .and_then(Path::file_name)
            .map(|aside| aside.to_string_lossy().into_owned()))
    }
    fn swap_back(&mut self, aside: &str, name: &str) -> Result<()> {
        crate::layout::rename(&self.0.join(aside), &self.0.join(name))
            .map_err(|code| TaskmgrError::service_code(code, Some(self.0)))
    }
    fn remove(&mut self, name: &str) {
        let _ = fs::remove_file(self.0.join(name));
    }
}

/// Brings an enabled replacement to this build without turning it off, before
/// an update of the service (`install::run_helper`, which holds install.lock):
/// the interface copy, the launcher, recovery program and instructions in
/// place. A copy that is running keeps another name until it exits, and a
/// record that names a copy of Argus 0.5 or earlier names `INTERFACE` from
/// then on. taskmgr.exe's entry names the launcher and stays as it is, and the
/// launcher does not need the service, so the service can change under it.
/// False when the replacement is not whole (off, half way or overwritten by
/// someone else): nothing changed, and the caller restores as before.
pub(crate) fn follow_update(dir: &Path) -> Result<bool> {
    // A development build carries no launcher and cannot enable one.
    let Some(&assets) = ASSETS.get() else {
        return Ok(false);
    };
    let mut machine = registry::Machine::new(dir.into());
    let mut journal = match machine.load() {
        Ok(Some(journal)) => journal,
        Ok(None) => return Ok(false),
        Err(error) if nothing_to_restore(&error, &machine.observe()?) => return Ok(false),
        Err(error) => return Err(error),
    };
    // Source code and embedded helper bytes are from the installed, elevated
    // executable, as for an enable.
    let interface = fs::read(std::env::current_exe()?)?;
    if !follow(
        &mut machine,
        &mut Folder(dir),
        &mut journal,
        &interface,
        assets,
    )? {
        return Ok(false);
    }
    // Copies replaced earlier go, unless they still run.
    sweep_images(&machine);
    Ok(true)
}

/// The order of `follow_update`: the interface copy first, then the launcher
/// and recovery program, then the record when it named a copy of Argus 0.5 or
/// earlier. A failure on the way puts back what `INTERFACE` named; the copy
/// the record names is there all along. False, touching nothing, when not
/// `whole`.
pub(super) fn follow(
    store: &mut impl Store,
    files: &mut impl Files,
    journal: &mut Journal,
    interface: &[u8],
    (launcher, recover): Assets,
) -> Result<bool> {
    if !whole(journal, &store.observe()?) {
        return Ok(false);
    }
    let swapped = if files.holds(INTERFACE, interface) {
        None
    } else {
        Some(files.swap_in(INTERFACE, interface)?)
    };
    let result = [(LAUNCHER, launcher), (RECOVER, recover)]
        .into_iter()
        .try_for_each(|(name, bytes)| {
            if files.holds(name, bytes) {
                Ok(())
            } else {
                files.put(name, bytes)
            }
        })
        .and_then(|()| name_interface(store, journal));
    match (&result, swapped) {
        // The copy that was there comes back, or none if there was none.
        (Err(_), Some(Some(aside))) => {
            let _ = files.swap_back(&aside, INTERFACE);
        }
        (Err(_), Some(None)) => files.remove(INTERFACE),
        // The replaced copy goes, unless it still runs: a later sweep then.
        (Ok(()), Some(Some(aside))) => files.remove(&aside),
        _ => {}
    }
    result?;
    let text = recovery_text();
    if !files.holds(RECOVERY_TEXT, text.as_bytes()) {
        // Instructions only; the old ones still lead to the same files.
        let _ = files.put(RECOVERY_TEXT, text.as_bytes());
    }
    Ok(true)
}

/// Deletes the interface copies no unfinished record names. For an update or
/// removal of the service, which restored the replacement first (or brought
/// it to this build) and holds install.lock.
pub(crate) fn sweep(dir: &Path) {
    sweep_images(&registry::Machine::new(dir.into()));
}

/// Deletes the interface copies no unfinished recovery record names: from
/// attempts that failed, or replacements restored since. A copy that is
/// running cannot be deleted and waits for the next time. Callers hold
/// install.lock.
pub(super) fn sweep_images(machine: &registry::Machine) {
    let Ok(journal) = machine.load() else { return };
    let keep = journal
        .filter(|j| j.phase != Phase::Restored)
        .map(|j| j.image);
    remove_images(&machine.dir, keep.as_deref());
}

pub(super) fn remove_images(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(name) = name.to_str()
            && is_interface_name(name)
            && !keep.is_some_and(|keep| keep.eq_ignore_ascii_case(name))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}
