//! Cross-monitor hardware bus synchronization locks.
//!
//! Hardware monitors on Windows coordinate access to shared index/data buses
//! through named global mutexes. The PCI and ISA names follow
//! LibreHardwareMonitor's `Mutexes.cs`; the SMBus name is the community
//! convention shared with HWiNFO. A lock only coordinates programs that take
//! the same mutex; firmware and system drivers are not covered.

use std::time::Duration;

use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::util::Handle;

/// Shared hardware bus protected by a named global mutex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// PCI configuration space and AMD SMN/SMU index/data registers.
    Pci,
    /// SuperIO LPC (`0x2E`/`0x4E`) and ISA hardware-monitor ports.
    IsaSuperIo,
    /// Intel/AMD SMBus host controllers (SPD, DIMM thermal sensors).
    Smbus,
}

impl Bus {
    /// Name of the Windows global mutex for this bus.
    const fn mutex_name(self) -> PCWSTR {
        match self {
            Self::Pci => w!(r"Global\Access_PCI"),
            Self::IsaSuperIo => w!(r"Global\Access_ISABUS.HTP.Method"),
            Self::Smbus => w!(r"Global\Access_SMBUS.HTP.Method"),
        }
    }
}

/// RAII guard holding one named hardware bus mutex until dropped. The mutex is
/// owned by the acquiring thread, so the guard must be dropped on it.
pub struct BusLock(Handle);

impl BusLock {
    /// Attempts to acquire `bus` within `timeout`. Returns `None` if another
    /// monitor holds the bus past `timeout` or if the mutex cannot be opened.
    pub fn acquire(bus: Bus, timeout: Duration) -> Option<Self> {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let handle = Handle(unsafe { CreateMutexW(None, false, bus.mutex_name()) }.ok()?);
        matches!(
            unsafe { WaitForSingleObject(handle.0, millis) },
            WAIT_OBJECT_0 | WAIT_ABANDONED
        )
        .then(|| Self(handle))
    }
}

impl Drop for BusLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_mutex_names_follow_open_monitor_conventions() {
        let name = |bus: Bus| unsafe { bus.mutex_name().to_string() }.unwrap();
        assert_eq!(name(Bus::Pci), r"Global\Access_PCI");
        assert_eq!(name(Bus::IsaSuperIo), r"Global\Access_ISABUS.HTP.Method");
        assert_eq!(name(Bus::Smbus), r"Global\Access_SMBUS.HTP.Method");
    }

    #[test]
    fn bus_lock_acquires_and_releases_cleanly() {
        let first = BusLock::acquire(Bus::Pci, Duration::from_millis(50));
        assert!(first.is_some());
        drop(first);
        let second = BusLock::acquire(Bus::Pci, Duration::from_millis(50));
        assert!(second.is_some());
    }
}
