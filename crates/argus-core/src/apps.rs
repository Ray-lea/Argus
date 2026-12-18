//! Installed programs read from the uninstall registry keys, for the
//! uninstall list. Only the fields needed to list a program and launch its
//! own uninstaller are read; the registry is never modified.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstalledApp {
    /// Stable id: `<hive>|<registry subkey>`.
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    /// Estimated installed size in bytes; zero when the entry does not say.
    pub size_bytes: u64,
    pub install_date: String,
    /// `hklm64`, `hklm32` or `hkcu`.
    pub hive: String,
    pub machine_wide: bool,
    pub uninstall_string: String,
    pub quiet_uninstall_string: String,
}

/// One value read from a program's uninstall key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Text(String),
    Dword(u32),
}

/// Why an uninstall could not be started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UninstallError {
    /// The program is installed for all users and Argus is not elevated.
    NotElevated,
    /// The entry has no uninstaller command.
    NoUninstaller,
    /// The shell refused to start the uninstaller.
    LaunchFailed,
}

fn value<'a>(values: &'a [(&str, RegValue)], name: &str) -> Option<&'a RegValue> {
    values
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

fn text(values: &[(&str, RegValue)], name: &str) -> String {
    match value(values, name) {
        Some(RegValue::Text(text)) => text.trim().to_owned(),
        _ => String::new(),
    }
}

fn dword(values: &[(&str, RegValue)], name: &str) -> u32 {
    match value(values, name) {
        Some(RegValue::Dword(number)) => *number,
        _ => 0,
    }
}

/// Builds an entry from one uninstall subkey's values. Returns None for
/// entries without a display name, system components, and updates or hotfix
/// entries that are not user-facing programs.
pub fn app_from_values(
    hive: &str,
    subkey: &str,
    values: &[(&str, RegValue)],
) -> Option<InstalledApp> {
    let name = text(values, "DisplayName");
    if name.is_empty() {
        return None;
    }
    if dword(values, "SystemComponent") == 1 {
        return None;
    }
    if !text(values, "ParentKeyName").is_empty() {
        return None;
    }
    let release_type = text(values, "ReleaseType").to_ascii_lowercase();
    if ["update", "hotfix", "security"]
        .iter()
        .any(|word| release_type.contains(word))
    {
        return None;
    }
    let uninstall_string = text(values, "UninstallString");
    let quiet_uninstall_string = text(values, "QuietUninstallString");
    if uninstall_string.is_empty() && quiet_uninstall_string.is_empty() {
        return None;
    }
    let size_bytes = u64::from(dword(values, "EstimatedSize")).saturating_mul(1024);
    Some(InstalledApp {
        id: format!("{hive}|{subkey}"),
        name,
        version: text(values, "DisplayVersion"),
        publisher: text(values, "Publisher"),
        size_bytes,
        install_date: text(values, "InstallDate"),
        hive: hive.to_owned(),
        machine_wide: !hive.eq_ignore_ascii_case("hkcu"),
        uninstall_string,
        quiet_uninstall_string,
    })
}

/// Splits an uninstall command line into the program and its arguments.
pub fn split_command_line(line: &str) -> (String, String) {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return (rest[..end].to_owned(), rest[end + 1..].trim().to_owned());
        }
        return (rest.to_owned(), String::new());
    }
    match line.find(char::is_whitespace) {
        Some(index) => (line[..index].to_owned(), line[index..].trim().to_owned()),
        None => (line.to_owned(), String::new()),
    }
}

/// Lists the installed programs from the three uninstall hives.
pub fn list_installed_apps() -> Vec<InstalledApp> {
    #[cfg(windows)]
    let mut apps = windows_apps();
    #[cfg(not(windows))]
    let mut apps: Vec<InstalledApp> = Vec::new();
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    apps.dedup_by(|a, b| a.id == b.id);
    apps
}

/// Launches the program's own uninstaller after looking its id up in a fresh
/// enumeration. Nothing is deleted from the registry and no silent removal
/// is performed.
pub fn uninstall_app(id: &str) -> Result<(), UninstallError> {
    let app = list_installed_apps()
        .into_iter()
        .find(|app| app.id == id)
        .ok_or(UninstallError::NoUninstaller)?;
    #[cfg(windows)]
    {
        if app.machine_wide && !crate::privilege::is_elevated() {
            return Err(UninstallError::NotElevated);
        }
    }
    let command = if app.uninstall_string.is_empty() {
        app.quiet_uninstall_string.clone()
    } else {
        app.uninstall_string.clone()
    };
    if command.trim().is_empty() {
        return Err(UninstallError::NoUninstaller);
    }
    launch(&command)
}

#[cfg(windows)]
fn launch(command: &str) -> Result<(), UninstallError> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;
    let (program, arguments) = split_command_line(command);
    if program.is_empty() {
        return Err(UninstallError::NoUninstaller);
    }
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let operation = wide("open");
    let file = wide(&program);
    let params = wide(&arguments);
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(UninstallError::LaunchFailed)
    }
}

#[cfg(not(windows))]
fn launch(_command: &str) -> Result<(), UninstallError> {
    Err(UninstallError::LaunchFailed)
}

#[cfg(windows)]
fn windows_apps() -> Vec<InstalledApp> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_SZ,
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open(root: HKEY, path: &str) -> Option<Key> {
        let w = wide(path);
        let mut key = HKEY::default();
        let result = unsafe { RegOpenKeyExW(root, PCWSTR(w.as_ptr()), None, KEY_READ, &mut key) };
        (result.0 == 0).then_some(Key(key))
    }

    fn read_value(key: HKEY, name: &str) -> Option<RegValue> {
        let w = wide(name);
        let mut kind = windows::Win32::System::Registry::REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let result = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(w.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if result.0 != 0 || size == 0 {
            return None;
        }
        if kind == REG_SZ || kind == REG_EXPAND_SZ {
            let mut buffer = vec![0u16; (size as usize / 2) + 1];
            let mut actual = (buffer.len() * 2) as u32;
            let result = unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(w.as_ptr()),
                    None,
                    Some(&mut kind),
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut actual),
                )
            };
            if result.0 != 0 {
                return None;
            }
            let len = (actual as usize / 2).min(buffer.len());
            let mut end = len;
            while end > 0 && buffer[end - 1] == 0 {
                end -= 1;
            }
            Some(RegValue::Text(String::from_utf16_lossy(&buffer[..end])))
        } else if kind == REG_DWORD && size >= 4 {
            let mut data = 0u32;
            let mut actual = 4u32;
            let result = unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(w.as_ptr()),
                    None,
                    Some(&mut kind),
                    Some((&mut data as *mut u32).cast()),
                    Some(&mut actual),
                )
            };
            (result.0 == 0).then_some(RegValue::Dword(data))
        } else {
            None
        }
    }

    let roots: [(&str, HKEY, &str); 3] = [
        (
            "hklm64",
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            "hklm32",
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            "hkcu",
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let names = [
        "DisplayName",
        "DisplayVersion",
        "Publisher",
        "EstimatedSize",
        "InstallDate",
        "UninstallString",
        "QuietUninstallString",
        "SystemComponent",
        "ReleaseType",
        "ParentKeyName",
    ];
    let mut apps = Vec::new();
    for (hive, root, path) in roots {
        let Some(parent) = open(root, path) else {
            continue;
        };
        let mut index = 0u32;
        loop {
            let mut buffer = [0u16; 256];
            let mut len = buffer.len() as u32;
            let result = unsafe {
                RegEnumKeyExW(
                    parent.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if result.0 != 0 {
                break;
            }
            index += 1;
            let subkey = String::from_utf16_lossy(&buffer[..len as usize]);
            let Some(child) = open(parent.0, &subkey) else {
                continue;
            };
            let mut values: Vec<(&str, RegValue)> = Vec::new();
            for name in names {
                if let Some(value) = read_value(child.0, name) {
                    values.push((name, value));
                }
            }
            if let Some(app) = app_from_values(hive, &subkey, &values) {
                apps.push(app);
            }
        }
    }
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(entries: &[(&'static str, RegValue)]) -> Vec<(&'static str, RegValue)> {
        entries.to_vec()
    }

    #[test]
    fn parses_entries_from_all_three_hives() {
        let base = values(&[
            ("DisplayName", RegValue::Text("Contoso Notes".into())),
            ("DisplayVersion", RegValue::Text("2.4.1".into())),
            ("Publisher", RegValue::Text("Contoso".into())),
            ("EstimatedSize", RegValue::Dword(2048)),
            ("InstallDate", RegValue::Text("20260115".into())),
            (
                "UninstallString",
                RegValue::Text(r#""C:\Program Files\Contoso\unins000.exe" /SILENT"#.into()),
            ),
        ]);
        let app = app_from_values("hklm64", "ContosoNotes", &base).unwrap();
        assert_eq!(app.id, "hklm64|ContosoNotes");
        assert_eq!(app.name, "Contoso Notes");
        assert_eq!(app.version, "2.4.1");
        assert_eq!(app.publisher, "Contoso");
        assert_eq!(app.size_bytes, 2048 * 1024);
        assert_eq!(app.install_date, "20260115");
        assert!(app.machine_wide);
        assert!(app.uninstall_string.contains("unins000.exe"));

        let user = app_from_values("hkcu", "ContosoUserTool", &base).unwrap();
        assert!(!user.machine_wide);
        assert_eq!(user.hive, "hkcu");
        let wow = app_from_values("hklm32", "ContosoLegacy", &base).unwrap();
        assert!(wow.machine_wide);
        assert_eq!(wow.hive, "hklm32");
    }

    #[test]
    fn missing_fields_default_and_entries_without_an_uninstaller_are_dropped() {
        let minimal = values(&[
            ("DisplayName", RegValue::Text("Contoso Minimal".into())),
            (
                "QuietUninstallString",
                RegValue::Text("unins.exe /S".into()),
            ),
        ]);
        let app = app_from_values("hkcu", "Minimal", &minimal).unwrap();
        assert_eq!(app.version, "");
        assert_eq!(app.publisher, "");
        assert_eq!(app.size_bytes, 0);
        assert_eq!(app.install_date, "");
        assert_eq!(app.quiet_uninstall_string, "unins.exe /S");

        assert!(app_from_values("hklm64", "NoName", &[]).is_none());
        let no_command = values(&[("DisplayName", RegValue::Text("Contoso".into()))]);
        assert!(app_from_values("hklm64", "NoCommand", &no_command).is_none());
    }

    #[test]
    fn system_components_and_updates_are_filtered_out() {
        let base = values(&[
            ("DisplayName", RegValue::Text("Contoso Update".into())),
            ("UninstallString", RegValue::Text("unins.exe".into())),
        ]);
        let mut hidden = base.clone();
        hidden.push(("SystemComponent", RegValue::Dword(1)));
        assert!(app_from_values("hklm64", "Hidden", &hidden).is_none());

        let mut update = base.clone();
        update.push(("ReleaseType", RegValue::Text("Security Update".into())));
        assert!(app_from_values("hklm64", "Update", &update).is_none());

        let mut child = base.clone();
        child.push(("ParentKeyName", RegValue::Text("Office".into())));
        assert!(app_from_values("hklm64", "Child", &child).is_none());

        let normal = base;
        assert!(app_from_values("hklm64", "Normal", &normal).is_some());
    }

    #[test]
    fn command_lines_split_quoted_and_unquoted_programs() {
        assert_eq!(
            split_command_line(r#""C:\Program Files\Contoso\unins000.exe" /SILENT"#),
            (
                r"C:\Program Files\Contoso\unins000.exe".to_owned(),
                "/SILENT".to_owned()
            )
        );
        assert_eq!(
            split_command_line(r#"MsiExec.exe /X{1234-5678}"#),
            ("MsiExec.exe".to_owned(), "/X{1234-5678}".to_owned())
        );
        assert_eq!(
            split_command_line("unins.exe"),
            ("unins.exe".to_owned(), String::new())
        );
    }

    #[test]
    fn listing_is_sorted_and_ids_are_unique() {
        let apps = list_installed_apps();
        for pair in apps.windows(2) {
            assert!(
                pair[0].name.to_lowercase() <= pair[1].name.to_lowercase(),
                "{} before {}",
                pair[0].name,
                pair[1].name
            );
        }
        let mut ids: Vec<&str> = apps.iter().map(|app| app.id.as_str()).collect();
        ids.dedup();
        assert_eq!(ids.len(), apps.len());
    }
}
