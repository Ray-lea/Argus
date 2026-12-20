//! Cross-monitor hardware bus synchronization locks.
//!
//! Hardware monitors on Windows coordinate access to shared index/data buses
//! through named global mutexes. The PCI and ISA names follow
//! LibreHardwareMonitor's `Mutexes.cs`; the SMBus name is the community
//! convention shared with HWiNFO. A lock only coordinates programs that take
//! the same mutex; firmware and system drivers are not covered.

use std::time::Duration;

use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateMutexW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

use crate::security::Descriptor;
use crate::util::Handle;

/// SYSTEM and administrators get full control (matching `CreateMutexW` callers
/// that request `MUTEX_ALL_ACCESS`); everyone else may only wait and release.
const MUTEX_SDDL: &str = "D:(A;;0x1F0001;;;SY)(A;;0x1F0001;;;BA)(A;;0x100001;;;WD)";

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
        Self::acquire_named(bus.mutex_name(), timeout)
    }

    fn acquire_named(name: PCWSTR, timeout: Duration) -> Option<Self> {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let descriptor = Descriptor::new(MUTEX_SDDL).ok();
        let attributes = descriptor.as_ref().map(Descriptor::attributes);
        let created =
            unsafe { CreateMutexW(attributes.as_ref().map(std::ptr::from_ref), false, name) };
        drop(descriptor);
        let handle = created
            .or_else(|_| unsafe {
                OpenMutexW(
                    SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                    false,
                    name,
                )
            })
            .ok()
            .map(Handle)?;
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
    use crate::util::wide;
    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, PSECURITY_DESCRIPTOR,
    };

    fn unique_mutex_name(tag: &str) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        format!(r"Local\ArgusBusLock-{tag}-{}-{nanos}", std::process::id())
    }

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

    #[test]
    fn created_mutex_dacl_grants_admin_full_access_and_everyone_sync_modify() {
        let name = wide(&unique_mutex_name("dacl"));
        let lock = BusLock::acquire_named(PCWSTR(name.as_ptr()), Duration::from_millis(50))
            .expect("created mutex");
        let mut dacl = std::ptr::null_mut::<ACL>();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            GetSecurityInfo(
                lock.0.0,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut dacl),
                None,
                Some(&mut sd),
            )
        }
        .ok()
        .expect("mutex DACL");
        let _sd = Descriptor(sd);
        assert!(!dacl.is_null());
        let count = unsafe { (*dacl).AceCount };
        assert_eq!(count, 3);
        let mut masks = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let mut ace = std::ptr::null_mut();
            unsafe { GetAce(dacl, u32::from(index), &mut ace) }.expect("ACE");
            masks.push(unsafe { (*ace.cast::<ACCESS_ALLOWED_ACE>()).Mask });
        }
        assert_eq!(masks, [0x001F_0001, 0x001F_0001, 0x0010_0001]);
    }

    #[test]
    fn falls_back_to_open_mutex_when_existing_dacl_denies_all_access() {
        let raw_name = unique_mutex_name("fallback");
        let name = wide(&raw_name);
        // Deny WRITE_DAC | WRITE_OWNER (part of MUTEX_ALL_ACCESS) so CreateMutexW
        // fails with ERROR_ACCESS_DENIED while OpenMutexW(SYNCHRONIZE | MODIFY) succeeds.
        let restricted = Descriptor::new("D:P(D;;0x000C0000;;;WD)(A;;0x00100001;;;WD)").unwrap();
        let attrs = restricted.attributes();
        let _existing = Handle(
            unsafe { CreateMutexW(Some(&attrs), false, PCWSTR(name.as_ptr())) }
                .expect("pre-existing mutex"),
        );
        drop(restricted);

        assert!(unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.is_err());

        let held = BusLock::acquire_named(PCWSTR(name.as_ptr()), Duration::from_millis(50));
        assert!(held.is_some());

        let contended_name = raw_name.clone();
        let contended = std::thread::spawn(move || {
            let w = wide(&contended_name);
            BusLock::acquire_named(PCWSTR(w.as_ptr()), Duration::from_millis(15)).is_some()
        })
        .join()
        .unwrap();
        assert!(!contended);

        drop(held);
        let released = std::thread::spawn(move || {
            let w = wide(&raw_name);
            BusLock::acquire_named(PCWSTR(w.as_ptr()), Duration::from_millis(50)).is_some()
        })
        .join()
        .unwrap();
        assert!(released);
    }
}
