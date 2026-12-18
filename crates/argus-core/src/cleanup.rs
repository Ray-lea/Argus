//! Bounded, whitelist-only cleanup of low-risk temporary files and usage
//! traces. Scanning never deletes anything; applying deletes only the
//! selected whitelisted categories, skips files that are in use or denied,
//! and never follows links out of a category root.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How much the user stands to lose from a category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupRisk {
    #[default]
    Low,
    Medium,
}

/// One cleanup category with what a scan found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CleanupCategory {
    pub id: String,
    pub title_key: String,
    pub bytes: u64,
    pub item_count: u64,
    pub risk: CleanupRisk,
    /// Deleting this category needs administrator rights.
    pub needs_admin: bool,
}

/// What applying a cleanup deleted and skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CleanupResult {
    pub freed_bytes: u64,
    pub removed_count: u64,
    pub skipped_count: u64,
    pub categories: Vec<String>,
}

#[derive(Clone, Copy)]
enum CategoryKind {
    UserTemp,
    WindowsTemp,
    RecycleBin,
    Recent,
    Thumbnails,
    UpdateCache,
}

struct CategorySpec {
    id: &'static str,
    title_key: &'static str,
    risk: CleanupRisk,
    needs_admin: bool,
    kind: CategoryKind,
}

const CATEGORIES: &[CategorySpec] = &[
    CategorySpec {
        id: "userTemp",
        title_key: "hardware.cleanup.category.userTemp",
        risk: CleanupRisk::Low,
        needs_admin: false,
        kind: CategoryKind::UserTemp,
    },
    CategorySpec {
        id: "windowsTemp",
        title_key: "hardware.cleanup.category.windowsTemp",
        risk: CleanupRisk::Low,
        needs_admin: true,
        kind: CategoryKind::WindowsTemp,
    },
    CategorySpec {
        id: "recycleBin",
        title_key: "hardware.cleanup.category.recycleBin",
        risk: CleanupRisk::Medium,
        needs_admin: false,
        kind: CategoryKind::RecycleBin,
    },
    CategorySpec {
        id: "recent",
        title_key: "hardware.cleanup.category.recent",
        risk: CleanupRisk::Low,
        needs_admin: false,
        kind: CategoryKind::Recent,
    },
    CategorySpec {
        id: "thumbnails",
        title_key: "hardware.cleanup.category.thumbnails",
        risk: CleanupRisk::Low,
        needs_admin: false,
        kind: CategoryKind::Thumbnails,
    },
    CategorySpec {
        id: "updateCache",
        title_key: "hardware.cleanup.category.updateCache",
        risk: CleanupRisk::Low,
        needs_admin: true,
        kind: CategoryKind::UpdateCache,
    },
];

/// Upper bound on entries visited per category, so a huge temporary folder
/// cannot stall the scan.
const MAX_ENTRIES: u64 = 200_000;
const MAX_DEPTH: usize = 32;

/// Whether `id` names a cleanup category this module knows.
pub fn is_known_category(id: &str) -> bool {
    CATEGORIES.iter().any(|spec| spec.id == id)
}

/// Scans the whitelisted categories without deleting anything.
pub fn scan_cleanup() -> Vec<CleanupCategory> {
    CATEGORIES
        .iter()
        .map(|spec| {
            let (bytes, item_count) = measure(spec);
            CleanupCategory {
                id: spec.id.to_owned(),
                title_key: spec.title_key.to_owned(),
                bytes,
                item_count,
                risk: spec.risk,
                needs_admin: spec.needs_admin,
            }
        })
        .collect()
}

/// Deletes the selected whitelisted categories. Unknown ids are ignored and
/// nothing outside the categories' own roots is touched.
pub fn apply_cleanup(selected: &[String]) -> CleanupResult {
    let mut result = CleanupResult::default();
    for spec in CATEGORIES {
        if !selected.iter().any(|id| id == spec.id) {
            continue;
        }
        result.categories.push(spec.id.to_owned());
        let (freed, removed, skipped) = purge(spec);
        result.freed_bytes = result.freed_bytes.saturating_add(freed);
        result.removed_count = result.removed_count.saturating_add(removed);
        result.skipped_count = result.skipped_count.saturating_add(skipped);
    }
    result
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// The directory a filesystem category scans and deletes inside, or None
/// when the category is not a plain directory.
fn root_for(kind: CategoryKind) -> Option<PathBuf> {
    match kind {
        CategoryKind::UserTemp => Some(std::env::temp_dir()),
        CategoryKind::WindowsTemp => Some(system_root().join("Temp")),
        CategoryKind::Recent => std::env::var_os("APPDATA").map(|base| {
            PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Recent")
        }),
        CategoryKind::Thumbnails => std::env::var_os("LOCALAPPDATA").map(|base| {
            PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Explorer")
        }),
        CategoryKind::UpdateCache => {
            Some(system_root().join("SoftwareDistribution").join("Download"))
        }
        CategoryKind::RecycleBin => None,
    }
}

fn is_thumbnail_cache(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("thumbcache_") && lower.ends_with(".db")
}

fn measure(spec: &CategorySpec) -> (u64, u64) {
    match spec.kind {
        CategoryKind::RecycleBin => recycle_bin_size(),
        CategoryKind::Thumbnails => root_for(spec.kind).map_or((0, 0), |root| {
            let mut total = 0u64;
            let mut count = 0u64;
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !is_thumbnail_cache(&name) {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    if meta.is_file() {
                        total = total.saturating_add(meta.len());
                        count += 1;
                    }
                }
            }
            (total, count)
        }),
        CategoryKind::Recent => root_for(spec.kind).map_or((0, 0), |root| {
            let mut total = 0u64;
            let mut count = 0u64;
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    if meta.is_file() {
                        total = total.saturating_add(meta.len());
                        count += 1;
                    }
                }
            }
            (total, count)
        }),
        _ => root_for(spec.kind).map_or((0, 0), |root| measure_tree(&root)),
    }
}

fn measure_tree(root: &Path) -> (u64, u64) {
    let mut total = 0u64;
    let mut count = 0u64;
    let mut visited = 0u64;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH || visited >= MAX_ENTRIES {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if visited >= MAX_ENTRIES {
                break;
            }
            visited += 1;
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push((entry.path(), depth + 1));
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (total, count)
}

fn purge(spec: &CategorySpec) -> (u64, u64, u64) {
    match spec.kind {
        CategoryKind::RecycleBin => empty_recycle_bin(),
        CategoryKind::Thumbnails => root_for(spec.kind).map_or((0, 0, 0), |root| {
            let mut freed = 0u64;
            let mut removed = 0u64;
            let mut skipped = 0u64;
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !is_thumbnail_cache(&name) {
                        continue;
                    }
                    let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                        continue;
                    };
                    if !meta.is_file() {
                        continue;
                    }
                    match std::fs::remove_file(entry.path()) {
                        Ok(()) => {
                            freed = freed.saturating_add(meta.len());
                            removed += 1;
                        }
                        Err(_) => skipped += 1,
                    }
                }
            }
            (freed, removed, skipped)
        }),
        CategoryKind::Recent => root_for(spec.kind).map_or((0, 0, 0), |root| {
            let mut freed = 0u64;
            let mut removed = 0u64;
            let mut skipped = 0u64;
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                        continue;
                    };
                    if !meta.is_file() {
                        continue;
                    }
                    match std::fs::remove_file(entry.path()) {
                        Ok(()) => {
                            freed = freed.saturating_add(meta.len());
                            removed += 1;
                        }
                        Err(_) => skipped += 1,
                    }
                }
            }
            (freed, removed, skipped)
        }),
        _ => root_for(spec.kind).map_or((0, 0, 0), |root| purge_dir(&root)),
    }
}

/// Removes everything inside `root` (keeping `root` itself), skipping links
/// and entries that cannot be removed. Returns (freed bytes, removed,
/// skipped).
fn purge_dir(root: &Path) -> (u64, u64, u64) {
    let mut freed = 0u64;
    let mut removed = 0u64;
    let mut skipped = 0u64;
    let Ok(entries) = std::fs::read_dir(root) else {
        return (0, 0, 0);
    };
    for entry in entries.flatten() {
        purge_entry(&entry.path(), 0, &mut freed, &mut removed, &mut skipped);
    }
    (freed, removed, skipped)
}

fn purge_entry(path: &Path, depth: usize, freed: &mut u64, removed: &mut u64, skipped: &mut u64) {
    if depth > MAX_DEPTH {
        *skipped += 1;
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        *skipped += 1;
        return;
    };
    if meta.file_type().is_symlink() {
        *skipped += 1;
        return;
    }
    if meta.is_dir() {
        match std::fs::read_dir(path) {
            Ok(children) => {
                for child in children.flatten() {
                    purge_entry(&child.path(), depth + 1, freed, removed, skipped);
                }
            }
            Err(_) => {
                *skipped += 1;
                return;
            }
        }
        match std::fs::remove_dir(path) {
            Ok(()) => *removed += 1,
            Err(_) => *skipped += 1,
        }
    } else if meta.is_file() {
        match std::fs::remove_file(path) {
            Ok(()) => {
                *freed = freed.saturating_add(meta.len());
                *removed += 1;
            }
            Err(_) => *skipped += 1,
        }
    } else {
        *skipped += 1;
    }
}

#[cfg(windows)]
fn recycle_bin_size() -> (u64, u64) {
    use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    use windows::core::PCWSTR;
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_ok() {
        (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
    } else {
        (0, 0)
    }
}

#[cfg(windows)]
fn empty_recycle_bin() -> (u64, u64, u64) {
    use windows::Win32::UI::Shell::{
        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
    };
    use windows::core::PCWSTR;
    let (bytes, items) = recycle_bin_size();
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    if unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), flags) }.is_ok() {
        (bytes, items, 0)
    } else {
        (0, 0, items.max(1))
    }
}

#[cfg(not(windows))]
fn recycle_bin_size() -> (u64, u64) {
    (0, 0)
}

#[cfg(not(windows))]
fn empty_recycle_bin() -> (u64, u64, u64) {
    (0, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "argus-cleanup-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn whitelist_accepts_known_ids_and_rejects_anything_else() {
        assert!(is_known_category("userTemp"));
        assert!(is_known_category("recycleBin"));
        assert!(!is_known_category(""));
        assert!(!is_known_category("..\\Windows"));
        assert!(!is_known_category("C:\\Windows"));
        let unknown = apply_cleanup(&["notACategory".into(), "C:\\".into()]);
        assert_eq!(unknown, CleanupResult::default());
    }

    #[test]
    fn purge_dir_removes_only_inside_the_root() {
        let base = temp_root("inside");
        let root = base.join("root");
        let sibling = base.join("sibling");
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::write(root.join("a.bin"), vec![1u8; 10]).unwrap();
        std::fs::write(root.join("nested").join("b.bin"), vec![2u8; 20]).unwrap();
        std::fs::write(sibling.join("keep.bin"), vec![3u8; 30]).unwrap();

        let (freed, removed, skipped) = purge_dir(&root);
        assert_eq!(freed, 30);
        assert_eq!(removed, 3);
        assert_eq!(skipped, 0);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(root.exists());
        assert_eq!(std::fs::read(sibling.join("keep.bin")).unwrap().len(), 30);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn purge_dir_skips_files_that_are_in_use() {
        let base = temp_root("inuse");
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let busy = root.join("busy.bin");
        let free = root.join("free.bin");
        std::fs::write(&busy, vec![1u8; 5]).unwrap();
        std::fs::write(&free, vec![2u8; 7]).unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&busy)
            .unwrap();

        let (freed, removed, skipped) = purge_dir(&root);
        assert_eq!(freed, 7);
        assert_eq!(removed, 1);
        assert_eq!(skipped, 1);
        assert!(busy.exists());
        assert!(!free.exists());
        drop(handle);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn measure_tree_counts_files_and_skips_links() {
        let base = temp_root("measure");
        std::fs::write(base.join("a.bin"), vec![1u8; 4]).unwrap();
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub").join("b.bin"), vec![2u8; 6]).unwrap();
        assert_eq!(measure_tree(&base), (10, 2));
        let _ = std::fs::remove_dir_all(&base);
    }
}
