use std::fs;
use std::path::{Path, PathBuf};

use super::health::{OWNER_FILE, OwnerStore, Record, image_missing};
use super::scm::{Machine, ScmControl};
use crate::util::{DAMAGED, OTHER_OWNER, Result, TASK_MANAGER_CONFLICT, io};

/// The service's executable, which the registration names. Argus 0.5 and
/// earlier gave every copy a name of its own (`legacy_image_name`).
pub(crate) const IMAGE: &str = "argus-service.exe";
pub(super) const STEM: &str = "argus-service";
/// A new executable, written in full before it takes `IMAGE`'s place.
pub(super) const STAGED: &str = "argus-service.new.exe";

/// Image-store operations required by service installation, update, and removal.
pub(super) trait ImageStore {
    /// The path of `name` in the service folder.
    fn path(&self, name: &str) -> PathBuf;
    /// Writes this executable in full as `path`, in place of a file there.
    fn write(&mut self, path: &Path) -> Result<()>;
    /// Gives the file `image` names another name as well, and returns it:
    /// `argus-service.old.exe`, or the next `layout::aside` name while
    /// something holds that one.
    fn backup(&mut self, image: &Path) -> Result<PathBuf>;
    /// Renames `from` to `to`, in place of a file there, in one step: `to`
    /// names a whole file throughout, the one before or `from`'s.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()>;
    fn present(&mut self, image: &Path) -> bool;
    /// The service executables in the folder.
    fn images(&mut self) -> Vec<PathBuf>;
    fn remove(&mut self, image: &Path) -> Result<()>;
}

impl ImageStore for Machine<'_> {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn write(&mut self, path: &Path) -> Result<()> {
        write_binary(path)
    }

    fn backup(&mut self, image: &Path) -> Result<PathBuf> {
        crate::util::file_stage(
            "service executable backup link",
            image,
            crate::layout::link_aside(self.dir, image, STEM),
        )
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        crate::util::file_stage(
            "service executable rename",
            to,
            crate::layout::rename(from, to),
        )
    }

    fn present(&mut self, image: &Path) -> bool {
        image_missing(image).is_none()
    }

    fn images(&mut self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(self.dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.file_name().to_str().is_some_and(image_name))
            .map(|entry| entry.path())
            .collect()
    }

    fn remove(&mut self, image: &Path) -> Result<()> {
        remove_file(image)
    }
}

/// Writes this executable in full as `path`, in place of a file left there.
fn write_binary(path: &Path) -> Result<()> {
    crate::util::file_stage("service executable copy", path, write_binary_inner(path))
}

fn write_binary_inner(path: &Path) -> Result<()> {
    remove_file(path)?;
    let source_path = std::env::current_exe().map_err(io)?;
    let mut source = crate::util::file_stage(
        "service source executable open",
        &source_path,
        fs::File::open(&source_path).map_err(io),
    )?;
    let mut dest = new_protected_file(path)?;
    let result = std::io::copy(&mut source, &mut dest).and_then(|_| dest.sync_all());
    drop(dest);
    if let Err(e) = result {
        argus_core::diagnostics::file_failure("service executable copy and flush", path, &e);
        let _ = fs::remove_file(path);
        return Err(io(e));
    }
    Ok(())
}

pub(crate) use crate::layout::new_protected_file;

/// The service's executables in its folder: `IMAGE`, a new one on its way
/// there (`STAGED`), the one it replaced (`argus-service.old.exe`, see
/// `swap`), and copies of Argus 0.5 and earlier.
pub(super) fn image_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(IMAGE)
        || name.eq_ignore_ascii_case(STAGED)
        || crate::layout::is_aside(STEM, name)
        || legacy_image_name(name)
}

/// The names Argus 0.5 and earlier gave the service's copies:
/// argus-service-<process>-<time>.exe.
fn legacy_image_name(name: &str) -> bool {
    name.strip_prefix("argus-service-")
        .and_then(|rest| rest.strip_suffix(".exe"))
        .and_then(|stamp| stamp.split_once('-'))
        .is_some_and(|(process, time)| {
            [process, time]
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Deletes a file of the pinned service folder; one already gone is fine.
pub(super) fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            argus_core::diagnostics::file_failure("service file removal", path, &error);
            Err(io(error))
        }
        _ => Ok(()),
    }
}

/// Installs the service for `sid`, or brings a registered one to this
/// executable.
///
/// The registration names `IMAGE`, which an update replaces in place
/// (`swap`). One of Argus 0.5 or earlier names a copy of its own: the update
/// writes `IMAGE` beside it and changes the registration once (`change`).
///
/// The SCM changes its database in the registry at once, but the registry
/// reaches the disk lazily: a crash can bring back a registration from before
/// the last change. So an image is deleted only once a registration that does
/// not name it has been written to disk (`settle`); until then every image a
/// registration named stays, and the service can start whatever comes back.
/// `IMAGE` itself is only ever replaced in one step, never deleted.
pub(super) fn install_or_update<S: ScmControl + ImageStore + OwnerStore>(
    system: &mut S,
    sid: &str,
) -> Result<()> {
    let old = system.registered()?;
    let was_running = old.is_some() && system.running()?;
    let authorize = match (system.record(), &old) {
        (Record::Unsafe(code), _) => return Err(code),
        (Record::Account(owner), _) if owner == sid => false,
        // A registered service stays with the account its record names.
        // Only a repair or a removal changes that, and neither comes here.
        (Record::Account(_), Some(_)) => return Err(OTHER_OWNER),
        (Record::Unusable(_), Some(_)) => return Err(DAMAGED),
        // Without a service a record authorizes nobody: a removal or an
        // installation that was cut short left it behind.
        (_, None) => true,
    };
    let (image, staged) = (system.path(IMAGE), system.path(STAGED));
    system.write(&staged)?;
    let result = if old.as_deref().is_some_and(|old| same_path(old, &image)) {
        swap(system, &image, &staged, was_running)
    } else {
        system.rename(&staged, &image).and_then(|()| {
            change(
                system,
                old.as_deref(),
                &image,
                was_running,
                authorize.then_some(sid),
            )
        })
    };
    settle(system, old.is_none() && result.is_err());
    result
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Replaces the registered `image` with `staged`, the registration naming it
/// all along. The image it replaces keeps another name (`backup`) until the
/// new one has started, and comes back when it does not. An image that is
/// gone is nothing to go back to: the new one stays, and may start the next
/// time.
fn swap<S: ScmControl + ImageStore>(
    system: &mut S,
    image: &Path,
    staged: &Path,
    was_running: bool,
) -> Result<()> {
    system.stop()?;
    // A service stopped before the update stays stopped if it fails, so its
    // failure actions go first: a replacement that dies while starting would
    // otherwise queue a restart the SCM runs after the rollback, bringing back
    // the image the rollback restores. The clear has to take effect to protect
    // anything, so a refusal ends the update here with the image untouched. A
    // running one keeps them, and the update starts it either way.
    if !was_running {
        system.clear_failure_actions()?;
    }
    let result = replace(system, image, staged, was_running);
    // Written back whatever the outcome: the replacement has run by now, and
    // what it did was measured against no actions. An in-place update never
    // reaches `point`, so this is also where an earlier version's registration
    // gets them.
    system.set_failure_actions();
    result
}

/// `swap` once the service is stopped.
fn replace<S: ScmControl + ImageStore>(
    system: &mut S,
    image: &Path,
    staged: &Path,
    was_running: bool,
) -> Result<()> {
    let swapped = (|| {
        let backup = if system.present(image) {
            Some(system.backup(image)?)
        } else {
            None
        };
        system.rename(staged, image)?;
        Ok(backup)
    })();
    let backup = match swapped {
        Ok(backup) => backup,
        Err(error) => {
            // `image` is as it was.
            if was_running {
                system.start()?;
            }
            return Err(error);
        }
    };
    // A restart the SCM queued for a failure before the update cannot be
    // cancelled, and it runs after the stop above as easily as before it. An
    // instance it started holds the image the name had then, and the name can
    // be replaced under it: the process keeps running what it loaded. Nothing
    // here has started the service yet, so anything up now is that instance,
    // and it is stopped before the start below: what runs from then on loads
    // the new image, whether this start begins it or the SCM does.
    system.stop()?;
    if let Err(error) = system.start() {
        if let Some(backup) = backup {
            system.stop()?;
            system.rename(&backup, image)?;
            if was_running {
                system.start()?;
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Registers `new`, in place of `old` if there is one, and starts it. When
/// that fails, the registration goes back to an `old` that is still there.
fn change<S: ScmControl + ImageStore + OwnerStore>(
    system: &mut S,
    old: Option<&Path>,
    new: &Path,
    was_running: bool,
    authorize: Option<&str>,
) -> Result<()> {
    let Some(old) = old else {
        if let Some(sid) = authorize {
            system.authorize(sid)?;
        }
        system.create(new)?;
        if let Err(error) = system.start() {
            system.stop()?;
            system.delete()?;
            return Err(error);
        }
        return Ok(());
    };
    // The registration is pointed before anything is stopped. A restart the SCM
    // queued for a failure before the update runs at its delay, after the stop
    // as easily as before it, and starts whatever the registration names at
    // that moment. Pointed first, that is the image being installed, and the
    // start below only has to wait for it. Pointed after, it would be the image
    // being replaced: it would come back up under a registration naming the
    // new one, and a start finding it running could not tell them apart.
    system.point(new)?;
    if let Err(error) = system.stop().and_then(|()| system.start()) {
        // An image that is gone is nothing to go back to: a new one that
        // got registered stays, and may start the next time. Going back names
        // `old` first, for the same reason, and even when the service refuses
        // to stop: what runs then is what the registration has to name.
        if system.present(old) {
            system.point(old)?;
            system.stop()?;
            if was_running {
                system.start()?;
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Deletes the images no registration names any more: the one an update
/// replaced, the new one of an attempt that failed, and those an earlier
/// attempt or crash left behind. After a failed installation the record
/// written for it goes too. Nothing is deleted unless the registration read
/// here has reached the disk.
fn settle<S: ScmControl + ImageStore + OwnerStore>(system: &mut S, installation_failed: bool) {
    // Read anew: a rollback may have stopped half way.
    let Ok(registered) = system.registered() else {
        return;
    };
    if system.flush().is_err() {
        return;
    }
    let registered = registered.as_deref().and_then(Path::file_name);
    for image in system.images() {
        let named = image
            .file_name()
            .zip(registered)
            .is_some_and(|(image, registered)| image.eq_ignore_ascii_case(registered));
        if !named {
            // One still running, or held by a scanner, waits for the next time.
            let _ = system.remove(&image);
        }
    }
    if registered.is_none() && installation_failed {
        let _ = system.forget();
    }
}

/// Stops and deletes a registered service, then writes that to disk. False
/// when it could not be written: the files then stay, since a crash could
/// bring the registration back.
pub(super) fn unregister<S: ScmControl>(system: &mut S) -> Result<bool> {
    if system.registered()?.is_some() {
        system.stop()?;
        system.delete()?;
    }
    Ok(system.flush().is_ok())
}

/// Deletes what a removed service leaves in its folder: the authorization
/// record first, which without a service authorizes nobody and must not meet
/// a later installation for another account, then every service executable,
/// including those an update could not delete, and the record of hardware
/// probes to skip. Tries every file and reports the first failure. Retires
/// the recovery files only after the caller
/// has checked their journal and the live task manager entry.
pub(super) fn clean(
    directory: &crate::cleanup::Directory,
    recovery_files_unused: bool,
) -> Result<()> {
    let mut result = directory.remove_file(OWNER_FILE);
    for image in directory.names(image_name)? {
        result = result.and(directory.remove_file(&image));
    }
    for name in crate::layout::SENSOR_PROBE_FILES {
        result = result.and(directory.remove_file(name));
    }
    if recovery_files_unused {
        result = result.and(
            crate::taskmgr::RECOVERY_FILES
                .into_iter()
                .try_for_each(|name| directory.remove_file(name)),
        );
    }
    result
}

pub(super) fn prepare_task_manager_update(
    action: &str,
    dir: &Path,
    follow: impl FnOnce(&Path) -> Result<bool>,
    restore: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let followed = action != "install" && follow(dir)?;
    if !followed {
        match restore(dir) {
            Ok(()) => {}
            Err(TASK_MANAGER_CONFLICT) if matches!(action, "update" | "repair") => {
                argus_core::diagnostics::warn(
                    "service.update.taskmgr_conflict_preserved",
                    format!("action={action}; third-party task manager replacement preserved"),
                );
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Logs why the task manager replacement kept the service from changing. The
/// code handed on in its place tells only whether another program holds the
/// entry, and the replacement's own steps log nothing.
pub(super) fn replacement_failure(stage: &'static str, error: &crate::taskmgr::Error) {
    argus_core::diagnostics::warn(stage, error.diagnostic());
}

/// Restores the system task manager before the service changes, then deletes
/// the interface copies nothing names any more (older versions left them).
/// The caller holds install.lock.
pub(super) fn restore_task_manager(dir: &Path) -> Result<()> {
    crate::taskmgr::restore_for_maintenance(dir).map_err(|error| {
        replacement_failure("service change: task manager restore", &error);
        crate::taskmgr::maintenance_error(dir)
    })?;
    crate::taskmgr::sweep(dir);
    Ok(())
}

/// `restore_task_manager` for a removal, or a repair that starts over as one
/// does: when the recovery record cannot do it, deleting Argus's own value
/// from taskmgr.exe's entry is the whole restore. The caller holds install.lock.
pub(super) fn restore_for_removal(dir: &Path) -> Result<()> {
    if restore_task_manager(dir).is_err() {
        crate::taskmgr::restore_registration(dir).map_err(|error| {
            replacement_failure("service removal: task manager entry restore", &error);
            crate::taskmgr::maintenance_error(dir)
        })?;
    }
    Ok(())
}
