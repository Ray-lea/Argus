//! Which processes go under "Windows processes" when the process list is
//! sorted by name, by Task Manager's rule: a critical process
//! (`IsProcessCritical`), a kernel process, or one of the system executables
//! Task Manager names by path. Any other process without a window is a
//! background process, whoever signed it: Runtime Broker, the WMI provider
//! host and the task host included. The list below is the one in Task
//! Manager's image (Windows 11 26300); measured against it in
//! `docs/architecture/core/process.md#分类`.
#![cfg_attr(not(windows), allow(dead_code))]

/// The executables Task Manager always puts under "Windows processes", under
/// their folder. `taskhost.exe` and `taskeng.exe` are Windows 7's; the
/// Defender entries name its old folder, which today's engine no longer runs
/// from, so neither matches now, as in Task Manager.
const LISTED: &[(Root, &str)] = &[
    (Root::Windows, "explorer.exe"),
    (Root::Windows, r"system32\werfault.exe"),
    (Root::ProgramFiles, r"internet explorer\iexplore.exe"),
    (Root::ProgramFilesX86, r"internet explorer\iexplore.exe"),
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
    (Root::Windows, r"system32\backgroundtaskhost.exe"),
    (Root::Windows, r"system32\backgroundtransferhost.exe"),
];

#[derive(Clone, Copy)]
enum Root {
    Windows,
    ProgramFiles,
    ProgramFilesX86,
}

/// The folders the list is relative to, lowercase without a trailing
/// backslash; an empty one matches nothing.
#[derive(Debug, Default, Clone)]
pub(crate) struct Roots {
    windows: String,
    program_files: String,
    program_files_x86: String,
}

impl Roots {
    pub(crate) fn new(windows: &str, program_files: &str, program_files_x86: &str) -> Self {
        let folder = |path: &str| {
            path.trim_end_matches(['\\', '/'])
                .replace('/', "\\")
                .to_lowercase()
        };
        Self {
            windows: folder(windows),
            program_files: folder(program_files),
            program_files_x86: folder(program_files_x86),
        }
    }

    /// This machine's folders, read once.
    #[cfg(windows)]
    pub(crate) fn current() -> &'static Self {
        static ROOTS: std::sync::OnceLock<Roots> = std::sync::OnceLock::new();
        ROOTS.get_or_init(|| {
            let variable = |name: &str| std::env::var(name).unwrap_or_default();
            // `ProgramW6432` names the 64-bit folder also to a 32-bit build.
            let program_files =
                std::env::var("ProgramW6432").unwrap_or_else(|_| variable("ProgramFiles"));
            Self::new(
                &crate::meta::windows_directory(),
                &program_files,
                &variable("ProgramFiles(x86)"),
            )
        })
    }

    fn of(&self, root: Root) -> &str {
        match root {
            Root::Windows => &self.windows,
            Root::ProgramFiles => &self.program_files,
            Root::ProgramFilesX86 => &self.program_files_x86,
        }
    }
}

/// Whether `path` is one of the executables Task Manager names under
/// "Windows processes".
pub(crate) fn listed(path: &str, roots: &Roots) -> bool {
    let path = path.replace('/', "\\").to_lowercase();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    LISTED.iter().any(|&(root, file)| {
        let root = roots.of(root);
        !root.is_empty()
            && path
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('\\'))
                .is_some_and(|rest| rest == file)
    })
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
        Roots::new(r"D:\WinNT\", r"D:\Program Files", r"D:\Program Files (x86)")
    }

    #[test]
    fn the_listed_executables_match_in_any_spelling_of_their_path() {
        let roots = roots();
        for path in [
            r"D:\WinNT\System32\svchost.exe",
            r"d:\winnt\system32\SVCHOST.EXE",
            "D:/WinNT/System32/csrss.exe",
            r"\\?\D:\WinNT\System32\conhost.exe",
            r"D:\WinNT\explorer.exe",
            r"D:\Program Files (x86)\Internet Explorer\iexplore.exe",
        ] {
            assert!(listed(path, &roots), "{path}");
        }
    }

    #[test]
    fn other_system_executables_are_not_listed() {
        let roots = roots();
        for path in [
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
            assert!(!listed(path, &roots), "{path}");
        }
    }

    #[test]
    fn an_unknown_folder_matches_nothing() {
        let roots = Roots::new("", "", "");
        assert!(!listed(r"\explorer.exe", &roots));
        assert!(!listed(r"\system32\svchost.exe", &roots));
        assert!(!listed("explorer.exe", &roots));
    }
}
