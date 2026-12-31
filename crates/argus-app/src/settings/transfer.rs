//! Portable export and import of Argus settings and interface preferences.
//!
//! Machine-bound, installation-bound and security-sensitive settings are
//! governed by one shared rule ([`keep_local`]): exporting resets them to
//! defaults before sparse serialization so they never enter the file, and
//! importing copies the local machine's current values back over whatever the
//! file contained. Preferences learned from what ran on this computer follow
//! the same rule ([`keep_local_preferences`]).

use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Settings;
use super::store::saved_value;
use crate::preferences::{FilePreferenceStore, Preferences};

/// Current `argusConfig` format version written on export and accepted on import.
pub const FORMAT_VERSION: u64 = 1;

/// Maximum accepted configuration file size on import (4 MiB).
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Copies machine-local, installation-local and security-sensitive settings
/// from `local` onto `target`: the onboarding and seen version, the history
/// folder, hardware acceleration and the graphics adapter, kernel sensors
/// (enabling them installs a driver), the CPU power calibration (a property
/// of this machine's firmware), AI access and the desktop monitor's position
/// on screen.
///
/// Export passes `&Settings::default()` as `local` so sparse serialization
/// omits every excluded field; import passes the running machine's current
/// `Settings` so local values survive untouched.
pub fn keep_local(target: &mut Settings, local: &Settings) {
    // The plugin itself is a file of this computer's.
    target.language_plugin.clone_from(&local.language_plugin);
    target.onboarding = local.onboarding;
    target.seen_version.clone_from(&local.seen_version);
    target.history_dir.clone_from(&local.history_dir);
    target.hardware_acceleration = local.hardware_acceleration;
    target.graphics_adapter = local.graphics_adapter.clone();
    target.kernel_sensors = local.kernel_sensors;
    target.sensor_setup_pending = local.sensor_setup_pending;
    target.power_calibration = local.power_calibration;
    target.ai_access = local.ai_access;
    target.desktop_monitor.position = local.desktop_monitor.position;
}

/// Combines imported settings with the local machine's preserved fields.
pub fn merge_settings(imported: &Settings, local: &Settings) -> Settings {
    let mut merged = imported.clone();
    keep_local(&mut merged, local);
    merged
}

/// The preference in which the history page keeps what the programs seen
/// running were: which sort as apps or as Windows' own, and the marks after
/// their names (32-bit, signature invalid, unsigned). It names the programs
/// that ran here, so it goes with the history and not with the
/// configuration.
pub const HISTORY_KINDS: &str = "history.kinds";

/// Preferences learned from what ran on this computer rather than chosen.
const LOCAL_PREFERENCES: [&str; 1] = [HISTORY_KINDS];

/// Copies the preferences learned on this computer from `local` onto
/// `target`, removing those `local` does not have. Export passes no
/// preferences as `local`, import the running ones.
pub fn keep_local_preferences(target: &mut Preferences, local: &Preferences) {
    for key in LOCAL_PREFERENCES {
        match local.get(key) {
            Some(value) => target.insert(key.to_owned(), value.clone()),
            None => target.remove(key),
        };
    }
}

/// Combines imported preferences with those learned on this computer.
pub fn merge_preferences(imported: &Preferences, local: &Preferences) -> Preferences {
    let mut merged = imported.clone();
    keep_local_preferences(&mut merged, local);
    merged
}

/// Which stage of configuration export or import encountered a [`TransferError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferOp {
    Export,
    ImportRead,
    ImportApply,
    Restart,
}

/// Structured failure returned when reading, validating or writing a
/// configuration file. Translated into localized UI text at the host boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferError {
    Io {
        kind: std::io::ErrorKind,
        code: Option<i32>,
    },
    TooLarge,
    NotArgusConfig,
    NewerVersion {
        version: u64,
    },
    Corrupt,
}

impl From<std::io::Error> for TransferError {
    fn from(error: std::io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            code: error.raw_os_error(),
        }
    }
}

impl TransferError {
    /// Reconstructs an [`std::io::Error`] carrying the OS code or kind for
    /// localized system message lookup.
    pub fn to_io_error(&self) -> Option<std::io::Error> {
        match self {
            Self::Io {
                code: Some(code), ..
            } => Some(std::io::Error::from_raw_os_error(*code)),
            Self::Io { kind, code: None } => Some((*kind).into()),
            _ => None,
        }
    }
}

/// Validated configuration parsed from an imported `.json` file.
#[derive(Debug, Clone)]
pub struct ImportedConfig {
    pub app_version: Option<String>,
    pub exported_at: Option<OffsetDateTime>,
    pub settings: Settings,
    pub preferences: Preferences,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedFile<'a> {
    argus_config: u64,
    app_version: &'a str,
    exported_at: String,
    settings: Value,
    preferences: Preferences,
}

/// Formats `now` as an ISO 8601 / RFC 3339 timestamp with its UTC offset to the
/// second, e.g. `2026-12-10T12:00:00+08:00`.
pub fn format_exported_at(now: OffsetDateTime) -> String {
    let offset = now.offset().whole_seconds();
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        abs / 3600,
        (abs % 3600) / 60,
    )
}

/// Serializes in-memory `settings` and `preferences` into a pretty-printed
/// UTF-8 JSON configuration bundle, omitting default settings and local-only
/// fields and preferences.
pub fn export(
    settings: &Settings,
    preferences: &Preferences,
    app_version: &str,
    now: OffsetDateTime,
) -> serde_json::Result<Vec<u8>> {
    let mut clean = settings.clone();
    keep_local(&mut clean, &Settings::default());
    let settings_value = saved_value(&clean)?;
    let mut clean_prefs: Preferences = preferences
        .iter()
        .filter(|(key, _)| FilePreferenceStore::valid_key(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    keep_local_preferences(&mut clean_prefs, &Preferences::new());
    let payload = ExportedFile {
        argus_config: FORMAT_VERSION,
        app_version,
        exported_at: format_exported_at(now),
        settings: settings_value,
        preferences: clean_prefs,
    };
    serde_json::to_vec_pretty(&payload)
}

/// Parses and validates raw bytes of a configuration file without modifying any
/// local state.
pub fn parse(bytes: &[u8]) -> Result<ImportedConfig, TransferError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(TransferError::TooLarge);
    }
    // Text that does not parse is damaged only if it names itself an Argus
    // configuration; anything else is some other file picked by mistake.
    let value: Value = serde_json::from_slice(bytes).map_err(|_| {
        if bytes.windows(13).any(|w| w == b"\"argusConfig\"") {
            TransferError::Corrupt
        } else {
            TransferError::NotArgusConfig
        }
    })?;
    let Value::Object(root) = value else {
        return Err(TransferError::NotArgusConfig);
    };
    let version = match root.get("argusConfig") {
        Some(Value::Number(number)) => match number.as_u64() {
            Some(0) | None => return Err(TransferError::NotArgusConfig),
            Some(v) => v,
        },
        _ => return Err(TransferError::NotArgusConfig),
    };
    if version > FORMAT_VERSION {
        return Err(TransferError::NewerVersion { version });
    }
    let app_version = match root.get("appVersion") {
        None | Some(Value::Null) => None,
        Some(Value::String(version)) => {
            let trimmed = version.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(_) => return Err(TransferError::Corrupt),
    };
    let exported_at = match root.get("exportedAt") {
        None | Some(Value::Null) => None,
        Some(Value::String(stamp)) => OffsetDateTime::parse(stamp.trim(), &Rfc3339).ok(),
        Some(_) => return Err(TransferError::Corrupt),
    };
    let Some(settings_value @ Value::Object(_)) = root.get("settings") else {
        return Err(TransferError::Corrupt);
    };
    let mut settings: Settings =
        serde_json::from_value(settings_value.clone()).map_err(|_| TransferError::Corrupt)?;
    settings.migrate();

    let Some(Value::Object(raw_prefs)) = root.get("preferences") else {
        return Err(TransferError::Corrupt);
    };
    let preferences: Preferences = raw_prefs
        .iter()
        .filter(|(key, _)| FilePreferenceStore::valid_key(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();

    Ok(ImportedConfig {
        app_version,
        exported_at,
        settings,
        preferences,
    })
}

/// Reads and validates a configuration file from disk, bounding memory usage to
/// [`MAX_BYTES`]. Logs only the failed stage and I/O error category, never the
/// file path or contents.
pub fn read_file(path: &Path) -> Result<ImportedConfig, TransferError> {
    let file = std::fs::File::open(path).map_err(|error| {
        argus_core::diagnostics::warn(
            "open config import file",
            argus_core::diagnostics::io(&error),
        );
        TransferError::from(error)
    })?;
    if file.metadata().is_ok_and(|meta| meta.len() > MAX_BYTES) {
        return Err(TransferError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            argus_core::diagnostics::warn(
                "read config import file",
                argus_core::diagnostics::io(&error),
            );
            TransferError::from(error)
        })?;
    parse(&bytes)
}

/// Writes an exported configuration bundle atomically through a temporary file
/// in the destination directory before replacing `path`. Logs only the failed
/// stage and I/O error category, never the file path or contents.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), TransferError> {
    let mut stage = "create config export temporary file";
    let result = write_atomic(path, bytes, &mut stage);
    if let Err(error) = &result {
        argus_core::diagnostics::warn(stage, argus_core::diagnostics::io(error));
    }
    result.map_err(TransferError::from)
}

fn write_atomic(path: &Path, bytes: &[u8], stage: &mut &'static str) -> std::io::Result<()> {
    let (temp, mut file) = crate::staging::create_export(path)?;
    let written = (|| -> std::io::Result<()> {
        *stage = "write temporary config export file";
        file.write_all(bytes)?;
        *stage = "flush temporary config export file";
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    *stage = "replace config export file";
    if let Err(error) = crate::staging::replace(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use argus_core::i18n::Locale;
    use argus_core::rules::ProcessRule;
    use serde_json::{Value, json};
    use time::{OffsetDateTime, UtcOffset};

    use super::*;
    use crate::settings::{
        DeskLayout, DeskStyle, GraphicsAdapter, Language, Metric, Reading, SelectedAdapter,
        TaskbarSize, Theme, TrayIcon, UpdateChannel,
    };

    fn sample_time() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_796_875_200)
            .unwrap()
            .to_offset(UtcOffset::from_hms(8, 0, 0).unwrap())
    }

    fn test_scratch(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/argus-transfer-{tag}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn export_leaves_unrelated_files_in_the_destination_directory_alone() {
        use std::fs;
        use std::time::{Duration, SystemTime};

        let dir = crate::test_dir::TestDir::new("export-neighbors");
        let path = dir.path().join("backup.json");
        let other = dir.path().join("backup.json.2026-01.tmp");
        fs::write(&other, b"keep").unwrap();
        fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        fs::create_dir(&path).unwrap();
        assert!(write_file(&path, b"config").is_err());
        assert_eq!(fs::read(&other).unwrap(), b"keep");
        fs::remove_dir(&path).unwrap();
        write_file(&path, b"config").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"config");
        assert_eq!(fs::read(&other).unwrap(), b"keep");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn export_supports_long_destination_names() {
        let dir = crate::test_dir::TestDir::new("export-long");
        let path = dir.path().join(format!("{}.json", "a".repeat(248)));
        write_file(&path, b"config").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"config");
    }

    fn custom_local_settings() -> Settings {
        let mut settings = Settings {
            language_plugin: Some("contoso.nl".into()),
            onboarding: 3,
            seen_version: "0.8.0".into(),
            history_dir: Some(PathBuf::from(r"D:\LocalOnly\History")),
            hardware_acceleration: false,
            graphics_adapter: GraphicsAdapter::Adapter(SelectedAdapter {
                vendor_id: 0x10DE,
                device_id: 0x28E0,
                sub_sys_id: Some(0x1234),
                pci: None,
                name: "Contoso GPU".into(),
            }),
            kernel_sensors: true,
            sensor_setup_pending: true,
            power_calibration: 2.0,
            ai_access: true,
            ..Settings::default()
        };
        settings.desktop_monitor.position = Some([-1440, 64]);
        settings
    }

    #[test]
    fn export_omits_defaults_and_local_only_settings() {
        let mut settings = custom_local_settings();
        settings.theme = Theme::Dark;
        settings.close_to_tray = false;
        // `desktopMonitor` differs ONLY in `position` (which is local-only):
        // the entire `desktopMonitor` key must be absent, not `{}`.
        let prefs = BTreeMap::from([
            ("migrations".into(), json!(1)),
            ("netUnit".into(), json!("bits")),
        ]);
        let bytes = export(&settings, &prefs, "0.8.0", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(raw["argusConfig"], 1);
        assert_eq!(raw["appVersion"], "0.8.0");
        assert_eq!(raw["exportedAt"], "2026-12-10T12:00:00+08:00");

        let exported_settings = raw["settings"].as_object().unwrap();
        assert_eq!(exported_settings.len(), 2);
        assert_eq!(exported_settings["theme"], "dark");
        assert_eq!(exported_settings["closeToTray"], false);
        for key in [
            "languagePlugin",
            "onboarding",
            "seenVersion",
            "historyDir",
            "hardwareAcceleration",
            "graphicsAdapter",
            "kernelSensors",
            "sensorSetupPending",
            "powerCalibration",
            "aiAccess",
            "desktopMonitor",
            "language",
            "trayVisible",
        ] {
            assert!(
                !exported_settings.contains_key(key),
                "unexpected key `{key}` in exported settings"
            );
        }

        // When other desktopMonitor options differ from default, they export
        // while `position` is still omitted.
        settings.desktop_monitor.enabled = true;
        settings.desktop_monitor.opacity = 80;
        let bytes = export(&settings, &prefs, "0.8.0", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(raw["settings"]["desktopMonitor"]["enabled"], true);
        assert_eq!(raw["settings"]["desktopMonitor"]["opacity"], 80);
        assert!(raw["settings"]["desktopMonitor"].get("position").is_none());
    }

    #[test]
    fn import_merge_preserves_local_only_settings_and_resets_omitted_fields_to_default() {
        let mut local = custom_local_settings();
        // Local non-excluded settings that are omitted from the imported file
        // must revert to defaults rather than linger.
        local.close_to_tray = false;
        local.tray_icon = TrayIcon::Runner;
        local.update_channel = UpdateChannel::Beta;
        local.desktop_monitor.enabled = true;
        local.desktop_monitor.opacity = 70;

        // Crafted file includes every local-only field with conflicting values
        // to prove import ignores them, plus a subset of transferable settings.
        let file = json!({
            "argusConfig": 1,
            "appVersion": "0.9.0",
            "exportedAt": "2026-11-01T09:30:00+00:00",
            "settings": {
                "theme": "light",
                "onboarding": 99,
                "seenVersion": "9.9.9",
                "historyDir": r"C:\OtherMachine\History",
                "hardwareAcceleration": true,
                "graphicsAdapter": "auto",
                "kernelSensors": false,
                "powerCalibration": 0.5,
                "aiAccess": false,
                "desktopMonitor": {
                    "layout": "strip",
                    "position": [500, 600]
                },
                "unknownFutureSetting": "ignored"
            },
            "preferences": {
                "navPosition": "top"
            }
        });
        let imported = parse(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(imported.app_version.as_deref(), Some("0.9.0"));
        assert!(imported.exported_at.is_some());

        let merged = merge_settings(&imported.settings, &local);
        // Transferable setting present in file:
        assert_eq!(merged.theme, Theme::Light);
        assert_eq!(merged.desktop_monitor.layout, DeskLayout::Strip);
        // Transferable settings omitted from file revert to defaults:
        assert!(merged.close_to_tray);
        assert_eq!(merged.tray_icon, TrayIcon::default());
        assert_eq!(merged.update_channel, UpdateChannel::default());
        assert!(!merged.desktop_monitor.enabled);
        assert_eq!(merged.desktop_monitor.opacity, 100);
        // Local-only settings keep the machine's current values:
        assert_eq!(merged.onboarding, local.onboarding);
        assert_eq!(merged.seen_version, local.seen_version);
        assert_eq!(merged.history_dir, local.history_dir);
        assert_eq!(merged.hardware_acceleration, local.hardware_acceleration);
        assert_eq!(merged.graphics_adapter, local.graphics_adapter);
        assert_eq!(merged.kernel_sensors, local.kernel_sensors);
        assert_eq!(merged.sensor_setup_pending, local.sensor_setup_pending);
        assert_eq!(merged.power_calibration, local.power_calibration);
        assert_eq!(merged.ai_access, local.ai_access);
        assert_eq!(
            merged.desktop_monitor.position,
            local.desktop_monitor.position
        );
    }

    #[test]
    fn programs_learned_from_history_stay_on_this_computer() {
        let learned = json!({
            "apps": ["contoso.exe"],
            "windows": [],
            "x86": ["legacy.exe"],
            "invalid": ["tampered.exe"],
            "unsigned": ["homebrew.exe"],
        });
        let prefs = BTreeMap::from([
            ("navPosition".into(), json!("top")),
            (HISTORY_KINDS.into(), learned.clone()),
        ]);
        let bytes = export(&Settings::default(), &prefs, "0.9.2", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(raw["preferences"]["navPosition"], "top");
        assert!(raw["preferences"].get(HISTORY_KINDS).is_none());
        for name in ["contoso", "legacy", "tampered", "homebrew"] {
            assert!(!String::from_utf8_lossy(&bytes).contains(name), "{name}");
        }

        // A file that carries them anyway (another build, or edited) does
        // not replace what this computer learned, nor fills it in.
        let other = json!({"apps": ["fabrikam.exe"], "unsigned": ["fabrikam.exe"]});
        let file = json!({
            "argusConfig": 1,
            "settings": {},
            "preferences": { "navPosition": "left", HISTORY_KINDS: other },
        });
        let imported = parse(&serde_json::to_vec(&file).unwrap()).unwrap();
        let merged = merge_preferences(&imported.preferences, &prefs);
        assert_eq!(merged["navPosition"], "left");
        assert_eq!(merged[HISTORY_KINDS], learned);
        let merged = merge_preferences(&imported.preferences, &BTreeMap::new());
        assert!(!merged.contains_key(HISTORY_KINDS));
        assert_eq!(merged["navPosition"], "left");
    }

    #[test]
    fn rejects_missing_non_positive_integer_or_newer_format_version() {
        for not_config in [
            json!({}),
            json!({"settings": {}, "preferences": {}}),
            json!({"argusConfig": 0, "settings": {}, "preferences": {}}),
            json!({"argusConfig": -1, "settings": {}, "preferences": {}}),
            json!({"argusConfig": 1.5, "settings": {}, "preferences": {}}),
            json!({"argusConfig": "1", "settings": {}, "preferences": {}}),
            json!({"argusConfig": true, "settings": {}, "preferences": {}}),
            json!({"argusConfig": null, "settings": {}, "preferences": {}}),
            json!([1, 2, 3]),
        ] {
            let err = parse(&serde_json::to_vec(&not_config).unwrap()).unwrap_err();
            assert_eq!(err, TransferError::NotArgusConfig, "{not_config}");
        }

        for newer in [2u64, 3, 999, u64::MAX] {
            let payload = json!({
                "argusConfig": newer,
                "settings": {},
                "preferences": {},
            });
            assert_eq!(
                parse(&serde_json::to_vec(&payload).unwrap()).unwrap_err(),
                TransferError::NewerVersion { version: newer }
            );
        }
    }

    #[test]
    fn rejects_files_larger_than_4_mib() {
        let oversized = vec![b' '; (MAX_BYTES + 1) as usize];
        assert_eq!(parse(&oversized).unwrap_err(), TransferError::TooLarge);

        let dir = test_scratch("size");
        let path = dir.join("huge.json");
        std::fs::write(&path, &oversized).unwrap();
        assert_eq!(read_file(&path).unwrap_err(), TransferError::TooLarge);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_corrupt_json_and_non_object_sections() {
        // Not JSON at all: some other file, unless it names itself a configuration.
        for other in [
            b"".as_slice(),
            b"{broken".as_slice(),
            b"\x89PNG\r\n".as_slice(),
        ] {
            assert_eq!(parse(other).unwrap_err(), TransferError::NotArgusConfig);
        }
        for bad in [
            br#"{"argusConfig": 1, "settings": {"#.as_slice(),
            br#"{"argusConfig": 1}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": null}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": []}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": "side"}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": 42}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": [], "preferences": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": null, "preferences": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "appVersion": 123, "settings": {}, "preferences": {}}"#
                .as_slice(),
            br#"{"argusConfig": 1, "exportedAt": [], "settings": {}, "preferences": {}}"#
                .as_slice(),
        ] {
            assert_eq!(
                parse(bad).unwrap_err(),
                TransferError::Corrupt,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn drops_invalid_preference_keys_and_keeps_valid_ones() {
        let too_long = "k".repeat(1025);
        let max_valid = "k".repeat(1024);
        let payload = json!({
            "argusConfig": 1,
            "settings": {},
            "preferences": {
                "": "empty",
                too_long: "oversized",
                max_valid.clone(): "kept",
                "migrations": 1,
                "processColumns": { "selected": ["name", "pid"] }
            }
        });
        let imported = parse(&serde_json::to_vec(&payload).unwrap()).unwrap();
        assert!(!imported.preferences.contains_key(""));
        assert_eq!(imported.preferences.len(), 3);
        assert_eq!(imported.preferences[&max_valid], "kept");
        assert_eq!(imported.preferences["migrations"], 1);
        assert_eq!(
            imported.preferences["processColumns"]["selected"],
            json!(["name", "pid"])
        );
    }

    #[test]
    fn round_trip_preserves_transferable_settings_and_preferences() {
        let mut source = custom_local_settings();
        source.language = Language::Locale(Locale::JaJp);
        source.theme = Theme::Dark;
        source.close_to_tray = false;
        source.tray_visible = false;
        source.tray_icon = TrayIcon::Share;
        source.minimized_interval = 10_000;
        source.tray_interval = 30_000;
        source.hotkey = "Ctrl+Shift+KeyM".into();
        source.hotkey_enabled = false;
        source.history = false;
        source.history_keep_days = Some(14);
        source.history_processes = 40;
        source.update_check = false;
        source.update_channel = UpdateChannel::Beta;
        source.whats_new = false;
        source.desktop_monitor.enabled = true;
        source.desktop_monitor.style = DeskStyle::Curves;
        source.desktop_monitor.metrics = vec![Reading::from(Metric::Cpu)];
        source.taskbar_monitor.enabled = true;
        source.taskbar_monitor.size = TaskbarSize::Large;
        source.taskbar_monitor.rows = 1;
        source.rules.push(ProcessRule {
            id: "rule-1".into(),
            name: "contoso.exe".into(),
            priority: Some(argus_core::actions::Priority::BelowNormal),
            efficiency: Some(true),
            enabled: true,
            io_priority: Some(argus_core::actions::IoPriority::Low),
            memory_priority: Some(argus_core::actions::MemoryPriority::Medium),
            cores: Some(argus_core::rules::RuleCores {
                affinity: true,
                choice: argus_core::rules::CoreChoice::Efficient,
            }),
        });

        let preferences = BTreeMap::from([
            ("migrations".into(), json!(1)),
            ("navPosition".into(), json!("top")),
            ("fontSize".into(), json!(15)),
            ("uiScale".into(), json!(115)),
            (
                "tableSort.processes".into(),
                json!({"key": "cpu", "desc": true}),
            ),
        ]);

        let dir = test_scratch("rt");
        let path = dir.join("config.json");

        let bytes = export(&source, &preferences, "0.8.0", sample_time()).unwrap();
        write_file(&path, &bytes).unwrap();
        let imported = read_file(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(imported.app_version.as_deref(), Some("0.8.0"));
        assert_eq!(imported.exported_at, Some(sample_time()));
        assert_eq!(imported.preferences, preferences);

        let destination_local = Settings {
            onboarding: 1,
            seen_version: "0.8.1".into(),
            history_dir: Some(PathBuf::from(r"E:\DestMachine\History")),
            hardware_acceleration: true,
            graphics_adapter: GraphicsAdapter::Auto,
            kernel_sensors: false,
            ai_access: false,
            ..Settings::default()
        };
        let merged = merge_settings(&imported.settings, &destination_local);

        // Re-exporting from the destination produces identical transferable JSON.
        let reexported = export(&merged, &imported.preferences, "0.8.0", sample_time()).unwrap();
        assert_eq!(reexported, bytes);
    }
}

/// A configuration file someone was sent, and the settings file itself: both
/// are read with the same types and brought up to date the same way.
#[cfg(test)]
mod fuzz {
    use super::*;

    #[test]
    fn fuzz_settings_files() {
        let now = OffsetDateTime::from_unix_timestamp(1_796_365_925).unwrap();
        let mut whole = serde_json::to_value(Settings::default()).unwrap();
        // The keys of what is off by default, too.
        whole["disabledValue"] = Value::Null;
        let mut preferences = Preferences::new();
        preferences.insert(
            "processes.columns".into(),
            serde_json::json!(["cpu", "memory"]),
        );
        preferences.insert("page".into(), "history".into());
        let bundle = |settings: &Value| {
            serde_json::to_vec(&serde_json::json!({
                "argusConfig": 1, "appVersion": "0.9.0", "exportedAt": "2026-12-10T12:00:00+08:00",
                "settings": settings, "preferences": preferences,
            }))
            .unwrap()
        };
        argus_fuzz::Fuzz::new(
            "app-settings",
            [
                export(&Settings::default(), &preferences, "0.9.0", now).unwrap(),
                bundle(&whole),
                serde_json::to_vec(&whole).unwrap(),
            ],
        )
        .json()
        .words(&[
            "null",
            "true",
            "-1",
            "1e308",
            "4294967295",
            "\"\"",
            "[]",
            "{}",
        ])
        .run(|input| {
            let settings = match parse(input) {
                Ok(read) => Some(read.settings),
                Err(_) => serde_json::from_slice::<Settings>(input).ok().map(|mut s| {
                    s.migrate();
                    s
                }),
            };
            let Some(settings) = settings else {
                return;
            };
            // What is read once is written and read the same from then on.
            let saved = export(&settings, &Preferences::new(), "0.9.0", now).unwrap();
            let again =
                parse(&saved).unwrap_or_else(|e| panic!("what was exported is refused: {e:?}"));
            let twice = export(&again.settings, &Preferences::new(), "0.9.0", now).unwrap();
            let once: Value = serde_json::from_slice(&saved).unwrap();
            let twice: Value = serde_json::from_slice(&twice).unwrap();
            assert_eq!(
                once["settings"], twice["settings"],
                "settings change each time they are read"
            );
        });
    }
}
