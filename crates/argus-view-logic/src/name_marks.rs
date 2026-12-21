//! The marks after a process's name: what a program is that its name does
//! not say, such as a 32-bit program or one run as administrator. The process
//! page marks the processes running now; the history page marks a program by
//! what Argus last saw of it, learned by name.
//!
//! Each mark can be turned off in the settings, and all are on by default.
//! A process is marked only from what was read of it: one whose facts are
//! not known (yet) carries no mark.

use crate::prefs::Prefs;
use argus_core::ProcessRow;

/// The preference that marks 32-bit programs (`bool`, on by default).
pub const X86: &str = "nameMarks.x86";

/// The preference that marks programs run as administrator (`bool`, on by
/// default).
pub const ELEVATED: &str = "nameMarks.elevated";

/// The marks shown, as the settings choose them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub x86: bool,
    pub elevated: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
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
            x86: prefs.get(X86, all.x86),
            elevated: prefs.get(ELEVATED, all.elevated),
        }
    }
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

/// How many of a row's processes carry each mark: a group is marked when
/// one of them is, its hint says how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub x86: usize,
    pub elevated: usize,
}

impl Counts {
    /// The marks over `members`, each process once.
    pub fn of<'a>(members: impl IntoIterator<Item = &'a ProcessRow>) -> Self {
        let mut counts = Self::default();
        for process in members {
            counts.x86 += usize::from(x86(process));
            counts.elevated += usize::from(elevated(process));
        }
        counts
    }

    /// The counts of the marks `shown`, the others none.
    pub fn shown(self, shown: Shown) -> Self {
        Self {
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
    use super::{Counts, Shown, elevated, x86};
    use argus_core::ProcessRow;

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
                elevated: 2
            }
        );
        assert!(!counts.is_empty());
        let hidden = counts.shown(Shown {
            x86: false,
            elevated: true,
        });
        assert_eq!(
            hidden,
            Counts {
                x86: 0,
                elevated: 2
            }
        );
        assert!(
            counts
                .shown(Shown {
                    x86: false,
                    elevated: false
                })
                .is_empty()
        );
        assert!(Counts::of(&[]).is_empty());
    }

    #[test]
    fn every_mark_is_shown_by_default() {
        assert_eq!(
            Shown::default(),
            Shown {
                x86: true,
                elevated: true
            }
        );
    }
}
