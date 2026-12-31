//! Network adapters: throughput from the interface table, addresses from
//! GetAdaptersAddresses.

use std::sync::Arc;
#[cfg(windows)]
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfTable2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
#[cfg(windows)]
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
#[cfg(windows)]
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKET_ADDRESS};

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
    /// Link speed in bits per second: the faster of the two directions.
    pub link_speed: u64,
    /// Receive link speed in bits per second, 0 when unknown. For Wi-Fi this
    /// is the rate currently negotiated with the access point, which changes
    /// with signal and differs from the transmit rate.
    pub receive_link_speed: u64,
    /// Transmit link speed in bits per second, 0 when unknown.
    pub transmit_link_speed: u64,
    pub mac: Option<String>,
    #[serde(flatten)]
    pub addresses: NicAddresses,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NicAddresses {
    pub ipv4: Vec<String>,
    /// Of the addresses in `ipv4`, each once.
    pub subnet_masks: Vec<String>,
    pub ipv6: Vec<String>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NicInfoWire {
    id: String,
    name: String,
    description: String,
    kind: String,
    link_speed: u64,
    receive_link_speed: u64,
    transmit_link_speed: u64,
    mac: Option<String>,
    #[serde(flatten)]
    addresses: NicAddresses,
}

impl<'de> serde::Deserialize<'de> for NicInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = <NicInfoWire as serde::Deserialize>::deserialize(deserializer)?;
        // Data written with only the combined speed reads as a symmetric link.
        let (receive_link_speed, transmit_link_speed) =
            if w.receive_link_speed == 0 && w.transmit_link_speed == 0 {
                (w.link_speed, w.link_speed)
            } else {
                (w.receive_link_speed, w.transmit_link_speed)
            };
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
            receive_link_speed,
            transmit_link_speed,
            mac: w.mac,
            addresses: w.addresses,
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
    addresses: HashMap<u64, NicAddresses>,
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
            // Wi-Fi renegotiates its rates as the signal changes: describe the
            // adapter again as soon as they move, not at the next address refresh.
            let speeds = link_speeds(row);
            let info = match self.infos.get(&luid) {
                Some(info) if (info.receive_link_speed, info.transmit_link_speed) == speeds => {
                    info.clone()
                }
                _ => {
                    let info = Arc::new(describe(row, self.addresses.get(&luid)));
                    self.infos.insert(luid, info.clone());
                    info
                }
            };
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

    /// Receive and transmit link speeds in bits per second, 0 when the
    /// adapter reports them unknown (`NDIS_LINK_SPEED_UNKNOWN`).
    pub(super) fn link_speeds(row: &MIB_IF_ROW2) -> (u64, u64) {
        (
            known_speed(row.ReceiveLinkSpeed),
            known_speed(row.TransmitLinkSpeed),
        )
    }

    pub(super) fn known_speed(bits_per_second: u64) -> u64 {
        if bits_per_second == u64::MAX {
            0
        } else {
            bits_per_second
        }
    }

    pub(super) fn describe(row: &MIB_IF_ROW2, addresses: Option<&NicAddresses>) -> NicInfo {
        let hardware = row.InterfaceAndOperStatusFlags._bitfield & 0x01 != 0;
        let mac_len = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
        let mac = (mac_len == 6).then(|| {
            row.PhysicalAddress[..6]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join("-")
        });
        let (receive_link_speed, transmit_link_speed) = link_speeds(row);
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
            link_speed: receive_link_speed.max(transmit_link_speed),
            receive_link_speed,
            transmit_link_speed,
            mac,
            addresses: addresses.cloned().unwrap_or_default(),
        }
    }

    /// Unicast, gateway and DNS server addresses per interface LUID.
    pub(super) fn adapter_addresses() -> HashMap<u64, NicAddresses> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_GATEWAYS;
        adapter_addresses_with_query(|buffer, size| unsafe {
            GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buffer), size)
        })
    }

    pub(super) fn adapter_addresses_with_query(
        mut query: impl FnMut(*mut IP_ADAPTER_ADDRESSES_LH, &mut u32) -> u32,
    ) -> HashMap<u64, NicAddresses> {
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
            let mut out = NicAddresses::default();
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let ua = unsafe { &*u };
                match unsafe { ip_address(&ua.Address) } {
                    Some(IpAddr::V4(ip)) => {
                        out.ipv4.push(ip.to_string());
                        push_new(&mut out.subnet_masks, subnet_mask(ua.OnLinkPrefixLength));
                    }
                    // Link-local addresses are noise for most users; keep global ones.
                    Some(IpAddr::V6(ip)) if !ip.is_unicast_link_local() => {
                        out.ipv6.push(ip.to_string());
                    }
                    _ => {}
                }
                u = ua.Next;
            }
            let mut g = a.FirstGatewayAddress;
            while !g.is_null() {
                let gateway = unsafe { &*g };
                if let Some(ip) = unsafe { ip_address(&gateway.Address) } {
                    push_new(&mut out.gateways, with_zone(ip, a.Ipv6IfIndex));
                }
                g = gateway.Next;
            }
            let mut d = a.FirstDnsServerAddress;
            while !d.is_null() {
                let server = unsafe { &*d };
                if let Some(ip) = unsafe { ip_address(&server.Address) }
                    && !placeholder_dns(ip)
                {
                    push_new(&mut out.dns, with_zone(ip, a.Ipv6IfIndex));
                }
                d = server.Next;
            }
            map.insert(unsafe { a.Luid.Value }, out);
            cur = a.Next;
        }
        map
    }

    /// # Safety
    /// `address` must point to a socket address of the length it states.
    unsafe fn ip_address(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
        let sa = address.lpSockaddr;
        let len = address.iSockaddrLength as usize;
        if sa.is_null() || len < 8 {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(sa as *const u8, len) };
        let family = u16::from_le_bytes([bytes[0], bytes[1]]);
        if family == AF_INET.0 {
            Some(Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]).into())
        } else if family == AF_INET6.0 && len >= 24 {
            let octets: [u8; 16] = bytes[8..24].try_into().ok()?;
            Some(Ipv6Addr::from(octets).into())
        } else {
            None
        }
    }

    fn push_new(list: &mut Vec<String>, value: String) {
        if !list.contains(&value) {
            list.push(value);
        }
    }

    pub(super) fn subnet_mask(prefix: u8) -> String {
        let bits = u32::MAX.checked_shl(32 - u32::from(prefix.min(32)));
        Ipv4Addr::from(bits.unwrap_or(0)).to_string()
    }

    /// A link-local address needs the interface it belongs to, as in ipconfig.
    pub(super) fn with_zone(ip: IpAddr, interface: u32) -> String {
        match ip {
            IpAddr::V6(v6) if v6.is_unicast_link_local() => format!("{ip}%{interface}"),
            _ => ip.to_string(),
        }
    }

    /// Windows lists the site-local fec0:0:0:ffff::1 to ::3 for an adapter
    /// that has no IPv6 DNS server.
    pub(super) fn placeholder_dns(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V6(ip) => matches!(ip.segments(), [0xfec0, 0, 0, 0xffff, 0, 0, 0, 1..=3]),
            IpAddr::V4(_) => false,
        }
    }
}

#[cfg(windows)]
use ops::{adapter_addresses, describe, link_speeds, wanted};
#[cfg(all(test, windows))]
use ops::{adapter_addresses_with_query, known_speed, placeholder_dns, subnet_mask, with_zone};

#[cfg(test)]
mod wire_tests {
    use super::NicInfo;

    #[test]
    fn each_direction_keeps_its_own_link_speed() {
        let info: NicInfo = serde_json::from_value(serde_json::json!({
            "kind": "wifi", "linkSpeed": 1_201_000_000u64,
            "receiveLinkSpeed": 1_201_000_000u64, "transmitLinkSpeed": 648_500_000u64
        }))
        .unwrap();
        assert_eq!(info.receive_link_speed, 1_201_000_000);
        assert_eq!(info.transmit_link_speed, 648_500_000);
    }

    #[test]
    fn a_combined_link_speed_alone_reads_as_symmetric() {
        let info: NicInfo =
            serde_json::from_value(serde_json::json!({ "linkSpeed": 1_000_000_000u64 })).unwrap();
        assert_eq!(info.receive_link_speed, 1_000_000_000);
        assert_eq!(info.transmit_link_speed, 1_000_000_000);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{
        adapter_addresses_with_query, known_speed, placeholder_dns, subnet_mask, with_zone,
    };
    use windows::Win32::NetworkManagement::IpHelper::IP_ADAPTER_ADDRESSES_LH;

    #[test]
    fn unknown_link_speeds_read_as_zero() {
        assert_eq!(known_speed(u64::MAX), 0);
        assert_eq!(known_speed(648_500_000), 648_500_000);
    }

    #[test]
    fn subnet_masks_cover_every_prefix_length() {
        for (prefix, mask) in [
            (0, "0.0.0.0"),
            (8, "255.0.0.0"),
            (20, "255.255.240.0"),
            (24, "255.255.255.0"),
            (32, "255.255.255.255"),
            (255, "255.255.255.255"),
        ] {
            assert_eq!(subnet_mask(prefix), mask);
        }
    }

    #[test]
    fn only_the_site_local_dns_placeholders_are_left_out() {
        for (ip, placeholder) in [
            ("fec0:0:0:ffff::1", true),
            ("fec0:0:0:ffff::3", true),
            ("fec0:0:0:ffff::53", false),
            ("fec0::1", false),
            ("fe80::1", false),
            ("2001:db8::53", false),
            ("192.0.2.53", false),
        ] {
            assert_eq!(placeholder_dns(ip.parse().unwrap()), placeholder, "{ip}");
        }
    }

    #[test]
    fn only_link_local_addresses_name_their_interface() {
        for (ip, shown) in [
            ("fe80::1", "fe80::1%9"),
            ("2001:db8::1", "2001:db8::1"),
            ("192.0.2.1", "192.0.2.1"),
        ] {
            assert_eq!(with_zone(ip.parse().unwrap(), 9), shown);
        }
    }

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
