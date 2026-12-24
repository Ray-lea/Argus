//! The marks after a process's name: what its name does not say, such as a
//! window that stopped responding, a program without a valid signature, a
//! 32-bit program or one run as administrator. The process page marks the
//! processes running now; the history page marks a program by what Argus last
//! saw of it, learned by name.
//!
//! Each mark can be turned off in the settings, and all are on by default.
//! A process is marked only from what was read of it: one whose facts are
//! not known (yet) carries no mark.

use crate::model::Row;
use crate::prefs::Prefs;
use argus_core::signatures::State;
use argus_core::{ProcessRow, Snapshot};

/// The preference that marks processes whose window stopped responding
/// (`bool`, on by default).
pub const HUNG: &str = "nameMarks.hung";

/// The preference that marks 32-bit programs (`bool`, on by default).
pub const X86: &str = "nameMarks.x86";

/// The preference that marks programs run as administrator (`bool`, on by
/// default).
pub const ELEVATED: &str = "nameMarks.elevated";

/// The preference that marks programs that are not signed or whose signature
/// does not verify (`bool`, on by default). It also has the programs checked
/// in the background.
pub const SIGNATURE: &str = "nameMarks.signature";

/// The marks shown, as the settings choose them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub hung: bool,
    pub signature: bool,
    pub x86: bool,
    pub elevated: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            hung: true,
            signature: true,
            x86: true,
            elevated: true,
        }
    }
}

impl Shown {
    /// The marks the preferences show.
    pub fn load(prefs: &Prefs) -> Self {
        let all = Self::default();
        Self {
            hung: prefs.get(HUNG, all.hung),
            signature: prefs.get(SIGNATURE, all.signature),
            x86: prefs.get(X86, all.x86),
            elevated: prefs.get(ELEVATED, all.elevated),
        }
    }
}

/// How long the longest-stopped of `process`'s taskbar windows has not
/// responded as of `snapshot`'s sample, in ms; None while they all respond
/// or it has none. A suspended process is passed by: its windows stopped
/// because it was, as its own tag says.
pub fn hung_for(process: &ProcessRow, snapshot: &Snapshot) -> Option<u64> {
    if process.suspended || process.frozen {
        return None;
    }
    let since = snapshot
        .windows
        .iter()
        .filter(|window| window.pid == process.pid)
        .filter_map(|window| window.hung_since)
        .min()?;
    Some(snapshot.timestamp.saturating_sub(since).max(0) as u64)
}

/// The process of `row` whose window has not responded for longest, and
/// for how long (`hung_for`). None for a window's row: the process it
/// belongs to carries the mark.
pub fn longest_hung(row: &Row) -> Option<(&ProcessRow, u64)> {
    let snapshot = row.snapshot()?;
    if snapshot
        .windows
        .iter()
        .all(|window| window.hung_since.is_none())
    {
        return None;
    }
    row.members()
        .filter_map(|process| Some((process, hung_for(process, snapshot)?)))
        .max_by_key(|&(_, ms)| ms)
}

/// Runs as a 32-bit program: x86 code, emulated on an Arm device too, or
/// 32-bit Arm code. Unknown when its architecture was not read.
pub fn x86(process: &ProcessRow) -> bool {
    matches!(process.facts.architecture, Some("x86" | "arm"))
}

/// Runs as administrator where that sets it apart: an elevated process in a
/// user's session that is not one of Windows' own. Services (session 0) and
/// Windows' processes run with such rights anyway, so marking them says
/// nothing.
pub fn elevated(process: &ProcessRow) -> bool {
    process.facts.elevated == Some(true) && process.session_id != 0 && !process.windows_process
}

/// Runs a program whose file carries a signature that does not verify.
pub fn invalid(process: &ProcessRow) -> bool {
    process
        .signature
        .as_deref()
        .is_some_and(|signature| signature.state.invalid())
}

/// Runs a program whose file has no signature. Unknown while it is being
/// checked, and when it could not be.
pub fn unsigned(process: &ProcessRow) -> bool {
    process
        .signature
        .as_deref()
        .is_some_and(|signature| signature.state == State::Unsigned)
}

/// How many of a row's processes carry each mark: a group is marked when
/// one of them is, its hint says how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Processes with a window that stopped responding (`hung_for`).
    pub hung: usize,
    /// How long the longest of those windows has not responded, in ms.
    pub hung_ms: u64,
    /// Processes whose program's signature does not verify.
    pub invalid: usize,
    pub x86: usize,
    pub elevated: usize,
    /// Processes whose program is not signed.
    pub unsigned: usize,
}

impl Counts {
    /// The marks over `members` that the processes alone tell, each process
    /// once: all but the windows that stopped responding (`of_row`).
    pub fn of<'a>(members: impl IntoIterator<Item = &'a ProcessRow>) -> Self {
        let mut counts = Self::default();
        for process in members {
            counts.invalid += usize::from(invalid(process));
            counts.unsigned += usize::from(unsigned(process));
            counts.x86 += usize::from(x86(process));
            counts.elevated += usize::from(elevated(process));
        }
        counts
    }

    /// The marks of `row`'s processes, with the windows of the snapshot they
    /// come from. A window's row has none.
    pub fn of_row(row: &Row) -> Self {
        let mut counts = Self::of(row.members());
        if let Some(snapshot) = row.snapshot()
            && snapshot
                .windows
                .iter()
                .any(|window| window.hung_since.is_some())
        {
            for ms in row
                .members()
                .filter_map(|process| hung_for(process, snapshot))
            {
                counts.hung += 1;
                counts.hung_ms = counts.hung_ms.max(ms);
            }
        }
        counts
    }

    /// The counts of the marks `shown`, the others none.
    pub fn shown(self, shown: Shown) -> Self {
        Self {
            hung: if shown.hung { self.hung } else { 0 },
            hung_ms: if shown.hung { self.hung_ms } else { 0 },
            invalid: if shown.signature { self.invalid } else { 0 },
            unsigned: if shown.signature { self.unsigned } else { 0 },
            x86: if shown.x86 { self.x86 } else { 0 },
            elevated: if shown.elevated { self.elevated } else { 0 },
        }
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Counts, Shown, elevated, hung_for, invalid, longest_hung, unsigned, x86};
    use crate::model::{GroupKind, Row};
    use argus_core::app_windows::TaskbarWindow;
    use argus_core::signatures::{Signature, State};
    use argus_core::{ProcessRow, Snapshot};
    use std::sync::Arc;

    fn process(architecture: Option<&'static str>, elevated: Option<bool>) -> ProcessRow {
        let mut process = ProcessRow {
            session_id: 1,
            ..Default::default()
        };
        process.facts.architecture = architecture;
        process.facts.elevated = elevated;
        process
    }

    #[test]
    fn only_32_bit_code_is_marked_and_unknown_is_not() {
        assert!(x86(&process(Some("x86"), None)));
        assert!(x86(&process(Some("arm"), None)));
        assert!(!x86(&process(Some("x64"), None)));
        assert!(!x86(&process(Some("arm64"), None)));
        assert!(!x86(&process(None, None)));
    }

    #[test]
    fn administrator_marks_only_user_sessions_and_not_windows_processes() {
        assert!(elevated(&process(None, Some(true))));
        assert!(!elevated(&process(None, Some(false))));
        assert!(!elevated(&process(None, None)));
        let service = ProcessRow {
            session_id: 0,
            ..process(None, Some(true))
        };
        assert!(!elevated(&service));
        let windows = ProcessRow {
            windows_process: true,
            ..process(None, Some(true))
        };
        assert!(!elevated(&windows));
    }

    #[test]
    fn counts_cover_every_member_and_drop_the_marks_turned_off() {
        let members = [
            process(Some("x86"), Some(true)),
            process(Some("x86"), Some(false)),
            process(Some("x64"), Some(true)),
            process(None, None),
        ];
        let counts = Counts::of(&members);
        assert_eq!(
            counts,
            Counts {
                x86: 2,
                elevated: 2,
                ..Counts::default()
            }
        );
        assert!(!counts.is_empty());
        let hidden = counts.shown(Shown {
            x86: false,
            ..Shown::default()
        });
        assert_eq!(
            hidden,
            Counts {
                elevated: 2,
                ..Counts::default()
            }
        );
        assert!(
            counts
                .shown(Shown {
                    x86: false,
                    elevated: false,
                    ..Shown::default()
                })
                .is_empty()
        );
        assert!(Counts::of(&[]).is_empty());
    }

    #[test]
    fn the_signature_marks_go_by_what_the_check_told() {
        let signed = |state| ProcessRow {
            signature: Some(Arc::new(Signature::unnamed(state))),
            ..Default::default()
        };
        let members = [
            signed(State::Unsigned),
            signed(State::Unsigned),
            signed(State::Modified),
            signed(State::Expired),
            signed(State::Embedded),
            signed(State::Package),
            // Neither known to hold nor known not to, and not checked yet.
            signed(State::Unconfirmed),
            signed(State::Unknown),
            ProcessRow::default(),
        ];
        assert!(unsigned(&members[0]) && !invalid(&members[0]));
        assert!(invalid(&members[2]) && !unsigned(&members[2]));
        let counts = Counts::of(&members);
        assert_eq!((counts.unsigned, counts.invalid), (2, 2));
        let off = counts.shown(Shown {
            signature: false,
            ..Shown::default()
        });
        assert!(off.is_empty(), "one switch for both");
    }

    #[test]
    fn every_mark_is_shown_by_default() {
        assert_eq!(
            Shown::default(),
            Shown {
                hung: true,
                signature: true,
                x86: true,
                elevated: true
            }
        );
    }

    fn window(pid: u32, handle: isize, hung_since: Option<i64>) -> TaskbarWindow {
        TaskbarWindow {
            pid,
            handle,
            title: "".into(),
            hung_since,
        }
    }

    /// Processes 10, 11 (suspended) and 12, with windows of 10 hung since 40
    /// and 25 s before the sample, one of 11 hung, and one of 12 answering.
    fn hung_snapshot() -> Arc<Snapshot> {
        let at = |pid, suspended| ProcessRow {
            pid,
            suspended,
            session_id: 1,
            ..Default::default()
        };
        Arc::new(Snapshot {
            timestamp: 100_000,
            processes: vec![at(10, false), at(11, true), at(12, false)],
            windows: vec![
                window(10, 1, Some(75_000)),
                window(10, 2, Some(60_000)),
                window(11, 3, Some(50_000)),
                window(12, 4, None),
            ],
            ..Default::default()
        })
    }

    #[test]
    fn a_process_is_hung_for_as_long_as_its_longest_stopped_window_unless_suspended() {
        let snapshot = hung_snapshot();
        assert_eq!(hung_for(&snapshot.processes[0], &snapshot), Some(40_000));
        assert_eq!(hung_for(&snapshot.processes[1], &snapshot), None);
        assert_eq!(hung_for(&snapshot.processes[2], &snapshot), None);
    }

    #[test]
    fn a_group_counts_its_hung_processes_and_the_longest_wait() {
        let snapshot = hung_snapshot();
        let group = Row::process_group(
            &snapshot,
            vec![0, 1, 2],
            GroupKind::App,
            "app".into(),
            "App".into(),
            String::new(),
        );
        let counts = Counts::of_row(&group);
        assert_eq!((counts.hung, counts.hung_ms), (1, 40_000));
        let (longest, ms) = longest_hung(&group).unwrap();
        assert_eq!((longest.pid, ms), (10, 40_000));
        assert_eq!(
            counts.shown(Shown {
                hung: false,
                ..Shown::default()
            }),
            Counts::default()
        );

        let answering = Row::process_row(Arc::clone(&snapshot), 2, 0);
        assert_eq!(Counts::of_row(&answering).hung, 0);
        assert!(longest_hung(&answering).is_none());
    }
}
