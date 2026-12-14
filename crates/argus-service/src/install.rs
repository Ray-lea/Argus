mod health;
mod scm;
mod tx;
mod uac;

pub(crate) use crate::registration::flush_key;
pub use health::{Damage, RepairAction, ServiceState, ServiceStatus, status};
pub(crate) use health::{directory, owner, running_pid};
#[cfg(test)]
pub(crate) use tx::IMAGE;
pub use uac::{ManageServiceAction, manage};
pub(crate) use uac::{refresh, run_helper};

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        REG_VALUE_TYPE, RegCreateKeyExW, RegDeleteKeyW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::Win32::System::Services::*;
    use windows::core::PCWSTR;

    use super::health::{
        Finding, Health, OWNER_FILE, OwnerStore, Record, describe, examine, note_ping, record,
    };
    use super::scm::{ScmControl, retry_denied, runs_image_in};
    use super::tx::{
        ImageStore, STAGED, clean, image_name, install_or_update, prepare_task_manager_update,
        unregister,
    };
    use super::uac::LOCK_FILE;
    use super::*;
    use crate::registration::{RegKey, StoppedFailure, is_registered, marked_for_deletion, scm};
    use crate::security;
    use crate::util::{
        DAMAGED, Handle, INCOMPATIBLE, OTHER_OWNER, Result, START_DENIED, ServiceIssue,
        TASK_MANAGER_ACTIVE, TASK_MANAGER_CONFLICT, UNSAFE_PATH, issue, wide,
    };

    #[test]
    fn a_refused_start_is_asked_again_until_it_goes_through_or_time_is_up() {
        // Refused twice, then started: two pauses, no error.
        let mut answers = vec![Ok(()), Err(5), Err(5)];
        let mut pauses = 0;
        assert_eq!(
            retry_denied(16, || pauses += 1, || answers.pop().unwrap()),
            Ok(())
        );
        assert_eq!(pauses, 2);
        // Refused every time: as many tries as allowed, then START_DENIED.
        let (mut tries, mut pauses) = (0, 0);
        assert_eq!(
            retry_denied(
                4,
                || pauses += 1,
                || {
                    tries += 1;
                    Err(5)
                }
            ),
            Err(START_DENIED)
        );
        assert_eq!((tries, pauses), (4, 3));
        // Any other failure ends it at once.
        let mut tries = 0;
        assert_eq!(
            retry_denied(
                16,
                || panic!("no pause"),
                || {
                    tries += 1;
                    Err(1058)
                }
            ),
            Err(1058)
        );
        assert_eq!(tries, 1);
    }

    #[test]
    fn stopped_state_logs_changes_and_rearms_after_recovery_or_removal() {
        let mut observed = StoppedFailure::default();
        let newly_registered = SERVICE_STATUS_PROCESS {
            dwCurrentState: SERVICE_STOPPED,
            dwWin32ExitCode: 1077,
            ..Default::default()
        };
        assert_eq!(observed.observe(Some(&newly_registered)), None);
        let mut failed = SERVICE_STATUS_PROCESS {
            dwCurrentState: SERVICE_STOPPED,
            dwWin32ExitCode: 232,
            ..Default::default()
        };
        assert_eq!(observed.observe(Some(&failed)), Some((232, 0)));
        for _ in 0..5000 {
            assert_eq!(observed.observe(Some(&failed)), None);
        }
        failed.dwWin32ExitCode = 1066;
        failed.dwServiceSpecificExitCode = 1;
        assert_eq!(observed.observe(Some(&failed)), Some((1066, 1)));
        failed.dwServiceSpecificExitCode = 2;
        assert_eq!(observed.observe(Some(&failed)), Some((1066, 2)));
        for state in [SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STOPPED] {
            let healthy = SERVICE_STATUS_PROCESS {
                dwCurrentState: state,
                ..Default::default()
            };
            assert_eq!(observed.observe(Some(&healthy)), None);
            assert_eq!(observed.observe(Some(&failed)), Some((1066, 2)));
            assert_eq!(observed.observe(Some(&failed)), None);
        }
        assert_eq!(observed.observe(None), None);
        assert_eq!(observed.observe(Some(&failed)), Some((1066, 2)));
    }

    fn pinged(ping: Result<crate::Reply>) -> ServiceStatus {
        let mut status = ServiceStatus {
            authorized: true,
            ..ServiceStatus::new(ServiceState::Running)
        };
        note_ping(&mut status, None, ping);
        status
    }

    #[test]
    fn a_ping_tells_an_incompatible_service_from_a_failed_one() {
        let connected = pinged(Ok(crate::Reply::Pong {
            version: "0.2.0".into(),
            protocol: crate::PROTOCOL,
            diagnostics: None,
            sensor_driver_version: None,
        }));
        assert_eq!(connected.version.as_deref(), Some("0.2.0"));
        assert!(connected.error.is_none() && !connected.incompatible);

        // Another protocol, refused by the pipe or answered with something else.
        for ping in [Err(INCOMPATIBLE), Ok(crate::Reply::Done)] {
            let status = pinged(ping);
            assert!(status.incompatible);
            assert_eq!(status.error, Some(ServiceIssue::Incompatible));
            assert!(status.version.is_none());
        }

        // A broken pipe or a timeout may pass: still an error, not incompatible.
        for code in [109, 1460] {
            let status = pinged(Err(code));
            assert!(!status.incompatible);
            assert_eq!(status.error, Some(issue(code, None)));
        }
    }

    const ACCOUNT: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";
    const OTHER: &str = "S-1-5-21-1004336348-1177238915-682003330-1002";

    /// A folder of the test's own, with the service folder (not made yet)
    /// inside it, as Program Files holds the real one.
    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let root = std::env::temp_dir()
                .join(format!("argus-install-{}", crate::taskmgr::id().unwrap()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn dir(&self) -> PathBuf {
            self.0.join("Argus Privileged")
        }
        fn image(&self) -> PathBuf {
            self.dir().join(IMAGE)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The path checks without the owner and permission rules, which a
    /// test's own folder cannot meet: what is absent is absent all the same.
    fn pinned(path: &Path) -> Result<Handle> {
        use std::os::windows::io::IntoRawHandle;
        OpenOptions::new()
            .access_mode(0x80)
            .share_mode(3)
            .custom_flags(0x0220_0000)
            .open(path)
            .map(|file| Handle(HANDLE(file.into_raw_handle())))
            .map_err(crate::util::io)
    }

    fn damaged(damage: Damage, code: u32, owner: Option<&str>) -> Health {
        Health::Damaged(Finding {
            damage,
            code,
            owner: owner.map(str::to_owned),
        })
    }

    #[test]
    fn a_registered_service_is_examined_for_its_folder_record_and_image() {
        let folder = Folder::new();
        let (dir, image) = (folder.dir(), folder.image());
        let health = || examine(&dir, &image, &pinned).1;

        // The whole folder is gone.
        assert_eq!(health(), damaged(Damage::Directory, 2, None));
        assert!(examine(&dir, &image, &pinned).0.is_none());

        fs::create_dir(&dir).unwrap();
        assert_eq!(health(), damaged(Damage::OwnerAndImage, 2, None));
        assert!(examine(&dir, &image, &pinned).0.is_some());

        // The image without the record, whose loss is what is reported.
        fs::write(&image, b"image").unwrap();
        assert_eq!(health(), damaged(Damage::Owner, 2, None));

        // A record that is there but names no account is as good as none.
        let record_path = dir.join(OWNER_FILE);
        for unusable in [
            String::new(),
            "S-1-1-0".into(),
            "not a sid".into(),
            format!("{ACCOUNT}\n"),
            "S".repeat(185),
        ] {
            fs::write(&record_path, unusable).unwrap();
            let Health::Damaged(finding) = health() else {
                panic!("an unusable record passed");
            };
            assert_eq!((finding.damage, finding.owner), (Damage::Owner, None));
            assert!(!matches!(finding.code, 0 | 2 | 3));
        }

        fs::write(&record_path, ACCOUNT).unwrap();
        assert_eq!(health(), Health::Whole(ACCOUNT.into()));

        // The record without the image still says whose the service is.
        fs::remove_file(&image).unwrap();
        assert_eq!(health(), damaged(Damage::Image, 2, Some(ACCOUNT)));
    }

    #[test]
    fn what_cannot_be_trusted_is_not_reported_as_damage() {
        let folder = Folder::new();
        let (dir, image) = (folder.dir(), folder.image());
        fs::create_dir(&dir).unwrap();
        fs::write(&image, b"image").unwrap();
        fs::write(dir.join(OWNER_FILE), ACCOUNT).unwrap();

        let dir_check = |path: &Path| security::protect_present(path, &dir);
        // The service's own check refuses a folder an account can write to.
        assert!(matches!(
            examine(&dir, &image, &dir_check).1,
            Health::Unsafe(code) if crate::util::is_unsafe_path(code)
        ));
        assert!(matches!(
            record(&dir, &dir_check),
            Record::Unsafe(code) if crate::util::is_unsafe_path(code)
        ));
        // So does one that refuses only the folder, or only the record.
        for refused in [dir.clone(), dir.join(OWNER_FILE)] {
            let pin = |path: &Path| {
                if path == refused {
                    Err(UNSAFE_PATH)
                } else {
                    pinned(path)
                }
            };
            assert_eq!(examine(&dir, &image, &pin).1, Health::Unsafe(UNSAFE_PATH));
        }
        // Any other failure to open the record is not its absence either.
        let pin = |path: &Path| {
            if path.ends_with(OWNER_FILE) {
                Err(5)
            } else {
                pinned(path)
            }
        };
        assert_eq!(examine(&dir, &image, &pin).1, Health::Unsafe(5));
        assert_eq!(record(&dir, &pin), Record::Unsafe(5));
        assert_eq!(record(&dir, &pinned), Record::Account(ACCOUNT.into()));
    }

    #[test]
    fn an_orphan_is_stopped_only_when_it_runs_the_service_executable_there() {
        use std::os::windows::process::CommandExt;
        let folder = Folder::new();
        let dir = folder.dir();
        fs::create_dir(&dir).unwrap();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        // A console program that waits, under the names an orphan may run.
        let spawn = |name: &str| {
            let path = dir.join(name);
            fs::copy(system.join("PING.EXE"), &path).unwrap();
            std::process::Command::new(&path)
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(0x0800_0000)
                .spawn()
                .unwrap()
        };
        let mut children = Vec::new();
        for (name, ours) in [
            (IMAGE, true),
            ("argus-service-1234-5678.exe", true),
            ("argus-service.old.exe", true),
            ("argus.exe", false),
        ] {
            let child = spawn(name);
            assert_eq!(runs_image_in(child.id(), &dir), ours, "{name}");
            children.push(child);
        }
        // The same executable elsewhere is not this folder's.
        assert!(!runs_image_in(children[0].id(), &folder.0));
        // Nor is no process, as a stopped service reports, or one that is gone.
        assert!(!runs_image_in(0, &dir));
        let ours = children[0].id();
        for mut child in children {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert!(!runs_image_in(ours, &dir));
    }

    #[test]
    #[ignore = "read-only: needs this build's service installed for this account and running"]
    fn the_installed_service_is_examined_in_its_protected_folder() {
        let manager = scm(SC_MANAGER_CONNECT).unwrap();
        let service =
            crate::registration::open(&manager, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)
                .unwrap()
                .expect("the service is installed");
        let dir = directory().unwrap();
        let image = super::scm::binary(&service, &dir).unwrap();
        let account = security::current_sid().unwrap();
        let check = |path: &Path| security::protect_present(path, &dir);

        assert!(is_registered());
        let (pins, health) = examine(&dir, &image, &check);
        assert!(pins.is_some());
        assert_eq!(health, Health::Whole(account.clone()));
        let status = super::health::inspect().unwrap();
        assert_eq!(
            (status.state, status.authorized),
            (ServiceState::Running, true)
        );
        assert!(status.damage.is_none() && status.repair.is_none() && !status.other_owner());
        assert!(running_pid().unwrap().is_some());

        // What damage reads as there, with nothing touched: an image and a
        // folder that do not exist beside the real ones.
        let absent = dir.join("argus-service-0-0.exe");
        assert_eq!(
            examine(&dir, &absent, &check).1,
            damaged(Damage::Image, 2, Some(&account))
        );
        let absent = dir.with_file_name(format!("Argus {}", crate::taskmgr::id().unwrap()));
        assert_eq!(
            examine(&absent, &absent.join("argus-service-0-0.exe"), &check).1,
            damaged(Damage::Directory, 2, None)
        );
    }

    fn stopped(exit: u32) -> SERVICE_STATUS_PROCESS {
        SERVICE_STATUS_PROCESS {
            dwCurrentState: SERVICE_STOPPED,
            dwWin32ExitCode: exit,
            ..Default::default()
        }
    }

    fn unreached(_: u32) -> Result<crate::Reply> {
        panic!("only a whole installation of this account is asked")
    }

    #[test]
    fn a_damaged_installation_is_a_status_with_its_code_and_what_can_be_done() {
        // The record is gone: nothing says whose the service is, so bringing
        // it back authorizes anew, which the interface confirms as it does
        // an installation.
        for damage in [Damage::Owner, Damage::OwnerAndImage, Damage::Directory] {
            let status = describe(
                damaged(damage, 2, None),
                &stopped(2),
                ACCOUNT,
                None,
                unreached,
            );
            assert_eq!(status.state, ServiceState::Broken);
            assert_eq!(status.damage, Some(damage));
            assert_eq!(status.repair, Some(RepairAction::Repair));
            assert_eq!(
                status.error,
                Some(ServiceIssue::Damaged {
                    damage,
                    other_owner: false,
                    code: Some(2),
                })
            );
            assert!(!status.authorized && !status.other_owner());
        }

        // The image is gone, the record names this account: an update is the repair.
        let status = describe(
            damaged(Damage::Image, 2, Some(ACCOUNT)),
            &stopped(2),
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(
            (status.state, status.repair),
            (ServiceState::Broken, Some(RepairAction::Update))
        );
        assert!(status.authorized && !status.other_owner());
        assert_eq!(
            status.error,
            Some(ServiceIssue::Damaged {
                damage: Damage::Image,
                other_owner: false,
                code: Some(2),
            })
        );

        // Another account's: only removing is left, and the status says whose it is.
        let status = describe(
            damaged(Damage::Image, 3, Some(OTHER)),
            &stopped(2),
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!((status.state, status.repair), (ServiceState::Broken, None));
        assert!(!status.authorized && status.other_owner());
        assert_eq!(
            status.error,
            Some(ServiceIssue::Damaged {
                damage: Damage::Image,
                other_owner: true,
                code: Some(3),
            })
        );

        // Whatever the SCM reports of it, a damaged service is not connected to.
        let running = SERVICE_STATUS_PROCESS {
            dwCurrentState: SERVICE_RUNNING,
            dwProcessId: 4242,
            ..Default::default()
        };
        let status = describe(
            damaged(Damage::Owner, 2, None),
            &running,
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(status.state, ServiceState::Broken);

        let value = serde_json::to_value(describe(
            damaged(Damage::OwnerAndImage, 2, None),
            &stopped(2),
            ACCOUNT,
            None,
            unreached,
        ))
        .unwrap();
        assert_eq!(value["state"], "broken");
        assert_eq!(value["damage"], "ownerAndImage");
        assert_eq!(value["repair"], "repair");
        assert!(value.get("otherOwner").is_none() && value.get("errorCode").is_none());
    }

    #[test]
    fn a_whole_installation_keeps_its_states() {
        let status = describe(
            Health::Whole(ACCOUNT.into()),
            &stopped(1077),
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(
            (status.state, status.authorized),
            (ServiceState::Stopped, true)
        );
        assert!(status.error.is_none() && status.damage.is_none() && status.repair.is_none());

        let status = describe(
            Health::Whole(ACCOUNT.into()),
            &stopped(2),
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(status.error, Some(issue(2, None)));

        let status = describe(
            Health::Whole(OTHER.into()),
            &stopped(0),
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(status.error, Some(ServiceIssue::OtherOwner));
        assert!(!status.authorized && status.other_owner());

        let running = SERVICE_STATUS_PROCESS {
            dwCurrentState: SERVICE_RUNNING,
            dwProcessId: 4242,
            ..Default::default()
        };
        let status = describe(
            Health::Whole(ACCOUNT.into()),
            &running,
            ACCOUNT,
            None,
            |pid| {
                assert_eq!(pid, 4242);
                Ok(crate::Reply::Pong {
                    version: "0.5.0".into(),
                    protocol: crate::PROTOCOL,
                    diagnostics: None,
                    sensor_driver_version: None,
                })
            },
        );
        assert_eq!(status.state, ServiceState::Running);
        assert_eq!(status.version.as_deref(), Some("0.5.0"));

        // An unsafe folder stays what it was: unavailable, with the cause.
        let status = describe(
            Health::Unsafe(UNSAFE_PATH),
            &running,
            ACCOUNT,
            None,
            unreached,
        );
        assert_eq!(status.state, ServiceState::Unavailable);
        assert_eq!(
            status.error,
            Some(ServiceIssue::UnsafePath {
                reason: None,
                item: None,
                path: None,
                code: Some(UNSAFE_PATH),
            })
        );
        assert!(status.damage.is_none() && status.repair.is_none());
    }

    #[test]
    fn only_copies_of_the_service_executable_are_swept() {
        for name in [
            "argus-service.exe",
            "Argus-Service.EXE",
            "argus-service.new.exe",
            "argus-service.old.exe",
            "argus-service.old-2.exe",
            "argus-service-4242-1.exe",
            "argus-service-1-18446744073709551615.exe",
        ] {
            assert!(image_name(name), "{name}");
        }
        for name in [
            "argus-service.exe.bak",
            "argus-service.new",
            "argus-service.old-0.exe",
            "argus-service-.exe",
            "argus-service--1.exe",
            "argus-service-1-.exe",
            "argus-service-1.exe",
            "argus-service-1-2-3.exe",
            "argus-service-a-1.exe",
            "argus-service-1-2.exe.bak",
            "argus-service-1-2.dll",
            "argus-taskmgr-launcher.exe",
            "argus-taskmgr-ui-01234567-89ab-cdef-0123-456789abcdef.exe",
            "owner.sid",
            "install.lock",
            "",
        ] {
            assert!(!image_name(name), "{name}");
        }
    }

    /// A scratch key under HKCU, removed with its values.
    struct ScratchKey(String);
    impl ScratchKey {
        fn new() -> Self {
            let path = format!(r"Software\ArgusTest-{}", crate::taskmgr::id().unwrap());
            let mut key = HKEY::default();
            let code = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide(&path).as_ptr()),
                    None,
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            };
            assert_eq!(code.0, 0);
            drop(RegKey(key));
            Self(path)
        }
        fn set(&self, kind: REG_VALUE_TYPE, bytes: &[u8]) {
            let mut key = HKEY::default();
            let code = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide(&self.0).as_ptr()),
                    None,
                    KEY_SET_VALUE,
                    &mut key,
                )
            };
            assert_eq!(code.0, 0);
            let key = RegKey(key);
            let code = unsafe {
                RegSetValueExW(
                    key.0,
                    windows::core::w!("DeleteFlag"),
                    None,
                    kind,
                    Some(bytes),
                )
            };
            assert_eq!(code.0, 0);
        }
    }
    impl Drop for ScratchKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(wide(&self.0).as_ptr()));
            }
        }
    }

    #[test]
    fn a_registration_marked_for_deletion_is_told_by_its_flag() {
        let key = ScratchKey::new();
        let marked = || marked_for_deletion(HKEY_CURRENT_USER, &key.0);
        assert!(!marked());
        key.set(REG_DWORD, &1u32.to_le_bytes());
        assert!(marked());
        key.set(REG_DWORD, &0u32.to_le_bytes());
        assert!(!marked());
        // Only the SCM's own value counts, not something else of that name.
        key.set(REG_SZ, &[b'1', 0, 0, 0]);
        assert!(!marked());
        key.set(REG_DWORD, &[1]);
        assert!(!marked());
        assert!(!marked_for_deletion(
            HKEY_CURRENT_USER,
            &format!(r"{}\missing", key.0)
        ));
    }

    #[test]
    fn a_registry_key_is_flushed_through_a_query_handle() {
        let key = ScratchKey::new();
        key.set(REG_DWORD, &1u32.to_le_bytes());
        assert_eq!(flush_key(HKEY_CURRENT_USER, &key.0), Ok(()));
        assert_eq!(
            flush_key(HKEY_CURRENT_USER, &format!(r"{}\missing", key.0)),
            Err(2)
        );
    }

    /// The registration and the folder in memory. Every change of a file or
    /// of the registration is checked against what a crash at that moment
    /// would leave.
    struct World {
        /// The image the registration names, as the SCM holds it.
        scm: Option<PathBuf>,
        /// Every registration the disk may hold: the SCM's since the last
        /// flush, any of which a crash can bring back.
        disk: Vec<Option<PathBuf>>,
        /// The folder's files, and which build each holds: "new" is this one.
        files: std::collections::BTreeMap<PathBuf, &'static str>,
        /// Registered images that were gone before anything here ran: damage
        /// an update repairs, not one it caused.
        lost: Vec<PathBuf>,
        record: Record,
        running: bool,
        /// Which build the running process loaded, if one runs: the image the
        /// name held when it started, which a replacement can change under it.
        running_build: Option<&'static str>,
        /// Whether the SCM runs a failure recovery restart as the service
        /// stops, which starts whatever the registration names at that moment.
        queued_restart: bool,
        /// The build that restart started.
        restarted: Option<&'static str>,
        /// A handle of another program keeps a deleted registration.
        held: bool,
        /// Whether the SCM holds failure actions: Some(true) after they are
        /// written, Some(false) after they are cleared, None when untouched.
        failure_actions: Option<bool>,
        /// `failure_actions` at each start: what a start that fails is
        /// measured against.
        started_with: Vec<Option<bool>>,
        /// Whether the SCM refuses to remove the failure actions.
        policy_refused: bool,
        /// The calls that fail: the nth of a step, counted from one.
        refused: Vec<(&'static str, usize)>,
        calls: std::collections::HashMap<&'static str, usize>,
        steps: Vec<String>,
    }

    const REFUSED: u32 = 0x00c0_ffee;
    /// Where `swap` keeps the image it replaces, unless something holds it.
    const BACKUP: &str = "argus-service.old.exe";

    impl World {
        /// A service registered with `image`, for `ACCOUNT`.
        fn installed(image: &str, present: bool) -> Self {
            let image = PathBuf::from(image);
            Self {
                files: present
                    .then(|| (image.clone(), "old"))
                    .into_iter()
                    .collect(),
                lost: (!present).then(|| image.clone()).into_iter().collect(),
                record: Record::Account(ACCOUNT.into()),
                ..Self::new(Some(image))
            }
        }

        fn new(scm: Option<PathBuf>) -> Self {
            Self {
                disk: vec![scm.clone()],
                scm,
                files: Default::default(),
                lost: Vec::new(),
                record: Record::Unusable(2),
                running: false,
                running_build: None,
                queued_restart: false,
                restarted: None,
                held: false,
                failure_actions: None,
                started_with: Vec::new(),
                policy_refused: false,
                refused: Vec::new(),
                calls: Default::default(),
                steps: Vec::new(),
            }
        }

        fn refusing(mut self, step: &'static str, nth: usize) -> Self {
            self.refused.push((step, nth));
            self
        }

        /// The SCM refuses to remove the failure actions.
        fn refusing_policy_clear(mut self) -> Self {
            self.policy_refused = true;
            self
        }

        /// The SCM runs a restart it had queued for a failure before the
        /// update, as the service stops.
        fn restarting_on_stop(mut self) -> Self {
            self.queued_restart = true;
            self
        }

        fn step(&mut self, name: &'static str, on: &[&Path]) -> Result<()> {
            self.steps.push(
                std::iter::once(name.to_owned())
                    .chain(on.iter().map(|path| path.display().to_string()))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            let nth = self.calls.entry(name).or_default();
            *nth += 1;
            if self.refused.contains(&(name, *nth)) {
                return Err(REFUSED);
            }
            Ok(())
        }

        fn register(&mut self, image: Option<PathBuf>) {
            self.scm = image.clone();
            self.disk.push(image);
            self.survives_a_crash();
        }

        /// After a crash now, Windows starts with one of `disk`: each of them
        /// must name a file that is there.
        fn survives_a_crash(&self) {
            for image in self.disk.iter().flatten() {
                assert!(
                    self.files.contains_key(image) || self.lost.contains(image),
                    "a crash after {:?} can bring back a registration of the missing {}",
                    self.steps.last(),
                    image.display()
                );
            }
        }

        fn put(&mut self, path: &Path, build: &'static str) {
            self.files.insert(path.into(), build);
            self.lost.retain(|lost| lost != path);
        }

        fn files(&self) -> Vec<&str> {
            self.files.keys().filter_map(|file| file.to_str()).collect()
        }

        /// Which build the registered image holds.
        fn build(&self) -> Option<&'static str> {
            self.files.get(self.scm.as_ref()?).copied()
        }

        fn steps(&self) -> Vec<&str> {
            self.steps.iter().map(String::as_str).collect()
        }
    }

    impl ScmControl for World {
        fn registered(&mut self) -> Result<Option<PathBuf>> {
            self.step("registered", &[])?;
            Ok(self.scm.clone())
        }
        fn running(&mut self) -> Result<bool> {
            Ok(self.running)
        }
        fn stop(&mut self) -> Result<()> {
            self.step("stop", &[])?;
            self.running = false;
            self.running_build = None;
            // A restart queued for an earlier failure runs at its delay, after
            // the stop as easily as before it, and starts what the
            // registration names at that moment.
            if std::mem::take(&mut self.queued_restart) {
                let build = self.build();
                self.restarted = build;
                self.running = build.is_some();
                self.running_build = build;
            }
            Ok(())
        }
        fn start(&mut self) -> Result<()> {
            self.started_with.push(self.failure_actions);
            self.step("start", &[])?;
            // A service already running is as started, whatever it loaded.
            if self.running {
                return Ok(());
            }
            // An image that is not there cannot start.
            match &self.scm {
                Some(image) if self.files.contains_key(image) => {
                    self.running = true;
                    self.running_build = self.build();
                    Ok(())
                }
                Some(_) => Err(2),
                None => Err(1060),
            }
        }
        fn create(&mut self, image: &Path) -> Result<()> {
            self.step("create", &[image])?;
            self.register(Some(image.into()));
            Ok(())
        }
        fn point(&mut self, image: &Path) -> Result<()> {
            self.step("point", &[image])?;
            self.register(Some(image.into()));
            Ok(())
        }
        fn set_failure_actions(&mut self) {
            // They live in the SCM, which the world does not model beyond
            // whether they are there: nothing on disk changes and no later
            // step depends on it.
            self.failure_actions = Some(true);
        }
        fn clear_failure_actions(&mut self) -> Result<()> {
            if self.policy_refused {
                return Err(REFUSED);
            }
            self.failure_actions = Some(false);
            Ok(())
        }
        fn delete(&mut self) -> Result<()> {
            self.step("delete", &[])?;
            // On disk a deletion, or the mark that keeps the service from
            // ever starting again: no registration either way.
            self.disk.push(None);
            if !self.held {
                self.scm = None;
            }
            Ok(())
        }
        fn flush(&mut self) -> Result<()> {
            self.step("flush", &[])?;
            self.disk = vec![if self.held { None } else { self.scm.clone() }];
            Ok(())
        }
    }

    impl ImageStore for World {
        fn path(&self, name: &str) -> PathBuf {
            PathBuf::from(name)
        }
        fn write(&mut self, path: &Path) -> Result<()> {
            self.step("write", &[path])?;
            self.put(path, "new");
            self.survives_a_crash();
            Ok(())
        }
        fn backup(&mut self, image: &Path) -> Result<PathBuf> {
            let to = PathBuf::from(BACKUP);
            self.step("link", &[image, &to])?;
            let build = *self.files.get(image).ok_or(2u32)?;
            self.put(&to, build);
            Ok(to)
        }
        fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
            self.step("rename", &[from, to])?;
            let build = self.files.remove(from).ok_or(2u32)?;
            self.put(to, build);
            self.survives_a_crash();
            Ok(())
        }
        fn present(&mut self, image: &Path) -> bool {
            self.files.contains_key(image)
        }
        fn images(&mut self) -> Vec<PathBuf> {
            self.files.keys().cloned().collect()
        }
        fn remove(&mut self, image: &Path) -> Result<()> {
            self.step("remove", &[image])?;
            self.files.remove(image);
            self.survives_a_crash();
            Ok(())
        }
    }

    impl OwnerStore for World {
        fn record(&mut self) -> Record {
            self.record.clone()
        }
        fn authorize(&mut self, sid: &str) -> Result<()> {
            self.step("authorize", &[])?;
            self.record = Record::Account(sid.into());
            Ok(())
        }
        fn forget(&mut self) -> Result<()> {
            self.step("forget", &[])?;
            self.record = Record::Unusable(2);
            Ok(())
        }
    }

    #[test]
    fn an_update_from_an_earlier_version_moves_to_the_fixed_image() {
        let mut world = World::installed("old.exe", true);
        world.files.insert("left.exe".into(), "old");
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "rename argus-service.new.exe argus-service.exe",
                "point argus-service.exe",
                "stop",
                "start",
                "registered",
                "flush",
                "remove left.exe",
                "remove old.exe",
            ]
        );
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.scm.as_deref(), Some(Path::new(IMAGE)));
        assert_eq!(world.build(), Some("new"));
        assert!(world.running);
        assert_eq!(world.record, Record::Account(ACCOUNT.into()));
    }

    #[test]
    fn a_restart_the_scm_runs_as_the_service_stops_gets_the_new_image() {
        let mut world = World::installed("old.exe", true).restarting_on_stop();
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        // The registration names the new image before anything stops, so the
        // restart that runs in between starts that one: a start finding the
        // service running has to be able to take it for its own.
        assert_eq!(world.restarted, Some("new"));
        assert_eq!(world.build(), Some("new"));
        assert!(world.running);
    }

    #[test]
    fn an_update_replaces_the_fixed_image_where_the_registration_names_it() {
        let mut world = World::installed(IMAGE, true);
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "stop",
                "link argus-service.exe argus-service.old.exe",
                "rename argus-service.new.exe argus-service.exe",
                "stop",
                "start",
                "registered",
                "flush",
                "remove argus-service.old.exe",
            ]
        );
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("new"));
        assert_eq!(world.running_build, Some("new"));
        assert!(world.running);
        assert_eq!(world.failure_actions, Some(true));
        // The registration never changed.
        assert_eq!(world.disk, vec![Some(PathBuf::from(IMAGE))]);

        // A service that was stopped is started by its update, as before,
        // without failure actions until it has started.
        let mut world = World::installed(IMAGE, true);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert!(world.running);
        assert_eq!(world.started_with, [Some(false)]);
        assert_eq!(world.failure_actions, Some(true));
    }

    #[test]
    fn a_restart_the_scm_runs_after_the_stop_does_not_leave_the_old_image_running() {
        let mut world = World::installed(IMAGE, true).restarting_on_stop();
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        // The restart ran the image the name held then, and the replacement
        // takes that name from under it: the process goes on running what it
        // loaded. An update taking the service as started would report the new
        // image while that one runs, so it is stopped before the start.
        assert_eq!(world.restarted, Some("old"));
        assert_eq!(world.running_build, Some("new"));
        assert!(world.running);
    }

    #[test]
    fn a_fixed_image_that_does_not_start_gives_way_to_the_one_before() {
        let mut world = World::installed(IMAGE, true).refusing("start", 1);
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "stop",
                "link argus-service.exe argus-service.old.exe",
                "rename argus-service.new.exe argus-service.exe",
                "stop",
                "start",
                "stop",
                "rename argus-service.old.exe argus-service.exe",
                "start",
                "registered",
                "flush",
            ]
        );
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("old"));
        assert!(world.running);
        assert_eq!(world.failure_actions, Some(true));

        // Stopped before: stopped after. The replacement failed with no
        // failure actions, so none queued a restart of the image put back,
        // and the registration has them again.
        let mut world = World::installed(IMAGE, true).refusing("start", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!((world.build(), world.running), (Some("old"), false));
        assert_eq!(world.started_with, [Some(false)]);
        assert_eq!(world.failure_actions, Some(true));

        // The image could not be kept aside, or not be replaced: it is as
        // it was, and runs again.
        for (step, nth) in [("link", 1), ("rename", 1)] {
            let mut world = World::installed(IMAGE, true).refusing(step, nth);
            world.running = true;
            assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
            assert_eq!(world.files(), [IMAGE], "{step}");
            assert_eq!(world.build(), Some("old"), "{step}");
            assert!(world.running, "{step}");
        }

        // Going back failed too: the new image stays registered and there.
        let mut world = World::installed(IMAGE, true)
            .refusing("start", 1)
            .refusing("rename", 2);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("new"));

        // The service does not stop: nothing changed but the copy, which goes.
        let mut world = World::installed(IMAGE, true).refusing("stop", 1);
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("old"));
        assert!(world.running);
    }

    #[test]
    fn an_update_stops_when_the_failure_actions_cannot_be_removed() {
        // A replacement that runs with the actions still in place could queue
        // a restart of the image a rollback puts back, so the update stops
        // before anything is replaced.
        let mut world = World::installed(IMAGE, true).refusing_policy_clear();
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("old"));
        assert!(!world.running);
        assert_eq!(world.failure_actions, None);
    }

    #[test]
    fn whatever_step_fails_the_registration_names_an_image_that_is_there() {
        let steps = [
            "registered",
            "write",
            "rename",
            "link",
            "stop",
            "start",
            "point",
            "create",
            "delete",
            "flush",
            "remove",
            "authorize",
            "forget",
        ];
        let worlds: [fn() -> World; 4] = [
            || World::installed("old.exe", true),
            || World::installed(IMAGE, true),
            // Registered, its image gone.
            || World::installed("old.exe", false),
            || World::new(None),
        ];
        for (index, make) in worlds.iter().enumerate() {
            for step in steps {
                for nth in 1..=3 {
                    let initial = make();
                    let mut world = make().refusing(step, nth);
                    world.running = world.build().is_some();
                    let result = install_or_update(&mut world, ACCOUNT);
                    let case = format!("world {index}, {step} #{nth}: {:?}", world.steps());
                    // `survives_a_crash` checked each step on the way. The
                    // registered image is there, unless it was gone before.
                    if let Some(image) = &world.scm {
                        assert!(
                            world.files.contains_key(image) || !initial.files.contains_key(image),
                            "{case}"
                        );
                    }
                    // Nothing but what the registration names stays behind,
                    // unless what allows deleting (the registration read
                    // anew and written to disk) or the deletion failed.
                    let kept =
                        matches!(step, "flush" | "remove") || (step, nth) == ("registered", 2);
                    if !kept {
                        assert!(
                            world
                                .files
                                .keys()
                                .all(|file| Some(file) == world.scm.as_ref()),
                            "{case}"
                        );
                    }
                    if result.is_ok() {
                        assert_eq!(world.scm.as_deref(), Some(Path::new(IMAGE)), "{case}");
                        assert_eq!(world.build(), Some("new"), "{case}");
                        assert!(world.running, "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn without_the_flush_an_update_deletes_nothing() {
        let mut world = World::installed("old.exe", true).refusing("flush", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(world.files(), [IMAGE, "old.exe"]);
        assert_eq!(world.scm.as_deref(), Some(Path::new(IMAGE)));

        let mut world = World::installed(IMAGE, true).refusing("flush", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(world.files(), [IMAGE, BACKUP]);
    }

    #[test]
    fn a_failed_update_goes_back_and_deletes_the_new_image_after_the_flush() {
        let mut world = World::installed("old.exe", true).refusing("start", 1);
        world.running = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "rename argus-service.new.exe argus-service.exe",
                "point argus-service.exe",
                "stop",
                "start",
                "point old.exe",
                "stop",
                "start",
                "registered",
                "flush",
                "remove argus-service.exe",
            ]
        );
        assert_eq!(world.files(), ["old.exe"]);
        assert_eq!(world.scm.as_deref(), Some(Path::new("old.exe")));
        assert!(world.running);

        // The path could not even be set: the old registration stands.
        let mut world = World::installed("old.exe", true).refusing("point", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), ["old.exe"]);
        assert_eq!(world.scm.as_deref(), Some(Path::new("old.exe")));

        // Going back failed too: the image the registration names stays.
        let mut world = World::installed("old.exe", true)
            .refusing("start", 1)
            .refusing("point", 2);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.scm.as_deref(), Some(Path::new(IMAGE)));
        assert!(world.files.contains_key(Path::new(IMAGE)));

        // Nothing could be copied: nothing changed.
        let mut world = World::installed("old.exe", true).refusing("write", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.steps(), ["registered", "write argus-service.new.exe"]);
    }

    #[test]
    fn an_update_brings_back_a_missing_image() {
        for old in ["old.exe", IMAGE] {
            let mut world = World::installed(old, false);
            assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()), "{old}");
            assert_eq!(world.files(), [IMAGE], "{old}");
            assert_eq!(world.build(), Some("new"), "{old}");
            assert!(world.running, "{old}");
        }

        // The new image does not start: there is no old one to go back to,
        // so the registration keeps naming a file that exists.
        let mut world = World::installed("old.exe", false).refusing("start", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.scm.as_deref(), Some(Path::new(IMAGE)));

        // The new path could not be set: as damaged as before, without the copy.
        let mut world = World::installed("old.exe", false).refusing("point", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert!(world.files.is_empty());
        assert_eq!(world.scm.as_deref(), Some(Path::new("old.exe")));
    }

    #[test]
    fn a_registered_service_is_never_given_to_another_account_or_to_none() {
        for (record, error) in [
            (Record::Account(OTHER.into()), OTHER_OWNER),
            (Record::Unusable(2), DAMAGED),
            (Record::Unusable(87), DAMAGED),
            (Record::Unsafe(UNSAFE_PATH), UNSAFE_PATH),
        ] {
            let mut world = World::installed("old.exe", true);
            world.record = record.clone();
            assert_eq!(install_or_update(&mut world, ACCOUNT), Err(error));
            assert_eq!(world.steps(), ["registered"]);
            assert_eq!(world.record, record);
        }
        // Nor does an installation read a record it cannot trust.
        let mut world = World::new(None);
        world.record = Record::Unsafe(UNSAFE_PATH);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(UNSAFE_PATH));
        assert_eq!(world.steps(), ["registered"]);
    }

    #[test]
    fn an_installation_writes_the_record_and_clears_what_a_cut_short_one_left() {
        let mut world = World::new(None);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "rename argus-service.new.exe argus-service.exe",
                "authorize",
                "create argus-service.exe",
                "start",
                "registered",
                "flush",
            ]
        );
        assert_eq!(world.record, Record::Account(ACCOUNT.into()));
        assert_eq!(world.files(), [IMAGE]);

        // A removal cut short left another account's record and images:
        // without a service they authorize and start nothing.
        let mut world = World::new(None);
        world.record = Record::Account(OTHER.into());
        world.files.insert("left.exe".into(), "old");
        world.files.insert(IMAGE.into(), "old");
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(world.record, Record::Account(ACCOUNT.into()));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.build(), Some("new"));

        // This account's own record is kept as it is.
        let mut world = World::new(None);
        world.record = Record::Account(ACCOUNT.into());
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert!(!world.steps().contains(&"authorize"));
    }

    #[test]
    fn a_failed_installation_leaves_neither_registration_nor_files() {
        let mut world = World::new(None).refusing("start", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(
            world.steps(),
            [
                "registered",
                "write argus-service.new.exe",
                "rename argus-service.new.exe argus-service.exe",
                "authorize",
                "create argus-service.exe",
                "start",
                "stop",
                "delete",
                "registered",
                "flush",
                "remove argus-service.exe",
                "forget",
            ]
        );
        assert!(world.scm.is_none() && world.files.is_empty());
        assert_eq!(world.record, Record::Unusable(2));

        // The service could not be registered at all.
        let mut world = World::new(None).refusing("create", 1);
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert!(world.files.is_empty());
        assert_eq!(world.record, Record::Unusable(2));

        // Another program's handle keeps the deleted registration for now:
        // what it names stays until it is gone.
        let mut world = World::new(None).refusing("start", 1);
        world.held = true;
        assert_eq!(install_or_update(&mut world, ACCOUNT), Err(REFUSED));
        assert_eq!(world.files(), [IMAGE]);
        assert_eq!(world.record, Record::Account(ACCOUNT.into()));
    }

    #[test]
    fn a_removal_puts_the_deletion_on_disk_before_any_file_goes() {
        let mut world = World::installed(IMAGE, true);
        world.running = true;
        assert_eq!(unregister(&mut world), Ok(true));
        assert_eq!(world.steps(), ["registered", "stop", "delete", "flush"]);
        assert_eq!(world.disk, vec![None::<PathBuf>]);
        // Only now may the files go, which the model checks.
        world.remove(Path::new(IMAGE)).unwrap();

        // Not written out: the caller keeps the files.
        let mut world = World::installed(IMAGE, true).refusing("flush", 1);
        assert_eq!(unregister(&mut world), Ok(false));
        assert_eq!(world.files(), [IMAGE]);

        // A service that does not stop keeps its registration and files.
        let mut world = World::installed(IMAGE, true).refusing("stop", 1);
        assert_eq!(unregister(&mut world), Err(REFUSED));
        assert_eq!(world.steps(), ["registered", "stop"]);
        assert!(world.scm.is_some());

        // Nothing registered: what an earlier removal left may still go.
        let mut world = World::new(None);
        assert_eq!(unregister(&mut world), Ok(true));
        assert_eq!(world.steps(), ["registered", "flush"]);

        // Kept by another program's handle: marked on disk, never to start.
        let mut world = World::installed("old.exe", true);
        world.held = true;
        assert_eq!(unregister(&mut world), Ok(true));
        world.remove(Path::new("old.exe")).unwrap();
    }

    #[test]
    fn a_removal_after_taskmgr_restore_deletes_the_recovery_files_and_empty_directory() {
        let folder = Folder::new();
        let dir = folder.dir();
        fs::create_dir(&dir).unwrap();
        let recovery_files = [
            "argus-taskmgr-launcher.exe",
            "argus-taskmgr-recover.exe",
            "taskmgr-recovery.json",
            "taskmgr-recovery.txt",
        ];
        for name in recovery_files {
            fs::write(dir.join(name), b"retired").unwrap();
        }
        let directory = crate::cleanup::Directory::open(&dir).unwrap().unwrap();
        clean(&directory, true).unwrap();
        directory.remove_empty().unwrap();
        let remaining = recovery_files.map(|name| dir.join(name).exists());
        assert_eq!(remaining, [false; 4], "{recovery_files:?}");
        assert!(!dir.exists());
    }

    #[test]
    fn a_removal_retries_a_busy_recovery_file_before_deleting_the_journal() {
        let folder = Folder::new();
        let dir = folder.dir();
        fs::create_dir(&dir).unwrap();
        for name in crate::taskmgr::RECOVERY_FILES {
            fs::write(dir.join(name), b"retired").unwrap();
        }
        fs::write(dir.join("other.txt"), b"keep").unwrap();
        let busy = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.join(crate::taskmgr::RECOVER))
            .unwrap();
        let directory = crate::cleanup::Directory::open(&dir).unwrap().unwrap();
        assert_eq!(clean(&directory, true), Err(32));
        assert!(!dir.join(crate::taskmgr::LAUNCHER).exists());
        assert!(dir.join("taskmgr-recovery.json").is_file());
        drop(busy);
        clean(&directory, true).unwrap();
        clean(&directory, true).unwrap();
        directory.remove_empty().unwrap();
        assert_eq!(fs::read(dir.join("other.txt")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn a_removal_deletes_the_record_and_every_service_executable() {
        let folder = Folder::new();
        let dir = folder.dir();
        fs::create_dir(&dir).unwrap();
        let kept = [
            "argus-taskmgr-launcher.exe",
            "argus-taskmgr-recover.exe",
            "taskmgr-recovery.json",
            "taskmgr-recovery.txt",
            LOCK_FILE,
        ];
        let removed = [
            OWNER_FILE,
            IMAGE,
            STAGED,
            BACKUP,
            "argus-service-4242-1.exe",
            "argus-service-4242-2.exe",
        ];
        for name in kept.iter().chain(&removed) {
            fs::write(dir.join(name), b"file").unwrap();
        }
        let names = |dir: &Path| {
            let mut names: Vec<String> = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        let directory = crate::cleanup::Directory::open(&dir).unwrap().unwrap();
        // Service files can go even when the replacement still needs recovery.
        assert_eq!(clean(&directory, false), Ok(()));
        let mut expected = kept.map(str::to_owned).to_vec();
        expected.sort();
        assert_eq!(names(&dir), expected);
        // Again, with nothing left of the service: fine.
        assert_eq!(clean(&directory, false), Ok(()));

        // What cannot be deleted is reported, after everything else went.
        fs::write(dir.join(OWNER_FILE), ACCOUNT).unwrap();
        fs::create_dir(dir.join("argus-service-1-1.exe")).unwrap();
        fs::write(dir.join("argus-service-2-2.exe"), b"file").unwrap();
        assert!(clean(&directory, false).is_err());
        let mut expected = kept.map(str::to_owned).to_vec();
        expected.push("argus-service-1-1.exe".into());
        expected.sort();
        assert_eq!(names(&dir), expected);
        drop(directory);
    }

    #[test]
    fn update_preserves_taskmgr_recovery_files_and_proceeds_when_ifeo_is_held_by_other() {
        let dir = std::env::temp_dir().join(format!(
            "argus-install-ifeo-conflict-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let kept = [
            "taskmgr-recovery.json",
            "taskmgr-recovery.txt",
            "argus-taskmgr-launcher.exe",
            "argus-taskmgr-recover.exe",
            "argus-taskmgr-ui.exe",
        ];
        for name in kept {
            fs::write(dir.join(name), b"preserved").unwrap();
        }
        let mut world = World::installed(IMAGE, true);
        world.running = true;

        let swept = AtomicBool::new(false);
        let conflict_restore = |_: &Path| -> Result<()> {
            if !swept.load(Ordering::Relaxed) {
                return Err(TASK_MANAGER_CONFLICT);
            }
            Ok(())
        };

        for action in ["update", "repair"] {
            assert_eq!(
                prepare_task_manager_update(action, &dir, |_| Ok(false), conflict_restore),
                Ok(())
            );
        }
        assert!(!swept.load(Ordering::Relaxed));
        for name in kept {
            assert!(dir.join(name).exists(), "missing preserved file {name}");
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"preserved");
        }

        // Proceeding with service update still succeeds and survives crashes.
        assert_eq!(install_or_update(&mut world, ACCOUNT), Ok(()));
        assert_eq!(world.build(), Some("new"));
        assert!(world.running);
        world.survives_a_crash();

        // Install and active-replacement errors remain blocking.
        assert_eq!(
            prepare_task_manager_update("install", &dir, |_| Ok(false), conflict_restore),
            Err(TASK_MANAGER_CONFLICT)
        );
        assert_eq!(
            prepare_task_manager_update(
                "update",
                &dir,
                |_| Ok(false),
                |_| Err(TASK_MANAGER_ACTIVE)
            ),
            Err(TASK_MANAGER_ACTIVE)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
