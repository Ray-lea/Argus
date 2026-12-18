//! Driver package inventory, INF metadata and online driver search.
//!
//! Reading third-party driver packages needs only ordinary rights: the INF
//! files in the Windows INF directory are parsed for their provider, class,
//! version and date, and their catalog signature is verified through the
//! Setup API. Installing, rolling back and waking changes live in the
//! privileged service.
use serde::{Deserialize, Serialize};

/// One third-party driver package installed on the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DriverPackage {
    /// The published name, such as `oem12.inf`.
    pub inf_name: String,
    pub provider: String,
    pub class: String,
    pub version: String,
    pub date: String,
    /// The catalog signer, empty when the package is not signed or the
    /// signature could not be checked.
    pub signer: String,
    pub size_bytes: u64,
}

/// One driver update Windows Update offers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DriverUpdate {
    pub title: String,
    pub description: String,
    pub update_id: String,
    pub revision: u32,
}

/// The result of an online driver search. `unavailable` says Windows Update
/// could not be asked at all, which is different from finding no updates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DriverUpdateSearch {
    pub updates: Vec<DriverUpdate>,
    pub unavailable: bool,
}

/// Lists the third-party driver packages, sorted by their published name.
pub fn list_driver_packages() -> Vec<DriverPackage> {
    #[cfg(windows)]
    {
        native::list_packages()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Searches Windows Update for driver updates that are not installed yet.
pub fn search_driver_updates() -> DriverUpdateSearch {
    #[cfg(windows)]
    {
        native::search_updates()
    }
    #[cfg(not(windows))]
    {
        DriverUpdateSearch {
            unavailable: true,
            ..Default::default()
        }
    }
}

/// The fields read from an INF's `[Version]` section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfMetadata {
    pub provider: String,
    pub class: String,
    pub version: String,
    pub date: String,
}

/// Decodes an INF file's bytes: UTF-16 with a byte order mark, UTF-8, or
/// the ANSI bytes of most INF files.
pub fn decode_inf_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (pairs, rest) = bytes[2..].as_chunks::<2>();
        if rest.is_empty() {
            let words: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            return String::from_utf16_lossy(&words);
        }
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Decodes console output: UTF-16 with a byte order mark, valid UTF-8, or
/// the OEM code page that `pnputil` and `powercfg` write on localized
/// Windows.
pub fn decode_console_output(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (pairs, rest) = bytes[2..].as_chunks::<2>();
        if rest.is_empty() {
            let words: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            return String::from_utf16_lossy(&words);
        }
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{
            CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
        };
        unsafe {
            let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
            let needed = MultiByteToWideChar(CP_OEMCP, flags, bytes, None);
            if needed > 0 {
                let mut wide = vec![0u16; needed as usize];
                let written = MultiByteToWideChar(CP_OEMCP, flags, bytes, Some(&mut wide));
                if written > 0 {
                    wide.truncate(written as usize);
                    return String::from_utf16_lossy(&wide);
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Normalizes `MM/DD/YYYY` to `YYYY-MM-DD`; other values are kept as given.
pub fn normalize_inf_date(value: &str) -> String {
    let trimmed = value.trim();
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() == 3
        && parts[0].len() <= 2
        && parts[1].len() <= 2
        && parts[2].len() == 4
        && parts
            .iter()
            .all(|part| part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return format!("{}-{:0>2}-{:0>2}", parts[2], parts[0], parts[1]);
    }
    trimmed.to_owned()
}

/// Parses the provider, class, version and date out of an INF's `[Version]`
/// section, resolving `%string%` references against `[Strings]`.
pub fn parse_inf_metadata(text: &str) -> InfMetadata {
    let mut section = String::new();
    let mut version: Vec<(String, String)> = Vec::new();
    let mut strings: Vec<(String, String)> = Vec::new();
    for raw in text.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if section == "version" {
            version.push((key, value.to_owned()));
        } else if section == "strings" {
            strings.push((key, unquote(value)));
        }
    }
    let lookup = |key: &str| -> Option<&str> {
        version
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    let resolve = |value: &str| -> String {
        let unquoted = unquote(value);
        if unquoted.len() > 2 && unquoted.starts_with('%') && unquoted.ends_with('%') {
            let name = unquoted[1..unquoted.len() - 1].to_ascii_lowercase();
            if let Some((_, resolved)) = strings.iter().find(|(key, _)| *key == name) {
                return resolved.clone();
            }
        }
        unquoted
    };
    let provider = lookup("provider").map(resolve).unwrap_or_default();
    let class = lookup("class").map(resolve).unwrap_or_default();
    let (date, version) = match lookup("driverver") {
        Some(raw) => {
            let raw = resolve(raw);
            match raw.split_once(',') {
                Some((date, version)) => (normalize_inf_date(date), version.trim().to_owned()),
                None => (String::new(), raw.trim().to_owned()),
            }
        }
        None => (String::new(), String::new()),
    };
    InfMetadata {
        provider,
        class,
        version,
        date,
    }
}

fn key_alias(line_key: &str) -> Option<&'static str> {
    let key = line_key
        .trim()
        .trim_end_matches(':')
        .trim()
        .to_ascii_lowercase();
    // The Chinese labels are pnputil's localized field names, matched as
    // input tokens rather than shown to the user.
    match key.as_str() {
        "published name" | "已发布名称" | "已發佈名稱" | "发布名称" | "發佈名稱" // i18n-ignore
        | "公開名稱" | "公開名" => Some("inf_name"), // i18n-ignore
        "provider name" | "提供程序名称" | "提供者名称" | "提供者名稱" | "提供商名称" // i18n-ignore
        | "提供程式名稱" => Some("provider"), // i18n-ignore
        "class name" | "类名" | "類名" | "類別名稱" | "类别名称" => Some("class"), // i18n-ignore
        "driver version" | "驱动程序版本" | "驅動程式版本" | "驱动程式版本" => Some("version"), // i18n-ignore
        "driver date" | "驱动程序日期" | "驅動程式日期" | "驱动程式日期" => Some("date"), // i18n-ignore
        "signer name" | "签名者姓名" | "簽署者名稱" | "签名者名称" => Some("signer"), // i18n-ignore
        "original name" | "原始名称" | "原始名稱" => Some("original_name"), // i18n-ignore
        _ => None,
    }
}

/// Parses `pnputil /enum-drivers` output, which is localized; known field
/// names in English and Chinese are recognized and other lines are skipped.
pub fn parse_pnputil_drivers(text: &str) -> Vec<DriverPackage> {
    let mut packages = Vec::new();
    let mut current = DriverPackage::default();
    let mut has_any = false;
    let flush = |package: &mut DriverPackage, has_any: &mut bool, out: &mut Vec<DriverPackage>| {
        if *has_any && !package.inf_name.is_empty() {
            out.push(std::mem::take(package));
        } else {
            *package = DriverPackage::default();
        }
        *has_any = false;
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush(&mut current, &mut has_any, &mut packages);
            continue;
        }
        let Some((key, value)) = line.split_once(':').or_else(|| line.split_once('：')) else {
            continue;
        };
        let Some(field) = key_alias(key) else {
            continue;
        };
        let value = value.trim();
        if field == "inf_name" && !current.inf_name.is_empty() {
            flush(&mut current, &mut has_any, &mut packages);
        }
        has_any = true;
        match field {
            "inf_name" => current.inf_name = value.to_owned(),
            "provider" => current.provider = value.to_owned(),
            "class" => current.class = value.to_owned(),
            "version" => {
                let mut parts = value.split_whitespace();
                let first = parts.next().unwrap_or("");
                let rest: Vec<&str> = parts.collect();
                if rest.is_empty() {
                    current.version = value.to_owned();
                } else if first.contains('/') || first.contains('-') {
                    current.date = normalize_inf_date(first);
                    current.version = rest.join(" ");
                } else {
                    current.version = value.to_owned();
                }
            }
            "date" => current.date = normalize_inf_date(value),
            "signer" => current.signer = value.to_owned(),
            _ => {}
        }
    }
    flush(&mut current, &mut has_any, &mut packages);
    packages
}

#[cfg(windows)]
mod native {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use super::{
        DriverPackage, DriverUpdate, DriverUpdateSearch, InfMetadata, decode_inf_bytes,
        parse_inf_metadata, parse_pnputil_drivers,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn decode_command_output(bytes: &[u8]) -> String {
        super::decode_console_output(bytes)
    }

    fn windows_root() -> PathBuf {
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
    }

    fn verify_inf_signer(path: &Path) -> Option<String> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SP_INF_SIGNER_INFO_V2_W, SetupVerifyInfFileW,
        };
        use windows::core::PCWSTR;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut info = SP_INF_SIGNER_INFO_V2_W {
            cbSize: std::mem::size_of::<SP_INF_SIGNER_INFO_V2_W>() as u32,
            ..Default::default()
        };
        if !unsafe { SetupVerifyInfFileW(PCWSTR(wide.as_ptr()), None, &mut info) }.as_bool() {
            return None;
        }
        let end = info
            .DigitalSigner
            .iter()
            .position(|word| *word == 0)
            .unwrap_or(info.DigitalSigner.len());
        let signer = String::from_utf16_lossy(&info.DigitalSigner[..end])
            .trim()
            .to_owned();
        (!signer.is_empty()).then_some(signer)
    }

    pub(super) fn list_packages() -> Vec<DriverPackage> {
        use std::os::windows::process::CommandExt;
        let root = windows_root();
        let inf_dir = root.join("INF");
        let mut packages = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&inf_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                if !lower.starts_with("oem") || !lower.ends_with(".inf") {
                    continue;
                }
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let meta: InfMetadata = parse_inf_metadata(&decode_inf_bytes(&bytes));
                let signer = verify_inf_signer(&path).unwrap_or_default();
                packages.push(DriverPackage {
                    inf_name: name.to_owned(),
                    provider: meta.provider,
                    class: meta.class,
                    version: meta.version,
                    date: meta.date,
                    signer,
                    size_bytes: size,
                });
            }
        }
        if packages.is_empty() {
            let tool = root.join("System32").join("pnputil.exe");
            let program = if tool.exists() {
                tool
            } else {
                PathBuf::from("pnputil")
            };
            if let Ok(output) = std::process::Command::new(program)
                .args(["/enum-drivers"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                && output.status.success()
            {
                packages = parse_pnputil_drivers(&decode_command_output(&output.stdout));
            }
        }
        packages.sort_by(|left, right| {
            left.inf_name
                .to_ascii_lowercase()
                .cmp(&right.inf_name.to_ascii_lowercase())
        });
        packages
    }

    pub(super) fn search_updates() -> DriverUpdateSearch {
        use windows::Win32::System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        };
        use windows::Win32::System::UpdateAgent::{IUpdateSearcher, UpdateSearcher};
        use windows::core::BSTR;
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let unavailable = || DriverUpdateSearch {
            updates: Vec::new(),
            unavailable: true,
        };
        unsafe {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let _com = ComGuard(initialized);
            let Ok(searcher) =
                CoCreateInstance::<_, IUpdateSearcher>(&UpdateSearcher, None, CLSCTX_ALL)
            else {
                return unavailable();
            };
            let criteria = BSTR::from("Type='Driver' AND IsInstalled=0 AND IsHidden=0");
            let Ok(result) = searcher.Search(&criteria) else {
                return unavailable();
            };
            let Ok(collection) = result.Updates() else {
                return unavailable();
            };
            let count = collection.Count().unwrap_or(0).clamp(0, 100);
            let mut updates = Vec::new();
            for index in 0..count {
                let Ok(update) = collection.get_Item(index) else {
                    continue;
                };
                let title = update
                    .Title()
                    .map(|text| String::from_utf16_lossy(&text))
                    .unwrap_or_default();
                let description = update
                    .Description()
                    .map(|text| String::from_utf16_lossy(&text))
                    .unwrap_or_default();
                let (update_id, revision) = match update.Identity() {
                    Ok(identity) => (
                        identity
                            .UpdateID()
                            .map(|text| String::from_utf16_lossy(&text))
                            .unwrap_or_default(),
                        identity.RevisionNumber().unwrap_or(0).max(0) as u32,
                    ),
                    Err(_) => (String::new(), 0),
                };
                if title.is_empty() && update_id.is_empty() {
                    continue;
                }
                updates.push(DriverUpdate {
                    title,
                    description,
                    update_id,
                    revision,
                });
            }
            DriverUpdateSearch {
                updates,
                unavailable: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inf_metadata_resolves_strings_and_normalizes_the_date() {
        let text = "\
[Version]
Signature=\"$Windows NT$\"
Provider=%Contoso%
Class=Display
DriverVer=11/12/2024,31.0.101.4500

[Strings]
Contoso=\"Contoso Graphics\"
";
        let meta = parse_inf_metadata(text);
        assert_eq!(meta.provider, "Contoso Graphics");
        assert_eq!(meta.class, "Display");
        assert_eq!(meta.version, "31.0.101.4500");
        assert_eq!(meta.date, "2024-11-12");
    }

    #[test]
    fn english_pnputil_output_parses() {
        let packages =
            parse_pnputil_drivers(include_str!("../tests/fixtures/pnputil-drivers-en.txt"));
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].inf_name, "oem12.inf");
        assert_eq!(packages[0].provider, "Contoso");
        assert_eq!(packages[0].class, "Display adapters");
        assert_eq!(packages[0].version, "31.0.101.4500");
        assert_eq!(packages[0].date, "2024-11-12");
        assert_eq!(packages[0].signer, "Contoso Corporation");
        assert_eq!(packages[1].inf_name, "oem18.inf");
    }

    #[test]
    fn chinese_pnputil_output_parses_to_the_same_packages() {
        let english =
            parse_pnputil_drivers(include_str!("../tests/fixtures/pnputil-drivers-en.txt"));
        let chinese =
            parse_pnputil_drivers(include_str!("../tests/fixtures/pnputil-drivers-zh.txt"));
        assert_eq!(english, chinese);
    }

    #[test]
    fn utf16_inf_files_decode() {
        let mut bytes = vec![0xFF, 0xFE];
        for word in "[Version]\r\nProvider=Contoso\r\n".encode_utf16() {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        let text = decode_inf_bytes(&bytes);
        assert!(text.contains("Provider=Contoso"));
    }

    #[cfg(windows)]
    #[test]
    fn listing_this_machines_packages_does_not_panic() {
        let packages = list_driver_packages();
        assert!(
            packages
                .iter()
                .all(|package| package.inf_name.ends_with(".inf"))
        );
    }
}
