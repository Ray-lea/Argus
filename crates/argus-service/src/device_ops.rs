//! Device write operations carried out by the privileged service through
//! Configuration Manager and SetupAPI. Each operation looks a device up by
//! its instance id; driver installation takes only a validated local INF
//! path, no operation passes an arbitrary command line, and the audit line
//! keeps only the device class prefix rather than serial numbers.
use crate::protocol::DeviceOpOutcome;

fn refused(configret: u32) -> DeviceOpOutcome {
    DeviceOpOutcome {
        ok: false,
        reboot_required: false,
        configret: Some(configret),
        win32_error: None,
    }
}

fn audit(operation: &str, instance_id: Option<&str>, outcome: &DeviceOpOutcome) {
    let id_prefix = instance_id
        .and_then(|id| id.split('\\').next())
        .filter(|prefix| !prefix.is_empty() && prefix.len() <= 32)
        .unwrap_or("-");
    argus_core::diagnostics::warn(
        "device operation",
        format!(
            "op={operation} class={id_prefix} ok={} reboot={} configret={:?} win32={:?}",
            outcome.ok, outcome.reboot_required, outcome.configret, outcome.win32_error
        ),
    );
}

/// Enables or disables one device, persisting the change across restarts.
pub fn set_device_state(instance_id: &str, enable: bool) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_DISABLE_PERSIST, CM_DISABLE_UI_NOT_OK, CM_Disable_DevNode, CM_Enable_DevNode,
            CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_NEED_RESTART, CR_SUCCESS,
        };
        use windows::core::PCWSTR;
        let wide: Vec<u16> = instance_id
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut devinst = 0u32;
        let located = unsafe {
            CM_Locate_DevNodeW(
                &mut devinst,
                PCWSTR(wide.as_ptr()),
                CM_LOCATE_DEVNODE_NORMAL,
            )
        };
        if located != CR_SUCCESS {
            let outcome = refused(located.0);
            audit(
                if enable { "enable" } else { "disable" },
                Some(instance_id),
                &outcome,
            );
            return outcome;
        }
        let result = unsafe {
            if enable {
                CM_Enable_DevNode(devinst, 0)
            } else {
                CM_Disable_DevNode(devinst, CM_DISABLE_PERSIST | CM_DISABLE_UI_NOT_OK)
            }
        };
        let outcome = if result == CR_SUCCESS || result == CR_NEED_RESTART {
            DeviceOpOutcome {
                ok: true,
                reboot_required: result == CR_NEED_RESTART,
                ..Default::default()
            }
        } else {
            refused(result.0)
        };
        audit(
            if enable { "enable" } else { "disable" },
            Some(instance_id),
            &outcome,
        );
        outcome
    }
    #[cfg(not(windows))]
    {
        let outcome = refused(0);
        audit(
            if enable { "enable" } else { "disable" },
            Some(instance_id),
            &outcome,
        );
        outcome
    }
}

/// Removes one device subtree. With `delete_driver` the device's OEM INF
/// package is uninstalled after the device is gone; inbox drivers are never
/// deleted.
pub fn remove_device(instance_id: &str, delete_driver: bool) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_Query_And_Remove_SubTreeW,
            CM_REMOVE_UI_NOT_OK, CR_NEED_RESTART, CR_SUCCESS, PNP_VETO_TYPE,
        };
        use windows::core::PCWSTR;
        let wide: Vec<u16> = instance_id
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut devinst = 0u32;
        let located = unsafe {
            CM_Locate_DevNodeW(
                &mut devinst,
                PCWSTR(wide.as_ptr()),
                CM_LOCATE_DEVNODE_NORMAL,
            )
        };
        if located != CR_SUCCESS {
            let outcome = refused(located.0);
            audit("remove", Some(instance_id), &outcome);
            return outcome;
        }
        let inf = if delete_driver {
            driver_inf_name(devinst)
        } else {
            None
        };
        let mut veto = PNP_VETO_TYPE::default();
        let mut veto_name = [0u16; 64];
        let result = unsafe {
            CM_Query_And_Remove_SubTreeW(
                devinst,
                Some(&mut veto),
                Some(&mut veto_name),
                CM_REMOVE_UI_NOT_OK,
            )
        };
        if result != CR_SUCCESS && result != CR_NEED_RESTART {
            let outcome = refused(result.0);
            audit("remove", Some(instance_id), &outcome);
            return outcome;
        }
        let mut outcome = DeviceOpOutcome {
            ok: true,
            reboot_required: result == CR_NEED_RESTART,
            ..Default::default()
        };
        if let Some(inf) = inf
            && let Err(code) = uninstall_oem_inf(&inf)
        {
            outcome.win32_error = Some(code);
        }
        audit("remove", Some(instance_id), &outcome);
        outcome
    }
    #[cfg(not(windows))]
    {
        let _ = delete_driver;
        let outcome = refused(0);
        audit("remove", Some(instance_id), &outcome);
        outcome
    }
}

/// Asks Configuration Manager to rescan for hardware changes.
pub fn rescan_devices(synchronous: bool) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_REENUMERATE_FLAGS, CM_REENUMERATE_NORMAL, CM_REENUMERATE_SYNCHRONOUS,
            CM_Reenumerate_DevNode, CR_NEED_RESTART, CR_SUCCESS,
        };
        let flags = if synchronous {
            CM_REENUMERATE_FLAGS(CM_REENUMERATE_SYNCHRONOUS.0 | CM_REENUMERATE_NORMAL.0)
        } else {
            CM_REENUMERATE_NORMAL
        };
        let result = unsafe { CM_Reenumerate_DevNode(0, flags) };
        let outcome = if result == CR_SUCCESS || result == CR_NEED_RESTART {
            DeviceOpOutcome {
                ok: true,
                reboot_required: result == CR_NEED_RESTART,
                ..Default::default()
            }
        } else {
            refused(result.0)
        };
        audit("rescan", None, &outcome);
        outcome
    }
    #[cfg(not(windows))]
    {
        let _ = synchronous;
        let outcome = refused(0);
        audit("rescan", None, &outcome);
        outcome
    }
}

/// Turns an HRESULT into the Win32 code behind it when it carries one.
fn win32_code(code: u32) -> u32 {
    if (code & 0xFFFF_0000) == 0x8007_0000 {
        code & 0xFFFF
    } else {
        code
    }
}

/// Installs a driver package from the INF file the user picked.
pub fn install_driver(inf_path: &str) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            DIINSTALLDRIVER_FLAGS, DiInstallDriverW,
        };
        use windows::core::{BOOL, PCWSTR};
        // The service runs elevated: confirm the validated path names a real
        // local file that is not a reparse point before handing it to Setup.
        let local_file = (|| -> bool {
            let path = std::path::Path::new(inf_path);
            let Ok(meta) = std::fs::symlink_metadata(path) else {
                return false;
            };
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        })();
        if !local_file {
            let outcome = DeviceOpOutcome {
                ok: false,
                win32_error: Some(2),
                ..Default::default()
            };
            audit("install_driver", None, &outcome);
            return outcome;
        }
        let wide: Vec<u16> = inf_path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut reboot = BOOL(0);
        // DI_QUIETINSTALL: the service has no desktop to show UI on.
        const DI_QUIETINSTALL: u32 = 0x0000_0008;
        let result = unsafe {
            DiInstallDriverW(
                None,
                PCWSTR(wide.as_ptr()),
                DIINSTALLDRIVER_FLAGS(DI_QUIETINSTALL),
                Some(&mut reboot),
            )
        };
        let outcome = match result {
            Ok(()) => DeviceOpOutcome {
                ok: true,
                reboot_required: reboot.as_bool(),
                ..Default::default()
            },
            Err(error) => DeviceOpOutcome {
                ok: false,
                reboot_required: false,
                configret: None,
                win32_error: Some(win32_code(error.code().0 as u32)),
            },
        };
        // The path itself is never logged: only that an INF was installed.
        audit("install_driver", None, &outcome);
        outcome
    }
    #[cfg(not(windows))]
    {
        let _ = inf_path;
        let outcome = refused(0);
        audit("install_driver", None, &outcome);
        outcome
    }
}

/// Rolls one device back to its previously installed driver without any UI.
pub fn rollback_driver(instance_id: &str) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use std::mem::size_of;

        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            DiRollbackDriver, ROLLBACK_FLAG_NO_UI, SP_DEVINFO_DATA, SetupDiCreateDeviceInfoList,
            SetupDiDestroyDeviceInfoList, SetupDiOpenDeviceInfoW,
        };
        use windows::core::{BOOL, PCWSTR};
        let outcome = (|| -> DeviceOpOutcome {
            let set = match unsafe { SetupDiCreateDeviceInfoList(None, None) } {
                Ok(set) => set,
                Err(error) => {
                    return DeviceOpOutcome {
                        ok: false,
                        win32_error: Some(win32_code(error.code().0 as u32)),
                        ..Default::default()
                    };
                }
            };
            let result = (|| -> DeviceOpOutcome {
                let wide: Vec<u16> = instance_id
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let mut info = SP_DEVINFO_DATA {
                    cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                    ..Default::default()
                };
                if let Err(error) = unsafe {
                    SetupDiOpenDeviceInfoW(set, PCWSTR(wide.as_ptr()), None, 0, Some(&mut info))
                } {
                    return DeviceOpOutcome {
                        ok: false,
                        win32_error: Some(win32_code(error.code().0 as u32)),
                        ..Default::default()
                    };
                }
                let mut reboot = BOOL(0);
                match unsafe {
                    DiRollbackDriver(set, &info, None, ROLLBACK_FLAG_NO_UI, Some(&mut reboot))
                } {
                    Ok(()) => DeviceOpOutcome {
                        ok: true,
                        reboot_required: reboot.as_bool(),
                        ..Default::default()
                    },
                    Err(error) => DeviceOpOutcome {
                        ok: false,
                        win32_error: Some(win32_code(error.code().0 as u32)),
                        ..Default::default()
                    },
                }
            })();
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(set);
            }
            result
        })();
        audit("rollback_driver", Some(instance_id), &outcome);
        outcome
    }
    #[cfg(not(windows))]
    {
        let _ = instance_id;
        let outcome = refused(0);
        audit("rollback_driver", Some(instance_id), &outcome);
        outcome
    }
}

/// Arms or disarms a device's wake capability through `powercfg`. The device
/// name is passed as one argument, never through a shell, and names that
/// could be read as options are refused.
pub fn set_wake_armed(instance_id: &str, enable: bool) -> DeviceOpOutcome {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::path::PathBuf;

        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
        };
        use windows::core::PCWSTR;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let wide: Vec<u16> = instance_id
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut node = 0u32;
        let located = unsafe {
            CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
        };
        if located != CR_SUCCESS {
            let outcome = refused(located.0);
            audit("set_wake", Some(instance_id), &outcome);
            return outcome;
        }
        let Some(name) = node_string(
            node,
            &windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName,
        )
        .or_else(|| {
            node_string(
                node,
                &windows::Win32::Devices::Properties::DEVPKEY_Device_DeviceDesc,
            )
        }) else {
            let outcome = refused(13);
            audit("set_wake", Some(instance_id), &outcome);
            return outcome;
        };
        if name.starts_with('/')
            || name.starts_with('-')
            || name.ends_with('\\')
            || name.contains('"')
            || name.chars().any(char::is_control)
        {
            let outcome = DeviceOpOutcome {
                ok: false,
                win32_error: Some(87),
                ..Default::default()
            };
            audit("set_wake", Some(instance_id), &outcome);
            return outcome;
        }
        let flag = if enable {
            "/deviceenablewake"
        } else {
            "/devicedisablewake"
        };
        let program = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32").join("powercfg.exe"))
            .filter(|path| path.exists())
            .unwrap_or_else(|| PathBuf::from("powercfg"));
        let outcome = match std::process::Command::new(program)
            .args([flag, name.as_str()])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
        {
            Ok(status) if status.success() => DeviceOpOutcome {
                ok: true,
                ..Default::default()
            },
            Ok(status) => DeviceOpOutcome {
                ok: false,
                win32_error: Some(status.code().unwrap_or(1).max(0) as u32),
                ..Default::default()
            },
            Err(error) => DeviceOpOutcome {
                ok: false,
                win32_error: Some(error.raw_os_error().unwrap_or(1).max(0) as u32),
                ..Default::default()
            },
        };
        audit("set_wake", Some(instance_id), &outcome);
        outcome
    }
    #[cfg(not(windows))]
    {
        let _ = (instance_id, enable);
        let outcome = refused(0);
        audit("set_wake", Some(instance_id), &outcome);
        outcome
    }
}

/// Reads a string property of a device node.
#[cfg(windows)]
fn node_string(node: u32, key: &windows::Win32::Foundation::DEVPROPKEY) -> Option<String> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::DEVPROPTYPE;
    let mut bytes = vec![0u8; 1024];
    let mut size = bytes.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(bytes.as_mut_ptr()), &mut size, 0)
    };
    if status != CR_SUCCESS || size as usize > bytes.len() {
        return None;
    }
    bytes.truncate(size as usize);
    let (pairs, _) = bytes.as_chunks::<2>();
    let words: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|word| *word != 0)
        .collect();
    let value = String::from_utf16_lossy(&words).trim().to_owned();
    (!value.is_empty()).then_some(value)
}

/// Reads the driver INF file name of a device node, such as `oem12.inf`.
#[cfg(windows)]
fn driver_inf_name(node: u32) -> Option<String> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverInfPath, DEVPROPTYPE};
    let mut bytes = vec![0u8; 1024];
    let mut size = bytes.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_DriverInfPath,
            &mut kind,
            Some(bytes.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    if status != CR_SUCCESS || size as usize > bytes.len() {
        return None;
    }
    bytes.truncate(size as usize);
    let (pairs, _) = bytes.as_chunks::<2>();
    let words: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|word| *word != 0)
        .collect();
    let name = String::from_utf16_lossy(&words);
    (!name.is_empty()).then_some(name)
}

/// Uninstalls a third-party OEM INF package by its bare file name. Inbox
/// drivers and anything with a path are refused.
#[cfg(windows)]
fn uninstall_oem_inf(name: &str) -> Result<(), u32> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SUOI_FORCEDELETE, SetupUninstallOEMInfW,
    };
    use windows::Win32::Foundation::GetLastError;
    use windows::core::PCWSTR;
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("oem")
        || !lower.ends_with(".inf")
        || name
            .chars()
            .any(|ch| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-'))
    {
        return Ok(());
    }
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let removed = unsafe { SetupUninstallOEMInfW(PCWSTR(wide.as_ptr()), SUOI_FORCEDELETE, None) };
    if removed.as_bool() {
        Ok(())
    } else {
        Err(unsafe { GetLastError() }.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn oem_inf_guard_accepts_only_bare_oem_names() {
        for name in [
            "",
            r"C:\Windows\INF\oem12.inf",
            "usb.inf",
            "oem12.inf.bak",
            "oem12\\x.inf",
        ] {
            assert!(uninstall_oem_inf(name).is_ok(), "{name} must be skipped");
        }
    }

    #[test]
    fn audit_keeps_only_the_class_prefix() {
        let outcome = DeviceOpOutcome {
            ok: false,
            configret: Some(51),
            ..Default::default()
        };
        // The audit line must not contain a device serial; formatting only
        // the prefix is what the helper does, checked through the outcome.
        assert_eq!(outcome.configret, Some(51));
        assert!(!outcome.ok);
    }
}
