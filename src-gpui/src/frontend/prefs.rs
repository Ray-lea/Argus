//! Native preferences and their migrations, in `argus_view_logic::prefs`
//! (no GPUI).
pub use argus_view_logic::prefs::*;

use argus_app::preferences::FilePreferenceStore;
use serde_json::Value;
use std::{collections::BTreeMap, io, path::PathBuf, sync::Arc};

/// Adapter wrapping [`FilePreferenceStore`] as an [`argus_view_logic::prefs::PreferenceStore`].
struct HostFileStore {
    file: FilePreferenceStore,
    /// Whether the data folder was removed for good
    /// (`portable_cleanup::data_deleted`): nothing is written any more, or
    /// the folder would come back.
    deleted: fn() -> bool,
}

impl PreferenceStore for HostFileStore {
    fn load(&self) -> io::Result<BTreeMap<String, Value>> {
        self.file.load()
    }

    fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
        if (self.deleted)() {
            return Ok(());
        }
        self.file.apply(entries)
    }

    fn valid_key(&self, key: &str) -> bool {
        FilePreferenceStore::valid_key(key)
    }
}

/// Extension adding file-backed [`Prefs::load`] for the desktop GPUI frontend.
pub trait PrefsFileExt {
    fn load(path: PathBuf) -> Self;
}

impl PrefsFileExt for Prefs {
    fn load(path: PathBuf) -> Self {
        Self::with_store(Arc::new(HostFileStore {
            file: FilePreferenceStore::new(path),
            deleted: crate::portable_cleanup::data_deleted,
        }))
    }
}

/// Bridges the blocking preference write-outcome channel onto an async receiver
/// for the GPUI window task.
pub(in crate::frontend) fn async_outcomes(
    prefs: &mut Prefs,
) -> Option<smol::channel::Receiver<bool>> {
    let outcomes = prefs.outcomes()?;
    let (tx, rx) = smol::channel::unbounded();
    let _ = std::thread::Builder::new()
        .name("prefs-outcomes".into())
        .spawn(move || {
            while let Ok(saved) = outcomes.recv() {
                if tx.send_blocking(saved).is_err() {
                    break;
                }
            }
        });
    Some(rx)
}

#[cfg(test)]
mod tests {
    use super::{FilePreferenceStore, HostFileStore, Prefs, flush};
    use std::{fs, sync::Arc, time::Duration};

    #[test]
    fn preferences_do_not_bring_a_deleted_data_folder_back() {
        let dir = std::env::temp_dir().join(format!("argus-prefs-deleted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("preferences.json");
        for (deleted, written) in [((|| true) as fn() -> bool, false), (|| false, true)] {
            let mut prefs = Prefs::with_store(Arc::new(HostFileStore {
                file: FilePreferenceStore::new(path.clone()),
                deleted,
            }));
            prefs.set("services.filter", "running");
            flush(Duration::from_secs(60));
            assert_eq!(path.exists(), written);
            assert_eq!(dir.exists(), written);
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
