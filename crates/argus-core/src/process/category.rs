//! Path-based process classification matching Windows 11 Task Manager
//! (`TaskManagerDataLayer.dll` and `Taskmgr.exe`):
//! - `windows_core`: processes Task Manager places under "Windows processes" by
//!   path (`c_criticalProcessPathList` plus `explorer.exe`), alongside kernel
//!   processes and runtime `IsProcessCritical`.
//! - `non_aggregatable`: processes isolated at Stage 1
//!   (`AggregateEntitiesByFixedRules`: `c_criticalProcessPathList` plus
//!   `c_nonAggregatableProcessPathList` — `explorer.exe` and `werfault.exe`).
//!   They neither merge into a parent nor absorb children, even if they inherit
//!   a package identity.
//!
//! `backgroundTaskHost.exe` and `backgroundTransferHost.exe` are in Task
//! Manager's separate `c_backgroundBrokerProcessPathList` (not fixed-isolated,
//! and background rather than Windows processes when standalone). `iexplore.exe`
//! is neither critical nor fixed-isolated.
#![cfg_attr(not(windows), allow(dead_code))]

/// Classification of an executable path under Task Manager's fixed path tables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PathClass {
    /// Listed under "Windows processes" when without a window.
    pub windows_core: bool,
    /// Isolated at Stage 1 (`AggregateEntitiesByFixedRules`).
    pub non_aggregatable: bool,
}

/// The executables Task Manager puts under "Windows processes" by path AND
/// isolates at Stage 1 (`c_criticalProcessPathList` + `explorer.exe`).
/// `taskhost.exe` and `taskeng.exe` are Windows 7's; the Defender entries name
/// its old folder, which today's engine no longer runs from, so neither matches
/// now, as in Task Manager.
const WINDOWS_CORE_PATHS: &[(Root, &str)] = &[
    (Root::Windows, "explorer.exe"),
    (Root::Windows, r"system32\winlogon.exe"),
    (Root::Windows, r"system32\wininit.exe"),
    (Root::Windows, r"system32\csrss.exe"),
    (Root::Windows, r"system32\lsass.exe"),
    (Root::Windows, r"system32\smss.exe"),
    (Root::Windows, r"system32\services.exe"),
    (Root::Windows, r"system32\taskeng.exe"),
    (Root::Windows, r"system32\taskhost.exe"),
    (Root::Windows, r"system32\dwm.exe"),
    (Root::Windows, r"system32\conhost.exe"),
    (Root::Windows, r"system32\svchost.exe"),
    (Root::Windows, r"system32\sihost.exe"),
    (Root::ProgramFiles, r"windows defender\msmpeng.exe"),
    (Root::ProgramFiles, r"windows defender\nissrv.exe"),
];

/// Executables in `c_nonAggregatableProcessPathList` that are NOT in
/// `c_criticalProcessPathList` (isolated from aggregation so crash reporting
/// stays separate from the crashing app, without being forced into "Windows
/// processes").
const NON_AGGREGATABLE_EXTRA: &[(Root, &str)] = &[(Root::Windows, r"system32\werfault.exe")];

#[derive(Clone, Copy)]
enum Root {
    Windows,
    ProgramFiles,
}

/// The folders the lists are relative to, lowercase without a trailing
/// backslash; an empty one matches nothing.
#[derive(Debug, Default, Clone)]
pub(crate) struct Roots {
    windows: String,
    program_files: String,
}

impl Roots {
    pub(crate) fn new(windows: &str, program_files: &str) -> Self {
        let folder = |path: &str| {
            path.trim_end_matches(['\\', '/'])
                .replace('/', "\\")
                .to_lowercase()
        };
        Self {
            windows: folder(windows),
            program_files: folder(program_files),
        }
    }

    /// This machine's folders, read once.
    #[cfg(windows)]
    pub(crate) fn current() -> &'static Self {
        static ROOTS: std::sync::OnceLock<Roots> = std::sync::OnceLock::new();
        ROOTS.get_or_init(|| {
            // `ProgramW6432` names the 64-bit folder also to a 32-bit build.
            let program_files = std::env::var("ProgramW6432")
                .or_else(|_| std::env::var("ProgramFiles"))
                .unwrap_or_default();
            Self::new(&crate::meta::windows_directory(), &program_files)
        })
    }

    /// Whether `path` lies anywhere under the Windows folder; None while that
    /// folder is not known.
    pub(crate) fn in_windows(&self, path: &str) -> Option<bool> {
        if self.windows.is_empty() {
            return None;
        }
        let path = comparable(path);
        Some(
            path.strip_prefix(&self.windows)
                .is_some_and(|rest| rest.starts_with('\\')),
        )
    }

    fn of(&self, root: Root) -> &str {
        match root {
            Root::Windows => &self.windows,
            Root::ProgramFiles => &self.program_files,
        }
    }
}

/// `path` in the spelling the folders are kept in.
fn comparable(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    match path.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_owned(),
        None => path,
    }
}

fn matches_any(path: &str, roots: &Roots, table: &[(Root, &str)]) -> bool {
    table.iter().any(|&(root, file)| {
        let root = roots.of(root);
        !root.is_empty()
            && path
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('\\'))
                .is_some_and(|rest| rest == file)
    })
}

/// Classifies `path` against Task Manager's fixed Windows-core and
/// non-aggregatable path lists.
pub(crate) fn classify(path: &str, roots: &Roots) -> PathClass {
    let path = &comparable(path);
    if matches_any(path, roots, WINDOWS_CORE_PATHS) {
        PathClass {
            windows_core: true,
            non_aggregatable: true,
        }
    } else if matches_any(path, roots, NON_AGGREGATABLE_EXTRA) {
        PathClass {
            windows_core: false,
            non_aggregatable: true,
        }
    } else {
        PathClass::default()
    }
}

/// Name-only pre-classification used strictly for `counters_pending` roster
/// placeholders before the next counter sample resolves the executable's real
/// path. Prevents newly spawned `conhost.exe` / `WerFault.exe` / `svchost.exe`
/// instances from briefly inflating their parent app's count for one tick.
pub(crate) fn pending_name_class(name: &str) -> PathClass {
    if [
        "explorer.exe",
        "winlogon.exe",
        "wininit.exe",
        "csrss.exe",
        "lsass.exe",
        "smss.exe",
        "services.exe",
        "taskeng.exe",
        "taskhost.exe",
        "dwm.exe",
        "conhost.exe",
        "svchost.exe",
        "sihost.exe",
    ]
    .iter()
    .any(|core| name.eq_ignore_ascii_case(core))
    {
        PathClass {
            windows_core: true,
            non_aggregatable: true,
        }
    } else if name.eq_ignore_ascii_case("werfault.exe") {
        PathClass {
            windows_core: false,
            non_aggregatable: true,
        }
    } else {
        PathClass::default()
    }
}

/// Whether the process is critical: ending it stops the system. Needs
/// `PROCESS_QUERY_LIMITED_INFORMATION`; false when the query fails.
#[cfg(windows)]
pub(crate) fn critical(process: windows::Win32::Foundation::HANDLE) -> bool {
    let mut critical = windows::core::BOOL(0);
    unsafe { windows::Win32::System::Threading::IsProcessCritical(process, &mut critical) }.is_ok()
        && critical.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Roots {
        Roots::new(r"D:\WinNT\", r"D:\Program Files")
    }

    #[test]
    fn windows_core_and_non_aggregatable_paths_match_task_manager_tables() {
        let roots = roots();
        for path in [
            r"D:\WinNT\System32\svchost.exe",
            r"d:\winnt\system32\SVCHOST.EXE",
            "D:/WinNT/System32/csrss.exe",
            r"\\?\D:\WinNT\System32\conhost.exe",
            r"D:\WinNT\explorer.exe",
        ] {
            assert_eq!(
                classify(path, &roots),
                PathClass {
                    windows_core: true,
                    non_aggregatable: true,
                },
                "{path}"
            );
        }
        // WerFault is isolated from aggregation (c_nonAggregatableProcessPathList)
        // without being forced into "Windows processes".
        assert_eq!(
            classify(r"D:\WinNT\System32\WerFault.exe", &roots),
            PathClass {
                windows_core: false,
                non_aggregatable: true,
            }
        );
    }

    #[test]
    fn background_brokers_ie_and_other_system_executables_are_not_fixed_isolated() {
        let roots = roots();
        for path in [
            // Background brokers participate in package aggregation and are
            // background processes when standalone.
            r"D:\WinNT\System32\backgroundTaskHost.exe",
            r"D:\WinNT\System32\backgroundTransferHost.exe",
            r"D:\Program Files\Internet Explorer\iexplore.exe",
            // Background processes in Task Manager.
            r"D:\WinNT\System32\taskhostw.exe",
            r"D:\WinNT\System32\RuntimeBroker.exe",
            r"D:\WinNT\System32\wbem\WmiPrvSE.exe",
            r"D:\WinNT\SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe",
            // The same names elsewhere.
            r"D:\WinNT\SysWOW64\conhost.exe",
            r"D:\WinNT\System32\Tasks\svchost.exe",
            r"C:\WinNT\System32\svchost.exe",
            r"D:\WinNT\System32\svchost.exe.bak",
            r"D:\ProgramData\Microsoft\Windows Defender\Platform\4.18.1\MsMpEng.exe",
            "svchost.exe",
            "",
        ] {
            assert_eq!(classify(path, &roots), PathClass::default(), "{path}");
        }
    }

    #[test]
    fn an_unknown_folder_matches_nothing() {
        let roots = Roots::new("", "");
        assert_eq!(classify(r"\explorer.exe", &roots), PathClass::default());
        assert_eq!(
            classify(r"\system32\svchost.exe", &roots),
            PathClass::default()
        );
        assert_eq!(classify("explorer.exe", &roots), PathClass::default());
    }

    #[test]
    fn pending_name_class_isolates_core_hosts_and_werfault_on_first_tick() {
        for name in ["conhost.exe", "CONHOST.EXE", "svchost.exe", "explorer.exe"] {
            assert_eq!(
                pending_name_class(name),
                PathClass {
                    windows_core: true,
                    non_aggregatable: true,
                },
                "{name}"
            );
        }
        assert_eq!(
            pending_name_class("WerFault.exe"),
            PathClass {
                windows_core: false,
                non_aggregatable: true,
            }
        );
        for name in [
            "bash.exe",
            "pwsh.exe",
            "backgroundTaskHost.exe",
            "msmpeng.exe",
        ] {
            assert_eq!(pending_name_class(name), PathClass::default(), "{name}");
        }
    }
}
