//! Pure command construction and retention planning for the built-in
//! `pktmon` capturer.
//!
//! Actually starting a capture needs administrator rights and is performed by
//! the privileged service/host layer (or explicitly in a disposable VM). This
//! module never spawns `pktmon`; it only builds the fixed argument vectors
//! verified against Windows 11 `pktmon start help` / `pktmon etl2pcap help`
//! and prunes Argus-owned capture files.

use std::path::{Path, PathBuf};

/// Fixed capture configuration. Full packets are requested so the resulting
/// pcapng supports real inspection; the ETL is bounded by size and uses
/// circular logging to avoid filling disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PktmonStartSpec {
    pub etl_path: PathBuf,
    /// Maximum ETL size in MB (`--file-size`).
    pub max_file_mb: u32,
    /// Bytes captured per packet; 0 records whole packets (`--pkt-size 0`).
    pub packet_bytes: u32,
}

/// `pktmon start --capture --comp nics --type all ...`
pub fn start_args(spec: &PktmonStartSpec) -> Vec<String> {
    vec![
        "start".to_owned(),
        "--capture".to_owned(),
        "--comp".to_owned(),
        "nics".to_owned(),
        "--type".to_owned(),
        "all".to_owned(),
        "--pkt-size".to_owned(),
        spec.packet_bytes.to_string(),
        "--file-name".to_owned(),
        spec.etl_path.to_string_lossy().into_owned(),
        "--file-size".to_owned(),
        spec.max_file_mb.to_string(),
        "--log-mode".to_owned(),
        "circular".to_owned(),
    ]
}

/// `pktmon stop`
pub fn stop_args() -> Vec<String> {
    vec!["stop".to_owned()]
}

/// `pktmon etl2pcap <etl> --out <pcapng>` (alias `e2p`).
pub fn etl2pcap_args(etl_path: &Path, pcapng_path: &Path) -> Vec<String> {
    vec![
        "etl2pcap".to_owned(),
        etl_path.to_string_lossy().into_owned(),
        "--out".to_owned(),
        pcapng_path.to_string_lossy().into_owned(),
    ]
}

/// Argus-owned capture file stem; the extension is added by the caller.
pub fn capture_stem(unix_ms: i64) -> String {
    format!("argus-capture-{unix_ms}")
}

/// Metadata used by retention planning, kept free of filesystem types for
/// deterministic unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureFileInfo {
    pub path: PathBuf,
    /// Last modification as Unix seconds.
    pub modified_secs: u64,
    pub len: u64,
}

/// Plans which capture files to remove.
///
/// Newest `keep_newest` files are candidates and survive only while their
/// total size stays within `max_total_bytes`; when the budget is exceeded the
/// oldest candidates are removed first. Files outside the newest set are
/// always removed. The caller is expected to restrict scanning to Argus-owned
/// `argus-capture-*` files so unrelated captures are never touched.
pub fn plan_prune(
    files: &mut [CaptureFileInfo],
    keep_newest: usize,
    max_total_bytes: u64,
) -> Vec<PathBuf> {
    files.sort_by(|a, b| {
        b.modified_secs
            .cmp(&a.modified_secs)
            .then_with(|| b.path.cmp(&a.path))
    });
    let (kept, expired) = files.split_at(keep_newest.min(files.len()));
    let mut remove: Vec<PathBuf> = expired.iter().map(|f| f.path.clone()).collect();

    let mut total: u64 = kept.iter().map(|f| f.len).sum();
    // `kept` is newest-first; walk from its tail (oldest of the kept set).
    for file in kept.iter().rev() {
        if total <= max_total_bytes {
            break;
        }
        total = total.saturating_sub(file.len);
        remove.push(file.path.clone());
    }
    remove
}

/// Lists Argus-owned capture artifacts (`.etl`, `.pcap`, `.pcapng`) in a
/// directory. Missing directories yield an empty list.
pub fn list_capture_files(dir: &Path) -> std::io::Result<Vec<CaptureFileInfo>> {
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let owned_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.starts_with("argus-capture-"));
        let capture_ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                matches!(ext.to_ascii_lowercase().as_str(), "etl" | "pcap" | "pcapng")
            });
        if !owned_name || !capture_ext {
            continue;
        }
        let metadata = entry.metadata()?;
        let modified_secs = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        files.push(CaptureFileInfo {
            path,
            modified_secs,
            len: metadata.len(),
        });
    }
    Ok(files)
}

/// Applies [`plan_prune`] and deletes the selected files. Returns the paths
/// actually removed; deletion errors on individual files are skipped so one
/// locked ETL does not block cleanup of the rest.
pub fn prune_capture_dir(
    dir: &Path,
    keep_newest: usize,
    max_total_bytes: u64,
) -> std::io::Result<Vec<PathBuf>> {
    let mut files = list_capture_files(dir)?;
    let planned = plan_prune(&mut files, keep_newest, max_total_bytes);
    let mut removed = Vec::new();
    for path in planned {
        if std::fs::remove_file(&path).is_ok() {
            removed.push(path);
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, modified_secs: u64, len: u64) -> CaptureFileInfo {
        CaptureFileInfo {
            path: PathBuf::from(name),
            modified_secs,
            len,
        }
    }

    #[test]
    fn start_args_match_verified_pktmon_syntax() {
        let spec = PktmonStartSpec {
            etl_path: PathBuf::from(r"C:\cap\argus-capture-1.etl"),
            max_file_mb: 256,
            packet_bytes: 0,
        };
        assert_eq!(
            start_args(&spec),
            vec![
                "start",
                "--capture",
                "--comp",
                "nics",
                "--type",
                "all",
                "--pkt-size",
                "0",
                "--file-name",
                r"C:\cap\argus-capture-1.etl",
                "--file-size",
                "256",
                "--log-mode",
                "circular"
            ]
        );
        assert_eq!(stop_args(), vec!["stop"]);
        assert_eq!(
            etl2pcap_args(Path::new("a.etl"), Path::new("a.pcapng")),
            vec!["etl2pcap", "a.etl", "--out", "a.pcapng"]
        );
        assert_eq!(
            capture_stem(1_700_000_000_000),
            "argus-capture-1700000000000"
        );
    }

    #[test]
    fn prune_keeps_newest_count_and_enforces_size_budget() {
        let mut files = vec![
            file("old-big.pcapng", 1, 100),
            file("new-a.pcapng", 3, 60),
            file("mid.pcapng", 2, 60),
            file("new-b.pcapng", 4, 40),
        ];
        // Keep newest 2 by count (new-b 40, new-a 60); budget 100 fits both.
        let remove = plan_prune(&mut files, 2, 100);
        assert!(remove.iter().any(|p| p.ends_with("old-big.pcapng")));
        assert!(remove.iter().any(|p| p.ends_with("mid.pcapng")));
        assert_eq!(remove.len(), 2);

        // Budget 50: among the kept set, oldest (new-a 60) is removed first.
        let mut files = vec![
            file("old-big.pcapng", 1, 100),
            file("new-a.pcapng", 3, 60),
            file("new-b.pcapng", 4, 40),
        ];
        let remove = plan_prune(&mut files, 2, 50);
        assert!(remove.iter().any(|p| p.ends_with("new-a.pcapng")));
        assert!(remove.iter().any(|p| p.ends_with("old-big.pcapng")));
        assert!(!remove.iter().any(|p| p.ends_with("new-b.pcapng")));
    }

    #[test]
    fn prune_with_zero_keep_removes_everything() {
        let mut files = vec![file("a.etl", 1, 10), file("b.pcapng", 2, 10)];
        assert_eq!(plan_prune(&mut files, 0, u64::MAX).len(), 2);
    }
}
