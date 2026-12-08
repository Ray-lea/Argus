//! WSL distribution discovery, daemon installation/removal, and live probe
//! client.
//!
//! Distribution enumeration reads the user's `Lxss` registry key on Windows
//! without launching any stopped distribution. Running distributions are
//! detected via `wsl.exe --list --running --quiet`, which also never wakes
//! stopped distributions.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// System directory inside a WSL distribution where the Argus WSL daemon binary
/// is installed and removed by uninstallers.
pub const DAEMON_INSTALL_DIR: &str = "/usr/local/lib/argus";
pub const DAEMON_INSTALL_PATH: &str = "/usr/local/lib/argus/argus-wsl-daemon";
/// Maintenance CLI flag invoked by the uninstaller to remove installed WSL daemons.
pub const UNINSTALL_ARG: &str = "--argus-wsl-daemon-remove";
/// Marks the run of [`UNINSTALL_ARG`] that already runs as the desktop user.
pub const UNINSTALL_AS_USER_ARG: &str = "--desktop-user";

/// Installation state of the Argus daemon inside a WSL 2 distribution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WslDaemonState {
    #[default]
    NotInstalled,
    Installed,
    Outdated,
    /// Not applicable (e.g. WSL 1 distribution) or cannot be inspected.
    Unavailable,
}

/// Summary of one registered WSL distribution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslDistroInfo {
    pub name: String,
    /// WSL version: 1 or 2.
    pub version: u32,
    pub default: bool,
    pub running: bool,
    pub daemon: WslDaemonState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daemon_version: Option<String>,
}

/// Overall WSL status reported to the settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslStatus {
    pub supported: bool,
    /// Argus runs elevated with no standard rights to start `wsl.exe` with,
    /// so it reads nothing from the distributions and cannot manage their
    /// daemons.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub elevated: bool,
    pub distros: Vec<WslDistroInfo>,
}

/// Structured error returned by WSL daemon management commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WslError {
    /// WSL is not supported on this platform.
    Unsupported,
    /// The named distribution was not found.
    DistroNotFound,
    /// The distribution uses WSL 1 and does not support the WSL 2 daemon.
    Wsl1Unsupported,
    /// The daemon binary is not bundled or not yet available.
    DaemonUnavailable,
    /// Installing the daemon binary into the distribution failed.
    InstallFailed { code: Option<i32> },
    /// Removing the daemon binary from the distribution failed.
    UninstallFailed { code: Option<i32> },
    /// Argus runs elevated with no standard rights to start `wsl.exe` with:
    /// it starts nothing inside a distribution then.
    Elevated,
    /// The installed daemon failed its `--version` verification check.
    VerifyFailed,
}

/// Why a service action inside a distribution failed. The daemon's own error
/// text is never shown as is: it is mapped to one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WslActionError {
    /// The daemon could not be reached or did not answer in time.
    Unreachable,
    /// The daemon rejected the service name.
    InvalidServiceName,
    /// The init system reported a failure, or the daemon answered otherwise.
    Failed,
}

impl WslActionError {
    /// Maps an error code the daemon returned.
    pub fn from_daemon_code(code: &str) -> Self {
        match code {
            "invalidServiceName" => Self::InvalidServiceName,
            _ => Self::Failed,
        }
    }
}

/// Raw process entry emitted by `argus-wsl-daemon`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslRawProcess {
    pub pid: u32,
    pub ppid: u32,
    pub starttime: u64,
    pub state: String,
    pub name: String,
    pub cmdline: Option<String>,
    pub exe: Option<String>,
    pub uid: Option<u32>,
    pub user: Option<String>,
    pub threads: u32,
    pub utime: u64,
    pub stime: u64,
    pub rss_bytes: u64,
    pub shared_bytes: u64,
    pub io_rchar: Option<u64>,
    pub io_wchar: Option<u64>,
    pub disk_read_bytes: Option<u64>,
    pub disk_write_bytes: Option<u64>,
    pub fd_count: Option<u64>,
    pub unit: Option<String>,
}

/// Process frame emitted by `argus-wsl-daemon`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslProcessFrame {
    pub ok: bool,
    pub uptime_secs: f64,
    pub clk_tck: u64,
    pub page_size: u64,
    pub cpu_count: u32,
    pub processes: Vec<WslRawProcess>,
}

/// Service entry emitted by `argus-wsl-daemon`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslServiceRow {
    pub name: String,
    pub display_name: String,
    pub description: Option<String>,
    pub state: String,
    pub start_type: String,
    pub pid: u32,
}

/// Service probe frame emitted by `argus-wsl-daemon`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WslServiceFrame {
    pub ok: bool,
    pub probe: String,
    pub services: Vec<WslServiceRow>,
}

/// Policy telling the WSL process collector which distributions to sample.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslCollectPolicy {
    pub default_active: bool,
    pub overrides: HashMap<String, bool>,
}

impl WslCollectPolicy {
    pub fn any_possible(&self) -> bool {
        self.default_active || self.overrides.values().any(|&on| on)
    }

    pub fn is_active(&self, distro: &str) -> bool {
        self.overrides
            .get(distro)
            .copied()
            .unwrap_or(self.default_active)
    }
}

/// Policy telling the WSL service probe which distributions to query and which
/// backend (`systemd`, `sysv`, `openrc`, `disabled`) to use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslServicePolicy {
    pub default_listed: bool,
    pub default_probe: String,
    pub overrides: HashMap<String, (Option<bool>, Option<String>)>,
}

impl WslServicePolicy {
    pub fn any_possible(&self) -> bool {
        self.default_listed
            || self
                .overrides
                .values()
                .any(|(listed, _)| *listed == Some(true))
    }

    pub fn probe_for(&self, distro: &str) -> Option<&str> {
        let (listed_ov, probe_ov) = self
            .overrides
            .get(distro)
            .map(|(l, p)| (*l, p.as_deref()))
            .unwrap_or((None, None));
        if !listed_ov.unwrap_or(self.default_listed) {
            return None;
        }
        let probe = probe_ov.unwrap_or(self.default_probe.as_str());
        if probe.is_empty() || probe == "disabled" {
            None
        } else {
            Some(probe)
        }
    }
}

/// The Windows path of a file inside a WSL distribution, through the
/// `\\wsl.localhost` share, for File Explorer. `None` for a path that is not
/// absolute, such as a kernel thread's empty one.
pub fn windows_path(distro: &str, linux_path: &str) -> Option<String> {
    let rest = linux_path.strip_prefix('/')?;
    if distro.is_empty() || rest.is_empty() {
        return None;
    }
    Some(format!(
        r"\\wsl.localhost\{distro}\{}",
        rest.replace('/', r"\")
    ))
}

/// Parses a daemon `--version` line: one short version token. Anything else
/// is rejected, so unexpected output is neither shown nor logged.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_daemon_version(line: &str) -> Option<&str> {
    let version = line.trim();
    let valid = !version.is_empty()
        && version.len() <= 64
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    valid.then_some(version)
}

/// Whether an installed daemon is the one this Argus version ships.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn classify_daemon(reported: Option<&str>, expected: &str) -> WslDaemonState {
    match reported.and_then(parse_daemon_version) {
        None => WslDaemonState::NotInstalled,
        Some(version) if version == expected => WslDaemonState::Installed,
        Some(_) => WslDaemonState::Outdated,
    }
}

/// Splits a synthetic WSL service name (`wsl:<distro>:<unit>`) into `(distro, unit)`.
pub fn parse_wsl_service_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("wsl:")?;
    let (distro, unit) = rest.split_once(':')?;
    (!distro.is_empty() && !unit.is_empty()).then_some((distro, unit))
}

/// Probes services inside running WSL 2 distributions with an installed daemon,
/// without waking stopped distributions.
#[cfg(windows)]
pub fn list_services(policy: &WslServicePolicy) -> Vec<crate::services::ServiceInfo> {
    native::list_services(policy)
}

#[cfg(not(windows))]
pub fn list_services(_policy: &WslServicePolicy) -> Vec<crate::services::ServiceInfo> {
    Vec::new()
}

/// Starts, stops, or restarts a service inside a WSL 2 distribution.
#[cfg(windows)]
pub fn control_service(
    distro: &str,
    probe: &str,
    unit: &str,
    action: crate::services::ServiceAction,
) -> Result<(), WslActionError> {
    native::control_service(distro, probe, unit, action)
}

#[cfg(not(windows))]
pub fn control_service(
    _distro: &str,
    _probe: &str,
    _unit: &str,
    _action: crate::services::ServiceAction,
) -> Result<(), WslActionError> {
    Err(WslActionError::Unreachable)
}

/// Lists registered WSL distributions without waking stopped ones.
#[cfg(windows)]
pub fn status() -> WslStatus {
    native::status()
}

/// Non-Windows platforms do not have WSL.
#[cfg(not(windows))]
pub fn status() -> WslStatus {
    WslStatus::default()
}

/// Installs the Argus WSL daemon into `distro` at [`DAEMON_INSTALL_PATH`].
#[cfg(windows)]
pub fn install_daemon(distro: &str) -> Result<WslStatus, WslError> {
    native::install_daemon(distro)
}

#[cfg(not(windows))]
pub fn install_daemon(_distro: &str) -> Result<WslStatus, WslError> {
    Err(WslError::Unsupported)
}

/// Removes the Argus WSL daemon from `distro`.
#[cfg(windows)]
pub fn uninstall_daemon(distro: &str) -> Result<WslStatus, WslError> {
    native::uninstall_daemon(distro)
}

#[cfg(not(windows))]
pub fn uninstall_daemon(_distro: &str) -> Result<WslStatus, WslError> {
    Err(WslError::Unsupported)
}

/// Removes every daemon Argus installed for the current account and clears
/// its records. Run it as the account that owns the distributions, with its
/// standard token: they and the records are that account's.
pub fn remove_installed_daemons() {
    #[cfg(windows)]
    native::uninstall_all_recorded();
}

#[cfg(windows)]
pub use native::{
    RELAY_FAILED, StandardChild, StandardLauncher, WslDaemonClient, WslProcessCollector,
    set_standard_launcher,
};

#[cfg(windows)]
mod native {
    use std::borrow::Cow;
    use std::collections::{HashMap, HashSet};
    use std::fs::File;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::windows::io::{AsRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE,
        WAIT_OBJECT_0,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
        RegDeleteKeyW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
        RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::{
        DAEMON_INSTALL_DIR, DAEMON_INSTALL_PATH, WslDaemonState, WslDistroInfo, WslError,
        WslProcessFrame, WslServiceFrame, WslStatus,
    };
    use crate::util::wide;

    const LXSS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    /// Daemons Argus installed: they are removed when Argus is uninstalled.
    const TRACK_KEY: &str = r"Software\Argus\WslDaemons";
    /// Daemons Argus found already installed: it reads from them but leaves
    /// them in place when it is uninstalled.
    const SEEN_KEY: &str = r"Software\Argus\WslDaemonsSeen";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// Longest wait for `wsl.exe --list` and one-shot `--version` probes.
    const LIST_TIMEOUT: Duration = Duration::from_secs(5);
    /// Longest wait for one distribution's process sample.
    const SAMPLE_TIMEOUT: Duration = Duration::from_secs(3);
    /// Longest wait for one distribution's service list.
    const SERVICES_TIMEOUT: Duration = Duration::from_secs(15);
    /// Longest wait for installing, removing or controlling a service.
    const ACTION_TIMEOUT: Duration = Duration::from_secs(60);
    /// Largest answer taken from a distribution: a process list of tens of
    /// thousands of rows fits. A distribution that sends more is cut off, so
    /// what it writes cannot exhaust the memory of the Argus process.
    const MAX_RESPONSE: usize = 16 * 1024 * 1024;

    /// A `wsl.exe` started with standard Windows rights for an elevated Argus:
    /// the process that stands for it, and its standard input and output.
    pub struct StandardChild {
        /// Exits with the exit code of `wsl.exe`, or with [`RELAY_FAILED`]
        /// when it could not run it. Terminating it ends `wsl.exe` as well.
        pub process: OwnedHandle,
        pub stdin: File,
        pub stdout: File,
    }

    /// How the host starts `wsl.exe` with standard rights while it runs
    /// elevated (`argus_app::tasks`).
    pub struct StandardLauncher {
        /// Whether standard rights exist to start it with: not under an
        /// elevated desktop shell (UAC off, the built-in Administrator) or
        /// one of another account.
        pub available: fn() -> bool,
        /// Starts `wsl.exe` with these arguments.
        pub spawn: fn(&[String]) -> std::io::Result<StandardChild>,
    }

    /// The exit code of a [`StandardChild::process`] that did not run `wsl.exe`.
    pub const RELAY_FAILED: u32 = 0xA127_0001;

    static LAUNCHER: std::sync::OnceLock<StandardLauncher> = std::sync::OnceLock::new();

    /// Lets an elevated Argus read from distributions: without a launcher it
    /// starts nothing inside them.
    pub fn set_standard_launcher(launcher: StandardLauncher) {
        let _ = LAUNCHER.set(launcher);
    }

    fn elevated() -> bool {
        static ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ELEVATED.get_or_init(crate::privilege::is_elevated)
    }

    /// The launcher an elevated Argus starts code inside a distribution with.
    fn standard_launcher() -> Option<&'static StandardLauncher> {
        LAUNCHER.get().filter(|launcher| (launcher.available)())
    }

    /// Whether Argus may start code inside a distribution: only with standard
    /// Windows rights. Started from an elevated process, a distribution's root
    /// could use those rights through WSL's Windows interop.
    fn launch_allowed() -> bool {
        !elevated() || standard_launcher().is_some()
    }

    /// What a `wsl.exe` reaches.
    #[derive(Clone, Copy, PartialEq)]
    enum Reach {
        /// The WSL service on the host only (`--list`).
        Host,
        /// Code inside a distribution: never with elevated rights.
        Inside,
    }

    enum Process {
        Direct(Child),
        Standard(OwnedHandle),
    }

    /// The exit code of a `wsl.exe`.
    struct Exit(u32);

    impl Exit {
        fn success(&self) -> bool {
            self.0 == 0
        }

        fn code(&self) -> Option<i32> {
            Some(self.0 as i32)
        }
    }

    /// A running `wsl.exe` (stderr closed, no console window).
    struct Wsl {
        process: Process,
        stdin: Option<File>,
        stdout: Option<File>,
    }

    impl Wsl {
        /// Starts `wsl.exe` with `args`; `stdin` keeps its standard input
        /// open for the caller, which is closed otherwise.
        fn spawn(args: &[&str], reach: Reach, stdin: bool) -> std::io::Result<Self> {
            if reach == Reach::Inside && elevated() {
                let launcher = standard_launcher().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "nothing inside a distribution is started with elevated rights",
                    )
                })?;
                let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
                let child = (launcher.spawn)(&args)?;
                return Ok(Self {
                    process: Process::Standard(child.process),
                    stdin: stdin.then_some(child.stdin),
                    stdout: Some(child.stdout),
                });
            }
            let mut child = Command::new("wsl.exe")
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            Ok(Self {
                stdin: child
                    .stdin
                    .take()
                    .map(|pipe| OwnedHandle::from(pipe).into()),
                stdout: child
                    .stdout
                    .take()
                    .map(|pipe| OwnedHandle::from(pipe).into()),
                process: Process::Direct(child),
            })
        }

        fn try_wait(&mut self) -> std::io::Result<Option<Exit>> {
            match &mut self.process {
                Process::Direct(child) => Ok(child
                    .try_wait()?
                    .map(|status| Exit(status.code().unwrap_or(1) as u32))),
                Process::Standard(process) => {
                    let process = HANDLE(process.as_raw_handle());
                    if unsafe { WaitForSingleObject(process, 0) } != WAIT_OBJECT_0 {
                        return Ok(None);
                    }
                    let mut code = 0;
                    unsafe { GetExitCodeProcess(process, &mut code) }
                        .map_err(std::io::Error::other)?;
                    if code == RELAY_FAILED {
                        return Err(std::io::Error::other("wsl.exe was not started"));
                    }
                    Ok(Some(Exit(code)))
                }
            }
        }

        fn kill(&mut self) {
            match &mut self.process {
                Process::Direct(child) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Process::Standard(process) => {
                    let _ = unsafe { TerminateProcess(HANDLE(process.as_raw_handle()), 1) };
                }
            }
        }
    }

    #[cfg(has_embedded_wsl_daemon)]
    const EMBEDDED_DAEMON: &[u8] = include_bytes!(env!("ARGUS_WSL_DAEMON_BIN"));

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn open_key(
        root: HKEY,
        path: &str,
        access: windows::Win32::System::Registry::REG_SAM_FLAGS,
    ) -> Option<Key> {
        let path = wide(path);
        let mut handle = HKEY::default();
        let code = unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, access, &mut handle) };
        (code == ERROR_SUCCESS).then_some(Key(handle))
    }

    fn create_key(root: HKEY, path: &str) -> Option<Key> {
        let path = wide(path);
        let mut handle = HKEY::default();
        let code = unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE | KEY_READ,
                None,
                &mut handle,
                None,
            )
        };
        (code == ERROR_SUCCESS).then_some(Key(handle))
    }

    fn read_string(key: &Key, name: &str) -> Option<String> {
        let name = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut bytes = 0u32;
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut bytes),
            )
        };
        if code != ERROR_SUCCESS || kind != REG_SZ || bytes < 2 {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        let mut size = (buf.len() * 2) as u32;
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr().cast::<u8>()),
                Some(&mut size),
            )
        };
        if code != ERROR_SUCCESS || kind != REG_SZ {
            return None;
        }
        let len = (size as usize / 2).min(buf.len());
        let slice = &buf[..len];
        let trimmed = slice.strip_suffix(&[0]).unwrap_or(slice);
        let end = trimmed
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(trimmed.len());
        Some(String::from_utf16_lossy(&trimmed[..end]))
    }

    fn read_dword(key: &Key, name: &str) -> Option<u32> {
        let name = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut data = [0u8; 4];
        let mut size = 4u32;
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if code == ERROR_FILE_NOT_FOUND || code != ERROR_SUCCESS || kind != REG_DWORD || size != 4 {
            return None;
        }
        Some(u32::from_le_bytes(data))
    }

    /// One registered distribution, as its `Lxss` key describes it.
    struct Registration {
        /// The key's name, in lower case: what the daemon records are kept
        /// under. A distribution registered later under the same name is
        /// another registration, and inherits no record.
        guid: String,
        name: String,
        version: u32,
        default: bool,
    }

    /// The registered distributions, read without starting any.
    fn registrations() -> Vec<Registration> {
        registered().0
    }

    /// The registered distributions, and whether the list is whole: not when
    /// the registry or one of its registrations could not be read, so that a
    /// registration missing from it is not taken for one that is gone.
    fn registered() -> (Vec<Registration>, bool) {
        let path = wide(LXSS_KEY);
        let mut handle = HKEY::default();
        let code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                KEY_READ,
                &mut handle,
            )
        };
        if code != ERROR_SUCCESS {
            // Without the key, WSL holds no distribution of this account.
            return (Vec::new(), code == ERROR_FILE_NOT_FOUND);
        }
        let lxss = Key(handle);
        let mut whole = true;
        let default_guid = read_string(&lxss, "DefaultDistribution");
        let mut found = Vec::new();
        let mut index = 0u32;
        loop {
            let mut subkey = [0u16; 256];
            let mut len = subkey.len() as u32;
            let code = unsafe {
                RegEnumKeyExW(
                    lxss.0,
                    index,
                    Some(PWSTR(subkey.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            index += 1;
            if code != ERROR_SUCCESS {
                whole &= code == ERROR_NO_MORE_ITEMS;
                break;
            }
            let guid = String::from_utf16_lossy(&subkey[..len as usize]);
            let name = open_key(lxss.0, &guid, KEY_READ).and_then(|entry| {
                let name = read_string(&entry, "DistributionName")?;
                (!name.is_empty()).then_some((entry, name))
            });
            let Some((entry, name)) = name else {
                whole = false;
                continue;
            };
            found.push(Registration {
                default: default_guid
                    .as_deref()
                    .is_some_and(|d| d.eq_ignore_ascii_case(&guid)),
                guid: guid.to_ascii_lowercase(),
                name,
                version: read_dword(&entry, "Version").unwrap_or(1),
            });
        }
        (found, whole)
    }

    /// Records the daemon `version` of the registration `guid`; whether the
    /// record was written.
    fn record_version(record: &str, guid: &str, version: &str) -> bool {
        let Some(key) = create_key(HKEY_CURRENT_USER, record) else {
            return false;
        };
        let name = wide(guid);
        let val = wide(version);
        let bytes = unsafe { std::slice::from_raw_parts(val.as_ptr().cast::<u8>(), val.len() * 2) };
        let code =
            unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) };
        code == ERROR_SUCCESS
    }

    fn forget_version(record: &str, guid: &str) {
        let Some(key) = open_key(HKEY_CURRENT_USER, record, KEY_SET_VALUE) else {
            return;
        };
        let name = wide(guid);
        unsafe {
            let _ = RegDeleteValueW(key.0, PCWSTR(name.as_ptr()));
        }
    }

    /// The daemon versions in `record`, by registration (`Registration::guid`).
    fn recorded_daemons(record: &str) -> HashMap<String, String> {
        read_records(record).0
    }

    /// The records in `record`, and whether they are all of them: not when
    /// the key or one of its values could not be read, so that deleting the
    /// key is not taken to retire only the records returned.
    fn read_records(record: &str) -> (HashMap<String, String>, bool) {
        let Some(key) = open_key(HKEY_CURRENT_USER, record, KEY_READ) else {
            return (HashMap::new(), false);
        };
        let mut whole = true;
        let mut out = HashMap::new();
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let mut kind = 0u32;
            let mut data_buf = [0u8; 256];
            let mut data_len = data_buf.len() as u32;
            let code = unsafe {
                RegEnumValueW(
                    key.0,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            index += 1;
            if code == ERROR_NO_MORE_ITEMS {
                break;
            }
            // A value too long for a record is passed over; any other
            // failure ends the reading.
            if code == ERROR_MORE_DATA {
                whole = false;
                continue;
            }
            if code != ERROR_SUCCESS {
                whole = false;
                break;
            }
            if kind != REG_SZ.0 {
                whole = false;
                continue;
            }
            let name =
                String::from_utf16_lossy(&name_buf[..name_len as usize]).to_ascii_lowercase();
            let units: Vec<u16> = data_buf[..data_len as usize]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let trimmed = units.strip_suffix(&[0]).unwrap_or(&units);
            let version = String::from_utf16_lossy(trimmed);
            if !name.is_empty() && !version.is_empty() {
                out.insert(name, version);
            } else {
                whole = false;
            }
        }
        (out, whole)
    }

    /// How many values `record` holds now.
    fn records_left(record: &str) -> Option<u32> {
        let key = open_key(HKEY_CURRENT_USER, record, KEY_READ)?;
        let mut values = 0u32;
        let code = unsafe {
            RegQueryInfoKeyW(
                key.0,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        };
        (code == ERROR_SUCCESS).then_some(values)
    }

    /// The names of the distributions with a known daemon, installed by Argus
    /// or not.
    fn known_daemons() -> HashSet<String> {
        let mut known = recorded_daemons(SEEN_KEY);
        known.extend(recorded_daemons(TRACK_KEY));
        if known.is_empty() {
            return HashSet::new();
        }
        registrations()
            .into_iter()
            .filter(|registration| known.contains_key(&registration.guid))
            .map(|registration| registration.name)
            .collect()
    }

    fn decode_wsl_output(bytes: &[u8]) -> String {
        // `wsl.exe --list` outputs UTF-16LE by default on Windows.
        if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
            let nulls = bytes.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
            if nulls * 2 >= bytes.len() / 2 {
                let mut units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                if units.first() == Some(&0xFEFF) {
                    units.remove(0);
                }
                return String::from_utf16_lossy(&units);
            }
        }
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Waits for `child` until `deadline`, killing it when the deadline passes.
    fn wait_until(child: &mut Wsl, deadline: Instant) -> Option<Exit> {
        loop {
            match child.try_wait() {
                Ok(Some(exit)) => return Some(exit),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    child.kill();
                    return None;
                }
            }
        }
    }

    /// Runs `wsl.exe` with `args` (stdin closed) and collects its exit code
    /// and standard output, or kills it after `timeout`: a distribution that
    /// stops responding must not hold up the caller.
    fn output_with_timeout(
        args: &[&str],
        reach: Reach,
        timeout: Duration,
    ) -> Option<(Exit, Vec<u8>)> {
        let deadline = Instant::now() + timeout;
        let mut child = Wsl::spawn(args, reach, false).ok()?;
        let Some(mut stdout) = child.stdout.take() else {
            child.kill();
            return None;
        };
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::Builder::new()
            .name("argus-wsl-output".into())
            .spawn(move || {
                let mut buf = Vec::new();
                let _ = (&mut stdout)
                    .take(MAX_RESPONSE as u64 + 1)
                    .read_to_end(&mut buf);
                let _ = tx.send((buf.len() <= MAX_RESPONSE).then_some(buf));
            });
        if reader.is_err() {
            child.kill();
            return None;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(buf)) = rx.recv_timeout(remaining) else {
            child.kill();
            return None;
        };
        let exit = wait_until(&mut child, deadline)?;
        Some((exit, buf))
    }

    /// Queries currently running WSL distributions without waking stopped ones.
    fn running_distros() -> HashSet<String> {
        let Some((status, stdout)) = output_with_timeout(
            &["--list", "--running", "--quiet"],
            Reach::Host,
            LIST_TIMEOUT,
        ) else {
            return HashSet::new();
        };
        if !status.success() {
            return HashSet::new();
        }
        decode_wsl_output(&stdout)
            .lines()
            .map(|l| l.trim().trim_matches('\0'))
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    /// Result of asking a running distribution for its daemon's version.
    enum LiveProbe {
        /// The daemon answered with a well-formed `--version` line.
        Reported(String),
        /// The distribution answered, but no working daemon is there.
        Missing,
        /// No answer (timeout or `wsl.exe` failed to start): nothing is known.
        Unknown,
    }

    /// Probes the installed daemon version inside an already-running distribution.
    fn query_live_daemon_version(distro: &str) -> LiveProbe {
        if !launch_allowed() {
            return LiveProbe::Unknown;
        }
        let Some((status, stdout)) = output_with_timeout(
            // As root, like every other use of the daemon.
            &[
                "-d",
                distro,
                "-u",
                "root",
                "--exec",
                DAEMON_INSTALL_PATH,
                "--version",
            ],
            Reach::Inside,
            LIST_TIMEOUT,
        ) else {
            return LiveProbe::Unknown;
        };
        if !status.success() {
            return LiveProbe::Missing;
        }
        let text = String::from_utf8_lossy(&stdout);
        match super::parse_daemon_version(&text) {
            Some(_) => LiveProbe::Reported(text.trim().to_owned()),
            None => LiveProbe::Missing,
        }
    }

    /// Whether the distribution answered that no daemon file is there. A
    /// daemon that failed to report its version may still be on disk.
    fn daemon_file_absent(distro: &str) -> bool {
        let check = format!("[ -e '{DAEMON_INSTALL_PATH}' ] && echo present || echo absent");
        output_with_timeout(
            &[
                "-d", distro, "-u", "root", "--exec", "/bin/sh", "-c", &check,
            ],
            Reach::Inside,
            LIST_TIMEOUT,
        )
        .is_some_and(|(_, stdout)| String::from_utf8_lossy(&stdout).trim() == "absent")
    }

    fn load_daemon_binary() -> Option<Cow<'static, [u8]>> {
        #[cfg(has_embedded_wsl_daemon)]
        {
            Some(Cow::Borrowed(EMBEDDED_DAEMON))
        }
        #[cfg(not(has_embedded_wsl_daemon))]
        {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            for candidate in [
                dir.join("argus-wsl-daemon"),
                dir.join("resources").join("argus-wsl-daemon"),
            ] {
                if let Ok(bytes) = std::fs::read(&candidate)
                    && !bytes.is_empty()
                {
                    return Some(Cow::Owned(bytes));
                }
            }
            None
        }
    }

    pub(super) fn status() -> WslStatus {
        let running = running_distros();
        let owned = recorded_daemons(TRACK_KEY);
        let seen = recorded_daemons(SEEN_KEY);
        let mut distros = Vec::new();
        for Registration {
            guid,
            name,
            version,
            default,
        } in registrations()
        {
            let is_running = running.contains(&name);
            let recorded = owned.get(&guid).or_else(|| seen.get(&guid));
            let reported = if version < 2 {
                None
            } else if is_running {
                match query_live_daemon_version(&name) {
                    LiveProbe::Reported(line) => {
                        if recorded != Some(&line) {
                            // A daemon found without a record was not installed
                            // by Argus, so uninstalling Argus leaves it in place.
                            let record = if owned.contains_key(&guid) {
                                TRACK_KEY
                            } else {
                                SEEN_KEY
                            };
                            record_version(record, &guid, &line);
                        }
                        Some(line)
                    }
                    // No working daemon. Its record goes only once its file
                    // is known to be gone: a daemon that failed this once is
                    // still the one Argus installed.
                    LiveProbe::Missing => {
                        if recorded.is_some() && daemon_file_absent(&name) {
                            forget_version(TRACK_KEY, &guid);
                            forget_version(SEEN_KEY, &guid);
                        }
                        None
                    }
                    // A distribution that did not answer in time keeps its
                    // record; it is checked again on the next refresh.
                    LiveProbe::Unknown => recorded.cloned(),
                }
            } else {
                recorded.cloned()
            };
            let daemon = if version < 2 {
                WslDaemonState::Unavailable
            } else {
                super::classify_daemon(reported.as_deref(), env!("CARGO_PKG_VERSION"))
            };
            let daemon_version = reported
                .as_deref()
                .and_then(super::parse_daemon_version)
                .map(str::to_owned);
            distros.push(WslDistroInfo {
                name,
                version,
                default,
                running: is_running,
                daemon,
                daemon_version,
            });
        }
        distros.sort_by(|a, b| {
            b.default
                .cmp(&a.default)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        WslStatus {
            supported: true,
            elevated: !launch_allowed(),
            distros,
        }
    }

    pub(super) fn install_daemon(distro: &str) -> Result<WslStatus, WslError> {
        if !launch_allowed() {
            return Err(WslError::Elevated);
        }
        let Some(found) = registrations().into_iter().find(|r| r.name == distro) else {
            return Err(WslError::DistroNotFound);
        };
        if found.version < 2 {
            return Err(WslError::Wsl1Unsupported);
        }
        let binary = load_daemon_binary().ok_or(WslError::DaemonUnavailable)?;

        let install_cmd = format!(
            "mkdir -p -m 755 '{DAEMON_INSTALL_DIR}' && cat > '{DAEMON_INSTALL_PATH}.tmp' && chmod 755 '{DAEMON_INSTALL_PATH}.tmp' && mv -f '{DAEMON_INSTALL_PATH}.tmp' '{DAEMON_INSTALL_PATH}'"
        );
        let mut child = Wsl::spawn(
            &[
                "-d",
                distro,
                "-u",
                "root",
                "--exec",
                "/bin/sh",
                "-c",
                &install_cmd,
            ],
            Reach::Inside,
            true,
        )
        .map_err(|_| WslError::InstallFailed { code: None })?;
        // The command prints nothing: its output is closed.
        child.stdout = None;
        let deadline = Instant::now() + ACTION_TIMEOUT;
        // Write from another thread: a distribution that stops reading must
        // not block this call past the deadline.
        let writer = child.stdin.take().map(|mut stdin| {
            std::thread::spawn(move || {
                let written = stdin.write_all(&binary).is_ok();
                drop(stdin);
                written
            })
        });
        let exit =
            wait_until(&mut child, deadline).ok_or(WslError::InstallFailed { code: None })?;
        if !writer.is_some_and(|w| w.join().unwrap_or(false)) {
            return Err(WslError::InstallFailed { code: None });
        }
        if !exit.success() {
            return Err(WslError::InstallFailed { code: exit.code() });
        }

        // The file is Argus's from here on, whatever its verification says:
        // recorded first, so that one that cannot be verified now is still
        // removed with Argus, and never taken for a daemon found in place.
        if !record_version(TRACK_KEY, &found.guid, env!("CARGO_PKG_VERSION")) {
            // Without the record the file would be left behind for good.
            let _ = remove_daemon_files(distro);
            return Err(WslError::InstallFailed { code: None });
        }
        forget_version(SEEN_KEY, &found.guid);
        match query_live_daemon_version(distro) {
            LiveProbe::Reported(verified) => {
                record_version(TRACK_KEY, &found.guid, &verified);
                // `verified` passed parse_daemon_version: a short printable token.
                log::info!("wsl daemon installed; version={verified}");
                Ok(status())
            }
            // The distribution answered and the file does not run there: it
            // is taken out again.
            LiveProbe::Missing => {
                if remove_daemon_files(distro).is_ok() {
                    forget_version(TRACK_KEY, &found.guid);
                }
                Err(WslError::VerifyFailed)
            }
            // No answer in time: the next status refresh verifies the file.
            LiveProbe::Unknown => Err(WslError::VerifyFailed),
        }
    }

    pub(super) fn uninstall_daemon(distro: &str) -> Result<WslStatus, WslError> {
        let Some(found) = registrations().into_iter().find(|r| r.name == distro) else {
            return Err(WslError::DistroNotFound);
        };
        remove_daemon_files(distro)?;
        forget_version(TRACK_KEY, &found.guid);
        forget_version(SEEN_KEY, &found.guid);
        Ok(status())
    }

    fn remove_daemon_files(distro: &str) -> Result<(), WslError> {
        if !launch_allowed() {
            return Err(WslError::Elevated);
        }
        // Only a failed `rm` (or a file still present afterwards) fails the
        // removal; the shared directory may stay when it holds other files.
        let remove_cmd = format!(
            "rm -f '{DAEMON_INSTALL_PATH}' '{DAEMON_INSTALL_PATH}.tmp' && test ! -e '{DAEMON_INSTALL_PATH}' && {{ rmdir '{DAEMON_INSTALL_DIR}' 2>/dev/null; true; }}"
        );
        let (exit, _) = output_with_timeout(
            &[
                "-d",
                distro,
                "-u",
                "root",
                "--exec",
                "/bin/sh",
                "-c",
                &remove_cmd,
            ],
            Reach::Inside,
            ACTION_TIMEOUT,
        )
        .ok_or(WslError::UninstallFailed { code: None })?;
        if !exit.success() {
            return Err(WslError::UninstallFailed { code: exit.code() });
        }
        Ok(())
    }

    /// Removes every daemon Argus installed; daemons it found already installed
    /// stay, and only their records go. A distribution whose removal fails
    /// keeps its record (and the tracking key stays), so the files are not
    /// forgotten while still present.
    pub(super) fn uninstall_all_recorded() {
        let seen_path = wide(SEEN_KEY);
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(seen_path.as_ptr()));
        }
        let (recorded, all_records) = read_records(TRACK_KEY);
        let (registered, whole) = registered();
        let mut failed = 0usize;
        for guid in recorded.keys() {
            // A record is of one registration: a distribution registered since
            // under the same name holds no daemon of Argus's. With the
            // registration gone, so are its files; one that only could not
            // be read keeps its record.
            let Some(found) = registered.iter().find(|r| &r.guid == guid) else {
                if whole {
                    forget_version(TRACK_KEY, guid);
                } else {
                    failed += 1;
                }
                continue;
            };
            match remove_daemon_files(&found.name) {
                Ok(()) => forget_version(TRACK_KEY, guid),
                Err(err) => {
                    failed += 1;
                    log::warn!("wsl daemon removal failed: {err:?}");
                }
            }
        }
        // The key goes only with every record in it accounted for: one that
        // could not be read stays for another attempt, and so does one an
        // install wrote meanwhile, which leaves the key with a value.
        if failed == 0 && all_records && records_left(TRACK_KEY) == Some(0) {
            let key_path = wide(TRACK_KEY);
            unsafe {
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key_path.as_ptr()));
            }
        }
    }

    pub(super) fn list_services(
        policy: &super::WslServicePolicy,
    ) -> Vec<crate::services::ServiceInfo> {
        if !policy.any_possible() || !launch_allowed() {
            return Vec::new();
        }
        let running = running_distros();
        if running.is_empty() {
            return Vec::new();
        }
        let recorded = known_daemons();
        let mut out = Vec::new();
        let mut targets: Vec<(&String, &str)> = running
            .iter()
            .filter(|d| recorded.contains(*d))
            .filter_map(|d| policy.probe_for(d).map(|probe| (d, probe)))
            .collect();
        targets.sort_by_key(|t| t.0.to_lowercase());

        // Probe the distributions side by side, each bounded by its own
        // timeout, so one that stops responding delays the list by at most
        // `SERVICES_TIMEOUT` and drops out of it.
        let frames: Vec<(&String, Option<WslServiceFrame>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets
                .iter()
                .map(|&(distro, probe)| {
                    (
                        distro,
                        scope.spawn(move || {
                            let (status, stdout) = output_with_timeout(
                                &[
                                    "-d",
                                    distro.as_str(),
                                    "-u",
                                    "root",
                                    "--exec",
                                    DAEMON_INSTALL_PATH,
                                    "--once-services",
                                    probe,
                                ],
                                Reach::Inside,
                                SERVICES_TIMEOUT,
                            )?;
                            if !status.success() {
                                return None;
                            }
                            serde_json::from_slice::<WslServiceFrame>(&stdout)
                                .ok()
                                .filter(|frame| frame.ok)
                        }),
                    )
                })
                .collect();
            handles
                .into_iter()
                .map(|(distro, handle)| (distro, handle.join().ok().flatten()))
                .collect()
        });

        for (distro, frame) in frames {
            let Some(frame) = frame else {
                continue;
            };
            for row in frame.services {
                let state = match row.state.as_str() {
                    "running" => "running",
                    "stopped" => "stopped",
                    "startPending" => "startPending",
                    "stopPending" => "stopPending",
                    "failed" => "failed",
                    _ => "unknown",
                };
                let start_type = match row.start_type.as_str() {
                    "enabled" => Some("auto"),
                    "disabled" | "masked" => Some("disabled"),
                    "static" | "manual" => Some("manual"),
                    _ => None,
                };
                out.push(crate::services::ServiceInfo {
                    name: format!("wsl:{distro}:{}", row.name),
                    display_name: format!("{} [WSL · {distro}]", row.display_name),
                    description: row.description.map(std::sync::Arc::from),
                    state,
                    start_type,
                    pending_start_type: None,
                    registry_start_type_allowed: false,
                    pid: row.pid,
                    path: None,
                    account: Some(std::sync::Arc::from(format!("WSL · {distro}"))),
                    can_stop: state == "running",
                    shared: false,
                });
            }
        }
        out
    }

    pub(super) fn control_service(
        distro: &str,
        probe: &str,
        unit: &str,
        action: crate::services::ServiceAction,
    ) -> Result<(), super::WslActionError> {
        let act = match action {
            crate::services::ServiceAction::Start => "start",
            crate::services::ServiceAction::Stop => "stop",
            crate::services::ServiceAction::Restart => "restart",
        };
        send_service_action(distro, probe, unit, act)
    }

    fn send_service_action(
        distro: &str,
        probe: &str,
        unit: &str,
        act: &str,
    ) -> Result<(), super::WslActionError> {
        use super::WslActionError;
        let mut client =
            WslDaemonClient::connect(distro).map_err(|_| WslActionError::Unreachable)?;
        let req = serde_json::json!({
            "cmd": "service_action",
            "probe": probe,
            "name": unit,
            "action": act,
        })
        .to_string();
        let line = client
            .request(&req, ACTION_TIMEOUT)
            .map_err(|_| WslActionError::Unreachable)?;
        let resp: serde_json::Value =
            serde_json::from_str(&line).map_err(|_| WslActionError::Failed)?;
        if resp.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            Ok(())
        } else {
            Err(resp
                .get("error")
                .and_then(|v| v.as_str())
                .map_or(WslActionError::Failed, WslActionError::from_daemon_code))
        }
    }

    /// Persistent line-delimited JSON client connected to an installed
    /// `argus-wsl-daemon` inside a running WSL 2 distribution.
    ///
    /// A reader thread forwards the daemon's lines, so each request waits at
    /// most its timeout; a daemon that misses it is killed and the client
    /// refuses further requests.
    pub struct WslDaemonClient {
        child: Wsl,
        stdin: File,
        lines: mpsc::Receiver<std::io::Result<String>>,
        broken: bool,
    }

    impl WslDaemonClient {
        pub fn connect(distro: &str) -> std::io::Result<Self> {
            let mut child = Wsl::spawn(
                &["-d", distro, "-u", "root", "--exec", DAEMON_INSTALL_PATH],
                Reach::Inside,
                true,
            )?;
            let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                child.kill();
                return Err(std::io::Error::other("missing wsl daemon pipe"));
            };
            // One answer at a time: a daemon that keeps writing waits here
            // rather than filling a queue.
            let (tx, lines) = mpsc::sync_channel(1);
            let reader = std::thread::Builder::new()
                .name("argus-wsl-daemon-reader".into())
                .spawn(move || {
                    let mut stdout = BufReader::new(stdout);
                    loop {
                        let mut line = String::new();
                        let read = (&mut stdout)
                            .take(MAX_RESPONSE as u64 + 1)
                            .read_line(&mut line);
                        let result = match read {
                            Ok(0) => Err(std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "wsl daemon closed stdout",
                            )),
                            Ok(_) if line.len() > MAX_RESPONSE => Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "wsl daemon answer too long",
                            )),
                            Ok(_) => Ok(line),
                            Err(err) => Err(err),
                        };
                        let done = result.is_err();
                        if tx.send(result).is_err() || done {
                            break;
                        }
                    }
                });
            if let Err(err) = reader {
                child.kill();
                return Err(err);
            }
            Ok(Self {
                child,
                stdin,
                lines,
                broken: false,
            })
        }

        fn request(&mut self, payload: &str, timeout: Duration) -> std::io::Result<String> {
            if self.broken {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "wsl daemon connection closed",
                ));
            }
            let result = self.exchange(payload, timeout);
            if result.is_err() {
                // A late answer must never be taken for the next request's.
                self.broken = true;
                self.child.kill();
            }
            result
        }

        fn exchange(&mut self, payload: &str, timeout: Duration) -> std::io::Result<String> {
            self.stdin.write_all(payload.as_bytes())?;
            self.stdin.write_all(b"\n")?;
            self.stdin.flush()?;
            match self.lines.recv_timeout(timeout) {
                Ok(line) => line.map(|mut line| {
                    line.truncate(line.trim_end().len());
                    line
                }),
                Err(mpsc::RecvTimeoutError::Timeout) => Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "wsl daemon did not answer in time",
                )),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "wsl daemon closed stdout",
                )),
            }
        }

        pub fn sample_processes(&mut self) -> std::io::Result<WslProcessFrame> {
            let line = self.request(r#"{"cmd":"processes"}"#, SAMPLE_TIMEOUT)?;
            serde_json::from_str(&line)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }

        pub fn probe_services(&mut self, probe: &str) -> std::io::Result<WslServiceFrame> {
            let req = serde_json::json!({ "cmd": "services", "probe": probe }).to_string();
            let line = self.request(&req, SERVICES_TIMEOUT)?;
            serde_json::from_str(&line)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }
    }

    impl Drop for WslDaemonClient {
        fn drop(&mut self) {
            if !self.broken {
                let _ = self.stdin.write_all(b"{\"cmd\":\"quit\"}\n");
                let _ = self.stdin.flush();
            }
            self.child.kill();
        }
    }

    struct CollectorShared {
        policy: super::WslCollectPolicy,
        has_vmmem: bool,
        background: bool,
        logical_cpus: u32,
        generation: u64,
        shutdown: bool,
        /// Latest rows of each sampled distribution, with the id of the only
        /// worker allowed to replace them. A retired worker finds its id gone
        /// and exits.
        rows: HashMap<String, (u64, std::sync::Arc<Vec<crate::ProcessRow>>)>,
    }

    type Shared = std::sync::Arc<(std::sync::Mutex<CollectorShared>, std::sync::Condvar)>;

    struct DistroRates {
        last_uptime: f64,
        prev: HashMap<(u32, u64), PrevCounters>,
    }

    struct PrevCounters {
        cpu_ticks: u64,
        rchar: Option<u64>,
        wchar: Option<u64>,
        disk_read: Option<u64>,
        disk_write: Option<u64>,
    }

    /// Background asynchronous WSL 2 process collector.
    ///
    /// Never blocks the main sampling thread and never wakes stopped
    /// distributions: when no `vmmemWSL` host process is present or no
    /// distribution is enabled for penetration, all daemon pipes are closed
    /// and the workers stop. Each distribution is sampled by its own worker
    /// with a bounded wait, so one that stops responding leaves the others'
    /// rows current.
    pub struct WslProcessCollector {
        shared: Shared,
    }

    impl WslProcessCollector {
        pub fn start() -> Self {
            let shared = std::sync::Arc::new((
                std::sync::Mutex::new(CollectorShared {
                    policy: super::WslCollectPolicy::default(),
                    has_vmmem: false,
                    background: false,
                    logical_cpus: 1,
                    generation: 0,
                    shutdown: false,
                    rows: HashMap::new(),
                }),
                std::sync::Condvar::new(),
            ));
            let coordinator_shared = shared.clone();
            let _ = std::thread::Builder::new()
                .name("argus-wsl-collector".into())
                .spawn(move || run_collector(coordinator_shared));
            Self { shared }
        }

        pub fn set_policy(&self, policy: super::WslCollectPolicy) {
            let (lock, cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap();
            if guard.policy != policy {
                guard.policy = policy;
                guard.generation = guard.generation.wrapping_add(1);
                cvar.notify_one();
            }
        }

        pub fn set_background(&self, background: bool) {
            let (lock, cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap();
            if guard.background != background {
                guard.background = background;
                cvar.notify_one();
            }
        }

        pub fn sync_host_state(&self, has_vmmem: bool, logical_cpus: u32) {
            let (lock, cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap();
            let changed = guard.has_vmmem != has_vmmem;
            guard.has_vmmem = has_vmmem;
            guard.logical_cpus = logical_cpus.max(1);
            if changed {
                cvar.notify_one();
            }
        }

        pub fn latest(&self) -> Vec<crate::ProcessRow> {
            let (lock, _) = &*self.shared;
            let guard = lock.lock().unwrap();
            if !guard.has_vmmem || !guard.policy.any_possible() {
                return Vec::new();
            }
            let mut names: Vec<&String> = guard
                .rows
                .keys()
                .filter(|name| guard.policy.is_active(name))
                .collect();
            names.sort();
            let mut out = Vec::with_capacity(names.iter().map(|n| guard.rows[*n].1.len()).sum());
            for name in names {
                out.extend(guard.rows[name].1.iter().cloned());
            }
            out
        }
    }

    impl Drop for WslProcessCollector {
        /// Asks the coordinator to stop without waiting for it: a worker may
        /// be inside a daemon request, which ends at its own timeout.
        fn drop(&mut self) {
            let (lock, cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
            guard.rows.clear();
            cvar.notify_one();
        }
    }

    /// Discovers running distributions and drives one worker per sampled
    /// distribution. A worker still busy with the previous tick skips this one.
    fn run_collector(shared: Shared) {
        const POLL_INTERVAL: Duration = Duration::from_secs(1);
        const DISCOVER_INTERVAL: Duration = Duration::from_secs(5);

        // Dropping a sender ends its worker, which closes its daemon pipe.
        let mut workers: HashMap<String, mpsc::SyncSender<u32>> = HashMap::new();
        let mut next_id = 0u64;
        let mut cached_running: HashSet<String> = HashSet::new();
        let mut last_discover: Option<Instant> = None;
        let mut seen_gen = u64::MAX;

        loop {
            let (policy, logical_cpus, generation) = {
                let (lock, cvar) = &*shared;
                let mut guard = lock.lock().unwrap();
                loop {
                    if guard.shutdown {
                        return;
                    }
                    if !guard.background && guard.has_vmmem && guard.policy.any_possible() {
                        break (guard.policy.clone(), guard.logical_cpus, guard.generation);
                    }
                    if !workers.is_empty() || !guard.rows.is_empty() {
                        workers.clear();
                        guard.rows.clear();
                        cached_running.clear();
                        last_discover = None;
                    }
                    guard = cvar.wait(guard).unwrap();
                }
            };

            // Elevated, with no standard rights to start the daemons with.
            if !launch_allowed() {
                workers.clear();
                let (lock, cvar) = &*shared;
                let mut guard = lock.lock().unwrap();
                guard.rows.clear();
                if guard.shutdown {
                    return;
                }
                let _ = cvar.wait_timeout(guard, DISCOVER_INTERVAL).unwrap();
                continue;
            }

            let now = Instant::now();
            if generation != seen_gen
                || last_discover.is_none_or(|t| now.duration_since(t) >= DISCOVER_INTERVAL)
            {
                cached_running = running_distros();
                last_discover = Some(now);
                seen_gen = generation;
            }

            let recorded = known_daemons();
            let targets: Vec<&String> = cached_running
                .iter()
                .filter(|d| policy.is_active(d) && recorded.contains(*d))
                .collect();
            {
                let (lock, _) = &*shared;
                let mut guard = lock.lock().unwrap();
                if guard.shutdown {
                    return;
                }
                workers.retain(|name, _| targets.contains(&name));
                guard.rows.retain(|name, _| workers.contains_key(name));
                for distro in targets {
                    if workers.contains_key(distro) {
                        continue;
                    }
                    next_id = next_id.wrapping_add(1);
                    let id = next_id;
                    let (tx, rx) = mpsc::sync_channel(1);
                    let worker_shared = shared.clone();
                    let name = distro.clone();
                    let spawned = std::thread::Builder::new()
                        .name("argus-wsl-distro".into())
                        .spawn(move || run_distro(worker_shared, name, id, rx));
                    if spawned.is_ok() {
                        workers.insert(distro.clone(), tx);
                        guard
                            .rows
                            .insert(distro.clone(), (id, std::sync::Arc::new(Vec::new())));
                    }
                }
            }
            for tick in workers.values() {
                let _ = tick.try_send(logical_cpus);
            }

            let (lock, cvar) = &*shared;
            let guard = lock.lock().unwrap();
            if guard.shutdown {
                return;
            }
            let _ = cvar.wait_timeout(guard, POLL_INTERVAL).unwrap();
        }
    }

    /// Samples one distribution on each tick until its sender is dropped or
    /// its slot in the shared rows is taken by another worker.
    fn run_distro(shared: Shared, distro: String, id: u64, ticks: mpsc::Receiver<u32>) {
        const RETRY_BACKOFF: Duration = Duration::from_secs(5);

        let distro_arc: std::sync::Arc<str> = std::sync::Arc::from(distro.as_str());
        let mut client: Option<WslDaemonClient> = None;
        let mut rates: Option<DistroRates> = None;
        let mut backoff_until: Option<Instant> = None;

        while let Ok(logical_cpus) = ticks.recv() {
            if backoff_until.is_some_and(|until| Instant::now() < until) {
                continue;
            }
            if client.is_none() {
                // A tick may still wait here after discovery retired this
                // worker, and a distribution may have stopped since discovery
                // last looked: connecting would start it again.
                let current = {
                    let (lock, _) = &*shared;
                    let guard = lock.lock().unwrap();
                    !guard.shutdown && guard.rows.get(&distro).is_some_and(|slot| slot.0 == id)
                };
                if !current {
                    return;
                }
                if !running_distros().contains(&distro) {
                    backoff_until = Some(Instant::now() + RETRY_BACKOFF);
                    continue;
                }
                match WslDaemonClient::connect(&distro) {
                    Ok(connected) => client = Some(connected),
                    Err(_) => {
                        backoff_until = Some(Instant::now() + RETRY_BACKOFF);
                        continue;
                    }
                }
            }
            let rows = match client.as_mut().map(WslDaemonClient::sample_processes) {
                Some(Ok(frame)) if frame.ok => {
                    Some(frame_rows(&distro_arc, frame, &mut rates, logical_cpus))
                }
                _ => None,
            };
            if rows.is_none() {
                client = None;
                rates = None;
                backoff_until = Some(Instant::now() + RETRY_BACKOFF);
            }
            let (lock, _) = &*shared;
            let mut guard = lock.lock().unwrap();
            match guard.rows.get_mut(&distro) {
                Some(slot) if slot.0 == id => {
                    slot.1 = std::sync::Arc::new(rows.unwrap_or_default());
                }
                _ => return,
            }
        }
    }

    /// Turns one daemon frame into process rows, with rates against the
    /// distribution's previous frame.
    fn frame_rows(
        distro: &std::sync::Arc<str>,
        frame: WslProcessFrame,
        rates: &mut Option<DistroRates>,
        logical_cpus: u32,
    ) -> Vec<crate::ProcessRow> {
        let state = rates.get_or_insert_with(|| DistroRates {
            last_uptime: frame.uptime_secs,
            prev: HashMap::new(),
        });
        let dt = (frame.uptime_secs - state.last_uptime).max(0.0);
        let clk_tck = frame.clk_tck.max(1) as f64;
        let logical_cpus = logical_cpus.max(1);
        let desc_arc: std::sync::Arc<str> = std::sync::Arc::from(format!("WSL · {distro}"));
        let mut next_prev = HashMap::with_capacity(frame.processes.len());
        let mut rows = Vec::with_capacity(frame.processes.len());

        for raw in frame.processes {
            let key = (raw.pid, raw.starttime);
            let total_ticks = raw.utime.saturating_add(raw.stime);
            let mut unmeasured = crate::process::Unmeasured::default();
            let (cpu, io_read, io_write, disk_read, disk_write) = if dt > 0.05
                && let Some(prev) = state.prev.get(&key)
            {
                let d_ticks = total_ticks.saturating_sub(prev.cpu_ticks) as f64;
                let cpu = ((d_ticks / (dt * clk_tck * f64::from(logical_cpus))) * 100.0)
                    .clamp(0.0, 100.0) as f32;
                let rate = |cur: Option<u64>, old: Option<u64>| -> Option<u64> {
                    Some((cur?.saturating_sub(old?) as f64 / dt).max(0.0).floor() as u64)
                };
                let io_read = rate(raw.io_rchar, prev.rchar);
                let io_write = rate(raw.io_wchar, prev.wchar);
                if io_read.is_none() || io_write.is_none() {
                    unmeasured.insert(crate::process::Unmeasured::IO);
                }
                (
                    cpu,
                    io_read.unwrap_or(0),
                    io_write.unwrap_or(0),
                    rate(raw.disk_read_bytes, prev.disk_read),
                    rate(raw.disk_write_bytes, prev.disk_write),
                )
            } else {
                unmeasured.insert(crate::process::Unmeasured::CPU);
                unmeasured.insert(crate::process::Unmeasured::IO);
                (0.0, 0, 0, None, None)
            };
            if raw.fd_count.is_none() {
                unmeasured.insert(crate::process::Unmeasured::HANDLES);
            }

            next_prev.insert(
                key,
                PrevCounters {
                    cpu_ticks: total_ticks,
                    rchar: raw.io_rchar,
                    wchar: raw.io_wchar,
                    disk_read: raw.disk_read_bytes,
                    disk_write: raw.disk_write_bytes,
                },
            );

            let ms = |ticks: u64| ticks.saturating_mul(1000) / frame.clk_tck.max(1);
            let cpu_time = ms(total_ticks);
            let private_ws = raw.rss_bytes.saturating_sub(raw.shared_bytes);
            let mut row = crate::ProcessRow {
                instance_key: Some(std::sync::Arc::from(format!(
                    "wsl:{distro}:{}:{}",
                    raw.pid, raw.starttime
                ))),
                pid: raw.pid,
                ppid: raw.ppid,
                create_time: crate::ProcessBirthMs::PENDING,
                name: std::sync::Arc::from(raw.name),
                path: raw.exe.map(std::sync::Arc::from),
                description: Some(
                    raw.unit
                        .map(|u| std::sync::Arc::from(format!("WSL · {distro} · {u}")))
                        .unwrap_or_else(|| desc_arc.clone()),
                ),
                wsl_distro: Some(distro.clone()),
                unmeasured,
                cpu,
                cpu_time,
                counters: crate::process::ProcessCounters {
                    cpu_user_time: ms(raw.utime),
                    cpu_kernel_time: ms(raw.stime),
                    ..Default::default()
                },
                private_ws,
                working_set: raw.rss_bytes,
                // Linux has no per-process commit charge comparable to
                // Windows's; resident memory is not it, so none is reported.
                commit: 0,
                io_read,
                io_write,
                disk_read,
                disk_write,
                threads: raw.threads,
                handles: raw.fd_count.unwrap_or(0).min(u32::MAX as u64) as u32,
                suspended: matches!(raw.state.as_str(), "T" | "t"),
                ..Default::default()
            };
            row.facts.command_line = raw.cmdline.map(std::sync::Arc::from);
            rows.push(row);
        }

        state.last_uptime = frame.uptime_secs;
        state.prev = next_prev;
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DAEMON_INSTALL_PATH, WslDaemonState, WslDistroInfo, WslStatus, classify_daemon,
        parse_daemon_version,
    };

    #[test]
    fn parses_daemon_version_lines() {
        assert_eq!(parse_daemon_version("0.8.0\n"), Some("0.8.0"));
        assert_eq!(parse_daemon_version(""), None);
        assert_eq!(parse_daemon_version("sh: not found"), None);
        assert_eq!(parse_daemon_version("0.8.0 extra"), None);
    }

    #[test]
    fn maps_linux_paths_to_the_wsl_share() {
        assert_eq!(
            super::windows_path("Ubuntu", "/usr/bin/bash").as_deref(),
            Some(r"\\wsl.localhost\Ubuntu\usr\bin\bash")
        );
        assert_eq!(super::windows_path("Ubuntu", ""), None);
        assert_eq!(super::windows_path("Ubuntu", "bash"), None);
        assert_eq!(super::windows_path("Ubuntu", "/"), None);
    }

    #[test]
    fn classifies_by_version() {
        assert_eq!(classify_daemon(None, "0.8.0"), WslDaemonState::NotInstalled);
        assert_eq!(
            classify_daemon(Some("0.8.0"), "0.8.0"),
            WslDaemonState::Installed
        );
        assert_eq!(
            classify_daemon(Some("0.7.2"), "0.8.0"),
            WslDaemonState::Outdated
        );
        assert_eq!(
            classify_daemon(Some("garbage line"), "0.8.0"),
            WslDaemonState::NotInstalled
        );
    }

    #[test]
    fn daemon_path_is_in_system_directory() {
        assert!(DAEMON_INSTALL_PATH.starts_with("/usr/local/lib/argus/"));
    }

    #[test]
    fn wsl_status_round_trips_json() {
        let status = WslStatus {
            supported: true,
            elevated: false,
            distros: vec![WslDistroInfo {
                name: "Ubuntu".into(),
                version: 2,
                default: true,
                running: true,
                daemon: WslDaemonState::NotInstalled,
                daemon_version: None,
            }],
        };
        let encoded = serde_json::to_string(&status).unwrap();
        let decoded: WslStatus = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, status);
    }
}
