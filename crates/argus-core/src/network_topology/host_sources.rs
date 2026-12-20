//! Read-only Windows host sources for authoritative topology associations.
//!
//! * HCN (`computenetwork.dll`) reports explicit Hyper-V virtual networks and
//!   endpoints. The IP Helper table APIs report the live routing and neighbor
//!   state. No packets are captured, no policy is changed and no driver is
//!   installed here.
//!
//! Every source is best-effort: an access-denied or unsupported query leaves
//! the corresponding cached rows empty and is reported through the diagnostics
//! channel at most once per [`WARN_INTERVAL`]. The sampling thread never blocks
//! on a slow source beyond the direct FFI call; results are cached on independent
//! TTLs so HCN COM enumeration does not run every second.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use serde_json::Value;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIpForwardTable2, GetIpNetTable2, MIB_IPFORWARD_TABLE2, MIB_IPNET_TABLE2,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::HostComputeNetwork::{
    HcnCloseEndpoint, HcnCloseNetwork, HcnEnumerateEndpoints, HcnEnumerateNetworks,
    HcnOpenEndpoint, HcnOpenNetwork, HcnQueryEndpointProperties, HcnQueryNetworkProperties,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use super::{AssociationInput, HcnEndpointInfo, HcnNetworkInfo, NeighborInfo, RouteInfo};

const HCN_TTL: Duration = Duration::from_secs(10);
const TABLE_TTL: Duration = Duration::from_secs(5);
const WARN_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default)]
struct HcnRows {
    networks: Vec<HcnNetworkInfo>,
    endpoints: Vec<HcnEndpointInfo>,
}

#[derive(Default)]
struct TableRows {
    routes: Vec<RouteInfo>,
    neighbors: Vec<NeighborInfo>,
}

pub(crate) struct HostAssociationSource {
    hcn: HcnRows,
    tables: TableRows,
    hcn_at: Option<Instant>,
    tables_at: Option<Instant>,
    last_warn: Option<Instant>,
}

impl Default for HostAssociationSource {
    fn default() -> Self {
        Self::new()
    }
}

impl HostAssociationSource {
    pub(crate) fn new() -> Self {
        Self {
            hcn: HcnRows::default(),
            tables: TableRows::default(),
            hcn_at: None,
            tables_at: None,
            last_warn: None,
        }
    }

    /// Returns the cached association rows, refreshing each source only when
    /// its TTL elapsed. `observed_at_ms` is the caller's sample clock.
    pub(crate) fn sample(&mut self, observed_at_ms: i64) -> AssociationInput {
        let now = Instant::now();
        if self
            .hcn_at
            .is_none_or(|at| now.duration_since(at) >= HCN_TTL)
        {
            match read_hcn() {
                Ok(rows) => self.hcn = rows,
                Err(code) => self.warn("hcn", code),
            }
            self.hcn_at = Some(now);
        }
        if self
            .tables_at
            .is_none_or(|at| now.duration_since(at) >= TABLE_TTL)
        {
            match read_tables() {
                Ok(rows) => self.tables = rows,
                Err(code) => self.warn("iphelper", code),
            }
            self.tables_at = Some(now);
        }
        AssociationInput {
            hcn_networks: self.hcn.networks.clone(),
            hcn_endpoints: self.hcn.endpoints.clone(),
            routes: self.tables.routes.clone(),
            neighbors: self.tables.neighbors.clone(),
            observed_at_ms,
        }
    }

    fn warn(&mut self, source: &'static str, code: i32) {
        let now = Instant::now();
        if self
            .last_warn
            .is_none_or(|at| now.duration_since(at) >= WARN_INTERVAL)
        {
            crate::diagnostics::warn(
                "topology.assoc",
                format_args!("{source} association query unavailable: hresult/win32={code}"),
            );
            self.last_warn = Some(now);
        }
    }
}

// ---------------------------------------------------------------------------
// HCN
// ---------------------------------------------------------------------------

fn read_hcn() -> Result<HcnRows, i32> {
    let mut networks = Vec::new();
    let mut endpoints = Vec::new();
    unsafe {
        let mut raw = PWSTR::null();
        HcnEnumerateNetworks(PCWSTR::null(), &mut raw, None).map_err(|e| e.code().0)?;
        let network_ids: Vec<String> = serde_json::from_str(&take_pwstr(raw)).unwrap_or_default();
        for id_text in network_ids {
            let Some(guid) = parse_guid(&id_text) else {
                continue;
            };
            let mut handle = std::ptr::null_mut();
            if HcnOpenNetwork(&guid, &mut handle, None).is_err() {
                continue;
            }
            if let Ok(Some(v)) =
                query_json(|out| HcnQueryNetworkProperties(handle, PCWSTR::null(), out, None))
            {
                networks.push(HcnNetworkInfo {
                    id: json_id(&v, &id_text),
                    name: json_str(&v, &["Name"]).unwrap_or_default(),
                    kind: json_str(&v, &["Type"]),
                });
            }
            let _ = HcnCloseNetwork(handle);
        }

        let mut raw = PWSTR::null();
        HcnEnumerateEndpoints(PCWSTR::null(), &mut raw, None).map_err(|e| e.code().0)?;
        let endpoint_ids: Vec<String> = serde_json::from_str(&take_pwstr(raw)).unwrap_or_default();
        for id_text in endpoint_ids {
            let Some(guid) = parse_guid(&id_text) else {
                continue;
            };
            let mut handle = std::ptr::null_mut();
            if HcnOpenEndpoint(&guid, &mut handle, None).is_err() {
                continue;
            }
            if let Ok(Some(v)) =
                query_json(|out| HcnQueryEndpointProperties(handle, PCWSTR::null(), out, None))
            {
                let network_id =
                    json_str(&v, &["HostComputeNetwork", "VirtualNetwork", "NetworkId"])
                        .map(|s| normalize_id(&s))
                        .unwrap_or_default();
                endpoints.push(HcnEndpointInfo {
                    id: json_str(&v, &["ID", "Id"]).unwrap_or_else(|| normalize_id(&id_text)),
                    network_id,
                    name: json_str(&v, &["Name"]),
                    mac: json_str(&v, &["MacAddress"]),
                    ip: endpoint_ip(&v),
                    interface_guid: json_str(
                        &v,
                        &["NetInterfaceId", "InterfaceId", "InterfaceGuid"],
                    ),
                });
            }
            let _ = HcnCloseEndpoint(handle);
        }
    }
    Ok(HcnRows {
        networks,
        endpoints,
    })
}

/// Runs a properties query and parses the returned JSON object.
unsafe fn query_json(
    call: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> Result<Option<Value>, i32> {
    let mut raw = PWSTR::null();
    call(&mut raw).map_err(|e| e.code().0)?;
    let text = unsafe { take_pwstr(raw) };
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&text).map(Some).map_err(|_| -1)
}

/// Copies an HCN-allocated wide string and releases it with the COM allocator.
unsafe fn take_pwstr(raw: PWSTR) -> String {
    unsafe {
        if raw.is_null() {
            return String::new();
        }
        let text = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        text
    }
}

fn endpoint_ip(v: &Value) -> Option<String> {
    if let Some(ip) = json_str(v, &["IpAddress", "IPAddress"]) {
        return Some(ip);
    }
    v.get("IpConfig")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| json_str(item, &["IpAddress", "IPAddress"]))
}

fn json_str(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        v.get(*key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
    })
}

fn json_id(v: &Value, fallback: &str) -> String {
    json_str(v, &["ID", "Id"])
        .map(|s| normalize_id(&s))
        .unwrap_or_else(|| normalize_id(fallback))
}

/// Normalizes GUID-like ids to 32 lowercase hex digits; leaves other ids intact.
fn normalize_id(raw: &str) -> String {
    let hex: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() == 32 {
        hex
    } else {
        raw.trim().to_string()
    }
}

fn parse_guid(raw: &str) -> Option<GUID> {
    let cleaned = raw.trim().trim_matches(['{', '}']);
    let groups: Vec<&str> = cleaned.split('-').collect();
    if groups.len() != 5 {
        return None;
    }
    let data1 = u32::from_str_radix(groups[0], 16).ok()?;
    let data2 = u16::from_str_radix(groups[1], 16).ok()?;
    let data3 = u16::from_str_radix(groups[2], 16).ok()?;
    let tail_hex = format!("{}{}", groups[3], groups[4]);
    if tail_hex.len() != 16 || !tail_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut data4 = [0u8; 8];
    for (i, byte) in data4.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&tail_hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(GUID {
        data1,
        data2,
        data3,
        data4,
    })
}

// ---------------------------------------------------------------------------
// IP Helper: routes and neighbors
// ---------------------------------------------------------------------------

fn read_tables() -> Result<TableRows, i32> {
    let mut routes = Vec::new();
    let mut neighbors = Vec::new();
    unsafe {
        let mut forward: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
        let rc = GetIpForwardTable2(AF_UNSPEC, &mut forward);
        if rc.0 == 0 && !forward.is_null() {
            let table = &*forward;
            let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
            for row in rows {
                let prefix_len = row.DestinationPrefix.PrefixLength;
                let destination = sockaddr_to_ip(&row.DestinationPrefix.Prefix)
                    .map(|ip| format!("{ip}/{prefix_len}"))
                    .unwrap_or_default();
                if destination.is_empty() {
                    continue;
                }
                let next_hop = sockaddr_to_ip(&row.NextHop).filter(|ip| !is_unspecified(ip));
                routes.push(RouteInfo {
                    if_luid: row.InterfaceLuid.Value,
                    destination,
                    next_hop: next_hop.map(|ip| ip.to_string()),
                });
            }
            FreeMibTable(forward as *const core::ffi::c_void);
        } else if rc.0 != 0 {
            return Err(rc.0 as i32);
        }

        let mut net: *mut MIB_IPNET_TABLE2 = std::ptr::null_mut();
        let rc = GetIpNetTable2(AF_UNSPEC, &mut net);
        if rc.0 == 0 && !net.is_null() {
            let table = &*net;
            let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
            for row in rows {
                let Some(ip) = sockaddr_to_ip(&row.Address) else {
                    continue;
                };
                let len = (row.PhysicalAddressLength as usize).min(32);
                let mac = if len > 0 {
                    Some(
                        row.PhysicalAddress[..len]
                            .iter()
                            .map(|b| format!("{b:02X}"))
                            .collect::<Vec<_>>()
                            .join("-"),
                    )
                } else {
                    None
                };
                neighbors.push(NeighborInfo {
                    if_luid: row.InterfaceLuid.Value,
                    ip: ip.to_string(),
                    mac,
                    state: row.State.0.max(0) as u32,
                });
            }
            FreeMibTable(net as *const core::ffi::c_void);
        } else if rc.0 != 0 {
            return Err(rc.0 as i32);
        }
    }
    Ok(TableRows { routes, neighbors })
}

fn is_unspecified(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets() == [0, 0, 0, 0],
        IpAddr::V6(v6) => v6.segments() == [0; 8],
    }
}

/// Converts a `SOCKADDR_INET` union to [`IpAddr`].
///
/// # Safety
/// The caller must pass a valid initialized socket-address union as returned
/// by the IP Helper table APIs.
unsafe fn sockaddr_to_ip(addr: &SOCKADDR_INET) -> Option<IpAddr> {
    unsafe {
        match addr.si_family {
            AF_INET => {
                let raw = u32::from_be(addr.Ipv4.sin_addr.S_un.S_addr);
                Some(IpAddr::V4(Ipv4Addr::from(raw)))
            }
            AF_INET6 => {
                let bytes = addr.Ipv6.sin6_addr.u.Byte;
                Some(IpAddr::V6(Ipv6Addr::from(bytes)))
            }
            _ => None,
        }
    }
}
