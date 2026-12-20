//! Detection and argument construction for an optionally installed
//! Wireshark/tshark.
//!
//! Argus does not bundle Wireshark or Npcap and never downloads them. This
//! module only locates an existing installation (read-only registry/PATH/
//! common-directory probes) and builds fixed argument vectors. Display
//! filters are derived from typed five-tuple values, never from free-form
//! user text, so callers can pass them as discrete process arguments.

use crate::apps::{list_installed_apps, split_command_line};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// A detected external Wireshark installation. Every field is optional so a
/// partial layout (for example only `tshark.exe` on PATH) still reports what
/// is actually usable.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WiresharkInstall {
    /// Absolute path to `Wireshark.exe`, when usable.
    pub wireshark_exe: Option<String>,
    /// Absolute path to `tshark.exe`, when usable.
    pub tshark_exe: Option<String>,
    /// Display version from the uninstall entry, when available.
    pub version: Option<String>,
    /// `registry-uninstall`, `path` or `common-dir`.
    pub source: String,
}

impl WiresharkInstall {
    /// The GUI can be offered when the Wireshark frontend exists.
    pub fn gui_available(&self) -> bool {
        self.wireshark_exe.is_some()
    }

    /// Headless statistics are possible when tshark exists.
    pub fn tshark_available(&self) -> bool {
        self.tshark_exe.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RegistryHint {
    dir: Option<PathBuf>,
    version: Option<String>,
}

fn is_wireshark_display_name(name: &str) -> bool {
    name.trim().to_ascii_lowercase().contains("wireshark")
}

/// The uninstaller of the official package lives in the install root, so its
/// executable's parent directory is the candidate install directory. MSI
/// entries whose command is `MsiExec.exe /X{...}` yield no directory and are
/// handled by the PATH/common-directory fallbacks.
fn dir_from_uninstall_command(command: &str) -> Option<PathBuf> {
    let (program, _) = split_command_line(command);
    if program.is_empty() {
        return None;
    }
    let path = Path::new(&program);
    // Only an absolute uninstaller path can identify the install root; bare
    // names such as `MsiExec.exe /X{...}` resolve through PATH and carry no
    // directory.
    if !path.is_absolute() {
        return None;
    }
    path.parent().map(Path::to_path_buf)
}

fn registry_hint() -> Option<RegistryHint> {
    let app = list_installed_apps()
        .into_iter()
        .find(|app| is_wireshark_display_name(&app.name))?;
    let dir = dir_from_uninstall_command(&app.uninstall_string)
        .or_else(|| dir_from_uninstall_command(&app.quiet_uninstall_string));
    let version = Some(app.version.trim().to_owned()).filter(|v| !v.is_empty());
    Some(RegistryHint { dir, version })
}

fn path_entries() -> Vec<PathBuf> {
    match std::env::var_os("PATH") {
        Some(path) => std::env::split_paths(&path).collect(),
        None => Vec::new(),
    }
}

fn exe_suffix() -> &'static str {
    if cfg!(windows) { ".exe" } else { "" }
}

fn find_executable(entries: &[PathBuf], name: &str) -> Option<PathBuf> {
    let file_name = format!("{name}{}", exe_suffix());
    entries
        .iter()
        .map(|dir| dir.join(&file_name))
        .find(|candidate| candidate.is_file())
}

/// Conventional per-machine and per-user install roots checked after PATH.
fn common_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            let Some(base) = std::env::var_os(key) else {
                continue;
            };
            let mut dir = PathBuf::from(base);
            if key == "LOCALAPPDATA" {
                dir.push("Programs");
            }
            dir.push("Wireshark");
            dirs.push(dir);
        }
    } else {
        dirs.push(PathBuf::from("/usr/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

fn path_string(path: Option<PathBuf>) -> Option<String> {
    path.map(|p| p.to_string_lossy().into_owned())
}

/// Pure selection policy separated from process/environment probes so the
/// precedence and merging can be unit tested with a fake filesystem check.
fn assemble(
    hint: Option<RegistryHint>,
    path_wireshark: Option<PathBuf>,
    path_tshark: Option<PathBuf>,
    common: &[PathBuf],
    is_file: impl Fn(&Path) -> bool,
) -> Option<WiresharkInstall> {
    let hint_version = hint.as_ref().and_then(|h| h.version.clone());
    if let Some(hint) = &hint
        && let Some(dir) = &hint.dir
    {
        let ws = dir.join(format!("Wireshark{}", exe_suffix()));
        let ts = dir.join(format!("tshark{}", exe_suffix()));
        if is_file(&ws) || is_file(&ts) {
            return Some(WiresharkInstall {
                wireshark_exe: if is_file(&ws) {
                    path_string(Some(ws))
                } else {
                    path_string(path_wireshark)
                },
                tshark_exe: if is_file(&ts) {
                    path_string(Some(ts))
                } else {
                    path_string(path_tshark)
                },
                version: hint.version.clone(),
                source: "registry-uninstall".to_owned(),
            });
        }
    }

    if path_wireshark.is_some() || path_tshark.is_some() {
        return Some(WiresharkInstall {
            wireshark_exe: path_string(path_wireshark),
            tshark_exe: path_string(path_tshark),
            version: hint_version,
            source: "path".to_owned(),
        });
    }

    for dir in common {
        let ws = dir.join(format!("Wireshark{}", exe_suffix()));
        let ts = dir.join(format!("tshark{}", exe_suffix()));
        if is_file(&ws) || is_file(&ts) {
            return Some(WiresharkInstall {
                wireshark_exe: if is_file(&ws) {
                    path_string(Some(ws))
                } else {
                    None
                },
                tshark_exe: if is_file(&ts) {
                    path_string(Some(ts))
                } else {
                    None
                },
                version: hint_version,
                source: "common-dir".to_owned(),
            });
        }
    }
    None
}

/// Reads the three uninstall hives (through [`list_installed_apps`]), PATH and
/// conventional install directories. Never spawns the detected binaries.
pub fn detect_wireshark() -> Option<WiresharkInstall> {
    let entries = path_entries();
    let path_wireshark = find_executable(&entries, "Wireshark");
    let path_tshark = find_executable(&entries, "tshark");
    let hint = registry_hint();
    assemble(
        hint,
        path_wireshark,
        path_tshark,
        &common_dirs(),
        Path::is_file,
    )
}

/// Builds a Wireshark display filter for one normalized five-tuple flow.
///
/// The filter is direction-agnostic on purpose: it matches both directions of
/// the same conversation because the ETW flow key fixes the local endpoint but
/// observed packets travel both ways. Address and port values are typed, so
/// the resulting text cannot inject extra filter clauses.
pub fn display_filter(
    proto: u8,
    local_ip: &IpAddr,
    local_port: u16,
    remote_ip: &IpAddr,
    remote_port: u16,
) -> Option<String> {
    let proto_name = match proto {
        6 => "tcp",
        17 => "udp",
        _ => return None,
    };
    let addr_field = |ip: &IpAddr| match ip {
        IpAddr::V4(_) => "ip.addr",
        IpAddr::V6(_) => "ipv6.addr",
    };
    Some(format!(
        "({local_field} == {local_ip} && {proto_name}.port == {local_port} && \
         {remote_field} == {remote_ip} && {proto_name}.port == {remote_port})",
        local_field = addr_field(local_ip),
        remote_field = addr_field(remote_ip),
    ))
}

/// Fixed GUI argv: optionally open one capture file and apply a display
/// filter (`-Y`). Returns the argument tail without the executable path.
pub fn gui_args(file: Option<&Path>, filter: Option<&str>) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(file) = file {
        args.push(file.to_string_lossy().into_owned());
    }
    if let Some(filter) = filter {
        let filter = filter.trim();
        if !filter.is_empty() {
            args.push("-Y".to_owned());
            args.push(filter.to_owned());
        }
    }
    args
}

/// Fixed tshark argv for read-only conversation/protocol-hierarchy stats.
pub fn tshark_stats_args(file: &Path) -> Vec<String> {
    vec![
        "-r".to_owned(),
        file.to_string_lossy().into_owned(),
        "-q".to_owned(),
        "-z".to_owned(),
        "conv,tcp".to_owned(),
        "-z".to_owned(),
        "conv,udp".to_owned(),
        "-z".to_owned(),
        "io,phs".to_owned(),
    ]
}

/// One parsed row of `tshark -q -z conv,...` output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TsharkConversation {
    pub protocol: String,
    pub endpoint_a: String,
    pub endpoint_b: String,
    pub frames: u64,
    pub bytes: u64,
}

/// Parses the space-aligned conversation tables tshark prints with
/// `-z conv,tcp/udp`. Only lines containing the `<->` endpoint separator are
/// interpreted; the protocol is inherited from the nearest
/// `TCP/UDP Conversations` heading.
pub fn parse_tshark_conversations(text: &str) -> Vec<TsharkConversation> {
    let mut protocol = String::new();
    let mut rows = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.ends_with("Conversations")
            && let Some(heading) = trimmed.split_whitespace().next()
        {
            protocol = heading.trim_end_matches(':').to_ascii_uppercase();
        }
        let Some(separator) = line.find("<->") else {
            continue;
        };
        let left: Vec<&str> = line[..separator].split_whitespace().collect();
        let right: Vec<&str> = line[separator + 3..].split_whitespace().collect();
        let (Some(endpoint_a), Some(endpoint_b)) = (left.last(), right.first()) else {
            continue;
        };
        let numbers: Vec<u64> = right
            .iter()
            .skip(1)
            .filter_map(|token| token.replace(',', "").parse().ok())
            .collect();
        let (Some(&frames), Some(&bytes)) = (numbers.first(), numbers.get(1)) else {
            continue;
        };
        rows.push(TsharkConversation {
            protocol: protocol.clone(),
            endpoint_a: (*endpoint_a).to_owned(),
            endpoint_b: (*endpoint_b).to_owned(),
            frames,
            bytes,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn hint(dir: &str, version: Option<&str>) -> Option<RegistryHint> {
        Some(RegistryHint {
            dir: Some(PathBuf::from(dir)),
            version: version.map(str::to_owned),
        })
    }

    #[test]
    fn name_matches_official_display_names() {
        assert!(is_wireshark_display_name("Wireshark"));
        assert!(is_wireshark_display_name("Wireshark 4.4.6 (x64)"));
        assert!(is_wireshark_display_name("wireshark 3.6.0"));
        assert!(!is_wireshark_display_name("Npcap"));
        assert!(!is_wireshark_display_name("Contoso Packet Viewer"));
    }

    #[test]
    fn uninstall_command_yields_install_root() {
        assert_eq!(
            dir_from_uninstall_command(
                r#""C:\Program Files\Wireshark\uninstall-wireshark.exe" /S"#
            )
            .unwrap(),
            PathBuf::from(r"C:\Program Files\Wireshark")
        );
        assert_eq!(
            dir_from_uninstall_command(r"C:\Tools\Wireshark\uninstall.exe").unwrap(),
            PathBuf::from(r"C:\Tools\Wireshark")
        );
        assert!(dir_from_uninstall_command("MsiExec.exe /X{1234}").is_none());
    }

    #[test]
    fn assemble_prefers_registry_directory_and_merges_path_tshark() {
        let root = PathBuf::from(r"C:\Program Files\Wireshark");
        let ws = root.join("Wireshark.exe");
        let ts = root.join("tshark.exe");
        let existing = |p: &Path| p == ws || p == ts;
        let install = assemble(
            hint(r"C:\Program Files\Wireshark", Some("4.4.6")),
            None,
            Some(PathBuf::from(r"C:\Windows\System32\tshark.exe")),
            &[],
            existing,
        )
        .expect("registry install");
        assert_eq!(install.source, "registry-uninstall");
        assert_eq!(install.version.as_deref(), Some("4.4.6"));
        assert_eq!(
            install.wireshark_exe.as_deref(),
            Some(r"C:\Program Files\Wireshark\Wireshark.exe")
        );
        assert_eq!(
            install.tshark_exe.as_deref(),
            Some(r"C:\Program Files\Wireshark\tshark.exe")
        );
    }

    #[test]
    fn assemble_falls_back_to_path_then_common_dirs() {
        let path_only = assemble(
            None,
            Some(PathBuf::from(r"D:\bin\Wireshark.exe")),
            Some(PathBuf::from(r"D:\bin\tshark.exe")),
            &[],
            |_| false,
        )
        .unwrap();
        assert_eq!(path_only.source, "path");
        assert!(path_only.gui_available() && path_only.tshark_available());

        let common = vec![PathBuf::from(r"C:\Program Files\Wireshark")];
        let install = assemble(None, None, None, &common, |p| {
            p.file_name().is_some_and(|n| n == "tshark.exe")
        })
        .unwrap();
        assert_eq!(install.source, "common-dir");
        assert!(install.wireshark_exe.is_none());
        assert!(install.tshark_available());

        assert!(assemble(None, None, None, &common, |_| false).is_none());
    }

    #[test]
    fn filter_covers_both_address_families_and_protocols() {
        let v4 = display_filter(
            6,
            &"192.0.2.3".parse().unwrap(),
            51654,
            &"198.51.100.144".parse().unwrap(),
            443,
        )
        .unwrap();
        assert_eq!(
            v4,
            "(ip.addr == 192.0.2.3 && tcp.port == 51654 && ip.addr == 198.51.100.144 && tcp.port == 443)"
        );
        let v6 = display_filter(
            17,
            &"2001:db8::1".parse().unwrap(),
            5353,
            &"fe80::2".parse().unwrap(),
            53,
        )
        .unwrap();
        assert!(v6.contains("ipv6.addr == 2001:db8::1"));
        assert!(v6.contains("udp.port == 5353"));
        assert!(
            display_filter(
                1,
                &"127.0.0.1".parse().unwrap(),
                0,
                &"127.0.0.1".parse().unwrap(),
                0
            )
            .is_none()
        );
    }

    #[test]
    fn gui_args_order_file_then_display_filter() {
        let args = gui_args(Some(Path::new(r"C:\cap\a.pcapng")), Some("tcp.port == 443"));
        assert_eq!(args, vec![r"C:\cap\a.pcapng", "-Y", "tcp.port == 443"]);
        let no_filter = gui_args(Some(Path::new("a.pcap")), Some("  "));
        assert_eq!(no_filter, vec!["a.pcap"]);
        assert!(gui_args(None, None).is_empty());
    }

    #[test]
    fn tshark_args_use_fixed_read_only_stat_set() {
        let args = tshark_stats_args(Path::new("c.pcapng"));
        assert_eq!(
            args,
            vec![
                "-r", "c.pcapng", "-q", "-z", "conv,tcp", "-z", "conv,udp", "-z", "io,phs"
            ]
        );
    }

    #[test]
    fn parses_real_style_tshark_conversation_output() {
        let text = "\
================================================================================
TCP Conversations
Filter:<No Filter>
                                               |       Frames       |       Bytes        |
192.0.2.3:51654           <-> 198.51.100.144:443                 39             5120
192.0.2.3:60159           <-> 127.0.0.1:47823                  12            414400
================================================================================
UDP Conversations
                                               |       Frames       |       Bytes        |
192.0.2.3:60195           <-> 192.0.2.1:53                     4              312
================================================================================
";
        let rows = parse_tshark_conversations(text);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].protocol, "TCP");
        assert_eq!(rows[0].endpoint_a, "192.0.2.3:51654");
        assert_eq!(rows[0].endpoint_b, "198.51.100.144:443");
        assert_eq!(rows[0].frames, 39);
        assert_eq!(rows[0].bytes, 5120);
        assert_eq!(rows[2].protocol, "UDP");
        assert_eq!(rows[2].frames, 4);
        assert_eq!(rows[2].bytes, 312);
    }
}
