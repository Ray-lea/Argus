//! Cross-monitor hardware bus synchronization locks.
//!
//! Hardware monitors on Windows coordinate access to shared index/data buses
//! through named global mutexes documented by the open-source `PawnIO.Modules`
//! and LibreHardwareMonitor projects. Acquiring the matching [`BusLock`] with a
//! short timeout prevents index/bank tearing when multiple tools poll at once.

use std::time::Duration;

use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::util::Handle;

/// Shared hardware bus protected by a community-standard named global mutex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// PCI configuration space and AMD SMN/SMU index/data registers.
    Pci,
    /// SuperIO LPC (`0x2E`/`0x4E`) and ISA hardware-monitor ports.
    IsaSuperIo,
    /// Intel/AMD SMBus host controllers (SPD, DIMM thermal, PMIC, VRM).
    Smbus,
    /// ACPI Embedded Controller (`0x62`/`0x66` and secondary EC ports).
    EmbeddedController,
    /// Corsair USB HID PSU and cooler telemetry channels.
    CorsairHid,
}

impl Bus {
    /// Wide string name of the Windows global mutex for this bus.
    pub const fn mutex_name_wide(self) -> PCWSTR {
        match self {
            Self::Pci => w!(r"Global\Access_PCI"),
            Self::IsaSuperIo => w!(r"Global\Access_ISABUS.HTP.Method"),
            Self::Smbus => w!(r"Global\Access_SMBUS.HTP.Method"),
            Self::EmbeddedController => w!(r"Global\Access_EC"),
            Self::CorsairHid => w!(r"Global\CorsairLinkReadWriteGuardMutex"),
        }
    }

    /// UTF-8 name of the Windows global mutex for diagnostics and tests.
    pub const fn mutex_name(self) -> &'static str {
        match self {
            Self::Pci => r"Global\Access_PCI",
            Self::IsaSuperIo => r"Global\Access_ISABUS.HTP.Method",
            Self::Smbus => r"Global\Access_SMBUS.HTP.Method",
            Self::EmbeddedController => r"Global\Access_EC",
            Self::CorsairHid => r"Global\CorsairLinkReadWriteGuardMutex",
        }
    }
}

/// RAII guard holding one named hardware bus mutex until dropped.
pub struct BusLock(Handle);

impl BusLock {
    /// Attempts to acquire `bus` within `timeout`. Returns `None` if another
    /// monitor holds the bus past `timeout` or if the mutex cannot be opened.
    pub fn acquire(bus: Bus, timeout: Duration) -> Option<Self> {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let handle = Handle(unsafe { CreateMutexW(None, false, bus.mutex_name_wide()) }.ok()?);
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
        assert_eq!(Bus::Pci.mutex_name(), r"Global\Access_PCI");
        assert_eq!(
            Bus::IsaSuperIo.mutex_name(),
            r"Global\Access_ISABUS.HTP.Method"
        );
        assert_eq!(Bus::Smbus.mutex_name(), r"Global\Access_SMBUS.HTP.Method");
        assert_eq!(Bus::EmbeddedController.mutex_name(), r"Global\Access_EC");
        assert_eq!(
            Bus::CorsairHid.mutex_name(),
            r"Global\CorsairLinkReadWriteGuardMutex"
        );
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
