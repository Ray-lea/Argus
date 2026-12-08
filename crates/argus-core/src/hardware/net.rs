//! Network adapters: throughput from the interface table, addresses from
//! GetAdaptersAddresses.

use std::sync::Arc;
#[cfg(windows)]
use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfTable2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
#[cfg(windows)]
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
#[cfg(windows)]
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};

#[cfg(windows)]
use crate::util::{AlignedBuf, from_wide};

#[cfg(windows)]
const ADDRESS_REFRESH: Duration = Duration::from_secs(10);
#[cfg(windows)]
const IF_TYPE_ETHERNET: u32 = 6;
#[cfg(windows)]
const IF_TYPE_LOOPBACK: u32 = 24;
#[cfg(windows)]
const IF_TYPE_WIFI: u32 = 71;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NicInfo {
    /// Interface LUID, as a string.
    pub id: String,
    #[serde(skip)]
    pub(crate) history_guid: String,
    /// User-visible connection name, e.g. `以太网`, `WLAN`.
    pub name: String,
    /// Adapter model, e.g. `Intel(R) Wi-Fi 6E AX211`.
    pub description: String,
    /// `ethernet` | `wifi` | `virtual` | `other`
    pub kind: &'static str,
    /// Link speed in bits per second.
    pub link_speed: u64,
    pub mac: Option<String>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NicInfoWire {
    id: String,
    name: String,
    description: String,
    kind: String,
    link_speed: u64,
    mac: Option<String>,
    ipv4: Vec<String>,
    ipv6: Vec<String>,
}

impl<'de> serde::Deserialize<'de> for NicInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = <NicInfoWire as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Self {
            id: w.id,
            history_guid: String::new(),
            name: w.name,
            description: w.description,
            kind: if w.kind.is_empty() {
                ""
            } else {
                crate::serde_intern::intern(&w.kind, crate::serde_intern::NIC_KINDS)
            },
            link_speed: w.link_speed,
            mac: w.mac,
            ipv4: w.ipv4,
            ipv6: w.ipv6,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NicStats {
    pub info: Arc<NicInfo>,
    /// Bytes per second.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub rx: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub tx: u64,
}

#[cfg(windows)]
pub(crate) struct NicTracker {
    prev: HashMap<u64, (u64, u64)>,
    infos: HashMap<u64, Arc<NicInfo>>,
    addresses: HashMap<u64, (Vec<String>, Vec<String>)>,
    addresses_at: Option<Instant>,
    last: Option<Instant>,
}

#[cfg(windows)]
impl NicTracker {
    pub fn new() -> Self {
        Self {
            prev: HashMap::new(),
            infos: HashMap::new(),
            addresses: HashMap::new(),
            addresses_at: None,
            last: None,
        }
    }

    pub fn sample(&mut self) -> Vec<NicStats> {
        const MAX_RATE_INTERVAL_SECS: f64 = 35.0;
        let now = Instant::now();
        let secs = self
            .last
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .filter(|&s| s > 0.0 && s <= MAX_RATE_INTERVAL_SECS);
        self.last = Some(now);

        if self
            .addresses_at
            .is_none_or(|t| t.elapsed() > ADDRESS_REFRESH)
        {
            self.addresses = adapter_addresses();
            self.addresses_at = Some(now);
            self.infos.clear(); // rebuilt below with fresh addresses
        }

        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
            return Vec::new();
        }
        let rows = unsafe {
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
        };

        let mut out = Vec::new();
        let mut next_prev = HashMap::new();
        for row in rows {
            if !wanted(row) {
                continue;
            }
            let luid = unsafe { row.InterfaceLuid.Value };
            let info = self
                .infos
                .entry(luid)
                .or_insert_with(|| Arc::new(describe(row, self.addresses.get(&luid))))
                .clone();
            let (rx, tx) = match (self.prev.get(&luid), secs) {
                (Some(&(pin, pout)), Some(s)) if s > 0.0 => (
                    (row.InOctets.saturating_sub(pin) as f64 / s) as u64,
                    (row.OutOctets.saturating_sub(pout) as f64 / s) as u64,
                ),
                _ => (0, 0),
            };
            next_prev.insert(luid, (row.InOctets, row.OutOctets));
            out.push(NicStats { info, rx, tx });
        }
        unsafe { FreeMibTable(table.cast()) };
        self.prev = next_prev;

        // Physical adapters first, busiest-capable first.
        out.sort_by_key(|n| {
            (
                n.info.kind == "virtual",
                std::cmp::Reverse(n.info.link_speed),
            )
        });
        out
    }
}

#[cfg(windows)]
mod ops {
    use super::*;

    /// Connected, non-loopback interfaces, excluding the per-filter-driver
    /// duplicates Windows lists for every adapter.
    pub(super) fn wanted(row: &MIB_IF_ROW2) -> bool {
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        let hardware = flags & 0x01 != 0;
        let filter = flags & 0x02 != 0;
        if filter || row.Type == IF_TYPE_LOOPBACK || row.OperStatus != IfOperStatusUp {
            return false;
        }
        hardware || row.InOctets.saturating_add(row.OutOctets) > 0
    }

    pub(super) fn describe(
        row: &MIB_IF_ROW2,
        addrs: Option<&(Vec<String>, Vec<String>)>,
    ) -> NicInfo {
        let hardware = row.InterfaceAndOperStatusFlags._bitfield & 0x01 != 0;
        let mac_len = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
        let mac = (mac_len == 6).then(|| {
            row.PhysicalAddress[..6]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join("-")
        });
        let (ipv4, ipv6) = addrs.cloned().unwrap_or_default();
        NicInfo {
            id: unsafe { row.InterfaceLuid.Value }.to_string(),
            history_guid: format!("{:032x}", row.InterfaceGuid.to_u128()),
            name: from_wide(&row.Alias),
            description: from_wide(&row.Description),
            kind: match row.Type {
                _ if !hardware => "virtual",
                IF_TYPE_ETHERNET => "ethernet",
                IF_TYPE_WIFI => "wifi",
                _ => "other",
            },
            link_speed: row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed),
            mac,
            ipv4,
            ipv6,
        }
    }

    /// Unicast addresses per interface LUID.
    pub(super) fn adapter_addresses() -> HashMap<u64, (Vec<String>, Vec<String>)> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        adapter_addresses_with_query(|buffer, size| unsafe {
            GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buffer), size)
        })
    }

    pub(super) fn adapter_addresses_with_query(
        mut query: impl FnMut(*mut IP_ADAPTER_ADDRESSES_LH, &mut u32) -> u32,
    ) -> HashMap<u64, (Vec<String>, Vec<String>)> {
        const MAX_ADDR_BYTES: usize = 16 * 1024 * 1024;
        let mut map = HashMap::new();
        let mut size = 16 * 1024u32;
        let Some(mut buf) = AlignedBuf::try_with_capacity(size as usize) else {
            return map;
        };
        let mut completed = false;
        for _ in 0..3 {
            let err = query(buf.as_mut_ptr().cast(), &mut size);
            match err {
                0 => {
                    completed = true;
                    break;
                }
                111 => {
                    // ERROR_BUFFER_OVERFLOW
                    if size as usize > MAX_ADDR_BYTES || buf.len() >= MAX_ADDR_BYTES {
                        return map;
                    }
                    let next = (size as usize)
                        .max(buf.len().saturating_mul(2))
                        .min(MAX_ADDR_BYTES);
                    if next <= buf.len() || !buf.try_grow_to(next) {
                        return map;
                    }
                    size = buf.len() as u32;
                }
                _ => return map,
            }
        }
        // Failed calls do not provide a valid linked list, even after resizing.
        if !completed {
            crate::diagnostics::warn("network.addresses", crate::diagnostics::code(111));
            return map;
        }

        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = unsafe { &*cur };
            let (mut v4, mut v6) = (Vec::new(), Vec::new());
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let ua = unsafe { &*u };
                let sa = ua.Address.lpSockaddr;
                let len = ua.Address.iSockaddrLength as usize;
                if !sa.is_null() && len >= 8 {
                    let bytes = unsafe { std::slice::from_raw_parts(sa as *const u8, len) };
                    let family = u16::from_le_bytes([bytes[0], bytes[1]]);
                    if family == AF_INET.0 && len >= 8 {
                        v4.push(Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]).to_string());
                    } else if family == AF_INET6.0 && len >= 24 {
                        let mut octets = [0u8; 16];
                        octets.copy_from_slice(&bytes[8..24]);
                        let ip = Ipv6Addr::from(octets);
                        // Link-local addresses are noise for most users; keep global ones.
                        if !ip.is_unicast_link_local() {
                            v6.push(ip.to_string());
                        }
                    }
                }
                u = ua.Next;
            }
            map.insert(unsafe { a.Luid.Value }, (v4, v6));
            cur = a.Next;
        }
        map
    }
}

#[cfg(all(test, windows))]
use ops::adapter_addresses_with_query;
#[cfg(windows)]
use ops::{adapter_addresses, describe, wanted};

#[cfg(all(test, windows))]
mod tests {
    use super::adapter_addresses_with_query;
    use windows::Win32::NetworkManagement::IpHelper::IP_ADAPTER_ADDRESSES_LH;

    #[test]
    fn exhausted_retries_never_consume_failed_output() {
        let mut calls = 0;
        let addresses = adapter_addresses_with_query(|buffer, size| {
            calls += 1;
            // The error-path contents are deliberately plausible, but invalid.
            unsafe {
                *buffer = IP_ADAPTER_ADDRESSES_LH::default();
                (*buffer).Luid.Value = 123;
            }
            *size *= 2;
            111
        });
        assert_eq!(calls, 3);
        assert!(addresses.is_empty());
    }

    #[test]
    fn successful_retry_uses_only_the_completed_response() {
        let mut calls = 0;
        let addresses = adapter_addresses_with_query(|buffer, size| {
            calls += 1;
            unsafe {
                *buffer = IP_ADAPTER_ADDRESSES_LH::default();
                (*buffer).Luid.Value = if calls == 1 { 123 } else { 456 };
            }
            if calls == 1 {
                *size *= 2;
                111
            } else {
                0
            }
        });
        assert_eq!(calls, 2);
        assert_eq!(addresses.len(), 1);
        assert!(addresses.contains_key(&456));
    }

    #[test]
    fn other_errors_discard_the_output_immediately() {
        let mut calls = 0;
        let addresses = adapter_addresses_with_query(|buffer, _| {
            calls += 1;
            unsafe {
                *buffer = IP_ADAPTER_ADDRESSES_LH::default();
                (*buffer).Luid.Value = 123;
            }
            5
        });
        assert_eq!(calls, 1);
        assert!(addresses.is_empty());
    }
}
