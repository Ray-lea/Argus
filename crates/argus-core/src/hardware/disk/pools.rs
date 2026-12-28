//! Read-only lookup of Storage Spaces pool membership.
//!
//! A Storage Spaces virtual disk reports its pool GUID in its device
//! descriptor, but a member disk does not: only GPT members carry the pool
//! name in their protective partition, and MBR members carry nothing. WMI's
//! `MSFT_StoragePoolToPhysicalDisk` association is the one place Windows
//! exposes all members.
//!
//! WMI only answers once COM security allows impersonation, and that has to
//! be set before any COM interface is created in the process. The UI toolkit
//! claims that setting as soon as it starts, so the lookup runs in a
//! short-lived copy of this executable (`--storage-pools`) that sets COM up
//! before anything else and prints the map as JSON. Nothing is written, no
//! privilege is requested and no other program is started.
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// The argument that turns this executable into the pool lookup helper.
pub const POOL_HELPER_ARG: &str = "--storage-pools";

/// The pool GUID of physical disk `index`, if it is a pool member.
pub(super) fn pool_id(index: u32) -> Option<&'static str> {
    static POOLS: OnceLock<HashMap<u32, String>> = OnceLock::new();
    POOLS.get_or_init(lookup).get(&index).map(String::as_str)
}

/// Prints `{"<disk number>": "<pool GUID>"}` for every Storage Spaces member.
pub fn print_storage_pools() {
    let map = query();
    if let Ok(json) = serde_json::to_string(&map) {
        println!("{json}");
    }
}

/// Runs the helper and reads the map it prints; an empty map when the helper
/// cannot be run or answers nothing, so grouping falls back to the partition
/// tables.
fn lookup() -> HashMap<u32, String> {
    let Ok(exe) = std::env::current_exe() else {
        return HashMap::new();
    };
    let mut command = std::process::Command::new(exe);
    command
        .arg(POOL_HELPER_ARG)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = command.spawn() else {
        return HashMap::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        return HashMap::new();
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = tx.send(text);
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() >= std::time::Duration::from_secs(10) => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(15)),
            Err(_) => {
                let _ = child.kill();
                break;
            }
        }
    }
    let text = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_default();
    let _ = reader.join();
    serde_json::from_str(&text).unwrap_or_default()
}

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I4, VT_UI4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_GENERIC_FLAG_TYPE,
};
use windows::core::{BSTR, GUID, Interface};

/// CLSID_WbemLocator, from wbemcli.h.
const WBEM_LOCATOR: GUID = GUID::from_u128(0x4590f811_1d3a_11d0_891f_00aa004b2e24);
const NAMESPACE: &str = "root\\Microsoft\\Windows\\Storage";
const QUERY_FLAGS: WBEM_GENERIC_FLAG_TYPE = WBEM_GENERIC_FLAG_TYPE(0);

/// Asks WMI which pool each member disk belongs to. Runs in the helper
/// process, before any other COM user has set the process security.
fn query() -> HashMap<u32, String> {
    let mut out = HashMap::new();
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    // WMI refuses queries unless the process allows impersonation, and that
    // has to be set before any COM interface is created.
    unsafe {
        let _ = CoInitializeSecurity(
            None,
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
            None,
        );
    }
    if let Some(services) = connect() {
        let primordial = primordial_pools(&services);
        match query_class(
            &services,
            "SELECT DeviceId, ObjectId FROM MSFT_PhysicalDisk",
        ) {
            Err(code) => log::warn!(target: "argus::disk", "wmi physical query: {code:?}"),
            Ok(disks) => {
                let mut by_member = HashMap::new();
                for disk in &disks {
                    if let (Some(path), Some(id)) =
                        (text(disk, "ObjectId"), number(disk, "DeviceId"))
                        && let Some(guid) = path_guid(&path)
                    {
                        by_member.insert(guid, id);
                    }
                }
                match query_class(&services, "SELECT * FROM MSFT_StoragePoolToPhysicalDisk") {
                    Err(code) => {
                        log::warn!(target: "argus::disk", "wmi association query: {code:?}")
                    }
                    Ok(links) => {
                        for link in &links {
                            let (Some(member), Some(pool)) =
                                (text(link, "PhysicalDisk"), text(link, "StoragePool"))
                            else {
                                continue;
                            };
                            let (Some(member), Some(pool)) = (path_guid(&member), path_guid(&pool))
                            else {
                                continue;
                            };
                            // Every disk also belongs to the primordial pool;
                            // only real pools group disks.
                            if primordial.contains(&pool) {
                                continue;
                            }
                            if let Some(id) = by_member.get(&member) {
                                out.insert(*id, pool);
                            }
                        }
                    }
                }
            }
        }
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
    out
}

/// The GUIDs of the system's primordial pools, which contain every disk.
fn primordial_pools(services: &IWbemServices) -> HashSet<String> {
    let mut out = HashSet::new();
    if let Ok(pools) = query_class(services, "SELECT * FROM MSFT_StoragePool") {
        for pool in &pools {
            if flag(pool, "IsPrimordial")
                && let Some(guid) = text(pool, "UniqueId")
            {
                out.insert(guid.trim_matches(['{', '}']).to_ascii_lowercase());
            }
        }
    }
    out
}

/// Lets the proxies built on this thread impersonate the caller.
fn blanket<T: Interface>(proxy: &T) -> windows::core::Result<()> {
    let unknown: windows::core::IUnknown = proxy.cast()?;
    unsafe {
        CoSetProxyBlanket(
            &unknown,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }
}

fn connect() -> Option<IWbemServices> {
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WBEM_LOCATOR, None, CLSCTX_INPROC_SERVER).ok()? };
    let services = unsafe {
        locator
            .ConnectServer(
                &BSTR::from(NAMESPACE),
                &BSTR::from(""),
                &BSTR::from(""),
                &BSTR::from(""),
                0,
                &BSTR::from(""),
                None,
            )
            .ok()?
    };
    let _ = blanket(&services);
    Some(services)
}

fn query_class(
    services: &IWbemServices,
    wql: &str,
) -> windows::core::Result<Vec<IWbemClassObject>> {
    let enumerator =
        unsafe { services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(wql), QUERY_FLAGS, None)? };
    let _ = blanket(&enumerator);
    let mut out = Vec::new();
    loop {
        let mut batch: [Option<IWbemClassObject>; 16] = std::array::from_fn(|_| None);
        let mut returned = 0u32;
        let hr = unsafe { enumerator.Next(-1, &mut batch, &mut returned) };
        if hr.is_err() || returned == 0 {
            break;
        }
        out.extend(batch[..returned as usize].iter().flatten().cloned());
        if returned < batch.len() as u32 {
            break;
        }
    }
    Ok(out)
}

/// A property's string value.
fn text(object: &IWbemClassObject, name: &str) -> Option<String> {
    let value = get(object, name)?;
    let data = unsafe { &value.Anonymous.Anonymous.Anonymous };
    if unsafe { value.Anonymous.Anonymous.vt } == VT_BSTR {
        Some(unsafe { &data.bstrVal }.display().to_string())
    } else {
        None
    }
}

/// A property's integer value; `DeviceId` arrives as a string.
fn number(object: &IWbemClassObject, name: &str) -> Option<u32> {
    let value = get(object, name)?;
    let data = unsafe { &value.Anonymous.Anonymous.Anonymous };
    match unsafe { value.Anonymous.Anonymous.vt } {
        VT_BSTR => unsafe { &data.bstrVal }
            .display()
            .to_string()
            .trim()
            .parse()
            .ok(),
        VT_I4 => Some(unsafe { data.lVal } as u32),
        VT_UI4 => Some(unsafe { data.ulVal }),
        _ => None,
    }
}

/// A property's boolean value.
fn flag(object: &IWbemClassObject, name: &str) -> bool {
    let Some(value) = get(object, name) else {
        return false;
    };
    let data = unsafe { &value.Anonymous.Anonymous.Anonymous };
    let is_bool = unsafe { value.Anonymous.Anonymous.vt } == VT_BOOL;
    is_bool && unsafe { data.boolVal.0 != 0 }
}

fn get(object: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { object.Get(&BSTR::from(name), 0, &mut value, None, None) }.ok()?;
    Some(value)
}

/// The GUID at the end of a WMI object path, e.g. `…:SP:{47ceebe9-…}` or
/// `…:PD:{12d325ce-…}`.
fn path_guid(path: &str) -> Option<String> {
    let (_, rest) = path.rsplit_once('{')?;
    let (guid, _) = rest.split_once('}')?;
    (!guid.is_empty()).then(|| guid.to_ascii_lowercase())
}

/// A GUID in the on-disk (mixed-endian) byte order, as a canonical string.
pub(super) fn guid_string(bytes: &[u8]) -> String {
    let d1 = u32::from_le_bytes(bytes[0..4].try_into().unwrap_or_default());
    let d2 = u16::from_le_bytes(bytes[4..6].try_into().unwrap_or_default());
    let d3 = u16::from_le_bytes(bytes[6..8].try_into().unwrap_or_default());
    format!(
        "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}
