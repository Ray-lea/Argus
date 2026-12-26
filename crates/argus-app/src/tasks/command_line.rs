//! Target environment expansion and `CreateProcess*` command-line resolution.

use std::cmp::Ordering;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use argus_core::command_line::quote;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Globalization::{CSTR_EQUAL, CSTR_LESS_THAN, CompareStringOrdinal};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::PCWSTR;

use super::tokens::wide;
use super::{Existing, TaskError, environment_block, environment_entries, split_command};

/// What `CreateProcess*` starts by itself: images (a screen saver is one), and
/// batch files, which it hands to `cmd.exe`. Another existing file is a
/// document.
const PROGRAMS: [&str; 5] = ["exe", "com", "bat", "cmd", "scr"];

/// The variables `cmd.exe` reads the document or link and its arguments from
/// (`through_association`); the second only when there are arguments. What
/// `start` opens inherits those set.
const TARGET: &str = "ARGUS_OPEN_TARGET";
const ARGUMENTS: &str = "ARGUS_OPEN_ARGS";

/// The most `start` takes after its name, once `cmd.exe` has expanded the
/// variables. Given more, `start` does not open the target, and `cmd.exe`
/// need not report it (it can exit with 0): only a check before the launch
/// catches it.
const START_LIMIT: usize = 8191;

/// How long `cmd.exe` may take to hand a document or link to the shell. Past
/// that, the shell is likely waiting in a dialog of its own (to pick a program,
/// or to say what went wrong), and the launch counts as started.
const OPEN_WAIT_MS: u32 = 10_000;

/// A command line for `CreateProcess*`, how its window shows, and what its
/// environment holds besides the target identity's own.
pub(super) struct ProcessLine {
    pub(super) text: String,
    /// `NAME`, value: for `cmd.exe` opening a document or link, whose console
    /// stays hidden while `start` shows what it opens as usual.
    variables: Vec<(&'static str, String)>,
}

impl ProcessLine {
    fn shown(text: String) -> Self {
        Self {
            text,
            variables: Vec::new(),
        }
    }

    /// Whether this is `cmd.exe` opening a document or link.
    pub(super) fn opens(&self) -> bool {
        !self.variables.is_empty()
    }

    /// `STARTUPINFOW::wShowWindow` for the process.
    pub(super) fn show(&self) -> u16 {
        if self.opens() {
            SW_HIDE.0 as u16
        } else {
            SW_SHOWNORMAL.0 as u16
        }
    }

    /// The environment block to start the process with: `base`, the target
    /// identity's, with the variables of `through_association` added. `None`:
    /// `base` as it is.
    pub(super) fn environment(&self, base: &[u16]) -> Option<Vec<u16>> {
        self.opens().then(|| with_variables(base, &self.variables))
    }

    /// What became of the launch of the created `process`. `cmd.exe` exits
    /// with what `start` reported, once the shell has taken the document or
    /// link: a failure is the launch's.
    pub(super) fn finished(&self, process: HANDLE) -> Result<(), TaskError> {
        if !self.opens() || unsafe { WaitForSingleObject(process, OPEN_WAIT_MS) } != WAIT_OBJECT_0 {
            return Ok(());
        }
        let mut code = 0;
        match unsafe { GetExitCodeProcess(process, &mut code) } {
            Ok(()) if code != 0 => Err(TaskError::code("open by association", code)),
            _ => Ok(()),
        }
    }
}

/// `base`, an environment block, with `variables` in place of any of the same
/// name, each where its name sorts among the others (as Windows keeps them).
/// Windows compares names code unit by code unit through its own uppercase
/// table, as `CompareStringOrdinal` ignoring case does; Rust's `to_uppercase`
/// can turn one letter into several (U+FB00 into `FF`).
fn with_variables(base: &[u16], variables: &[(&str, String)]) -> Vec<u16> {
    let order = |a: &[u16], b: &[u16]| match unsafe { CompareStringOrdinal(a, b, true) } {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_EQUAL => Ordering::Equal,
        _ => Ordering::Greater,
    };
    let ours: Vec<(Vec<u16>, Vec<u16>)> = variables
        .iter()
        .map(|(name, value)| {
            (
                name.encode_utf16().collect(),
                value.encode_utf16().collect(),
            )
        })
        .collect();
    let mut entries: Vec<(&[u16], &[u16])> = environment_entries(base)
        .into_iter()
        .filter(|(name, _)| !ours.iter().any(|(own, _)| order(own, name).is_eq()))
        .collect();
    for (name, value) in &ours {
        let at = entries
            .iter()
            .position(|(other, _)| order(other, name).is_gt())
            .unwrap_or(entries.len());
        entries.insert(at, (name, value));
    }
    let mut block = Vec::new();
    for (name, value) in entries {
        block.extend_from_slice(name);
        block.push(u16::from(b'='));
        block.extend_from_slice(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

pub(super) fn system_directory() -> Result<PathBuf, TaskError> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(TaskError::code("system directory", 3));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Expands `%NAME%` placeholders against a target environment block (`NAME=value`
/// pairs), leaving unknown placeholders intact just like `ExpandEnvironmentStringsW`.
fn expand_with_entries(command: &str, entries: &[(&str, &str)]) -> Result<String, TaskError> {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty()
                && let Some((_, value)) = entries
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(var_name))
            {
                out.push_str(value);
                rest = &after_start[end + 1..];
                if out.encode_utf16().count() > 32767 {
                    return Err(TaskError::code("environment expansion", 87));
                }
                continue;
            }
            // Keep the leading `%` literal and continue scanning from after it
            // so `%UNKNOWN% %SystemRoot%` still expands `%SystemRoot%`.
            out.push('%');
            rest = after_start;
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    if out.encode_utf16().count() > 32767 {
        return Err(TaskError::code("environment expansion", 87));
    }
    Ok(out)
}

pub(super) fn expand_for_token(
    command: &str,
    env_block: Option<*const c_void>,
) -> Result<String, TaskError> {
    if let Some(ptr) = env_block
        && !ptr.is_null()
    {
        let owned: Vec<(String, String)> =
            environment_entries(unsafe { environment_block(ptr.cast()) })
                .into_iter()
                .map(|(k, v)| (String::from_utf16_lossy(k), String::from_utf16_lossy(v)))
                .collect();
        let refs: Vec<(&str, &str)> = owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        return expand_with_entries(command, &refs);
    }
    let input = wide(command);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(input.as_ptr()), None) } as usize;
    if needed == 0 || needed > 32767 {
        return Err(TaskError::code("environment expansion", 87));
    }
    let mut expanded = vec![0u16; needed];
    let written =
        unsafe { ExpandEnvironmentStringsW(PCWSTR(input.as_ptr()), Some(&mut expanded)) } as usize;
    if written == 0 || written > expanded.len() {
        return Err(TaskError::code("environment expansion", 87));
    }
    Ok(String::from_utf16_lossy(&expanded[..written - 1]))
}

/// Resolves `command` into a command line suitable for `CreateProcess*` with
/// `lpApplicationName == None`, rewriting `.msc`, `.cpl`, and directory targets
/// to their standard Windows host executables, and documents and links to
/// `cmd.exe`'s `start`, so shell-like targets work under `SYSTEM`,
/// `TrustedInstaller`, and `OtherUser` tokens too.
pub(super) fn build_process_command_line(
    expanded: &str,
    sys_dir: &Path,
    probe_dir: &Path,
    existing: impl Fn(&Path) -> Option<Existing>,
) -> Result<ProcessLine, TaskError> {
    let (file, arguments) = split_command(expanded, |candidate| {
        let path = Path::new(candidate);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            probe_dir.join(path)
        };
        existing(&full).or_else(|| {
            (!path.is_absolute())
                .then(|| existing(&sys_dir.join(path)))
                .flatten()
        })
    })?;

    let seen = |path: &Path| matches!(existing(path), Some(Existing::File | Existing::Other));
    let resolve_candidate = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            return p.to_path_buf();
        }
        let in_probe = probe_dir.join(p);
        if seen(&in_probe) {
            return in_probe;
        }
        let in_sys = sys_dir.join(p);
        if seen(&in_sys) {
            return in_sys;
        }
        p.to_path_buf()
    };

    let resolved = resolve_candidate(file);
    let found = existing(&resolved);
    if found == Some(Existing::Other) && !file.contains("://") {
        let explorer = sys_dir
            .parent()
            .unwrap_or(sys_dir)
            .join("explorer.exe")
            .to_string_lossy()
            .into_owned();
        let target = resolved.to_string_lossy();
        let line = if arguments.is_empty() {
            format!("{} {}", quote(&explorer), quote(&target))
        } else {
            format!("{} {} {arguments}", quote(&explorer), quote(&target))
        };
        return Ok(ProcessLine::shown(line));
    }
    if found.is_none() && is_link(file) {
        return through_association(sys_dir, file, arguments);
    }

    let ext = Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("msc" | "cpl")) {
        let host = if ext.as_deref() == Some("msc") {
            "mmc.exe"
        } else {
            "control.exe"
        };
        let host_path = sys_dir.join(host).to_string_lossy().into_owned();
        let target = resolved.to_string_lossy();
        let line = if arguments.is_empty() {
            format!("{} {}", quote(&host_path), quote(&target))
        } else {
            format!("{} {} {arguments}", quote(&host_path), quote(&target))
        };
        return Ok(ProcessLine::shown(line));
    }
    // A file with a program's extension, or with none, still runs as before;
    // any other existing file is a document, opened by its type. So is one
    // that this account may not look at, which the identity may open.
    if matches!(found, Some(Existing::File | Existing::Denied))
        && resolved.is_absolute()
        && ext.as_deref().is_some_and(|ext| !PROGRAMS.contains(&ext))
    {
        return through_association(sys_dir, &resolved.to_string_lossy(), arguments);
    }

    // Launch the file that was resolved here. `CreateProcess*` would search a
    // bare name again, starting with Argus's own folder and the current
    // directory, so a same-named program there could take the place of the
    // system one under the chosen identity.
    let program = if resolved.is_absolute() && existing(&resolved) == Some(Existing::File) {
        quote(&resolved.to_string_lossy())
    } else if file.contains(char::is_whitespace) {
        format!("\"{file}\"")
    } else {
        file.to_owned()
    };
    let line = if arguments.is_empty() {
        program
    } else {
        format!("{program} {arguments}")
    };
    if line.encode_utf16().count() >= 32767 {
        return Err(TaskError::code("command size", 87));
    }
    Ok(ProcessLine::shown(line))
}

/// A link such as `https://…` or `ms-settings:`: a scheme before the colon,
/// longer than a drive letter.
fn is_link(target: &str) -> bool {
    target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// `cmd.exe` running `start` on a document or link. `CreateProcess*` takes
/// either for a program and fails; `start` opens it as the shell does, as the
/// account the process runs as and through that account's associations.
/// `/d` skips the account's AutoRun commands, and `/e:on` keeps `start`
/// opening files by association.
///
/// The command was expanded once already, and cmd would parse what it is
/// given again: `%`, `^`, `&` and quotes there all mean something to it. So
/// the target and the arguments reach it in variables of its environment
/// (`ProcessLine::environment`), and the command names them only, for
/// delayed expansion (`/v:on`): their values take no further part in cmd's
/// parsing, and `start` gets them as they are. What `start` opens inherits
/// the variables set: without arguments, `ARGUS_OPEN_TARGET` only.
fn through_association(
    sys_dir: &Path,
    target: &str,
    arguments: &str,
) -> Result<ProcessLine, TaskError> {
    // `start` would take a quote for the end of the name; a path holds none.
    if target.contains('"') {
        return Err(TaskError::code("link quote", 87));
    }
    // What `start` is given after its name.
    let given = |target: &str, arguments: &str| {
        let mut given = format!("\"\" \"{target}\"");
        if !arguments.is_empty() {
            given.push(' ');
            given.push_str(arguments);
        }
        given
    };
    if given(target, arguments).encode_utf16().count() > START_LIMIT {
        return Err(TaskError::code("command size", 87));
    }
    let mut variables = vec![(TARGET, target.to_owned())];
    let mut named = String::new();
    if !arguments.is_empty() {
        variables.push((ARGUMENTS, arguments.to_owned()));
        named = format!("!{ARGUMENTS}!");
    }
    let cmd = quote(&sys_dir.join("cmd.exe").to_string_lossy());
    let start = given(&format!("!{TARGET}!"), &named);
    Ok(ProcessLine {
        text: format!("{cmd} /d /e:on /v:on /c start {start}"),
        variables,
    })
}

pub(super) fn fs_existing(path: &Path) -> Option<Existing> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => Some(Existing::File),
        Ok(_) => Some(Existing::Other),
        // ERROR_ACCESS_DENIED, ERROR_NETWORK_ACCESS_DENIED: there or not, the
        // file is out of this account's sight.
        Err(error) if matches!(error.raw_os_error(), Some(5 | 65)) => Some(Existing::Denied),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_placeholder_expansion_uses_target_entries_case_insensitively() {
        let entries = [
            ("USERPROFILE", r"C:\Users\ContosoAdmin"),
            ("SystemRoot", r"C:\Windows"),
        ];
        assert_eq!(
            expand_with_entries(
                r#"%userprofile%\Tools\run.exe --sys "%SYSTEMROOT%\Temp" --keep %UNSET%"#,
                &entries
            )
            .unwrap(),
            r#"C:\Users\ContosoAdmin\Tools\run.exe --sys "C:\Windows\Temp" --keep %UNSET%"#
        );
    }

    #[test]
    fn process_command_line_rewrites_snapins_folders_and_spaced_executables() {
        let sys = Path::new(r"C:\Windows\System32");
        let probe = Path::new(r"C:\Users\Contoso");
        let existing = |p: &Path| match p.to_str()? {
            r"C:\Windows\System32\services.msc" => Some(Existing::File),
            r"C:\Windows\System32\ncpa.cpl" => Some(Existing::File),
            r"C:\Program Files\Contoso\App Tool.exe" => Some(Existing::File),
            r"C:\Work Folder" => Some(Existing::Other),
            _ => None,
        };

        assert_eq!(
            build_process_command_line("services.msc", sys, probe, existing)
                .unwrap()
                .text,
            r#""C:\Windows\System32\mmc.exe" "C:\Windows\System32\services.msc""#
        );
        assert_eq!(
            build_process_command_line("ncpa.cpl", sys, probe, existing)
                .unwrap()
                .text,
            r#""C:\Windows\System32\control.exe" "C:\Windows\System32\ncpa.cpl""#
        );
        assert_eq!(
            build_process_command_line(r"C:\Work Folder", sys, probe, existing)
                .unwrap()
                .text,
            r#""C:\Windows\explorer.exe" "C:\Work Folder""#
        );
        assert_eq!(
            build_process_command_line(
                r#"C:\Program Files\Contoso\App Tool.exe --flag "a b""#,
                sys,
                probe,
                existing
            )
            .unwrap()
            .text,
            r#""C:\Program Files\Contoso\App Tool.exe" --flag "a b""#
        );
        assert_eq!(
            build_process_command_line("powershell -NoLogo", sys, probe, existing)
                .unwrap()
                .text,
            "powershell -NoLogo"
        );
    }

    #[test]
    fn documents_and_links_open_through_the_identity_s_associations() {
        let sys = Path::new(r"C:\Windows\System32");
        let existing = |p: &Path| match p.to_str()? {
            r"C:\Users\Contoso\Documents\Q3 Report.pdf" => Some(Existing::File),
            r"C:\Data\100% & (final).txt" => Some(Existing::File),
            r"C:\Tools\build.cmd" => Some(Existing::File),
            r"C:\Tools\viewer" => Some(Existing::File),
            r"C:\Tools\Ribbons.scr" => Some(Existing::File),
            // Shared with the identity, not with this account.
            r"\\fs01\private\Plan.docx" | r"\\fs01\private\setup.exe" => Some(Existing::Denied),
            _ => None,
        };
        let line = |command| build_process_command_line(command, sys, sys, existing);
        // cmd.exe, its console hidden while what `start` opens shows as usual,
        // and the variables it reads the target and arguments from.
        let opened = |command| {
            let line = line(command).unwrap();
            assert!(line.opens(), "{command}");
            assert_eq!(line.show(), SW_HIDE.0 as u16);
            let variables: Vec<(&str, &str)> = line
                .variables
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            (line.text.clone(), format!("{variables:?}"))
        };
        let run = |command| {
            let line = line(command).unwrap();
            assert!(!line.opens(), "{command}");
            assert_eq!(line.show(), SW_SHOWNORMAL.0 as u16);
            line.text
        };
        let start = r#""C:\Windows\System32\cmd.exe" /d /e:on /v:on /c start """#;
        let target = format!(r#"{start} "!ARGUS_OPEN_TARGET!""#);
        let both = format!(r#"{start} "!ARGUS_OPEN_TARGET!" !ARGUS_OPEN_ARGS!"#);
        let given = |pairs: &[(&str, &str)]| format!("{pairs:?}");

        assert_eq!(
            opened(r"C:\Users\Contoso\Documents\Q3 Report.pdf"),
            (
                target.clone(),
                given(&[(TARGET, r"C:\Users\Contoso\Documents\Q3 Report.pdf")])
            )
        );
        // The target and the arguments go in variables, as they are: cmd parses
        // only the names.
        assert_eq!(
            opened(r#""C:\Data\100% & (final).txt" /p a&b "c %d% e" (x) ^y !z! é"#),
            (
                both,
                given(&[
                    (TARGET, r"C:\Data\100% & (final).txt"),
                    (ARGUMENTS, r#"/p a&b "c %d% e" (x) ^y !z! é"#)
                ])
            )
        );
        assert_eq!(
            opened("https://example.com/search?q=a&lang=%CD%BC"),
            (
                target.clone(),
                given(&[(TARGET, "https://example.com/search?q=a&lang=%CD%BC")])
            )
        );
        assert_eq!(
            opened("ms-settings:display"),
            (target.clone(), given(&[(TARGET, "ms-settings:display")]))
        );
        // A document this account may not look at still opens as one.
        assert_eq!(
            opened(r#""\\fs01\private\Plan.docx""#),
            (target, given(&[(TARGET, r"\\fs01\private\Plan.docx")]))
        );
        // A link holding a quote would end early in `start`.
        assert!(line(r#"https://example.com/a"b"#).is_err());
        // What `start` is given, `"" "<target>"`, fits in what it takes.
        let fits = format!("https://example.com/{}", "a".repeat(START_LIMIT - 25));
        assert!(line(&fits).is_ok());
        let long = format!("{fits}a");
        assert_eq!(line(&long).err().map(|error| error.code), Some(87));
        // Programs stay programs: a batch file, an image of any name, a screen
        // saver, and one this account may not look at.
        assert_eq!(
            run(r"C:\Tools\build.cmd --fast"),
            r#""C:\Tools\build.cmd" --fast"#
        );
        assert_eq!(run(r"C:\Tools\viewer"), r#""C:\Tools\viewer""#);
        assert_eq!(
            run(r"C:\Tools\Ribbons.scr /s"),
            r#""C:\Tools\Ribbons.scr" /s"#
        );
        assert_eq!(
            run(r#""\\fs01\private\setup.exe" /q"#),
            r"\\fs01\private\setup.exe /q"
        );
        // A drive letter is no scheme, and what does not exist is left to
        // CreateProcess, which reports it missing.
        assert_eq!(run(r"C:\missing.txt"), r"C:\missing.txt");
    }

    #[test]
    fn the_variables_join_the_identity_s_environment_in_name_order() {
        let sys = Path::new(r"C:\Windows\System32");
        let block = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        // As `environment_block` gives it: no terminator after the last entry.
        let identity = block(
            "=C:=C:\\Work\0ALLUSERSPROFILE=C:\\ProgramData\0argus_open_args=stale\0\
             Path=C:\\Windows\0windir=C:\\Windows",
        );
        let line =
            build_process_command_line(r#"https://example.com/?q=%x% "a b" !c!"#, sys, sys, |_| {
                None
            })
            .unwrap();
        assert_eq!(
            String::from_utf16(&line.environment(&identity).unwrap()).unwrap(),
            "=C:=C:\\Work\0ALLUSERSPROFILE=C:\\ProgramData\0ARGUS_OPEN_ARGS=\"a b\" !c!\0\
             ARGUS_OPEN_TARGET=https://example.com/?q=%x%\0Path=C:\\Windows\0\
             windir=C:\\Windows\0\0"
        );
        // A program starts with the identity's environment as it is.
        let program =
            build_process_command_line(r"C:\Tools\viewer.exe", sys, sys, |_| Some(Existing::File))
                .unwrap();
        assert!(program.environment(&identity).is_none());
    }

    #[test]
    fn variable_names_match_and_sort_letter_by_letter_as_windows_compares_them() {
        let block = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        // U+FB00 has no uppercase letter of its own: Windows keeps it, after
        // the Latin letters, where `to_uppercase` makes it "FF". U+00E9 and
        // U+00C9 are the same name.
        let identity = block("ALLUSERSPROFILE=C:\\ProgramData\0A\u{fb00}=1\0CAF\u{c9}=old\0XFF=2");
        let variables = [
            (TARGET, "x".to_owned()),
            ("caf\u{e9}", "new".to_owned()),
            ("X\u{fb00}", "3".to_owned()),
        ];
        assert_eq!(
            String::from_utf16(&with_variables(&identity, &variables)).unwrap(),
            "ALLUSERSPROFILE=C:\\ProgramData\0ARGUS_OPEN_TARGET=x\0A\u{fb00}=1\0\
             caf\u{e9}=new\0XFF=2\0X\u{fb00}=3\0\0"
        );
    }

    #[test]
    fn a_failed_start_is_the_launch_s_failure_and_a_program_is_not_waited_for() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;

        let cmd = |code: u32| {
            std::process::Command::new(system_directory().unwrap().join("cmd.exe"))
                .raw_arg(format!("/d /c exit {code}"))
                .creation_flags(0x0800_0000)
                .spawn()
                .unwrap()
        };
        let opening = ProcessLine {
            text: String::new(),
            variables: vec![(TARGET, "ms-settings:display".into())],
        };
        let program = ProcessLine::shown(String::new());
        for (code, expected) in [(0, None), (2, Some(2)), (1155, Some(1155))] {
            let mut child = cmd(code);
            let finished = opening.finished(HANDLE(child.as_raw_handle()));
            assert_eq!(finished.err().map(|error| error.code), expected);
            let mut child_program = cmd(code);
            assert!(
                program
                    .finished(HANDLE(child_program.as_raw_handle()))
                    .is_ok()
            );
            child.wait().unwrap();
            child_program.wait().unwrap();
        }
    }

    #[test]
    fn a_program_found_in_the_system_folder_is_launched_by_its_full_path() {
        let system = Path::new(r"C:\Windows\System32");
        let expected = system.join("example.exe");
        let command = build_process_command_line("example.exe /q", system, system, |path| {
            (path == expected).then_some(Existing::File)
        })
        .unwrap()
        .text;

        let (image, args) = split_command(&command, |_| None).unwrap();
        assert_eq!(Path::new(image), expected.as_path());
        assert_eq!(args, "/q");
    }

    /// The name of `start_echo_fixture`, which a copy of this test program
    /// runs when started with it.
    const ECHO: &str = "tasks::command_line::tests::start_echo_fixture --exact --ignored --";

    /// Writes its own path and the command line it was started with to
    /// `echo.txt` beside it, when it is the copy `run_start` made.
    #[test]
    #[ignore = "fixture, run by the parent test"]
    fn start_echo_fixture() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        if !dir
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("argus-open-"))
        {
            return;
        }
        let line =
            unsafe { windows::Win32::System::Environment::GetCommandLineW().to_string() }.unwrap();
        std::fs::write(dir.join("echo.tmp"), format!("{}\n{line}", exe.display())).unwrap();
        std::fs::rename(dir.join("echo.tmp"), dir.join("echo.txt")).unwrap();
    }

    /// Runs `line` as `cmd.exe` would be run, with this process's environment
    /// for the identity's, and `/b` given to `start`: the program it opens is
    /// a console one, and runs in cmd's console, which has no window. What it
    /// echoed, if it ran before `deadline`.
    fn run_start(
        line: &ProcessLine,
        dir: &Path,
        deadline: std::time::Instant,
    ) -> (Result<(), TaskError>, Option<String>) {
        use windows::Win32::System::Environment::{
            FreeEnvironmentStringsW, GetEnvironmentStringsW,
        };
        use windows::Win32::System::Threading::{
            CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION,
            STARTUPINFOW,
        };
        use windows::core::PWSTR;

        let base = unsafe { GetEnvironmentStringsW() };
        let block = line
            .environment(unsafe { environment_block(base.0) })
            .unwrap();
        let _ = unsafe { FreeEnvironmentStringsW(PCWSTR(base.0)) };
        let mut text = wide(&line.text.replacen(r#"start """#, r#"start "" /b"#, 1));
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(text.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                Some(block.as_ptr().cast()),
                PCWSTR::null(),
                &startup,
                &mut pi,
            )
        }
        .unwrap();
        let finished = line.finished(pi.hProcess);
        drop(super::super::tokens::Handle(pi.hProcess));
        drop(super::super::tokens::Handle(pi.hThread));
        let echo = dir.join("echo.txt");
        let echoed = loop {
            if let Ok(text) = std::fs::read_to_string(&echo) {
                let _ = std::fs::remove_file(&echo);
                break Some(text);
            }
            if finished.is_err() || std::time::Instant::now() > deadline {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        (finished, echoed)
    }

    /// A copy of this test program in a folder of its own beside it, under
    /// `name`; the folder goes with the guard.
    struct Copy {
        dir: PathBuf,
        exe: PathBuf,
        deadline: std::time::Instant,
    }

    impl Copy {
        fn new(name: &str, deadline: std::time::Instant) -> Self {
            let this = std::env::current_exe().unwrap();
            let dir = this.with_file_name(format!(
                "argus-open-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&dir).unwrap();
            let exe = dir.join(name);
            std::fs::hard_link(&this, &exe).unwrap();
            Self { dir, exe, deadline }
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            // The copy may still be exiting.
            while std::fs::remove_file(&self.exe).is_err()
                && std::time::Instant::now() < self.deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// `start` gets the target and the arguments as they were typed, `%`, `&`,
    /// `^`, `!`, quotes and all, up to the most it takes.
    #[test]
    fn start_is_given_the_target_and_arguments_as_they_are() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        let copy = Copy::new("100% & ^ ! (é 文).exe", deadline);
        let target = copy.exe.to_string_lossy().into_owned();
        let sys = system_directory().unwrap();
        let typed = format!(r#"{ECHO} /p a&b "c %PATH% e" (x) ^y !z! %PATH% é 文 😀 "u"#);
        // This run gives `start` ` /b` too (`run_start`), and with it what
        // `start` is given fills the most it takes.
        let given = |arguments: &str| {
            format!(r#""" /b "{target}" {arguments}"#)
                .encode_utf16()
                .count()
        };
        let filled = format!("{typed} {}", "x".repeat(START_LIMIT - given(&typed) - 1));
        assert_eq!(given(&filled), START_LIMIT);
        for arguments in [typed, filled] {
            let line = through_association(&sys, &target, &arguments).unwrap();
            let (finished, echoed) = run_start(&line, &copy.dir, deadline);
            assert!(finished.is_ok(), "{finished:?}");
            let echoed = echoed.expect("the copy echoed what it was given");
            let (exe, command_line) = echoed.split_once('\n').unwrap();
            assert_eq!(Path::new(exe), copy.exe);
            assert!(
                command_line.ends_with(&format!(" {arguments}")),
                "{command_line}"
            );
        }
    }
}

/// Commands typed into the run window or kept by a shortcut, against a disk
/// that has whatever the input says it has.
#[cfg(test)]
mod fuzz {
    use super::*;

    #[test]
    fn fuzz_command_lines() {
        let sys = Path::new(r"C:\Windows\System32");
        argus_fuzz::Fuzz::new(
            "app-command-lines",
            [
                &b"\x01notepad.exe C:\\Contoso\\a b.txt"[..],
                b"\x02\"C:\\Program Files\\Contoso\\app.exe\" --flag \"x\\\\\" y",
                b"\x03%SystemRoot%\\system32\\devmgmt.msc /s",
                b"\x04https://example.com/?a=1&b=%20",
                b"\x05C:\\Program Files\\Contoso\\run.bat 1",
                b"\x06code .",
            ],
        )
        .words(&[
            "\"", " ", "\\", "%", "..", ".msc", ".cpl", "://", "\t", "é", "ß", "%A%", "\u{3000}",
        ])
        .run(|input| {
            let Some((&seen, text)) = input.split_first() else {
                return;
            };
            let text = String::from_utf8_lossy(text);
            let long = "x".repeat(20_000);
            let entries = [
                ("A", "b c"),
                ("SystemRoot", r"C:\Windows"),
                ("LONG", long.as_str()),
                ("é", "%A%"),
            ];
            let Ok(expanded) = expand_with_entries(&text, &entries) else {
                return;
            };
            // Which of the paths asked about exist, and as what.
            let existing = |path: &Path| {
                let n = path.as_os_str().len() as u8;
                match n.wrapping_mul(seen | 1).wrapping_add(seen) % 5 {
                    0 => Some(Existing::File),
                    1 => Some(Existing::Other),
                    2 => Some(Existing::Denied),
                    _ => None,
                }
            };
            for probe in [sys, Path::new(r"C:\Contoso"), Path::new("")] {
                if let Ok(line) = build_process_command_line(&expanded, sys, probe, existing) {
                    let _ = line.show();
                    let units: Vec<u16> = input
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_le_bytes(*c))
                        .collect();
                    std::hint::black_box(line.environment(&units));
                }
            }
            std::hint::black_box(quote(&text));
        });
    }
}
