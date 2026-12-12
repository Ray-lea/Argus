//! Packet framing: every v5 file is a run of self-delimiting packets, each closed by a
//! CRC-32C of its head and payload.

use super::*;

/// Appends one packet to `out`: a 4-byte CRC-32C closes it, or for the frequent
/// `V5_STD_DELTA` its low 2 bytes.
pub(in crate::history) fn write_v5_packet(out: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    let start = out.len();
    write_v5_packet_head(out, tag, payload.len());
    out.extend_from_slice(payload);
    write_v5_packet_crc(out, start, tag);
}

/// The head of a packet whose payload is `len` bytes long (`write_v5_packet`).
fn write_v5_packet_head(out: &mut Vec<u8>, tag: u8, len: usize) {
    debug_assert!((1..=15).contains(&tag));
    if len < 15 {
        out.push((tag << 4) | (len as u8));
    } else {
        out.push((tag << 4) | 15);
        put_uvar(out, (len - 15) as u64);
    }
}

/// Room `begin_v5_packet_in_place` keeps for the longest packet head.
const PACKET_HEAD_ROOM: usize = 11;

/// Starts a packet whose payload is appended to `out` next, without knowing its length
/// yet; `end_v5_packet_in_place` puts the head in front and the checksum behind.
pub(in crate::history) fn begin_v5_packet_in_place(out: &mut Vec<u8>) -> usize {
    let start = out.len();
    out.resize(start + PACKET_HEAD_ROOM, 0);
    start
}

/// Ends the packet `begin_v5_packet_in_place` started at `start`: the bytes of `out` from
/// there on are its payload. The result is the one of `write_v5_packet`.
pub(in crate::history) fn end_v5_packet_in_place(out: &mut Vec<u8>, start: usize, tag: u8) {
    let body = start + PACKET_HEAD_ROOM;
    let len = out.len() - body;
    let mut head = Vec::with_capacity(PACKET_HEAD_ROOM);
    write_v5_packet_head(&mut head, tag, len);
    let to = start + head.len();
    out.copy_within(body.., to);
    out.truncate(to + len);
    out[start..to].copy_from_slice(&head);
    write_v5_packet_crc(out, start, tag);
}

/// Ends the packet that starts at `out[start]` with its checksum (`write_v5_packet`).
fn write_v5_packet_crc(out: &mut Vec<u8>, start: usize, tag: u8) {
    let crc = crc32c(&out[start..]);
    if tag == V5_STD_DELTA {
        out.extend_from_slice(&(crc as u16).to_le_bytes());
    } else {
        out.extend_from_slice(&crc.to_le_bytes());
    }
}

/// Where the packet at the start of `bytes` lies per its head, if all of it is there:
/// its tag, its payload and its length with the checksum. The checksum is not checked.
fn v5_packet_bounds(bytes: &[u8]) -> Option<(u8, Range<usize>, usize)> {
    let (&head, mut rest) = bytes.split_first()?;
    let tag = head >> 4;
    if tag == 0 {
        return None;
    }
    let low = head & 0x0f;
    let len = if low < 15 {
        usize::from(low)
    } else {
        15usize.checked_add(usize::try_from(get_uvar(&mut rest)?).ok()?)?
    };
    let hdr_len = bytes.len() - rest.len();
    let payload_end = hdr_len.checked_add(len)?;
    let crc_len = if tag == V5_STD_DELTA { 2 } else { 4 };
    let total = payload_end.checked_add(crc_len)?;
    (total <= bytes.len()).then_some((tag, hdr_len..payload_end, total))
}

/// Parses the packet at the start of `bytes`: `(tag, payload, length with the checksum)`,
/// or `None` if it is cut short or its checksum does not match.
pub(in crate::history) fn next_v5_packet(bytes: &[u8]) -> Option<(u8, &[u8], usize)> {
    let (tag, payload, total) = v5_packet_bounds(bytes)?;
    let crc = crc32c(&bytes[..payload.end]);
    let stored = &bytes[payload.end..total];
    let intact = if tag == V5_STD_DELTA {
        stored == (crc as u16).to_le_bytes()
    } else {
        stored == crc.to_le_bytes()
    };
    intact.then(|| (tag, &bytes[payload], total))
}

/// Tag and length of the packet at the start of `bytes` per its head, if all of it is
/// there. The checksum is not checked.
pub(super) fn v5_packet_extent(bytes: &[u8]) -> Option<(u8, usize)> {
    v5_packet_bounds(bytes).map(|(tag, _, total)| (tag, total))
}
