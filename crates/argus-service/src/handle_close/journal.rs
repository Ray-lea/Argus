//! Private local intent journal. An interrupted intent is uncertainty, never a
//! command to replay. Corruption or capacity exhaustion disables new submissions.
use argus_core::handle_close::{Request, Snapshot};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const LIMIT: usize = 128;
const MAX_BYTES: usize = 65536;
// Only used to deny retries. Never authorize an action from this digest.
fn scope_key(image: &str, kind: &str, name: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    for field in [image, kind, name] {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field.as_bytes());
    }
    digest.finalize().into()
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    pid: u32,
    birth_ms: i64,
    birth_ticks: String,
    value: u64,
    #[serde(default)]
    scope: Option<[u8; 32]>,
}
impl Intent {
    fn matches(&self, request: &Request) -> bool {
        self.pid == request.process.pid
            && self.birth_ms == request.process.create_time.0
            && self.value == request.value
    }
    fn from_snapshot(details: &Snapshot) -> Self {
        Self {
            pid: details.request.process.pid,
            birth_ms: details.request.process.create_time.0,
            birth_ticks: details.birth_ticks.clone(),
            value: details.request.value,
            scope: Some(scope_key(
                &details.image,
                &details.request.object_type,
                &details.request.name,
            )),
        }
    }
}
pub(super) struct Journal {
    path: PathBuf,
    file: crate::handle_store::Store,
    records: Vec<Intent>,
    failed: bool,
}
impl Journal {
    pub(super) fn open(directory: &Path) -> std::io::Result<Self> {
        Self::open_checked(directory, crate::handle_store::ended())
    }
    fn open_checked(
        directory: &Path,
        mut ended: impl FnMut(u32, argus_core::ProcessBirthMs) -> bool,
    ) -> std::io::Result<Self> {
        std::fs::create_dir_all(directory)?;
        let path = directory.join("handle-close-intents.json");
        // Exclusive file ownership also prevents two ordinary hosts from
        // dropping each other's uncertainty records. Never add this to logs.
        let (mut file, bytes) = crate::handle_store::Store::open(path.clone(), MAX_BYTES, b"[]")?;
        let mut records: Vec<Intent> = serde_json::from_slice(&bytes)?;
        if records.len() > LIMIT
            || records.iter().any(|r| {
                r.pid <= 4
                    || r.birth_ms <= 0
                    || r.birth_ticks.parse::<u64>().is_err()
                    || r.value == 0
            })
        {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        if records.len() == LIMIT {
            let (retired, active): (Vec<_>, Vec<_>) = records
                .into_iter()
                .partition(|r| ended(r.pid, argus_core::ProcessBirthMs(r.birth_ms)));
            if !retired.is_empty() {
                file.archive(&serde_json::to_vec(&retired)?)?;
                file.publish(&serde_json::to_vec(&active)?)?
                    .require_lock()?;
            }
            records = active;
        }
        Ok(Self {
            path,
            file,
            records,
            failed: false,
        })
    }
    pub(super) fn directory(&self, directory: &Path) -> bool {
        self.path.parent() == Some(directory)
    }
    pub(super) fn blocked(&self, request: &Request) -> bool {
        self.records.iter().any(|r| r.matches(request))
    }
    pub(super) fn blocked_rule(
        &self,
        process: &argus_core::inspector::Request,
        rule: &argus_core::handle_rules::Rule,
    ) -> bool {
        let key = scope_key(&rule.image, &rule.object_type, &rule.name);
        self.records.iter().any(|r| {
            r.pid == process.pid && r.birth_ms == process.create_time.0
                // Legacy intents lack a selector. Never guess which object
                // was affected in that process instance.
                && r.scope.is_none_or(|s| s == key)
        })
    }
    pub(super) fn unavailable(&self) -> bool {
        self.failed || self.records.len() >= LIMIT
    }
    fn save(&mut self) -> std::io::Result<()> {
        let result = (|| {
            let bytes = serde_json::to_vec(&self.records)?;
            self.file.publish(&bytes)?.require_lock()
        })();
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    pub(super) fn begin(&mut self, details: &Snapshot) -> bool {
        if self.unavailable() || self.blocked(&details.request) {
            return false;
        }
        self.records.push(Intent::from_snapshot(details));
        self.save().is_ok()
    }
    pub(super) fn completed(&mut self, details: &Snapshot) {
        self.records
            .retain(|r| r != &Intent::from_snapshot(details));
        let _ = self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn details() -> Snapshot {
        Snapshot {
            request: Request {
                process: argus_core::inspector::Request {
                    pid: 1234,
                    create_time: argus_core::ProcessBirthMs(123456),
                    kind: argus_core::inspector::Kind::Handles,
                },
                value: 128,
                object_type: "Event".into(),
                name: "Contoso".into(),
                access: 1,
            },
            image: "Contoso.exe".into(),
            birth_ticks: "133000000000000000".into(),
        }
    }
    #[test]
    fn capacity_recovery_only_archives_proven_retired_instances() {
        let dir = std::env::temp_dir().join(format!("argus-full-journal-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut journal = Journal::open(&dir).unwrap();
        let details = details();
        journal.records = (0..LIMIT)
            .map(|index| {
                let mut record = Intent::from_snapshot(&details);
                record.pid += index as u32;
                record
            })
            .collect();
        journal.save().unwrap();
        drop(journal);
        assert!(
            Journal::open_checked(&dir, |_, _| false)
                .unwrap()
                .unavailable()
        );
        let mut recovered = Journal::open_checked(&dir, |pid, birth| {
            pid == 1235 && birth == details.request.process.create_time
        })
        .unwrap();
        assert_eq!(recovered.records.len(), LIMIT - 1);
        assert!(recovered.blocked(&details.request));
        assert!(!recovered.begin(&details));
        let mut fresh = details.clone();
        fresh.request.process.pid = 1235;
        fresh.request.process.create_time.0 += 1;
        assert!(recovered.begin(&fresh));
        drop(recovered);
        let reopened = Journal::open_checked(&dir, |_, _| false).unwrap();
        assert!(reopened.blocked(&details.request));
        assert!(reopened.blocked(&fresh.request));
        drop(reopened);
        let archive = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().contains(".retired-"))
            .unwrap();
        let retired: Vec<Intent> =
            serde_json::from_slice(&std::fs::read(archive.path()).unwrap()).unwrap();
        assert_eq!(retired.len(), 1);
        assert_eq!(retired[0].pid, 1235);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_intent_survives_reload_without_replay() {
        let dir = std::env::temp_dir().join(format!(
            "argus-close-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let details = details();
        {
            let mut journal = Journal::open(&dir).unwrap();
            assert!(journal.begin(&details));
        }
        {
            let mut journal = Journal::open(&dir).unwrap();
            assert!(journal.blocked(&details.request));
            let mut another = details.request.clone();
            another.process.pid += 1;
            assert!(!journal.blocked(&another));
            another = details.request.clone();
            another.value += 4;
            assert!(!journal.blocked(&another));
            journal.completed(&details);
        }
        assert!(!Journal::open(&dir).unwrap().blocked(&details.request));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn torn_journal_and_exclusive_ownership_fail_closed() {
        let dir =
            std::env::temp_dir().join(format!("argus-close-journal-bad-{}", std::process::id()));
        {
            let _first = Journal::open(&dir).unwrap();
            assert!(Journal::open(&dir).is_err());
        }
        std::fs::write(dir.join("handle-close-intents.json"), b"[").unwrap();
        assert!(Journal::open(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scope_digest_is_private_and_legacy_intent_only_fences_its_instance() {
        let dir = std::env::temp_dir().join(format!("argus-journal-scope-{}", std::process::id()));
        let details = details();
        let path = dir.join("handle-close-intents.json");
        let mut rule = argus_core::handle_rules::Rule {
            id: "new".into(),
            image: details.image.clone(),
            name: details.request.name.clone(),
            object_type: details.request.object_type.clone(),
            enabled: true,
        };
        let mut process = details.request.process;
        assert!(Journal::open(&dir).unwrap().begin(&details));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("Contoso"));
        let journal = Journal::open(&dir).unwrap();
        assert!(journal.blocked_rule(&process, &rule));
        rule.name.push('x');
        assert!(!journal.blocked_rule(&process, &rule));
        drop(journal);
        let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
        old[0].as_object_mut().unwrap().remove("scope");
        std::fs::write(path, old.to_string()).unwrap();
        let journal = Journal::open(&dir).unwrap();
        assert!(journal.blocked_rule(&process, &rule));
        process.create_time.0 += 1;
        assert!(!journal.blocked_rule(&process, &rule));
        drop(journal);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_completion_publication_cannot_drop_the_durable_fence() {
        let dir =
            std::env::temp_dir().join(format!("argus-journal-completion-{}", std::process::id()));
        let details = details();
        let path = dir.join("handle-close-intents.json");
        {
            let mut journal = Journal::open(&dir).unwrap();
            assert!(journal.begin(&details));
        }
        let original = std::fs::read(&path).unwrap();
        {
            let mut journal = Journal::open(&dir).unwrap();
            std::fs::write(path.with_extension("pending"), b"interrupted").unwrap();
            journal.completed(&details);
            assert!(journal.unavailable());
            assert!(!journal.begin(&details));
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(Journal::open(&dir).is_err());
        // Removing only the owned staging file is not acknowledgement of an intent.
        std::fs::remove_file(path.with_extension("pending")).unwrap();
        let journal = Journal::open(&dir).unwrap();
        assert!(journal.blocked(&details.request));
        drop(journal);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
