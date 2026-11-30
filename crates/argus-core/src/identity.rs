//! Process birth-time value objects separating raw NT FILETIME ticks from
//! Unix-millisecond wire timestamps and verified positive process instances.

use std::fmt;
use std::num::NonZeroI64;

use serde::{Deserialize, Serialize};

/// Offset between the Windows epoch (1601) and the Unix epoch, in 100 ns ticks.
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

/// Converts a Windows timestamp in 100 ns ticks to Unix milliseconds (0 stays 0).
pub(crate) const fn ticks_to_unix_ms(ticks: i64) -> i64 {
    if ticks <= EPOCH_DIFF_100NS {
        0
    } else {
        (ticks - EPOCH_DIFF_100NS) / 10_000
    }
}

/// Raw process creation timestamp in Windows NT 100 ns FILETIME ticks.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NtBirthTicks(pub i64);

impl NtBirthTicks {
    /// Converts NT FILETIME ticks to Unix milliseconds (`ProcessBirthMs`).
    pub const fn to_birth_ms(self) -> ProcessBirthMs {
        ProcessBirthMs(ticks_to_unix_ms(self.0))
    }

    /// Whether the raw timestamp holds a positive NT tick value.
    pub const fn is_valid(self) -> bool {
        self.0 > 0
    }
}

/// A strictly positive (`> 0`) Unix-millisecond birth timestamp identifying a
/// user-mode process instance.
#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixBirthMs(pub NonZeroI64);

impl UnixBirthMs {
    /// Wraps `ms` when it is strictly positive (`> 0`).
    pub const fn new(ms: i64) -> Option<Self> {
        if ms > 0 {
            // SAFETY: `ms > 0` guarantees a non-zero integer.
            Some(Self(unsafe { NonZeroI64::new_unchecked(ms) }))
        } else {
            None
        }
    }

    /// Returns the underlying strictly positive Unix-millisecond timestamp.
    pub const fn get(self) -> i64 {
        self.0.get()
    }
}

impl TryFrom<i64> for UnixBirthMs {
    type Error = ();

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(())
    }
}

impl TryFrom<ProcessBirthMs> for UnixBirthMs {
    type Error = ();

    fn try_from(value: ProcessBirthMs) -> Result<Self, Self::Error> {
        Self::new(value.0).ok_or(())
    }
}

impl From<UnixBirthMs> for i64 {
    fn from(value: UnixBirthMs) -> Self {
        value.get()
    }
}

impl From<UnixBirthMs> for ProcessBirthMs {
    fn from(value: UnixBirthMs) -> Self {
        Self(value.get())
    }
}

impl fmt::Display for UnixBirthMs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.get())
    }
}

/// Classification of a `ProcessBirthMs` wire/snapshot timestamp.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BirthTime {
    Pending,
    KernelBoot,
    Verified(UnixBirthMs),
}

/// Wire and snapshot representation of a process creation timestamp in Unix ms.
///
/// Negative values denote a pending/unresolved birth time (`PENDING`), `0`
/// denotes kernel/boot-time processes (`KERNEL_BOOT`), and positive values
/// denote verified process instances.
#[repr(transparent)]
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ProcessBirthMs(pub i64);

impl ProcessBirthMs {
    pub const PENDING: Self = Self(-1);
    pub const KERNEL_BOOT: Self = Self(0);

    pub const fn from_raw(raw: i64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> i64 {
        self.0
    }

    pub const fn is_pending(self) -> bool {
        self.0 < 0
    }

    pub const fn is_known(self) -> bool {
        self.0 >= 0
    }

    pub const fn birth(self) -> BirthTime {
        if self.0 < 0 {
            BirthTime::Pending
        } else if let Some(ms) = UnixBirthMs::new(self.0) {
            BirthTime::Verified(ms)
        } else {
            BirthTime::KernelBoot
        }
    }
}

impl From<i64> for ProcessBirthMs {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<ProcessBirthMs> for i64 {
    fn from(value: ProcessBirthMs) -> Self {
        value.0
    }
}

impl fmt::Display for ProcessBirthMs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birth_time_classification_and_serde_keep_i64_wire_format() {
        assert_eq!(ProcessBirthMs::PENDING.birth(), BirthTime::Pending);
        assert!(ProcessBirthMs::PENDING.is_pending());
        assert!(!ProcessBirthMs::PENDING.is_known());

        assert_eq!(ProcessBirthMs::KERNEL_BOOT.birth(), BirthTime::KernelBoot);
        assert!(!ProcessBirthMs::KERNEL_BOOT.is_pending());
        assert!(ProcessBirthMs::KERNEL_BOOT.is_known());

        let positive = ProcessBirthMs::from_raw(1_700_000_000_000);
        let unix = UnixBirthMs::try_from(positive).unwrap();
        assert_eq!(unix.get(), 1_700_000_000_000);
        assert_eq!(positive.birth(), BirthTime::Verified(unix));
        assert_eq!(serde_json::to_string(&positive).unwrap(), "1700000000000");
        assert_eq!(
            serde_json::from_str::<ProcessBirthMs>("-1").unwrap(),
            ProcessBirthMs::PENDING
        );

        assert!(UnixBirthMs::try_from(0_i64).is_err());
        assert!(UnixBirthMs::try_from(-5_i64).is_err());
        assert!(!NtBirthTicks(0).is_valid());
        assert!(!NtBirthTicks(-1).is_valid());
        assert!(NtBirthTicks(116_444_736_010_000_000).is_valid());
        assert_eq!(
            NtBirthTicks(116_444_736_010_000_000).to_birth_ms(),
            ProcessBirthMs::from_raw(1_000)
        );
        assert_eq!(NtBirthTicks(0).to_birth_ms(), ProcessBirthMs::KERNEL_BOOT);
    }
}
