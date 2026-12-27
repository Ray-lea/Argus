//! Literal, persistent selectors. Deliberately separate from process tuning rules.
use crate::{ProcessBirthMs, handle_action::Status};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub image: String,
    pub object_type: String,
    pub name: String,
    pub enabled: bool,
}
impl Rule {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 128
            && full_image(&self.image)
            && matches!(
                self.object_type.as_str(),
                "Event" | "Mutant" | "Semaphore" | "Timer" | "File"
            )
            && self.name.starts_with('\\')
            && self.name.len() > 1
            && self.name.len() <= 65536
            && !self.name.chars().any(char::is_control)
    }
    pub fn same_scope(&self, other: &Self) -> bool {
        self.image == other.image
            && self.object_type == other.object_type
            && self.name == other.name
    }
}
pub fn full_image(image: &str) -> bool {
    let bytes = image.as_bytes();
    image.len() <= 32768
        && !image.chars().any(char::is_control)
        && !image.contains(['*', '?', '/'])
        && !image.split('\\').any(|part| part == "." || part == "..")
        && ((bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\")
            || (image.starts_with("\\\\")
                && image.split('\\').filter(|s| !s.is_empty()).count() >= 3))
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    #[serde(default)]
    pub name: String,
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub image: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Disabled,
    #[default]
    Waiting,
    ObjectMissing,
    Ambiguous,
    Pending,
    Closed,
    Unknown,
    Refused,
    Unavailable,
    /// The new file is durable but this runner cannot safely continue.
    PublishedUnavailable,
    Conflict,
    Invalid,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Execution {
    pub state: State,
    pub closed: u64,
    pub last_pid: Option<u32>,
    pub last_value: Option<u64>,
    pub last_time: Option<u64>,
    pub outcome: Option<Status>,
    /// Most recent attempt, including a refusal before any commit was sent.
    pub last_attempt: Option<crate::handle_action::Outcome>,
    pub last_attempt_pid: Option<u32>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Report {
    pub revision: u64,
    pub rules: Vec<Rule>,
    pub executions: std::collections::BTreeMap<String, Execution>,
    pub error: Option<State>,
    pub blocked: Vec<BlockedScope>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedScope {
    pub scope: Rule,
    pub pid: u32,
    pub create_time: ProcessBirthMs,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Edit {
    Put(Rule),
    Delete(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub rule: Option<Rule>,
    pub error: Option<Status>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selectors_are_literal_and_program_tuning_is_not_involved() {
        let a = Rule {
            id: "a".into(),
            image: r"C:\Contoso\app.exe".into(),
            object_type: "Event".into(),
            name: r"\BaseNamedObjects\Exact".into(),
            enabled: false,
        };
        assert!(a.valid());
        let mut b = a.clone();
        b.id = "b".into();
        assert!(a.same_scope(&b));
        for (field, value) in [
            (0, r"D:\Contoso\app.exe"),
            (1, "Semaphore"),
            (2, r"\BaseNamedObjects\exact"),
        ] {
            b = a.clone();
            match field {
                0 => b.image = value.into(),
                1 => b.object_type = value.into(),
                _ => b.name = value.into(),
            };
            assert!(!a.same_scope(&b));
        }
        for image in [
            "app.exe",
            r"C:app.exe",
            r"C:\*\app.exe",
            r"C:\Contoso\..\app.exe",
        ] {
            assert!(!full_image(image));
        }
        b = a.clone();
        b.name.clear();
        assert!(!b.valid());
        b = a;
        b.object_type = "DLL".into();
        assert!(!b.valid());
    }
}
