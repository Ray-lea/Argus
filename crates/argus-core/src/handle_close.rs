//! Explicit, one-shot handle closure. Scanning remains read-only.
//! Native queries and closure must only run in a disposable ordinary-user helper.
use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{Prepared, standard_user, trusted_peer};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub process: crate::inspector::Request,
    pub value: u64,
    pub object_type: String,
    pub name: String,
    pub access: u32,
}

impl Request {
    pub fn from_entry(
        process: crate::inspector::Request,
        entry: &crate::inspector::Entry,
    ) -> Option<Self> {
        let crate::inspector::Entry::Handle {
            value,
            object_type: Some(object_type),
            name: Some(name),
            access,
        } = entry
        else {
            return None;
        };
        let request = Self {
            process,
            value: *value,
            object_type: object_type.clone(),
            name: name.clone(),
            access: *access,
        };
        request.valid().then_some(request)
    }

    pub fn valid(&self) -> bool {
        self.process.kind == crate::inspector::Kind::Handles
            && self.process.pid > 4
            && matches!(
                self.process.create_time.birth(),
                crate::BirthTime::Verified(_)
            )
            && self.value != 0
            && self.value <= usize::MAX as u64
            && self.object_type.len() <= 128
            && self.name.len() <= 65536
    }

    pub fn supported(&self) -> bool {
        matches!(
            self.object_type.as_str(),
            "Event" | "Mutant" | "Semaphore" | "Timer" | "File"
        )
    }
}

pub use crate::handle_action::{Outcome, Status};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub request: Request,
    pub image: String,
    /// Full FILETIME, not a lossy JSON number.
    pub birth_ticks: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Report {
    Prepared { ticket: u64, details: Snapshot },
    Finished { outcome: Outcome },
}
impl Report {
    pub fn finished(status: Status) -> Self {
        Self::Finished {
            outcome: Outcome::new(status),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modules_and_unresolved_objects_never_become_close_requests() {
        let process = crate::inspector::Request {
            pid: 100,
            create_time: crate::ProcessBirthMs::PENDING,
            kind: crate::inspector::Kind::Modules,
        };
        let module = crate::inspector::Entry::Module {
            base: 4,
            size: None,
            path: Some("fixture.dll".into()),
        };
        assert!(Request::from_entry(process, &module).is_none());
        let entry = crate::inspector::Entry::Handle {
            value: 4,
            object_type: Some("Event".into()),
            name: None,
            access: 0,
        };
        assert!(Request::from_entry(process, &entry).is_none());
    }
    #[test]
    fn unknown_is_distinct_from_not_submitted() {
        for status in [Status::Unknown, Status::Closed, Status::Changed] {
            let report = Report::finished(status);
            assert_eq!(
                serde_json::from_str::<Report>(&serde_json::to_string(&report).unwrap()).unwrap(),
                report
            );
        }
        assert_ne!(Status::Unknown, Status::Unavailable);
    }
}
