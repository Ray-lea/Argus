//! Decoding of Configuration Manager resource descriptors into the ranges
//! shown on the device details view's resources tab.
//!
//! The byte layouts follow the native `CM_PARTIAL_RESOURCE_DESCRIPTOR` and
//! `CM_RESOURCE_LIST` structures so that the decoding is a pure function the
//! tests can exercise without a live device.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ResourceRange {
    pub start: u64,
    pub length: u64,
}

/// The resources a device's current configuration claims.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceResources {
    pub memory: Vec<ResourceRange>,
    pub io: Vec<ResourceRange>,
    pub interrupts: Vec<u32>,
    pub dma: Vec<u32>,
}

const RESOURCE_PORT: u8 = 1;
const RESOURCE_INTERRUPT: u8 = 2;
const RESOURCE_MEMORY: u8 = 3;
const RESOURCE_DMA: u8 = 4;
const RESOURCE_MEMORY_LARGE: u8 = 7;

/// Offset of the descriptor's value union: the header is 4 bytes and the
/// union aligns to a pointer-sized integer.
#[cfg(target_pointer_width = "64")]
pub const UNION_OFFSET: usize = 8;
#[cfg(not(target_pointer_width = "64"))]
pub const UNION_OFFSET: usize = 4;

/// Size of one `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[cfg(target_pointer_width = "64")]
pub const DESCRIPTOR_SIZE: usize = 24;
#[cfg(not(target_pointer_width = "64"))]
pub const DESCRIPTOR_SIZE: usize = 16;

const INTERRUPT_MESSAGE_FLAG: u16 = 2;
const MEMORY_LARGE_40: u16 = 0x200;
const MEMORY_LARGE_48: u16 = 0x400;
const MEMORY_LARGE_64: u16 = 0x800;

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..offset + 2)
        .and_then(|raw| raw.try_into().ok())
        .map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .and_then(|raw| raw.try_into().ok())
        .map(u32::from_le_bytes)
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    bytes
        .get(offset..offset + 8)
        .and_then(|raw| raw.try_into().ok())
        .map(u64::from_le_bytes)
}

fn align_up(value: usize, align: usize) -> usize {
    value.div_ceil(align) * align
}

/// Decodes one `CM_PARTIAL_RESOURCE_DESCRIPTOR` at `base`, appending what it
/// claims to `resources`. Returns false when the bytes end before the
/// descriptor does.
fn decode_descriptor_at(bytes: &[u8], base: usize, resources: &mut DeviceResources) -> bool {
    if base + DESCRIPTOR_SIZE > bytes.len() {
        return false;
    }
    let Some(kind) = bytes.get(base).copied() else {
        return false;
    };
    let Some(flags) = u16_at(bytes, base + 2) else {
        return false;
    };
    let union = base + UNION_OFFSET;
    match kind {
        RESOURCE_PORT | RESOURCE_MEMORY => {
            let (Some(start), Some(length)) = (u64_at(bytes, union), u32_at(bytes, union + 8))
            else {
                return false;
            };
            let range = ResourceRange {
                start,
                length: length as u64,
            };
            if kind == RESOURCE_PORT {
                resources.io.push(range);
            } else {
                resources.memory.push(range);
            }
        }
        RESOURCE_MEMORY_LARGE => {
            let (Some(start), Some(raw)) = (u64_at(bytes, union), u32_at(bytes, union + 8)) else {
                return false;
            };
            let length = if flags & MEMORY_LARGE_40 != 0 {
                ((raw & !0xF) as u64) << 8
            } else if flags & MEMORY_LARGE_48 != 0 {
                ((raw & !0xF) as u64) << 16
            } else if flags & MEMORY_LARGE_64 != 0 {
                ((raw & !0xF) as u64) << 32
            } else {
                raw as u64
            };
            resources.memory.push(ResourceRange { start, length });
        }
        RESOURCE_INTERRUPT => {
            let (Some(level), Some(vector)) = (u32_at(bytes, union), u32_at(bytes, union + 4))
            else {
                return false;
            };
            let irq = if flags & INTERRUPT_MESSAGE_FLAG != 0 || level == 0 {
                vector
            } else {
                level
            };
            resources.interrupts.push(irq);
        }
        RESOURCE_DMA => {
            let Some(channel) = u32_at(bytes, union) else {
                return false;
            };
            resources.dma.push(channel);
        }
        _ => {}
    }
    true
}

/// Decodes the buffer a single `CM_Get_Res_Des_Data` call fills, which is one
/// partial resource descriptor.
pub fn decode_descriptor(bytes: &[u8]) -> DeviceResources {
    let mut resources = DeviceResources::default();
    let _ = decode_descriptor_at(bytes, 0, &mut resources);
    resources
}

/// Decodes a whole `CM_RESOURCE_LIST`: a count followed by that many full
/// resource descriptors, each with its own count of partial descriptors.
pub fn decode_resource_list(bytes: &[u8]) -> DeviceResources {
    let mut resources = DeviceResources::default();
    let Some(count) = u32_at(bytes, 0) else {
        return resources;
    };
    let mut offset = 4usize;
    for _ in 0..count {
        // InterfaceType (4), BusNumber (4), Version (2), Revision (2), Count (4).
        let Some(partial_count) = u32_at(bytes, offset + 12) else {
            break;
        };
        let mut cursor = align_up(offset + 16, UNION_OFFSET);
        for _ in 0..partial_count {
            if !decode_descriptor_at(bytes, cursor, &mut resources) {
                return resources;
            }
            cursor += DESCRIPTOR_SIZE;
        }
        offset = cursor;
    }
    resources
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    /// Writes one descriptor into `bytes` at `base` and returns its end.
    fn write_descriptor(
        bytes: &mut Vec<u8>,
        kind: u8,
        flags: u16,
        first: u64,
        second: u32,
    ) -> usize {
        let base = bytes.len();
        bytes.resize(base + DESCRIPTOR_SIZE, 0);
        bytes[base] = kind;
        put_u16(bytes, base + 2, flags);
        let union = base + UNION_OFFSET;
        put_u64(bytes, union, first);
        put_u32(bytes, union + 8, second);
        base + DESCRIPTOR_SIZE
    }

    fn resource_list() -> Vec<u8> {
        // Count, then the full descriptor header: InterfaceType, BusNumber,
        // Version, Revision, Count.
        let mut bytes = vec![0u8; 20];
        put_u32(&mut bytes, 0, 1);
        let header = 4usize;
        put_u16(&mut bytes, header + 8, 1);
        put_u16(&mut bytes, header + 10, 1);
        put_u32(&mut bytes, header + 12, 4);
        let cursor = align_up(header + 16, UNION_OFFSET);
        bytes.resize(cursor, 0);
        // Interrupt: level 16, vector 0x31.
        write_descriptor(&mut bytes, RESOURCE_INTERRUPT, 0, 16, 0x31);
        // Port 0x3F8, length 8.
        write_descriptor(&mut bytes, RESOURCE_PORT, 0, 0x3F8, 8);
        // Memory 0xFED00000, length 0x1000.
        write_descriptor(&mut bytes, RESOURCE_MEMORY, 0, 0xFED0_0000, 0x1000);
        // DMA channel 2.
        write_descriptor(&mut bytes, RESOURCE_DMA, 0, 2, 0);
        bytes
    }

    #[test]
    fn a_resource_list_decodes_irq_io_memory_and_dma() {
        let resources = decode_resource_list(&resource_list());
        assert_eq!(resources.interrupts, vec![16]);
        assert_eq!(
            resources.io,
            vec![ResourceRange {
                start: 0x3F8,
                length: 8
            }]
        );
        assert_eq!(
            resources.memory,
            vec![ResourceRange {
                start: 0xFED0_0000,
                length: 0x1000
            }]
        );
        assert_eq!(resources.dma, vec![2]);
    }

    #[test]
    fn a_truncated_or_empty_buffer_decodes_without_panicking() {
        assert_eq!(decode_resource_list(&[]), DeviceResources::default());
        assert_eq!(decode_descriptor(&[0u8; 3]), DeviceResources::default());
        let short = &resource_list()[..DESCRIPTOR_SIZE + 8];
        let resources = decode_resource_list(short);
        assert!(resources.interrupts.is_empty());
    }

    #[test]
    fn message_interrupts_report_their_vector() {
        let mut bytes = vec![0u8; DESCRIPTOR_SIZE];
        bytes[0] = RESOURCE_INTERRUPT;
        put_u16(&mut bytes, 2, INTERRUPT_MESSAGE_FLAG);
        put_u32(&mut bytes, UNION_OFFSET, 0);
        put_u32(&mut bytes, UNION_OFFSET + 4, 0x42);
        let resources = decode_descriptor(&bytes);
        assert_eq!(resources.interrupts, vec![0x42]);
    }

    #[cfg(windows)]
    #[test]
    fn the_decoder_layout_matches_the_windows_structures() {
        use windows::Wdk::System::SystemServices::{
            CM_PARTIAL_RESOURCE_DESCRIPTOR, CM_RESOURCE_LIST,
        };
        assert_eq!(
            std::mem::size_of::<CM_PARTIAL_RESOURCE_DESCRIPTOR>(),
            DESCRIPTOR_SIZE
        );
        assert_eq!(
            std::mem::offset_of!(CM_PARTIAL_RESOURCE_DESCRIPTOR, u),
            UNION_OFFSET
        );
        assert!(std::mem::size_of::<CM_RESOURCE_LIST>() >= 4 + 16);
    }
}
