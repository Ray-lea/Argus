//! The file the checked signatures are kept in between runs, so that a
//! program is not read through again at every start of Argus.
//!
//! It is a cache: a file that is missing, damaged or of another version is
//! started over, and nobody is told. It names the programs that ran, so it
//! stays in the local data folder and goes with the history when the user
//! clears that (`SignatureStore::forget`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Signature, Stamp, State};

/// Raised when the layout changes, or what a state means: the files are then
/// checked anew.
const VERSION: u32 = 1;

/// The most files kept, the latest checked first.
pub(super) const MOST: usize = 4096;

/// How long a result stands. A file still in use is then checked again:
/// what the computer trusts may have changed since.
pub(super) const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Larger than any file `write` makes: something else is not read into memory.
const MOST_BYTES: u64 = 8 * 1024 * 1024;

/// A checked file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    /// Lowercase, as the store's keys.
    pub path: Box<str>,
    #[serde(flatten)]
    pub stamp: Stamp,
    /// When, in Unix ms.
    pub checked: i64,
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer: Option<Arc<str>>,
}

impl Entry {
    pub fn signature(&self) -> Signature {
        Signature {
            state: self.state,
            signer: self.signer.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    files: Vec<Entry>,
}

/// Whether a result of `checked` still stands at `now`; one from the future
/// (the clock was set back) does not.
pub(super) fn stands(checked: i64, now: i64) -> bool {
    (0..KEEP_MS).contains(&now.saturating_sub(checked))
}

/// The entries of `bytes` that still stand at `now`; none for anything but
/// a file of this version.
fn parse(bytes: &[u8], now: i64) -> Vec<Entry> {
    // The version first: another one's entries may not even be read as these.
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    if !serde_json::from_slice::<Version>(bytes).is_ok_and(|file| file.version == VERSION) {
        return Vec::new();
    }
    let Ok(File { mut files, .. }) = serde_json::from_slice::<File>(bytes) else {
        return Vec::new();
    };
    files.retain(|entry| entry.state.lasting() && stands(entry.checked, now));
    files.truncate(MOST);
    files
}

pub(super) fn read(path: &Path, now: i64) -> Vec<Entry> {
    let read = std::fs::metadata(path).and_then(|file| {
        if file.len() > MOST_BYTES {
            return Ok(Vec::new());
        }
        std::fs::read(path)
    });
    match read {
        Ok(bytes) => parse(&bytes, now),
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                crate::diagnostics::file_failure("read signature cache", path, &error);
            }
            Vec::new()
        }
    }
}

/// Where `write` puts the new file before it replaces the one at `path`.
pub(super) fn staged(path: &Path) -> PathBuf {
    path.with_extension("json.tmp")
}

/// Replaces the file with `files`, the latest checked first and no more than
/// `MOST` of them.
pub(super) fn write(path: &Path, mut files: Vec<Entry>) -> std::io::Result<()> {
    files.sort_by(|a, b| b.checked.cmp(&a.checked).then_with(|| a.path.cmp(&b.path)));
    files.truncate(MOST);
    let bytes = serde_json::to_vec(&File {
        version: VERSION,
        files,
    })?;
    // One process has this profile, and the store writes one file at a time.
    let staged = staged(path);
    std::fs::write(&staged, bytes)
        .and_then(|()| std::fs::rename(&staged, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&staged);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn folder(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("argus-signatures-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(path: &str, state: State, checked: i64) -> Entry {
        Entry {
            path: path.into(),
            stamp: Stamp {
                size: 4096,
                written: 12,
                changed: 34,
            },
            checked,
            state,
            signer: state.verified().then(|| "Contoso Ltd.".into()),
        }
    }

    #[test]
    fn what_is_written_is_read_back_the_latest_first() {
        let dir = folder("written");
        let path = dir.join("signatures.json");
        assert!(read(&path, NOW).is_empty(), "no file yet");
        let (old, new) = (
            entry(r"c:\apps\tool.exe", State::Unsigned, NOW - 1000),
            entry(r"c:\apps\文档.exe", State::Embedded, NOW),
        );
        write(&path, vec![old.clone(), new.clone()]).unwrap();
        assert_eq!(read(&path, NOW), [new, old.clone()]);
        // Written over, and nothing is left beside it.
        write(&path, vec![old.clone()]).unwrap();
        assert_eq!(read(&path, NOW), [old]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_lasting_results_young_enough_are_taken() {
        let file = |entries: Vec<Entry>| {
            serde_json::to_vec(&File {
                version: VERSION,
                files: entries,
            })
            .unwrap()
        };
        let kept = entry("kept", State::Modified, NOW - KEEP_MS + 1);
        let bytes = file(vec![
            kept.clone(),
            entry("aged", State::Embedded, NOW - KEEP_MS),
            entry("ahead", State::Embedded, NOW + 1),
            entry("trust", State::Untrusted, NOW),
            entry("unread", State::Unknown, NOW),
        ]);
        assert_eq!(parse(&bytes, NOW), [kept]);
    }

    #[test]
    fn a_damaged_file_or_another_version_starts_over() {
        assert!(parse(b"", NOW).is_empty());
        assert!(parse(b"{\"version\":1,\"files\":[{\"path\":\"a\"", NOW).is_empty());
        assert!(parse(b"{\"version\":1,\"files\":[{\"path\":\"a\"}]}", NOW).is_empty());
        let other = serde_json::to_vec(&File {
            version: VERSION + 1,
            files: vec![entry("a", State::Unsigned, NOW)],
        })
        .unwrap();
        assert!(parse(&other, NOW).is_empty());
    }

    #[test]
    fn no_more_than_the_most_are_kept() {
        let dir = folder("most");
        let path = dir.join("signatures.json");
        let files = (0..MOST as i64 + 10)
            .map(|i| entry(&format!("file-{i}"), State::Unsigned, NOW - i))
            .collect();
        write(&path, files).unwrap();
        let read = read(&path, NOW);
        assert_eq!(read.len(), MOST);
        assert_eq!(&*read[0].path, "file-0");
        assert!(std::fs::metadata(&path).unwrap().len() < MOST_BYTES);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use argus_fuzz::Fuzz;

    #[test]
    fn fuzz_saved_signatures() {
        const NOW: i64 = 1_800_000_000_000;
        let text = serde_json::json!({"version": VERSION, "files": [
            {"path": "C:\\Contoso\\app.exe", "size": 1, "modified": 2, "state": "trusted", "signer": "Contoso", "checked": NOW - 5},
        ]});
        Fuzz::new("core-saved-signatures", [text.to_string()])
            .json()
            .run(|bytes| {
                for entry in parse(bytes, NOW) {
                    std::hint::black_box(entry.signature());
                }
            });
    }
}
