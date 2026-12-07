//! A process's I/O and memory priorities: the values a process row carries,
//! and how they are read through the handle the tracker keeps for each
//! process. Setting them is an operation (`actions`), which names these
//! types as `actions::IoPriority` and `actions::MemoryPriority`.

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessIoPriority};
#[cfg(windows)]
use windows::Win32::Foundation::HANDLE;
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetProcessInformation, MEMORY_PRIORITY_INFORMATION, ProcessMemoryPriority,
};

/// A process's I/O priority hint, which the I/O manager and storage stack use
/// to order its requests. Windows reserves `High` for processes with the
/// privilege to raise priority and `Critical` for the memory manager, so they
/// can be read but not set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IoPriority {
    VeryLow,
    Low,
    Normal,
    High,
    Critical,
}

impl IoPriority {
    #[cfg(windows)]
    const ALL: [Self; 5] = [
        Self::VeryLow,
        Self::Low,
        Self::Normal,
        Self::High,
        Self::Critical,
    ];

    /// The `IO_PRIORITY_HINT` value.
    #[cfg(windows)]
    pub(crate) fn hint(self) -> u32 {
        Self::ALL.iter().position(|p| *p == self).unwrap() as u32
    }

    #[cfg(windows)]
    fn from_hint(hint: u32) -> Option<Self> {
        Self::ALL.get(hint as usize).copied()
    }

    /// Whether a user may set it.
    pub fn settable(self) -> bool {
        matches!(self, Self::VeryLow | Self::Low | Self::Normal)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VeryLow => "veryLow",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

/// A process's memory priority: the lower it is, the sooner its pages leave
/// the working set and standby list under memory pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryPriority {
    VeryLow,
    Low,
    Medium,
    BelowNormal,
    Normal,
}

impl MemoryPriority {
    #[cfg(windows)]
    const ALL: [Self; 5] = [
        Self::VeryLow,
        Self::Low,
        Self::Medium,
        Self::BelowNormal,
        Self::Normal,
    ];

    /// The `MEMORY_PRIORITY` value, 1 to 5.
    #[cfg(windows)]
    pub(crate) fn level(self) -> u32 {
        Self::ALL.iter().position(|p| *p == self).unwrap() as u32 + 1
    }

    #[cfg(windows)]
    fn from_level(level: u32) -> Option<Self> {
        Self::ALL.get((level as usize).checked_sub(1)?).copied()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VeryLow => "veryLow",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::BelowNormal => "belowNormal",
            Self::Normal => "normal",
        }
    }
}

/// The I/O priority of a process, through a handle with limited query
/// rights; None when it can't be read.
#[cfg(windows)]
pub(crate) fn io_priority(process: HANDLE) -> Option<IoPriority> {
    let mut hint = 0u32;
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessIoPriority,
            (&mut hint as *mut u32).cast(),
            size_of::<u32>() as u32,
            std::ptr::null_mut(),
        )
    };
    status
        .is_ok()
        .then(|| IoPriority::from_hint(hint))
        .flatten()
}

/// The memory priority of a process, like `io_priority`.
#[cfg(windows)]
pub(crate) fn memory_priority(process: HANDLE) -> Option<MemoryPriority> {
    let mut info = MEMORY_PRIORITY_INFORMATION::default();
    unsafe {
        GetProcessInformation(
            process,
            ProcessMemoryPriority,
            (&mut info as *mut MEMORY_PRIORITY_INFORMATION).cast(),
            size_of::<MEMORY_PRIORITY_INFORMATION>() as u32,
        )
    }
    .ok()?;
    MemoryPriority::from_level(info.MemoryPriority.0)
}
