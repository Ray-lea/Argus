//! What the updater knows between its steps: the status the interface shows
//! and the rules by which a check, a channel change and an installation
//! take turns. Nothing here reaches the network, the disk or a window;
//! `updater` does, and holds this state through `Host`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// One changelog entry, as changelog/zh-CN.md has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseEntry {
    pub version: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The entry's Markdown.
    pub notes: String,
    /// The entry in other languages, by locale (`de-DE`: changelog/de-DE.md).
    /// Notes signed before 0.3 have none, those up to 0.4.0 English only.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, String>,
}

/// Lifecycle phase of the background updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdatePhase {
    Disabled,
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Installing,
    Error,
}

impl UpdatePhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::UpToDate => "upToDate",
            Self::Available => "available",
            Self::Downloading => "downloading",
            Self::Ready => "ready",
            Self::Installing => "installing",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateStatus {
    pub state: UpdatePhase,
    pub version: Option<String>,
    /// Signed changelog entries of `version` and the releases before it,
    /// newest first.
    pub releases: Option<Vec<ReleaseEntry>>,
    /// Release date, Unix ms.
    pub date: Option<i64>,
    pub received: u64,
    /// The installer's size once known.
    pub total: Option<u64>,
    /// Why the last check failed, or why updates are disabled.
    pub error: Option<String>,
    /// Last finished check, Unix ms.
    pub checked_at: Option<i64>,
    /// Where the last answer came from: "GitHub" or the proxy's host.
    pub source: Option<String>,
    /// Not an installation (the standalone exe): updates are downloaded by hand.
    pub portable: bool,
}

/// The verified installer of `version`, on disk.
#[derive(Clone)]
pub(crate) struct Ready {
    pub(crate) version: String,
    pub(crate) path: PathBuf,
    pub(crate) signature: String,
    pub(crate) pq_signature: Option<String>,
}

pub(crate) struct Inner {
    pub(crate) status: UpdateStatus,
    pub(crate) ready: Option<Ready>,
    pub(crate) next_check: i64,
    /// A check is running (`check`); there is never more than one.
    checking: bool,
    /// Bumped by `reset`: what a running check finds after that belongs to
    /// the channel before, so it drops it and looks again.
    pub(crate) generation: u64,
}

impl Inner {
    pub(crate) fn new(status: UpdateStatus) -> Self {
        Self {
            status,
            ready: None,
            next_check: 0,
            checking: false,
            generation: 0,
        }
    }

    /// Forgets the downloaded update (another channel), unless an installer
    /// is starting. A check under way looks again once it ends, so meanwhile
    /// the state says checking. Returns whether it forgot.
    pub(crate) fn reset(&mut self) -> bool {
        if matches!(
            self.status.state,
            UpdatePhase::Disabled | UpdatePhase::Installing
        ) {
            return false;
        }
        self.generation += 1;
        self.ready = None;
        self.next_check = 0;
        self.status = UpdateStatus {
            state: if self.checking {
                UpdatePhase::Checking
            } else {
                UpdatePhase::Idle
            },
            portable: self.status.portable,
            ..Default::default()
        };
        true
    }

    /// Starts a check unless one is running: its generation.
    pub(crate) fn begin_check(&mut self) -> Option<u64> {
        if self.checking {
            return None;
        }
        self.checking = true;
        Some(self.generation)
    }

    /// Ends a check of `generation`, or returns the generation to check again
    /// for when a reset came meanwhile. Under the same lock as `reset`, so a
    /// reset either reaches this check or finds none running and the caller
    /// starts one.
    pub(crate) fn end_check(&mut self, generation: u64) -> Option<u64> {
        if self.generation != generation {
            return Some(self.generation);
        }
        self.checking = false;
        None
    }

    /// Whether what a check of `generation` found still applies: not after a
    /// reset, and never while an installer is starting, whose state only the
    /// install itself ends.
    pub(crate) fn current(&self, generation: u64) -> bool {
        self.generation == generation && self.status.state != UpdatePhase::Installing
    }

    /// Hands out the ready installer to run, now installing.
    pub(crate) fn start_install(&mut self) -> Option<Ready> {
        let ready = self
            .ready
            .clone()
            .filter(|_| self.status.state == UpdatePhase::Ready)?;
        self.status.state = UpdatePhase::Installing;
        self.status.error = None;
        Some(ready)
    }

    /// The installer did not start: offered again, with `error` unless the
    /// administrator prompt was declined; or, `changed` on disk, dropped.
    pub(crate) fn install_failed(&mut self, changed: bool, error: Option<String>) {
        if self.status.state != UpdatePhase::Installing {
            return;
        }
        if changed {
            self.ready = None;
            self.next_check = 0;
            self.status.state = UpdatePhase::Error;
        } else {
            self.status.state = UpdatePhase::Ready;
        }
        self.status.error = error;
    }
}

/// The updater's state as `Host` holds it, and whether the installer kept
/// from the last run has been read back (`updater::start`), which checks
/// wait for.
pub struct Updates(
    pub(crate) Mutex<Inner>,
    pub(crate) tokio::sync::watch::Sender<bool>,
);

/// Why an update was not installed. `cancelled`: the administrator prompt
/// was declined, which is no failure.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallError {
    pub cancelled: bool,
    pub message: String,
}

impl InstallError {
    pub(crate) fn failed(message: String) -> Self {
        Self {
            cancelled: false,
            message,
        }
    }
}
