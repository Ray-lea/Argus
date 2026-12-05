//! Target environment expansion and `CreateProcess*` command-line resolution.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::core::PCWSTR;

use super::tokens::{quote, wide};
use super::{Existing, TaskError, environment_block, environment_entries, split_command};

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
/// to their standard Windows host executables so shell-like targets work under
/// `SYSTEM`, `TrustedInstaller`, and `OtherUser` tokens too.
pub(super) fn build_process_command_line(
    expanded: &str,
    sys_dir: &Path,
    probe_dir: &Path,
    existing: impl Fn(&Path) -> Option<Existing>,
) -> Result<String, TaskError> {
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

    let resolve_candidate = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            return p.to_path_buf();
        }
        let in_probe = probe_dir.join(p);
        if existing(&in_probe).is_some() {
            return in_probe;
        }
        let in_sys = sys_dir.join(p);
        if existing(&in_sys).is_some() {
            return in_sys;
        }
        p.to_path_buf()
    };

    let resolved = resolve_candidate(file);
    if existing(&resolved) == Some(Existing::Other) && !file.contains("://") {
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
        return Ok(line);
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
        return Ok(line);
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
    Ok(line)
}

pub(super) fn fs_existing(path: &Path) -> Option<Existing> {
    std::fs::metadata(path).ok().map(|m| {
        if m.is_file() {
            Existing::File
        } else {
            Existing::Other
        }
    })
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
            build_process_command_line("services.msc", sys, probe, existing).unwrap(),
            r#""C:\Windows\System32\mmc.exe" "C:\Windows\System32\services.msc""#
        );
        assert_eq!(
            build_process_command_line("ncpa.cpl", sys, probe, existing).unwrap(),
            r#""C:\Windows\System32\control.exe" "C:\Windows\System32\ncpa.cpl""#
        );
        assert_eq!(
            build_process_command_line(r"C:\Work Folder", sys, probe, existing).unwrap(),
            r#""C:\Windows\explorer.exe" "C:\Work Folder""#
        );
        assert_eq!(
            build_process_command_line(
                r#"C:\Program Files\Contoso\App Tool.exe --flag "a b""#,
                sys,
                probe,
                existing
            )
            .unwrap(),
            r#""C:\Program Files\Contoso\App Tool.exe" --flag "a b""#
        );
        assert_eq!(
            build_process_command_line("powershell -NoLogo", sys, probe, existing).unwrap(),
            "powershell -NoLogo"
        );
    }

    #[test]
    fn a_program_found_in_the_system_folder_is_launched_by_its_full_path() {
        let system = Path::new(r"C:\Windows\System32");
        let expected = system.join("example.exe");
        let command = build_process_command_line("example.exe /q", system, system, |path| {
            (path == expected).then_some(Existing::File)
        })
        .unwrap();

        let (image, args) = split_command(&command, |_| None).unwrap();
        assert_eq!(Path::new(image), expected.as_path());
        assert_eq!(args, "/q");
    }
}
