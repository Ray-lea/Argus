//! Checks that a private copy of the launcher loads, exits normally, and can
//! be started under a debugger and detached. The self-test does not create
//! IFEO entries: permission to redirect an unrelated probe is not permission
//! to replace Task Manager.

use super::errors::TaskmgrError;
use super::registry::{self, RegResult};
use super::state::{Observation, Result};
use super::{Cause, Failure, LAUNCHER, Step, launch};
use crate::{security, util};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Names the test program of a self-test that is not cleaned up yet.
pub const RECORD: &str = "taskmgr-probe.txt";
/// The test program, a copy of the launcher. Argus 0.5 and earlier gave each
/// one a name of its own, `ArgusTaskmgrProbe-<GUID>.exe`, which a record left
/// by an interrupted self-test may still name.
pub const PROGRAM: &str = "argus-taskmgr-probe.exe";

/// What the self-test touches.
pub trait Probe {
    /// The test program a self-test recorded and did not clean up.
    fn recorded(&mut self) -> Result<Option<String>>;
    /// Records the test program, then writes it.
    fn prepare(&mut self, name: &str) -> Result<()>;
    /// Deletes the test program, then its record.
    fn forget(&mut self, name: &str) -> Result<()>;
    fn observe(&mut self, name: &str) -> RegResult<Observation>;
    /// Starts the test program, bypassing IFEO or not, and returns its exit code.
    fn start(&mut self, name: &str, bypass: bool) -> Result<u32>;
    /// See `registry::refusal`.
    fn refusal(&mut self, error: &registry::Error, name: &str) -> Option<Cause>;
}

/// Runs the self-test, then cleans up. When the cleanup fails too, the
/// self-test's error stays the main one and the cleanup's is added to it.
pub fn run(probe: &mut impl Probe) -> std::result::Result<(), Box<Failure>> {
    cleanup(probe, Step::ProbeLeftover)?;
    let name = PROGRAM.to_owned();
    let failed_check = |error| TaskmgrError::SelfTestFailed {
        error: Box::new(error),
    };
    // An entry of the name that redirects the start would test another
    // program. One without, as Windows Exploit Protection keeps per program,
    // is another tool's: the test runs, and it stays untouched.
    match probe.observe(&name) {
        Ok(entry) if entry.debugger.is_some() || entry.filtered => {
            return Err(failed(Step::ProbeFiles, TaskmgrError::ProbeNameTaken));
        }
        Err(error) => {
            return Err(refused(probe, Step::ProbeFiles, &name, error, failed_check));
        }
        Ok(_) => {}
    }
    probe.prepare(&name).map_err(|error| {
        Failure::new(
            Step::ProbeFiles,
            TaskmgrError::ProbeFilesFailed {
                error: Box::new(error),
            },
        )
    })?;
    let result = test(probe, &name);
    match (result, cleanup(probe, Step::ProbeCleanup)) {
        (result, Ok(())) => result,
        (Ok(()), Err(cleanup)) => Err(cleanup),
        (Err(failure), Err(cleanup)) => Err(Box::new(failure.kept(*cleanup))),
    }
}

fn test(probe: &mut impl Probe, name: &str) -> std::result::Result<(), Box<Failure>> {
    match probe.start(name, false) {
        Ok(0) => {}
        Ok(_) => {
            return Err(failed(Step::ProbeStart, TaskmgrError::ProbeUnexpectedExit));
        }
        Err(error) => {
            return Err(Failure::new(
                Step::ProbeStart,
                TaskmgrError::ProbeStartFailed {
                    error: Box::new(error),
                },
            )
            .into());
        }
    }
    match probe.start(name, true) {
        Ok(0) => Ok(()),
        Ok(_) => Err(failed(Step::ProbeBypass, TaskmgrError::ProbeFallbackFailed)),
        Err(error) => Err(Failure::new(
            Step::ProbeBypass,
            TaskmgrError::ProbeStartFailed {
                error: Box::new(error),
            },
        )
        .into()),
    }
}

/// Removes the test program, then the record.
pub fn cleanup(probe: &mut impl Probe, step: Step) -> std::result::Result<(), Box<Failure>> {
    let wrap = |error: TaskmgrError| {
        if step == Step::ProbeLeftover {
            TaskmgrError::ProbeLeftoverFailed {
                error: Box::new(error),
            }
        } else {
            TaskmgrError::ProbeCleanupFailed {
                error: Box::new(error),
            }
        }
    };
    let Some(name) = probe
        .recorded()
        .map_err(|error| Failure::new(step, wrap(error)))?
    else {
        return Ok(());
    };
    if !valid(&name) {
        return Err(Failure::new(step, wrap(TaskmgrError::ProbeRecordInvalid)).into());
    }
    probe
        .forget(&name)
        .map_err(|error| Failure::new(step, wrap(error)).into())
}

/// A self-test failure that is not an OS error of its own.
fn failed(step: Step, error: TaskmgrError) -> Box<Failure> {
    Failure::new(
        step,
        TaskmgrError::SelfTestFailed {
            error: Box::new(error),
        },
    )
    .into()
}

/// An IFEO change the self-test could not make, with why when Windows can
/// tell.
fn refused(
    probe: &mut impl Probe,
    step: Step,
    name: &str,
    error: registry::Error,
    wrap: impl FnOnce(TaskmgrError) -> TaskmgrError,
) -> Box<Failure> {
    let cause = probe.refusal(&error, name);
    Box::new(Failure {
        registry: error.os(),
        ..Failure::refused(step, wrap(error.into()), cause)
    })
}

fn valid(name: &str) -> bool {
    name == PROGRAM || legacy(name)
}

/// The names Argus 0.5 and earlier gave the test program in `taskmgr-probe.txt`.
fn legacy(name: &str) -> bool {
    name.strip_prefix("ArgusTaskmgrProbe-")
        .and_then(|s| s.strip_suffix(".exe"))
        .is_some_and(|s| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// The machine: files beside the launcher.
pub struct System {
    dir: PathBuf,
    /// Pins the record while a cleanup works with it.
    record: Option<util::Handle>,
}

impl System {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.into(),
            record: None,
        }
    }

    fn key(name: &str) -> String {
        format!("{}\\{name}", registry::IFEO)
    }
}

impl Probe for System {
    fn recorded(&mut self) -> Result<Option<String>> {
        let record = self.dir.join(RECORD);
        if !record.exists() {
            return Ok(None);
        }
        self.record = Some(
            security::protect_directory(&record, &self.dir)
                .map_err(|code| TaskmgrError::service_code(code, Some(&self.dir)))?,
        );
        if fs::metadata(&record)?.len() > 128 {
            return Err(TaskmgrError::ProbeRecordInvalid);
        }
        Ok(Some(fs::read_to_string(&record)?))
    }

    fn prepare(&mut self, name: &str) -> Result<()> {
        registry::atomic_file(&self.dir, RECORD, name.as_bytes())?;
        let launcher = fs::read(self.dir.join(LAUNCHER))?;
        registry::atomic_file(&self.dir, name, &launcher)
    }

    fn forget(&mut self, name: &str) -> Result<()> {
        let path = self.dir.join(name);
        if path.exists() {
            drop(
                security::protect_directory(&path, &self.dir)
                    .map_err(|code| TaskmgrError::service_code(code, Some(&self.dir)))?,
            );
            fs::remove_file(&path)?;
        }
        self.record = None;
        Ok(fs::remove_file(self.dir.join(RECORD))?)
    }

    fn observe(&mut self, name: &str) -> RegResult<Observation> {
        registry::observe(&Self::key(name))
    }

    fn start(&mut self, name: &str, bypass: bool) -> Result<u32> {
        let process = launch::spawn(&self.dir.join(name), &["--probe-child".into()], bypass)?;
        launch::exit_code(&process, Duration::from_secs(5))
    }

    fn refusal(&mut self, error: &registry::Error, name: &str) -> Option<Cause> {
        registry::refusal(error, &Self::key(name))
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::Value;
    use super::*;
    use std::collections::HashMap;

    /// A machine whose files, entries and test program are a few fields.
    #[derive(Default)]
    struct Memory {
        record: Option<String>,
        program: Option<String>,
        entries: HashMap<String, Observation>,
        refuse_files: bool,
        start_error: Option<bool>,
        normal_exit: u32,
        debug_exit: u32,
        starts: Vec<bool>,
    }

    impl Memory {
        fn left_anything(&self) -> bool {
            self.record.is_some() || self.program.is_some() || !self.entries.is_empty()
        }

        fn legacy() -> Self {
            let name = format!("ArgusTaskmgrProbe-{}.exe", super::super::id().unwrap());
            Self {
                record: Some(name.clone()),
                program: Some(name),
                ..Default::default()
            }
        }
    }

    impl Probe for Memory {
        fn recorded(&mut self) -> Result<Option<String>> {
            Ok(self.record.clone())
        }
        fn prepare(&mut self, name: &str) -> Result<()> {
            self.record = Some(name.into());
            self.program = Some(name.into());
            Ok(())
        }
        fn forget(&mut self, _: &str) -> Result<()> {
            if self.refuse_files {
                return Err(TaskmgrError::service_code(5, None));
            }
            self.program = None;
            self.record = None;
            Ok(())
        }
        fn observe(&mut self, name: &str) -> RegResult<Observation> {
            Ok(self.entries.get(name).cloned().unwrap_or_default())
        }
        fn start(&mut self, name: &str, bypass: bool) -> Result<u32> {
            assert_eq!(self.program.as_deref(), Some(name));
            self.starts.push(bypass);
            if self.start_error == Some(bypass) {
                return Err(TaskmgrError::service_code(5, None));
            }
            Ok(if bypass {
                self.debug_exit
            } else {
                self.normal_exit
            })
        }
        fn refusal(&mut self, _: &registry::Error, _: &str) -> Option<Cause> {
            None
        }
    }

    #[test]
    fn the_test_program_has_a_fixed_name_and_an_earlier_one_is_still_cleaned_up() {
        // A self-test cut short leaves its record and program behind.
        let mut m = Memory {
            normal_exit: 13,
            refuse_files: true,
            ..Default::default()
        };
        run(&mut m).unwrap_err();
        assert_eq!(m.record.as_deref(), Some(PROGRAM));
        assert_eq!(m.program.as_deref(), Some(PROGRAM));
        m.refuse_files = false;
        cleanup(&mut m, Step::ProbeLeftover).unwrap();
        assert!(!m.left_anything());

        // Another tool's entry of the fixed name (Exploit Protection's
        // settings, say): the test runs, and the entry is left as it was.
        let mut m = Memory::default();
        m.entries.insert(PROGRAM.into(), Observation::default());
        run(&mut m).unwrap();
        assert_eq!(m.starts, [false, true]);
        assert!(m.entries.contains_key(PROGRAM));
        assert!(m.record.is_none() && m.program.is_none());
        // One that redirects the start would test another program.
        for entry in [
            Observation {
                debugger: Some(Value::string("other.exe")),
                filtered: false,
            },
            Observation {
                debugger: None,
                filtered: true,
            },
        ] {
            let mut m = Memory::default();
            m.entries.insert(PROGRAM.into(), entry.clone());
            assert_eq!(run(&mut m).unwrap_err().step, Step::ProbeFiles);
            assert!(m.starts.is_empty());
            assert_eq!(m.entries.get(PROGRAM), Some(&entry));
        }

        // Argus 0.5 and earlier: a probe executable name of its own in taskmgr-probe.txt.
        let mut m = Memory::legacy();
        assert!(valid(m.record.as_deref().unwrap()));
        run(&mut m).unwrap();
        assert!(!m.left_anything());
        assert!(!valid("argus-taskmgr-probe.old.exe") && !valid("ArgusTaskmgrProbe-x.exe"));

        // A corrupt or path-traversal record fails at ProbeLeftover.
        let mut m = Memory {
            record: Some(r"..\argus.exe".into()),
            ..Default::default()
        };
        assert_eq!(run(&mut m).unwrap_err().step, Step::ProbeLeftover);
        assert!(m.starts.is_empty());
    }

    #[test]
    fn either_start_must_succeed_before_enabling() {
        for debug in [false, true] {
            for os_error in [false, true] {
                let mut m = Memory {
                    start_error: os_error.then_some(debug),
                    normal_exit: if !debug && !os_error { 13 } else { 0 },
                    debug_exit: if debug && !os_error { 13 } else { 0 },
                    ..Default::default()
                };
                let failure = run(&mut m).unwrap_err();
                assert_eq!(
                    failure.step,
                    if debug {
                        Step::ProbeBypass
                    } else {
                        Step::ProbeStart
                    }
                );
                assert_eq!(
                    m.starts,
                    if debug {
                        vec![false, true]
                    } else {
                        vec![false]
                    }
                );
                assert!(failure.kept.is_none());
                assert!(!m.left_anything());
            }
        }
    }

    #[test]
    fn a_failed_file_cleanup_keeps_the_start_error_and_is_retried_first() {
        let mut m = Memory {
            normal_exit: 13,
            refuse_files: true,
            ..Default::default()
        };
        let failure = run(&mut m).unwrap_err();
        assert_eq!(failure.step, Step::ProbeStart);
        assert!(failure.kept.is_some());
        assert!(m.record.is_some() && m.program.is_some());
        assert_eq!(run(&mut m).unwrap_err().step, Step::ProbeLeftover);
        assert_eq!(m.starts, [false]);
        m.refuse_files = false;
        m.normal_exit = 0;
        run(&mut m).unwrap();
        assert!(!m.left_anything());
    }

    #[test]
    #[ignore = "requires a built release launcher in ARGUS_TEST_LAUNCHER"]
    fn release_launcher_runs_normally_and_after_debug_detachment() {
        struct Files(PathBuf);
        impl Drop for Files {
            fn drop(&mut self) {
                let _ = fs::remove_file(self.0.join(LAUNCHER));
                let _ = fs::remove_dir(&self.0);
            }
        }
        let source = std::env::var_os("ARGUS_TEST_LAUNCHER").expect("release launcher path");
        let dir = std::env::temp_dir().join(format!(
            "argus launcher probe-{}",
            super::super::id().unwrap()
        ));
        fs::create_dir(&dir).unwrap();
        let files = Files(dir.clone());
        fs::copy(source, dir.join(LAUNCHER)).unwrap();
        let mut system = System::new(&dir);
        for debug in [false, true] {
            assert_eq!(system.start(LAUNCHER, debug).unwrap(), 0);
        }
        drop(files);
        assert!(!dir.exists());
    }
}
