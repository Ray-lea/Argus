//! Minimal, dependency-free offline capture parser.
//!
//! Reads classic pcap (microsecond/nanosecond, little/big endian) and pcapng
//! (SHB/IDB/EPB/SPB) containers and decodes Ethernet/802.1Q, raw IPv4/IPv6,
//! TCP/UDP/ICMP/ICMPv6 headers into bounded packet rows plus normalized
//! conversations. It deliberately performs no stream reassembly or
//! application-layer decoding: deep protocol analysis is delegated to an
//! optional external Wireshark/tshark via [`crate::network_analysis::wireshark`].
//!
//! The parser never panics on malformed input; every bounds check returns a
//! truncation/unsupported error or a placeholder row.

use crate::network_analysis::wireshark::display_filter;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAX_PACKETS_HARD: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    /// The container ended before a required header.
    TruncatedFile,
    /// The bytes carry no supported pcap/pcapng magic.
    UnsupportedFormat,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::TruncatedFile => write!(f, "truncated capture file"),
            CaptureError::UnsupportedFormat => write!(f, "unsupported capture format"),
        }
    }
}

impl std::error::Error for CaptureError {}

/// One decoded packet row shown in the analysis panel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PacketRecord {
    pub index: u64,
    pub timestamp_ms: i64,
    pub source: String,
    pub destination: String,
    pub protocol: String,
    pub length: u32,
    pub src_port: u16,
    pub dst_port: u16,
    /// IP protocol number (6 TCP, 17 UDP, 1 ICMP, 58 ICMPv6); 0 otherwise.
    pub proto_num: u8,
    pub info: String,
    /// Stable normalized conversation id shared by both directions.
    pub conversation_id: String,
}

/// Bidirectional conversation aggregate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConversationStat {
    pub id: String,
    pub protocol: String,
    pub endpoint_a: String,
    pub endpoint_b: String,
    pub packets: u64,
    pub bytes: u64,
    /// Ready-to-use Wireshark display filter for this conversation.
    pub display_filter: Option<String>,
}

/// Parsed capture result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CaptureSummary {
    pub format: String,
    pub link_type: u32,
    /// Rows retained (bounded by the caller's limit).
    pub packet_count: u64,
    /// All packet records encountered, including rows beyond the limit.
    pub total_packets: u64,
    /// True when the container itself was cut off or malformed mid-block.
    pub truncated: bool,
    pub parse_errors: u32,
    pub packets: Vec<PacketRecord>,
    pub conversations: Vec<ConversationStat>,
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn u16_at(&self, offset: usize, little_endian: bool) -> Option<u16> {
        let bytes = self.bytes.get(offset..offset + 2)?;
        Some(if little_endian {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        })
    }

    fn u32_at(&self, offset: usize, little_endian: bool) -> Option<u32> {
        let bytes = self.bytes.get(offset..offset + 4)?;
        Some(if little_endian {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    }
}

/// Parses a capture with a hard safety ceiling. `max_packets` bounds stored
/// rows and decoding work; pass [`MAX_PACKETS_HARD`] for the largest accepted
/// interactive parse.
pub fn parse_capture(data: &[u8], max_packets: usize) -> Result<CaptureSummary, CaptureError> {
    if data.len() < 24 {
        return Err(CaptureError::TruncatedFile);
    }
    // pcapng Section Header Block type is the symmetric 0x0A0D0D0A.
    if data.starts_with(&[0x0a, 0x0d, 0x0d, 0x0a]) {
        return parse_pcapng(data, max_packets.min(MAX_PACKETS_HARD));
    }

    let magic_be = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let (little_endian, nanosecond) = match magic_be {
        0xa1b2c3d4 => (false, false),
        0xd4c3b2a1 => (true, false),
        0xa1b23c4d => (false, true),
        0x4d3cb2a1 => (true, true),
        _ => return Err(CaptureError::UnsupportedFormat),
    };
    parse_classic_pcap(
        data,
        little_endian,
        nanosecond,
        max_packets.min(MAX_PACKETS_HARD),
    )
}

fn parse_classic_pcap(
    data: &[u8],
    little_endian: bool,
    nanosecond: bool,
    max_packets: usize,
) -> Result<CaptureSummary, CaptureError> {
    let reader = Reader::new(data);
    let link_type = reader.u32_at(20, little_endian).unwrap_or(1);
    let mut position = 24usize;
    let mut total = 0u64;
    let mut parse_errors = 0u32;
    let mut truncated = false;
    let mut packets = Vec::new();
    let mut conversations = HashMap::new();

    while position + 16 <= data.len() {
        let Some(ts_sec) = reader.u32_at(position, little_endian) else {
            truncated = true;
            break;
        };
        let Some(ts_frac) = reader.u32_at(position + 4, little_endian) else {
            truncated = true;
            break;
        };
        let incl_len = reader.u32_at(position + 8, little_endian).unwrap_or(0) as usize;
        let orig_len = reader
            .u32_at(position + 12, little_endian)
            .unwrap_or(incl_len as u32);
        position += 16;
        let Some(frame) = data.get(position..position + incl_len) else {
            truncated = true;
            break;
        };
        position += incl_len;
        total += 1;

        if packets.len() < max_packets {
            let timestamp_ms = ts_sec as i64 * 1000
                + if nanosecond {
                    (ts_frac / 1_000_000) as i64
                } else {
                    (ts_frac / 1000) as i64
                };
            match decode_packet(total, timestamp_ms, link_type, frame, orig_len) {
                Some(record) => accumulate(&mut conversations, record, orig_len, &mut packets),
                None => parse_errors += 1,
            }
        }
    }

    Ok(finalize(
        "pcap",
        link_type,
        total,
        truncated,
        parse_errors,
        packets,
        conversations,
    ))
}

fn parse_pcapng(data: &[u8], max_packets: usize) -> Result<CaptureSummary, CaptureError> {
    if data.len() < 12 {
        return Err(CaptureError::TruncatedFile);
    }
    // Byte-Order Magic lives at offset 8 inside the SHB body.
    let little_endian = match data.get(8..12) {
        Some([0x1a, 0x2b, 0x3c, 0x4d]) => false,
        Some([0x4d, 0x3c, 0x2b, 0x1a]) => true,
        _ => return Err(CaptureError::UnsupportedFormat),
    };
    let reader = Reader::new(data);
    let mut position = 0usize;
    // Interface 0 exists by convention; real IDBs append their link type.
    let mut link_types: Vec<u32> = vec![1];
    let mut timestamp_resolution: Vec<u8> = vec![6];
    let mut total = 0u64;
    let mut parse_errors = 0u32;
    let mut truncated = false;
    let mut packets = Vec::new();
    let mut conversations = HashMap::new();

    while position + 8 <= data.len() {
        let Some(block_type) = reader.u32_at(position, little_endian) else {
            truncated = true;
            break;
        };
        let Some(block_total) = reader.u32_at(position + 4, little_endian) else {
            truncated = true;
            break;
        };
        let block_total = block_total as usize;
        if block_total < 12 || position + block_total > data.len() {
            truncated = true;
            break;
        }
        let body_start = position + 8;
        let body_end = position + block_total - 4;

        match block_type {
            1 => {
                // Interface Description Block.
                if body_end >= body_start + 8 {
                    let link_type = reader.u16_at(body_start, little_endian).unwrap_or(1) as u32;
                    let resolution =
                        parse_idb_resolution(&data[body_start + 8..body_end], little_endian);
                    link_types.push(link_type);
                    timestamp_resolution.push(resolution);
                }
            }
            6 => {
                // Enhanced Packet Block.
                if body_end >= body_start + 20 {
                    let interface_id =
                        reader.u32_at(body_start, little_endian).unwrap_or(0) as usize;
                    let ts_high = reader.u32_at(body_start + 4, little_endian).unwrap_or(0) as u64;
                    let ts_low = reader.u32_at(body_start + 8, little_endian).unwrap_or(0) as u64;
                    let cap_len =
                        reader.u32_at(body_start + 12, little_endian).unwrap_or(0) as usize;
                    let orig_len = reader.u32_at(body_start + 16, little_endian).unwrap_or(0);
                    let packet_start = body_start + 20;
                    let Some(frame) = data.get(packet_start..packet_start + cap_len) else {
                        truncated = true;
                        position += block_total;
                        continue;
                    };
                    total += 1;
                    if packets.len() < max_packets {
                        let units = (ts_high << 32) | ts_low;
                        let resolution =
                            timestamp_resolution.get(interface_id).copied().unwrap_or(6);
                        let timestamp_ms = units_to_ms(units, resolution);
                        let link_type = link_types.get(interface_id).copied().unwrap_or(1);
                        match decode_packet(total, timestamp_ms, link_type, frame, orig_len) {
                            Some(record) => {
                                accumulate(&mut conversations, record, orig_len, &mut packets)
                            }
                            None => parse_errors += 1,
                        }
                    }
                }
            }
            3 => {
                // Simple Packet Block: original length then padded frame, no
                // timestamp and no interface reference.
                if body_end >= body_start + 4 {
                    let orig_len = reader.u32_at(body_start, little_endian).unwrap_or(0) as usize;
                    let packet_start = body_start + 4;
                    let available = body_end.saturating_sub(packet_start);
                    let cap_len = orig_len.min(available);
                    if let Some(frame) = data.get(packet_start..packet_start + cap_len) {
                        total += 1;
                        if packets.len() < max_packets {
                            match decode_packet(total, 0, 1, frame, orig_len as u32) {
                                Some(record) => accumulate(
                                    &mut conversations,
                                    record,
                                    orig_len as u32,
                                    &mut packets,
                                ),
                                None => parse_errors += 1,
                            }
                        }
                    }
                }
            }
            _ => {
                // SHB, NRB, ISB and unknown blocks are skipped.
            }
        }
        position += block_total;
    }

    Ok(finalize(
        "pcapng",
        link_types.get(1).copied().unwrap_or(1),
        total,
        truncated,
        parse_errors,
        packets,
        conversations,
    ))
}

/// Extracts `if_tsresol` (option code 9) from IDB options.
fn parse_idb_resolution(options: &[u8], little_endian: bool) -> u8 {
    let mut offset = 0usize;
    while offset + 4 <= options.len() {
        let code = Reader::new(options)
            .u16_at(offset, little_endian)
            .unwrap_or(0);
        let length = Reader::new(options)
            .u16_at(offset + 2, little_endian)
            .unwrap_or(0) as usize;
        let value_start = offset + 4;
        let Some(value) = options.get(value_start..value_start + length) else {
            break;
        };
        if code == 9 && !value.is_empty() {
            return value[0];
        }
        // Options are padded to 4 bytes.
        offset += 4 + ((length + 3) & !3);
    }
    6
}

/// Converts a pcapng timestamp in interface resolution units to Unix ms.
fn units_to_ms(units: u64, resolution: u8) -> i64 {
    if resolution & 0x80 != 0 {
        let exponent = (resolution & 0x7f).min(63) as u32;
        let divisor = 1u128 << exponent;
        ((units as u128 * 1000) / divisor) as i64
    } else {
        let exponent = resolution.min(9) as u32;
        let divisor = 10u128.pow(exponent);
        ((units as u128 * 1000) / divisor) as i64
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // Structured addresses are retained for future callers.
struct DecodedPacket {
    source: String,
    destination: String,
    protocol: String,
    info: String,
    src_ip: Option<IpAddr>,
    dst_ip: Option<IpAddr>,
    src_port: u16,
    dst_port: u16,
    proto_num: u8,
}

fn decode_packet(
    index: u64,
    timestamp_ms: i64,
    link_type: u32,
    frame: &[u8],
    original_length: u32,
) -> Option<PacketRecord> {
    let decoded = decode_link(link_type, frame)?;
    let (conversation_id, src_port, dst_port, proto_num) = (
        conversation_id(&decoded),
        decoded.src_port,
        decoded.dst_port,
        decoded.proto_num,
    );
    Some(PacketRecord {
        index,
        timestamp_ms,
        source: decoded.source,
        destination: decoded.destination,
        protocol: decoded.protocol,
        length: if original_length > 0 {
            original_length
        } else {
            frame.len() as u32
        },
        src_port,
        dst_port,
        proto_num,
        info: decoded.info,
        conversation_id,
    })
}

fn decode_link(link_type: u32, frame: &[u8]) -> Option<DecodedPacket> {
    match link_type {
        1 => decode_ethernet(frame),
        113 => decode_linux_sll(frame),
        101 => decode_raw_ip(frame),
        228 => decode_ipv4(frame, 0),
        229 => decode_ipv6(frame, 0),
        other => Some(placeholder(
            "-",
            "-",
            &format!("LINK-{other}"),
            "unsupported link layer",
        )),
    }
}

fn decode_ethernet(frame: &[u8]) -> Option<DecodedPacket> {
    if frame.len() < 14 {
        return None;
    }
    let source_mac = mac_string(&frame[6..12]);
    let destination_mac = mac_string(&frame[0..6]);
    let mut ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    let mut offset = 14usize;
    // Up to two stacked 802.1Q tags (QinQ).
    for _ in 0..2 {
        if matches!(ethertype, 0x8100 | 0x88a8 | 0x9100) {
            let tci_type = frame.get(offset + 2..offset + 4)?;
            ethertype = u16::from_be_bytes([tci_type[0], tci_type[1]]);
            offset += 4;
        } else {
            break;
        }
    }
    decode_ethertype(ethertype, frame, offset, source_mac, destination_mac)
}

fn decode_linux_sll(frame: &[u8]) -> Option<DecodedPacket> {
    // Linux cooked capture v1: 16-byte header, protocol type at offset 14.
    if frame.len() < 16 {
        return None;
    }
    let ethertype = u16::from_be_bytes([frame[14], frame[15]]);
    decode_ethertype(ethertype, frame, 16, "-".to_owned(), "-".to_owned())
}

fn decode_raw_ip(frame: &[u8]) -> Option<DecodedPacket> {
    let version = frame.first().map(|b| b >> 4)?;
    match version {
        4 => decode_ipv4(frame, 0),
        6 => decode_ipv6(frame, 0),
        _ => Some(placeholder("-", "-", "RAW", "unknown IP version")),
    }
}

fn decode_ethertype(
    ethertype: u16,
    frame: &[u8],
    offset: usize,
    source_mac: String,
    destination_mac: String,
) -> Option<DecodedPacket> {
    match ethertype {
        0x0800 => decode_ipv4(frame, offset),
        0x86dd => decode_ipv6(frame, offset),
        0x0806 => Some(DecodedPacket {
            source: source_mac,
            destination: destination_mac,
            protocol: "ARP".to_owned(),
            info: arp_info(frame, offset),
            src_ip: None,
            dst_ip: None,
            src_port: 0,
            dst_port: 0,
            proto_num: 0,
        }),
        _ => Some(DecodedPacket {
            source: source_mac,
            destination: destination_mac,
            protocol: format!("0x{ethertype:04X}"),
            info: "unhandled ethertype".to_owned(),
            src_ip: None,
            dst_ip: None,
            src_port: 0,
            dst_port: 0,
            proto_num: 0,
        }),
    }
}

fn arp_info(frame: &[u8], offset: usize) -> String {
    // ARP packet starts at `offset`; sender/target IP are at +14/+24 for IPv4.
    let Some(arp) = frame.get(offset..) else {
        return "ARP".to_owned();
    };
    if arp.len() >= 28 {
        let operation = u16::from_be_bytes([arp[6], arp[7]]);
        let sender = Ipv4Addr::new(arp[14], arp[15], arp[16], arp[17]);
        let target = Ipv4Addr::new(arp[24], arp[25], arp[26], arp[27]);
        let verb = match operation {
            1 => "request who-has",
            2 => "reply is-at",
            _ => "op",
        };
        format!("ARP {verb} {target} (sender {sender})")
    } else {
        "ARP".to_owned()
    }
}

fn decode_ipv4(frame: &[u8], offset: usize) -> Option<DecodedPacket> {
    let packet = frame.get(offset..)?;
    if packet.len() < 20 || packet[0] >> 4 != 4 {
        return None;
    }
    let ihl = (packet[0] & 0x0f) as usize * 4;
    if !(20..=60).contains(&ihl) || packet.len() < ihl {
        return None;
    }
    let protocol = packet[9];
    let source = IpAddr::V4(Ipv4Addr::new(
        packet[12], packet[13], packet[14], packet[15],
    ));
    let destination = IpAddr::V4(Ipv4Addr::new(
        packet[16], packet[17], packet[18], packet[19],
    ));
    let fragment = u16::from_be_bytes([packet[6], packet[7]]);
    let fragment_offset = fragment & 0x1fff;
    let more_fragments = fragment & 0x2000 != 0;
    let l4 = &packet[ihl..];

    if fragment_offset != 0 {
        return Some(DecodedPacket {
            source: source.to_string(),
            destination: destination.to_string(),
            protocol: ip_proto_name(protocol).to_owned(),
            info: format!("IPv4 fragment offset {fragment_offset}"),
            src_ip: Some(source),
            dst_ip: Some(destination),
            src_port: 0,
            dst_port: 0,
            proto_num: protocol,
        });
    }
    Some(decode_transport(
        protocol,
        l4,
        source,
        destination,
        more_fragments,
    ))
}

fn decode_ipv6(frame: &[u8], offset: usize) -> Option<DecodedPacket> {
    let packet = frame.get(offset..)?;
    if packet.len() < 40 || packet[0] >> 4 != 6 {
        return None;
    }
    let mut next_header = packet[6];
    let source = IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&packet[8..24]).ok()?));
    let destination = IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&packet[24..40]).ok()?));
    let mut header_offset = 40usize;

    // Walk common extension headers; bounded to avoid pathological chains.
    for _ in 0..8 {
        match next_header {
            6 | 17 | 1 | 58 => break,
            0 | 43 | 60 => {
                let header = packet.get(header_offset..)?;
                if header.len() < 2 {
                    return None;
                }
                let length = (header[1] as usize + 1) * 8;
                next_header = header[0];
                header_offset += length;
            }
            44 => {
                let header = packet.get(header_offset..)?;
                if header.len() < 8 {
                    return None;
                }
                let fragment_word = u16::from_be_bytes([header[2], header[3]]);
                let fragment_offset = fragment_word >> 3;
                next_header = header[0];
                header_offset += 8;
                if fragment_offset != 0 {
                    return Some(DecodedPacket {
                        source: source.to_string(),
                        destination: destination.to_string(),
                        protocol: ip_proto_name(next_header).to_owned(),
                        info: format!("IPv6 fragment offset {}", fragment_offset * 8),
                        src_ip: Some(source),
                        dst_ip: Some(destination),
                        src_port: 0,
                        dst_port: 0,
                        proto_num: next_header,
                    });
                }
            }
            51 => {
                let header = packet.get(header_offset..)?;
                if header.len() < 2 {
                    return None;
                }
                let length = (header[1] as usize + 2) * 4;
                next_header = header[0];
                header_offset += length;
            }
            50 => {
                return Some(DecodedPacket {
                    source: source.to_string(),
                    destination: destination.to_string(),
                    protocol: "ESP".to_owned(),
                    info: "Encapsulating Security Payload".to_owned(),
                    src_ip: Some(source),
                    dst_ip: Some(destination),
                    src_port: 0,
                    dst_port: 0,
                    proto_num: 50,
                });
            }
            _ => {
                return Some(DecodedPacket {
                    source: source.to_string(),
                    destination: destination.to_string(),
                    protocol: ip_proto_name(next_header).to_owned(),
                    info: "extension header not decoded".to_owned(),
                    src_ip: Some(source),
                    dst_ip: Some(destination),
                    src_port: 0,
                    dst_port: 0,
                    proto_num: next_header,
                });
            }
        }
    }

    let l4 = packet.get(header_offset..).unwrap_or(&[]);
    Some(decode_transport(
        next_header,
        l4,
        source,
        destination,
        false,
    ))
}

fn decode_transport(
    protocol: u8,
    segment: &[u8],
    source: IpAddr,
    destination: IpAddr,
    more_fragments: bool,
) -> DecodedPacket {
    let base = DecodedPacket {
        source: source.to_string(),
        destination: destination.to_string(),
        protocol: ip_proto_name(protocol).to_owned(),
        info: String::new(),
        src_ip: Some(source),
        dst_ip: Some(destination),
        src_port: 0,
        dst_port: 0,
        proto_num: protocol,
    };
    match protocol {
        6 if segment.len() >= 20 => {
            let src_port = u16::from_be_bytes([segment[0], segment[1]]);
            let dst_port = u16::from_be_bytes([segment[2], segment[3]]);
            let sequence = u32::from_be_bytes([segment[4], segment[5], segment[6], segment[7]]);
            let acknowledgment =
                u32::from_be_bytes([segment[8], segment[9], segment[10], segment[11]]);
            let data_offset = (segment[12] >> 4) as usize * 4;
            let flags = segment[13];
            let mut names = Vec::new();
            for (bit, name) in [
                (0x01u8, "FIN"),
                (0x02, "SYN"),
                (0x04, "RST"),
                (0x08, "PSH"),
                (0x10, "ACK"),
                (0x20, "URG"),
                (0x40, "ECE"),
                (0x80, "CWR"),
            ] {
                if flags & bit != 0 {
                    names.push(name);
                }
            }
            let flags_text = if names.is_empty() {
                "NONE".to_owned()
            } else {
                names.join(", ")
            };
            let mut info = if flags & 0x10 != 0 {
                format!(
                    "{src_port} → {dst_port} [{flags_text}] Seq={sequence} Ack={acknowledgment}"
                )
            } else {
                format!("{src_port} → {dst_port} [{flags_text}] Seq={sequence}")
            };
            if more_fragments {
                info.push_str(" (fragmented)");
            }
            if data_offset > segment.len() {
                // Header length claims more than captured; still show ports.
            }
            DecodedPacket {
                src_port,
                dst_port,
                info,
                ..base
            }
        }
        17 if segment.len() >= 8 => {
            let src_port = u16::from_be_bytes([segment[0], segment[1]]);
            let dst_port = u16::from_be_bytes([segment[2], segment[3]]);
            let length = u16::from_be_bytes([segment[4], segment[5]]);
            DecodedPacket {
                src_port,
                dst_port,
                info: format!("{src_port} → {dst_port} Len={length}"),
                ..base
            }
        }
        1 if segment.len() >= 2 => DecodedPacket {
            info: format!(
                "ICMP type {} code {} ({})",
                segment[0],
                segment[1],
                icmpv4_name(segment[0])
            ),
            ..base
        },
        58 if segment.len() >= 2 => DecodedPacket {
            info: format!(
                "ICMPv6 type {} code {} ({})",
                segment[0],
                segment[1],
                icmpv6_name(segment[0])
            ),
            ..base
        },
        _ => DecodedPacket {
            info: if segment.is_empty() {
                "empty segment".to_owned()
            } else {
                format!("{} bytes", segment.len())
            },
            ..base
        },
    }
}

fn placeholder(source: &str, destination: &str, protocol: &str, info: &str) -> DecodedPacket {
    DecodedPacket {
        source: source.to_owned(),
        destination: destination.to_owned(),
        protocol: protocol.to_owned(),
        info: info.to_owned(),
        src_ip: None,
        dst_ip: None,
        src_port: 0,
        dst_port: 0,
        proto_num: 0,
    }
}

fn mac_string(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

fn ip_proto_name(number: u8) -> &'static str {
    match number {
        1 => "ICMP",
        2 => "IGMP",
        6 => "TCP",
        17 => "UDP",
        41 => "IPv6",
        47 => "GRE",
        50 => "ESP",
        51 => "AH",
        58 => "ICMPv6",
        89 => "OSPF",
        132 => "SCTP",
        _ => "IP",
    }
}

fn icmpv4_name(r#type: u8) -> &'static str {
    match r#type {
        0 => "echo reply",
        3 => "destination unreachable",
        5 => "redirect",
        8 => "echo request",
        11 => "time exceeded",
        _ => "other",
    }
}

fn icmpv6_name(r#type: u8) -> &'static str {
    match r#type {
        1 => "destination unreachable",
        2 => "packet too big",
        3 => "time exceeded",
        128 => "echo request",
        129 => "echo reply",
        133 => "router solicitation",
        134 => "router advertisement",
        135 => "neighbor solicitation",
        136 => "neighbor advertisement",
        _ => "other",
    }
}

fn conversation_id(decoded: &DecodedPacket) -> String {
    if decoded.src_port > 0 && decoded.dst_port > 0 {
        let a = format!("{}:{}", decoded.source, decoded.src_port);
        let b = format!("{}:{}", decoded.destination, decoded.dst_port);
        let protocol = ip_proto_name(decoded.proto_num).to_ascii_lowercase();
        if a <= b {
            format!("{protocol}|{a}|{b}")
        } else {
            format!("{protocol}|{b}|{a}")
        }
    } else {
        let protocol = decoded.protocol.to_ascii_lowercase();
        if decoded.source <= decoded.destination {
            format!("{protocol}|{}|{}", decoded.source, decoded.destination)
        } else {
            format!("{protocol}|{}|{}", decoded.destination, decoded.source)
        }
    }
}

struct ConversationAccumulator {
    protocol: String,
    endpoint_a: String,
    endpoint_b: String,
    packets: u64,
    bytes: u64,
    display_filter: Option<String>,
}

impl ConversationAccumulator {
    fn from_record(record: &PacketRecord) -> Self {
        let endpoint_a;
        let endpoint_b;
        let filter;
        if record.src_port > 0 && record.dst_port > 0 {
            let source = format!("{}:{}", record.source, record.src_port);
            let destination = format!("{}:{}", record.destination, record.dst_port);
            let (a, b, a_ip, a_port, b_ip, b_port) = if source <= destination {
                (
                    source.clone(),
                    destination.clone(),
                    record.source.parse::<IpAddr>().ok(),
                    record.src_port,
                    record.destination.parse::<IpAddr>().ok(),
                    record.dst_port,
                )
            } else {
                (
                    destination.clone(),
                    source.clone(),
                    record.destination.parse::<IpAddr>().ok(),
                    record.dst_port,
                    record.source.parse::<IpAddr>().ok(),
                    record.src_port,
                )
            };
            filter = match (a_ip, b_ip) {
                (Some(a_ip), Some(b_ip)) => {
                    display_filter(record.proto_num, &a_ip, a_port, &b_ip, b_port)
                }
                _ => None,
            };
            endpoint_a = a;
            endpoint_b = b;
        } else {
            let (a, b) = if record.source <= record.destination {
                (record.source.clone(), record.destination.clone())
            } else {
                (record.destination.clone(), record.source.clone())
            };
            endpoint_a = a;
            endpoint_b = b;
            filter = None;
        }
        ConversationAccumulator {
            protocol: record.protocol.clone(),
            endpoint_a,
            endpoint_b,
            packets: 0,
            bytes: 0,
            display_filter: filter,
        }
    }
}

fn accumulate(
    conversations: &mut HashMap<String, ConversationAccumulator>,
    record: PacketRecord,
    original_length: u32,
    packets: &mut Vec<PacketRecord>,
) {
    let entry = conversations
        .entry(record.conversation_id.clone())
        .or_insert_with(|| ConversationAccumulator::from_record(&record));
    entry.packets += 1;
    entry.bytes += u64::from(original_length);
    packets.push(record);
}

fn finalize(
    format: &str,
    link_type: u32,
    total_packets: u64,
    truncated: bool,
    parse_errors: u32,
    packets: Vec<PacketRecord>,
    conversations: HashMap<String, ConversationAccumulator>,
) -> CaptureSummary {
    let mut conversation_rows: Vec<ConversationStat> = conversations
        .into_iter()
        .map(|(id, acc)| ConversationStat {
            id,
            protocol: acc.protocol,
            endpoint_a: acc.endpoint_a,
            endpoint_b: acc.endpoint_b,
            packets: acc.packets,
            bytes: acc.bytes,
            display_filter: acc.display_filter,
        })
        .collect();
    conversation_rows.sort_by(|a, b| {
        b.packets
            .cmp(&a.packets)
            .then_with(|| b.bytes.cmp(&a.bytes))
            .then_with(|| a.id.cmp(&b.id))
    });
    CaptureSummary {
        format: format.to_owned(),
        link_type,
        packet_count: packets.len() as u64,
        total_packets,
        truncated,
        parse_errors,
        packets,
        conversations: conversation_rows,
    }
}

/// Constructs a small deterministic pcapng sample for offline UI verification
/// and tests. The bytes are generated in code (no binary fixture files).
#[doc(hidden)]
pub mod sample {
    fn ethernet_ipv4(
        src_mac: [u8; 6],
        dst_mac: [u8; 6],
        src_ip: [u8; 4],
        dst_ip: [u8; 4],
        protocol: u8,
        l4: &[u8],
    ) -> Vec<u8> {
        let total_length = (20 + l4.len()) as u16;
        let mut packet = Vec::with_capacity(14 + 20 + l4.len());
        packet.extend_from_slice(&dst_mac);
        packet.extend_from_slice(&src_mac);
        packet.extend_from_slice(&0x0800u16.to_be_bytes());
        packet.push(0x45);
        packet.push(0);
        packet.extend_from_slice(&total_length.to_be_bytes());
        packet.extend_from_slice(&0u16.to_be_bytes());
        packet.extend_from_slice(&0u16.to_be_bytes());
        packet.push(64);
        packet.push(protocol);
        packet.extend_from_slice(&0u16.to_be_bytes());
        packet.extend_from_slice(&src_ip);
        packet.extend_from_slice(&dst_ip);
        packet.extend_from_slice(l4);
        packet
    }

    fn tcp(sport: u16, dport: u16, sequence: u32, flags: u8) -> [u8; 20] {
        let mut segment = [0u8; 20];
        segment[0..2].copy_from_slice(&sport.to_be_bytes());
        segment[2..4].copy_from_slice(&dport.to_be_bytes());
        segment[4..8].copy_from_slice(&sequence.to_be_bytes());
        segment[8..12].copy_from_slice(&0u32.to_be_bytes());
        segment[12] = 0x50;
        segment[13] = flags;
        segment[14..16].copy_from_slice(&65535u16.to_be_bytes());
        segment
    }

    fn udp(sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
        let length = (8 + payload.len()) as u16;
        let mut segment = Vec::with_capacity(8 + payload.len());
        segment.extend_from_slice(&sport.to_be_bytes());
        segment.extend_from_slice(&dport.to_be_bytes());
        segment.extend_from_slice(&length.to_be_bytes());
        segment.extend_from_slice(&0u16.to_be_bytes());
        segment.extend_from_slice(payload);
        segment
    }

    /// Three packets: a TCP SYN and its reverse SYN-ACK (one conversation),
    /// plus a UDP DNS query.
    pub fn sample_frames() -> Vec<Vec<u8>> {
        let client_mac = [0x02, 0x00, 0x00, 0x00, 0x00, 0x02];
        let gateway_mac = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
        let client_ip = [192, 0, 2, 3];
        let dns_ip = [192, 0, 2, 1];
        let public_ip = [198, 51, 100, 8];
        let syn = ethernet_ipv4(
            client_mac,
            gateway_mac,
            client_ip,
            public_ip,
            6,
            &tcp(51000, 443, 1000, 0x02),
        );
        let syn_ack = ethernet_ipv4(
            gateway_mac,
            client_mac,
            public_ip,
            client_ip,
            6,
            &tcp(443, 51000, 9000, 0x12),
        );
        let dns = ethernet_ipv4(
            client_mac,
            gateway_mac,
            client_ip,
            dns_ip,
            17,
            &udp(5353, 53, b"\x12\x34\x01\x00"),
        );
        vec![syn, syn_ack, dns]
    }

    /// Little-endian pcapng (SHB + IDB + one EPB per frame).
    pub fn sample_capture_bytes() -> Vec<u8> {
        let frames = sample_frames();
        let mut pcapng = Vec::new();
        // SHB.
        let shb_body_len = 16u32;
        pcapng.extend_from_slice(&0x0A0D0D0Au32.to_le_bytes());
        pcapng.extend_from_slice(&(shb_body_len + 12).to_le_bytes());
        pcapng.extend_from_slice(&0x1A2B3C4Du32.to_le_bytes());
        pcapng.extend_from_slice(&1u16.to_le_bytes());
        pcapng.extend_from_slice(&0u16.to_le_bytes());
        pcapng.extend_from_slice(&(-1i64).to_le_bytes());
        pcapng.extend_from_slice(&(shb_body_len + 12).to_le_bytes());
        // IDB for Ethernet.
        pcapng.extend_from_slice(&1u32.to_le_bytes());
        pcapng.extend_from_slice(&20u32.to_le_bytes());
        pcapng.extend_from_slice(&1u16.to_le_bytes());
        pcapng.extend_from_slice(&0u16.to_le_bytes());
        pcapng.extend_from_slice(&65535u32.to_le_bytes());
        pcapng.extend_from_slice(&20u32.to_le_bytes());
        // EPBs.
        for (index, frame) in frames.iter().enumerate() {
            let padded = (frame.len() + 3) & !3;
            let body_len = 20 + padded as u32;
            let block_len = body_len + 12;
            pcapng.extend_from_slice(&6u32.to_le_bytes());
            pcapng.extend_from_slice(&block_len.to_le_bytes());
            let timestamp = 1_700_000_000_000_000u64 + index as u64 * 1_000_000;
            pcapng.extend_from_slice(&0u32.to_le_bytes()); // interface id
            pcapng.extend_from_slice(&((timestamp >> 32) as u32).to_le_bytes()); // ts high
            pcapng.extend_from_slice(&(timestamp as u32).to_le_bytes()); // ts low
            pcapng.extend_from_slice(&(frame.len() as u32).to_le_bytes());
            pcapng.extend_from_slice(&(frame.len() as u32).to_le_bytes());
            pcapng.extend_from_slice(frame);
            pcapng.extend(std::iter::repeat_n(0u8, padded - frame.len()));
            pcapng.extend_from_slice(&block_len.to_le_bytes());
        }
        pcapng
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pcapng_sample_and_normalizes_bidirectional_tcp() {
        let data = sample::sample_capture_bytes();
        let summary = parse_capture(&data, 500).expect("pcapng sample parses");
        assert_eq!(summary.format, "pcapng");
        assert_eq!(summary.link_type, 1);
        assert_eq!(summary.total_packets, 3);
        assert_eq!(summary.packet_count, 3);
        assert!(!summary.truncated);
        assert_eq!(summary.packets[0].protocol, "TCP");
        assert_eq!(summary.packets[0].src_port, 51000);
        assert_eq!(summary.packets[0].dst_port, 443);
        assert!(summary.packets[0].info.contains("[SYN]"));
        assert!(summary.packets[1].info.contains("[SYN, ACK]"));
        assert_eq!(summary.packets[2].protocol, "UDP");
        assert!(summary.packets[2].info.contains("Len=12"));

        // Two TCP directions merge into one conversation; UDP stays separate.
        assert_eq!(summary.conversations.len(), 2);
        let tcp = summary
            .conversations
            .iter()
            .find(|c| c.protocol == "TCP")
            .unwrap();
        assert_eq!(tcp.packets, 2);
        assert_eq!(tcp.endpoint_a, "192.0.2.3:51000");
        assert_eq!(tcp.endpoint_b, "198.51.100.8:443");
        let filter = tcp.display_filter.as_ref().unwrap();
        assert!(filter.contains("ip.addr == 192.0.2.3"));
        assert!(filter.contains("tcp.port == 443"));
        let udp = summary
            .conversations
            .iter()
            .find(|c| c.protocol == "UDP")
            .unwrap();
        assert_eq!(udp.packets, 1);
        assert!(
            udp.display_filter
                .as_ref()
                .unwrap()
                .contains("udp.port == 53")
        );
    }

    fn classic_pcap(frames: &[Vec<u8>], little_endian: bool, nanosecond: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let magic = match (little_endian, nanosecond) {
            (true, false) => 0xa1b2c3d4u32.to_le_bytes(),
            (false, false) => 0xa1b2c3d4u32.to_be_bytes(),
            (true, true) => 0xa1b23c4du32.to_le_bytes(),
            (false, true) => 0xa1b23c4du32.to_be_bytes(),
        };
        out.extend_from_slice(&magic);
        let put_u16 = |v: u16, out: &mut Vec<u8>| {
            if little_endian {
                out.extend_from_slice(&v.to_le_bytes());
            } else {
                out.extend_from_slice(&v.to_be_bytes());
            }
        };
        let put_u32 = |v: u32, out: &mut Vec<u8>| {
            if little_endian {
                out.extend_from_slice(&v.to_le_bytes());
            } else {
                out.extend_from_slice(&v.to_be_bytes());
            }
        };
        put_u16(2, &mut out);
        put_u16(4, &mut out);
        put_u32(0, &mut out);
        put_u32(0, &mut out);
        put_u32(65535, &mut out);
        put_u32(1, &mut out);
        for frame in frames {
            put_u32(1_700_000_000, &mut out);
            put_u32(if nanosecond { 500_000_000 } else { 500_000 }, &mut out);
            put_u32(frame.len() as u32, &mut out);
            put_u32(frame.len() as u32, &mut out);
            out.extend_from_slice(frame);
        }
        out
    }

    #[test]
    fn parses_classic_pcap_endian_and_timestamp_variants() {
        let frames = sample::sample_frames();
        for (le, nano) in [(true, false), (false, false), (true, true), (false, true)] {
            let data = classic_pcap(&frames, le, nano);
            let summary = parse_capture(&data, 500).expect("classic pcap");
            assert_eq!(summary.format, "pcap");
            assert_eq!(summary.total_packets, 3, "le={le} nano={nano}");
            assert_eq!(summary.packets[0].timestamp_ms, 1_700_000_000_500);
        }
    }

    #[test]
    fn packet_limit_keeps_count_but_reports_total() {
        let data = sample::sample_capture_bytes();
        let summary = parse_capture(&data, 2).unwrap();
        assert_eq!(summary.packet_count, 2);
        assert_eq!(summary.total_packets, 3);
    }

    #[test]
    fn rejects_garbage_and_short_input() {
        assert!(matches!(
            parse_capture(b"not a capture file at all really", 10),
            Err(CaptureError::UnsupportedFormat)
        ));
        assert!(matches!(
            parse_capture(&[0x0a, 0x0d], 10),
            Err(CaptureError::TruncatedFile)
        ));
    }

    #[test]
    fn decodes_vlan_tagged_frame() {
        // Build an 802.1Q frame carrying the sample TCP SYN.
        let frames = sample::sample_frames();
        let inner = &frames[0];
        let mut vlan = Vec::new();
        vlan.extend_from_slice(&inner[0..12]); // dst/src mac
        vlan.extend_from_slice(&0x8100u16.to_be_bytes());
        vlan.extend_from_slice(&0x0064u16.to_be_bytes()); // VLAN 100
        vlan.extend_from_slice(&0x0800u16.to_be_bytes());
        vlan.extend_from_slice(&inner[14..]);
        let data = classic_pcap(&[vlan], true, false);
        let summary = parse_capture(&data, 10).unwrap();
        assert_eq!(summary.packets[0].protocol, "TCP");
        assert_eq!(summary.packets[0].src_port, 51000);
    }

    #[test]
    fn timestamp_resolution_converts_default_microseconds() {
        assert_eq!(units_to_ms(1_700_000_000_500_000, 6), 1_700_000_000_500);
        // Nanosecond resolution byte is 9 (10^-9).
        assert_eq!(units_to_ms(1_700_000_000_500_000_000, 9), 1_700_000_000_500);
    }
}
