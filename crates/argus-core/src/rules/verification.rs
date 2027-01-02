//! Read-only, per-instance rule verification. A successful write alone never
//! proves that a setting stuck, and a failed read never means "off".
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RulePhase {
    Normal,
    Launch,
    Gaming,
    Trigger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleState {
    Inactive,
    Verified,
    Unknown,
    Mismatch,
    Partial,
    Denied,
    Overridden,
}

impl RuleState {
    pub fn warning(self) -> bool {
        !matches!(self, Self::Verified | Self::Inactive)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub values: PowerValues,
    pub limits: Option<CoreLimits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCheck {
    pub pid: u32,
    pub created: ProcessBirthMs,
    pub expected: RuleActions,
    pub actual: Reading,
    pub phase: RulePhase,
    pub state: RuleState,
    pub denied: bool,
}

pub(super) struct Watch {
    pub report: RuleCheck,
    started: i64,
    pub due: i64,
    confirmed: u8,
}

impl Watch {
    pub fn new(
        target: &RuleTarget,
        expected: RuleActions,
        phase: RulePhase,
        denied: bool,
        now: i64,
    ) -> Self {
        Self {
            report: RuleCheck {
                pid: target.pid,
                created: target.created,
                expected,
                actual: Reading::default(),
                phase,
                state: RuleState::Inactive,
                denied,
            },
            started: now,
            due: now,
            confirmed: 0,
        }
    }

    pub fn check(
        &mut self,
        now: i64,
        read: &mut impl FnMut(u32, ProcessBirthMs, &RuleActions) -> Result<Reading, ActionError>,
    ) -> bool {
        if now < self.due {
            return true;
        }
        let r = &mut self.report;
        if r.expected.is_empty() {
            self.due = i64::MAX;
            return true;
        }
        self.due = [3000, 10000, 30000]
            .into_iter()
            .map(|ms| self.started.saturating_add(ms))
            .find(|at| *at > now)
            .unwrap_or_else(|| now.saturating_add(30000));
        r.actual = match read(r.pid, r.created, &r.expected) {
            Ok(actual) => actual,
            Err(ActionError::NotFound) => return false,
            Err(_) => Reading::default(),
        };
        let a = &r.actual.values;
        let e = &r.expected;
        // Track each field separately. An override requires a previously
        // observed match on that same setting, not merely a successful call.
        let fields = [
            e.priority.map(|v| a.priority.map(|x| x == v)),
            e.efficiency.map(|v| a.efficiency.map(|x| x == v)),
            e.io_priority.map(|v| a.io_priority.map(|x| x == v)),
            e.memory_priority.map(|v| a.memory_priority.map(|x| x == v)),
            e.cores
                .as_ref()
                .map(|_| r.actual.limits.as_ref().map(|limits| e.kept(Some(limits)))),
        ];
        let (mut same, mut different, mut unknown) = (0u8, 0u8, 0u8);
        for (i, field) in fields.into_iter().enumerate() {
            match field {
                Some(Some(true)) => same |= 1 << i,
                Some(Some(false)) => different |= 1 << i,
                Some(None) => unknown |= 1 << i,
                None => {}
            }
        }
        r.state = if different & self.confirmed != 0 {
            RuleState::Overridden
        } else if different == 0 && unknown == 0 {
            r.denied = false;
            RuleState::Verified
        } else if different == 0 && !r.denied {
            RuleState::Unknown
        } else if same != 0 {
            RuleState::Partial
        } else if r.denied {
            RuleState::Denied
        } else {
            RuleState::Mismatch
        };
        self.confirmed |= same;
        true
    }
}
