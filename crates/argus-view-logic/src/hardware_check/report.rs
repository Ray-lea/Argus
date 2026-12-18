//! A self-check report: per-item statuses with their locale keys and numeric
//! parameters, counts, the part-status overrides the scene applies, and
//! sanitized text/JSON exports (no device names, paths, accounts or command
//! lines).
use super::catalog::{CHECK_DEFS, CheckGroup};
use crate::hardware_scene::{PartId, PartStatus};
use std::fmt::Display;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Pending,
    Running,
    Pass,
    Warn,
    Fail,
    Skipped,
}

impl CheckStatus {
    pub fn key(self) -> &'static str {
        match self {
            CheckStatus::Pending => "hardware.check.status.pending",
            CheckStatus::Running => "hardware.check.status.running",
            CheckStatus::Pass => "hardware.check.status.pass",
            CheckStatus::Warn => "hardware.check.status.warn",
            CheckStatus::Fail => "hardware.check.status.fail",
            CheckStatus::Skipped => "hardware.check.status.skipped",
        }
    }

    pub fn is_problem(self) -> bool {
        matches!(self, CheckStatus::Warn | CheckStatus::Fail)
    }

    /// The part status a problem result overrides the scene with.
    pub fn part_status(self) -> Option<PartStatus> {
        match self {
            CheckStatus::Fail => Some(PartStatus::Fault),
            CheckStatus::Warn => Some(PartStatus::Warn),
            _ => None,
        }
    }
}

/// One evaluated check. `detail_key` and `params` render the localized
/// explanation (`detail()`); `related_device` is kept for the interface to
/// jump to the device in the manager and is never exported.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckItem {
    pub id: &'static str,
    pub group: CheckGroup,
    pub title_key: &'static str,
    pub status: CheckStatus,
    pub detail_key: &'static str,
    pub params: Vec<(&'static str, String)>,
    pub related_part: Option<PartId>,
    pub related_device: Option<String>,
}

impl CheckItem {
    pub fn title(&self) -> String {
        argus_core::i18n::text(self.title_key)
    }

    pub fn detail(&self) -> String {
        let args: Vec<(&str, &dyn Display)> = self
            .params
            .iter()
            .map(|(key, value)| (*key, value as &dyn Display))
            .collect();
        argus_core::i18n::format(self.detail_key, &args)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckCounts {
    pub total: usize,
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub skipped: usize,
    pub pending: usize,
    pub running: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckReport {
    pub items: Vec<CheckItem>,
    pub finished_at_ms: i64,
}

impl CheckReport {
    pub fn counts(&self) -> CheckCounts {
        let mut counts = CheckCounts {
            total: self.items.len(),
            ..CheckCounts::default()
        };
        for item in &self.items {
            match item.status {
                CheckStatus::Pass => counts.pass += 1,
                CheckStatus::Warn => counts.warn += 1,
                CheckStatus::Fail => counts.fail += 1,
                CheckStatus::Skipped => counts.skipped += 1,
                CheckStatus::Pending => counts.pending += 1,
                CheckStatus::Running => counts.running += 1,
            }
        }
        counts
    }

    /// The most severe status any check reached.
    pub fn worst(&self) -> CheckStatus {
        if self
            .items
            .iter()
            .any(|item| item.status == CheckStatus::Fail)
        {
            CheckStatus::Fail
        } else if self
            .items
            .iter()
            .any(|item| item.status == CheckStatus::Warn)
        {
            CheckStatus::Warn
        } else if self
            .items
            .iter()
            .any(|item| item.status == CheckStatus::Pass)
        {
            CheckStatus::Pass
        } else {
            CheckStatus::Skipped
        }
    }

    /// The part-status overrides the scene applies for problem results.
    pub fn part_overrides(&self) -> Vec<(PartId, PartStatus)> {
        self.items
            .iter()
            .filter_map(|item| {
                let part = item.related_part?;
                Some((part, item.status.part_status()?))
            })
            .collect()
    }

    /// A sanitized JSON export: ids, groups, statuses, locale keys and the
    /// numeric parameters only — never device names, ids, paths or accounts.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "finishedAt": self.finished_at_ms,
            "counts": {
                "total": self.counts().total,
                "pass": self.counts().pass,
                "warn": self.counts().warn,
                "fail": self.counts().fail,
                "skipped": self.counts().skipped,
            },
            "items": self
                .items
                .iter()
                .map(|item| {
                    let params: serde_json::Map<String, serde_json::Value> = item
                        .params
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), serde_json::Value::String(value.clone())))
                        .collect();
                    serde_json::json!({
                        "id": item.id,
                        "group": item.group.key(),
                        "status": item.status.key(),
                        "detailKey": item.detail_key,
                        "params": params,
                        "relatedPart": item.related_part.map(PartId::key),
                    })
                })
                .collect::<Vec<_>>(),
        })
    }

    /// A localized plain-text report, one line per check, safe to paste into
    /// a bug report.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            out.push_str(&format!(
                "[{}] {}: {}\n",
                argus_core::i18n::text(item.status.key()),
                item.title(),
                item.detail(),
            ));
        }
        out
    }
}

/// A report whose checks are all pending, in catalog order, for the panel to
/// show before a run starts.
pub fn pending_report(enabled: &[CheckGroup]) -> CheckReport {
    CheckReport {
        items: CHECK_DEFS
            .iter()
            .filter(|def| enabled.is_empty() || enabled.contains(&def.group))
            .map(|def| CheckItem {
                id: def.id,
                group: def.group,
                title_key: def.title_key,
                status: CheckStatus::Pending,
                detail_key: "hardware.check.detail.pending",
                params: Vec::new(),
                related_part: None,
                related_device: None,
            })
            .collect(),
        finished_at_ms: 0,
    }
}
