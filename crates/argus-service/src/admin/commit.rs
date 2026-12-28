//! The order in which a grant, or the maintenance of one, changes the
//! account's folder and task (`commit`), apart from the doing (`Runtime`), so
//! that the tests can look at what a failure or a crash after each step
//! leaves.
//!
//! Two things hold throughout: the task starts a copy that is there, and the
//! records the launcher reads name a copy that is there.

use super::*;

/// What `commit` changes, one step each.
pub(super) trait Steps {
    /// Writes this executable as the account's copy, `IMAGE`. A copy there,
    /// which may be running, keeps another name.
    fn put_image(&mut self) -> Result<()>;
    /// Puts back the copy `put_image` replaced. A new copy stays: a
    /// registration of the task that names it may still reach the disk.
    fn undo_image(&mut self);
    /// Deletes the replaced copy and those no record names, unless they run.
    fn release_image(&mut self);
    /// The launcher, its icon, and the grant record to commit.
    fn prepare(&mut self) -> Result<()>;
    /// Brings an enabled task manager replacement to this build.
    fn follow(&mut self) -> Result<()>;
    /// Makes the task start the account's copy.
    fn register(&mut self) -> Result<()>;
    /// Makes the task start what it started before, or removes a new one.
    fn restore_task(&mut self);
    fn write_launch(&mut self) -> Result<()>;
    /// Commits the grant record (`enable`), or discards it.
    fn commit_grant(&mut self) -> Result<()>;
    /// Deletes the grant record to commit.
    fn discard(&mut self);
    /// Points this account's shortcuts at the launcher.
    fn links(&mut self);
}

/// `enable`: the task starts the copy, as a grant does; otherwise only the
/// standard launcher's records are kept up (a revoked grant's maintenance).
pub(super) fn commit(steps: &mut impl Steps, enable: bool, same_account: bool) -> Result<()> {
    steps.put_image()?;
    let result = (|| {
        steps.prepare()?;
        steps.follow()?;
        if enable {
            steps.register()?;
        }
        steps.write_launch()?;
        steps.commit_grant()
    })();
    if result.is_err() {
        steps.restore_task();
        steps.undo_image();
        steps.discard();
        // Preserve a record that may already have committed; status exposes
        // any inconsistency and repair can complete it with explicit consent.
        return result;
    }
    steps.release_image();
    // The grant is committed. Optional shortcut/compatibility migration
    // failures must not report that the working authorization failed.
    if same_account {
        steps.links();
    }
    Ok(())
}

/// The account's folder and task.
pub(super) struct Runtime<'a> {
    pub id: &'a str,
    pub sid: &'a str,
    pub dir: PathBuf,
    /// This executable, which becomes the copy.
    pub current: PathBuf,
    pub record: Grant,
    /// The grant record before this.
    pub previous: Option<Grant>,
    pub scheduler: &'a task::Scheduler,
    pub enable: bool,
    /// The grant record to commit.
    pub pending: PathBuf,
    pub swapped: Option<crate::layout::Swapped>,
}

fn put_image_with(
    dir: &Path,
    current: &Path,
    create: impl FnOnce(&Path) -> Result<fs::File>,
    wait: std::time::Duration,
) -> Result<crate::layout::Swapped> {
    let pending = dir.join(format!("image-{}.exe", guid()?));
    let mut input = util::file_stage(
        "administrator copy source read",
        current,
        fs::File::open(current).map_err(io),
    )?;
    let mut output = create(&pending)?;
    let copied = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    // Re-enabling or repairing from the running copy replaces the very
    // image we just read. Windows denies the rename while it is open.
    drop(input);
    util::file_stage("administrator copy write", &pending, copied.map_err(io))
        .and_then(|_| {
            let target = dir.join(IMAGE);
            util::file_stage(
                "administrator copy replacement",
                &target,
                crate::layout::swap_in_within(&pending, &target, STEM, wait),
            )
        })
        .inspect_err(|_| {
            let _ = fs::remove_file(&pending);
        })
}

impl Steps for Runtime<'_> {
    fn put_image(&mut self) -> Result<()> {
        self.swapped = Some(put_image_with(
            &self.dir,
            &self.current,
            crate::layout::new_protected_file,
            WAIT,
        )?);
        Ok(())
    }

    fn undo_image(&mut self) {
        if let Some(swapped) = self.swapped.take()
            && swapped.aside.is_some()
        {
            let _ = swapped.undo(&self.dir.join(IMAGE));
        }
    }

    fn release_image(&mut self) {
        if let Some(swapped) = self.swapped.take() {
            swapped.release();
        }
        if let Ok(Some(dir)) = crate::cleanup::Directory::open(&self.dir) {
            sweep(&dir, Some(IMAGE));
        }
    }

    fn prepare(&mut self) -> Result<()> {
        if let Some(bytes) = crate::taskmgr::launcher_asset() {
            put_launcher(&self.dir, bytes)?;
            put_icon(&self.dir)?;
        }
        // Prepare the complete replacement before changing the authoritative task.
        let mut output = crate::layout::new_protected_file(&self.pending)?;
        output
            .write_all(&serde_json::to_vec(&self.record).map_err(|_| 13u32)?)
            .map_err(io)?;
        output.sync_all().map_err(io)
    }

    fn follow(&mut self) -> Result<()> {
        // An older replacement copy must also learn the new startup policy.
        if self.id == "dev.argus.taskmanager" {
            let service = crate::layout::root()?;
            if service.exists() {
                let _guard = security::protect_directory(&service, &service)?;
                crate::taskmgr::follow_update(&service).map_err(|error| {
                    launch_failure("administrator task manager copy refresh", error)
                })?;
            }
        }
        Ok(())
    }

    fn register(&mut self) -> Result<()> {
        self.scheduler
            .register(self.id, self.sid, &self.dir.join(IMAGE))
    }

    fn restore_task(&mut self) {
        let _ = match &self.previous {
            Some(old) => self
                .scheduler
                .register(self.id, self.sid, &self.dir.join(&old.image)),
            None => self.scheduler.remove(self.id, self.sid),
        };
    }

    fn write_launch(&mut self) -> Result<()> {
        write_launch(&self.dir, &self.record)
    }

    fn commit_grant(&mut self) -> Result<()> {
        if self.enable {
            replace(&self.pending, &self.dir.join("grant.json"))
        } else {
            util::file_stage(
                "administrator pending grant removal",
                &self.pending,
                fs::remove_file(&self.pending).map_err(io),
            )
        }
    }

    fn discard(&mut self) {
        let _ = fs::remove_file(&self.pending);
    }

    fn links(&mut self) {
        links::retarget(self.id, &self.record.source, &self.dir.join(LAUNCHER));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::test_files::{Scratch, running};
    use std::collections::BTreeMap;

    fn put_copy(dir: &Path, source: &Path) -> Result<crate::layout::Swapped> {
        put_image_with(
            dir,
            source,
            |path| fs::File::create_new(path).map_err(io),
            std::time::Duration::from_millis(250),
        )
    }

    #[test]
    fn a_running_admin_copy_can_replace_itself() {
        let dir = Scratch::new();
        let (image, mut child) = running(&dir.0, IMAGE);
        let result = put_copy(&dir.0, &image);
        child.kill().unwrap();
        child.wait().unwrap();
        let swapped = result.unwrap();
        let previous = swapped.aside.as_ref().unwrap();
        assert_eq!(fs::read(&image).unwrap(), fs::read(previous).unwrap());
        swapped.release();
        assert_eq!(dir.names(), [IMAGE]);
    }

    #[test]
    fn another_reader_blocking_repair_leaves_the_image_and_no_staged_copy() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = Scratch::new();
        let image = dir.0.join(IMAGE);
        fs::write(&image, b"original").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&image)
            .unwrap();
        assert!(matches!(put_copy(&dir.0, &image), Err(5 | 32)));
        assert_eq!(dir.names(), [IMAGE]);
        assert_eq!(fs::read(&image).unwrap(), b"original");
        drop(held);
        put_copy(&dir.0, &image).unwrap().release();
        assert_eq!(dir.names(), [IMAGE]);
    }

    const COPY: &str = "argus-admin.exe";
    const ASIDE: &str = "argus-admin.old.exe";
    const REFUSED: u32 = 0x00c0_ffee;

    /// The account's folder and task in memory. Each step is checked against
    /// what a crash at that moment would leave.
    #[derive(Default)]
    struct World {
        /// Each file and which build it holds: "new" is this one.
        files: BTreeMap<&'static str, &'static str>,
        task: Option<&'static str>,
        /// Every registration of the task the disk may hold.
        disk: Vec<Option<&'static str>>,
        /// The copy the launcher's records name.
        records: Option<&'static str>,
        granted: bool,
        /// Whether the grant is on, as `commit` is told.
        enable: bool,
        pending: bool,
        /// What `put_image` did: None before, Some(true) when it kept a copy aside.
        swapped: Option<bool>,
        previous: Option<&'static str>,
        refused: Vec<&'static str>,
        steps: Vec<&'static str>,
    }

    impl World {
        /// An account that never had a grant.
        fn first() -> Self {
            Self {
                enable: true,
                ..Default::default()
            }
        }
        /// A grant made by an earlier build.
        fn current() -> Self {
            Self {
                files: [(COPY, "old")].into(),
                task: Some(COPY),
                disk: vec![Some(COPY)],
                records: Some(COPY),
                granted: true,
                previous: Some(COPY),
                enable: true,
                ..Default::default()
            }
        }
        /// A revoked grant: only the standard launcher's records, no task.
        fn revoked() -> Self {
            Self {
                files: [(COPY, "old")].into(),
                records: Some(COPY),
                ..Default::default()
            }
        }

        fn refusing(mut self, step: &'static str) -> Self {
            self.refused.push(step);
            self
        }

        fn step(&mut self, name: &'static str) -> Result<()> {
            self.steps.push(name);
            if self.refused.contains(&name) {
                return Err(REFUSED);
            }
            Ok(())
        }

        /// After a crash now, the task starts one of `disk`, and the
        /// launcher reads `records`: each must name a copy that is there.
        fn check(&self) {
            for image in self.disk.iter().flatten().chain(self.records.as_ref()) {
                assert!(
                    self.files.contains_key(image),
                    "a crash after {:?} leaves {image} named and missing",
                    self.steps.last()
                );
            }
        }
    }

    impl Steps for World {
        fn put_image(&mut self) -> Result<()> {
            self.step("put_image")?;
            let aside = self.files.get(COPY).copied();
            if let Some(build) = aside {
                self.files.insert(ASIDE, build);
            }
            self.files.insert(COPY, "new");
            self.swapped = Some(aside.is_some());
            self.check();
            Ok(())
        }
        fn undo_image(&mut self) {
            self.steps.push("undo_image");
            if self.swapped.take() == Some(true) {
                let build = self.files.remove(ASIDE).unwrap();
                self.files.insert(COPY, build);
            }
            self.check();
        }
        fn release_image(&mut self) {
            self.steps.push("release_image");
            self.files.remove(ASIDE);
            self.check();
        }
        fn prepare(&mut self) -> Result<()> {
            self.step("prepare")?;
            self.pending = true;
            Ok(())
        }
        fn follow(&mut self) -> Result<()> {
            self.step("follow")
        }
        fn register(&mut self) -> Result<()> {
            self.step("register")?;
            self.task = Some(COPY);
            self.disk.push(self.task);
            self.check();
            Ok(())
        }
        fn restore_task(&mut self) {
            if self.step("restore_task").is_ok() {
                self.task = self.previous;
                self.disk.push(self.task);
            }
        }
        fn write_launch(&mut self) -> Result<()> {
            self.step("write_launch")?;
            self.records = Some(COPY);
            self.check();
            Ok(())
        }
        fn commit_grant(&mut self) -> Result<()> {
            self.step("commit_grant")?;
            self.pending = false;
            self.granted |= self.enable;
            Ok(())
        }
        fn discard(&mut self) {
            self.steps.push("discard");
            self.pending = false;
            self.check();
        }
        fn links(&mut self) {
            self.steps.push("links");
        }
    }

    #[test]
    fn a_first_grant_commits_its_record_once_the_task_starts_the_copy() {
        let mut world = World::first();
        assert_eq!(commit(&mut world, true, true), Ok(()));
        assert_eq!(
            world.steps,
            [
                "put_image",
                "prepare",
                "follow",
                "register",
                "write_launch",
                "commit_grant",
                "release_image",
                "links",
            ]
        );
        assert_eq!(world.files, BTreeMap::from([(COPY, "new")]));
        assert_eq!((world.task, world.records), (Some(COPY), Some(COPY)));
        assert!(world.granted && !world.pending);
    }

    #[test]
    fn a_grant_in_place_replaces_its_copy_and_keeps_the_task_as_it_is() {
        let mut world = World::current();
        assert_eq!(commit(&mut world, true, true), Ok(()));
        assert_eq!(world.files, BTreeMap::from([(COPY, "new")]));
        assert_eq!(world.disk, [Some(COPY), Some(COPY)]);
        assert!(world.granted);
    }

    /// An installer running as another account keeps the launcher's records
    /// up without a task, and leaves the shortcuts alone.
    #[test]
    fn a_revoked_grant_is_kept_up_without_a_task() {
        let mut world = World::revoked();
        assert_eq!(commit(&mut world, false, false), Ok(()));
        assert!(!world.steps.contains(&"register") && !world.steps.contains(&"links"));
        assert_eq!((world.task, world.records), (None, Some(COPY)));
        assert_eq!(world.files, BTreeMap::from([(COPY, "new")]));
        assert!(!world.granted && !world.pending);
    }

    #[test]
    fn a_failed_grant_leaves_the_task_and_records_where_they_were() {
        type Make = fn() -> World;
        let worlds: [Make; 3] = [World::first, World::current, World::revoked];
        for (index, make) in worlds.into_iter().enumerate() {
            let before = make();
            for step in [
                "put_image",
                "prepare",
                "follow",
                "register",
                "write_launch",
                "commit_grant",
            ] {
                if step == "register" && !before.enable {
                    continue;
                }
                // `check` looks at each step on the way.
                let mut world = make().refusing(step);
                assert_eq!(commit(&mut world, before.enable, true), Err(REFUSED));
                let case = format!("world {index}, {step}: {:?}", world.steps);
                // Back to what was there: the task, the grant and the copy
                // the records name, holding the earlier build.
                assert_eq!(world.task, before.task, "{case}");
                assert_eq!(world.granted, before.granted, "{case}");
                if before.records.is_some() {
                    assert_eq!(world.records, before.records, "{case}");
                    assert_eq!(world.files.get(COPY), Some(&"old"), "{case}");
                }
                assert!(!world.pending, "{case}");
                assert!(!world.files.contains_key(ASIDE), "{case}");
            }
        }

        // The task could not be removed: the new copy it may start stays.
        let mut world = World::first()
            .refusing("commit_grant")
            .refusing("restore_task");
        assert_eq!(commit(&mut world, true, true), Err(REFUSED));
        assert_eq!(world.task, Some(COPY));
        assert!(world.files.contains_key(COPY));
    }
}
