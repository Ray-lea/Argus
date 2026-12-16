//! PCIe Base Specification configuration-space decoding: standard and extended
//! capabilities, negotiated PCIe link, AER error status, Resizable BAR,
//! L1 PM Substates, and VSEC/DVSEC headers.
//!
//! Every entry point is a pure function of a configuration-space snapshot
//! (256-byte standard header or 4 KB ECAM block), independent of whichever
//! read-only hardware transport supplied the bytes.

use windows::Win32::Foundation::ERROR_BAD_FORMAT;

use crate::util::Result;

/// Standard PCI configuration space length read from every device.
pub const HEADER_LEN: usize = 0x100;
/// Full PCIe extended configuration space length (requires ECAM direct mode).
pub const EXTENDED_LEN: usize = 0x1000;

const CAPABILITY_POINTER: usize = 0x34;
const PCIE_CAPABILITY: u8 = 0x10;
const LINK_CAPABILITIES: usize = 0x0C;
const LINK_CONTROL: usize = 0x10;
const LINK_STATUS: usize = 0x12;

/// PCIe Extended Capability IDs decoded from 4 KB ECAM snapshots.
pub const EXT_CAP_AER: u16 = 0x0001;
pub const EXT_CAP_VSEC: u16 = 0x000B;
pub const EXT_CAP_RESIZABLE_BAR: u16 = 0x0015;
pub const EXT_CAP_L1_SUBSTATES: u16 = 0x001E;
pub const EXT_CAP_DVSEC: u16 = 0x0023;

/// One entry of the standard PCI capability linked list (`0x40..0xFC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    pub id: u8,
    pub offset: u8,
}

/// One entry of the PCIe extended capability linked list (`0x100..0xFFC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtendedCapability {
    pub id: u16,
    pub version: u8,
    pub offset: u16,
}

/// A PCIe generation, from the four-bit encoding in the link registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Gen1,
    Gen2,
    Gen3,
    Gen4,
    Gen5,
    Gen6,
    /// An encoding this module does not know.
    Unknown(u8),
}

impl Speed {
    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Gen1,
            2 => Self::Gen2,
            3 => Self::Gen3,
            4 => Self::Gen4,
            5 => Self::Gen5,
            6 => Self::Gen6,
            other => Self::Unknown(other),
        }
    }

    /// Raw four-bit encoding (`1..=6` for Gen1..Gen6).
    pub const fn code(self) -> u8 {
        match self {
            Self::Gen1 => 1,
            Self::Gen2 => 2,
            Self::Gen3 => 3,
            Self::Gen4 => 4,
            Self::Gen5 => 5,
            Self::Gen6 => 6,
            Self::Unknown(raw) => raw,
        }
    }

    /// Transfer rate as the specification names it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Gen1 => "2.5 GT/s",
            Self::Gen2 => "5.0 GT/s",
            Self::Gen3 => "8.0 GT/s",
            Self::Gen4 => "16.0 GT/s",
            Self::Gen5 => "32.0 GT/s",
            Self::Gen6 => "64.0 GT/s",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// Negotiated and supported link properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// Speed the link runs at now, from the link status register.
    pub speed: Speed,
    /// Lanes the link runs at now.
    pub width: u16,
    /// Highest speed the device supports.
    pub max_speed: Speed,
    /// Widest link the device supports.
    pub max_width: u16,
    /// ASPM control in effect (`0` disabled, `1` L0s, `2` L1, `3` both).
    pub aspm: u8,
    pub l0s_supported: bool,
    pub l1_supported: bool,
}

impl Link {
    /// True when an active link runs below what the device can do, which
    /// usually means a slot, riser or firmware setting limits it.
    pub fn is_degraded(&self) -> bool {
        self.width > 0
            && self.max_width > 0
            && (self.width < self.max_width || self.speed.code() < self.max_speed.code())
    }
}

/// What a device page needs from the configuration header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub vendor: u16,
    pub device: u16,
    pub subsystem_vendor: u16,
    pub subsystem_device: u16,
    pub class: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub revision: u8,
    pub header_type: u8,
    pub capabilities: Vec<Capability>,
    pub link: Option<Link>,
}

impl Summary {
    /// True when bit 7 of the header type marks a multi-function device.
    pub const fn is_multifunction(&self) -> bool {
        self.header_type & 0x80 != 0
    }
}

/// One discovered device during bus enumeration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub bus: u8,
    pub slot: u8,
    pub function: u8,
    pub summary: Summary,
}

/// Advanced Error Reporting (AER, extended capability `0x0001`) snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AerStatus {
    pub offset: u16,
    /// Uncorrectable error status register (`+0x04`).
    pub uncorrectable_status: u32,
    /// Uncorrectable error mask register (`+0x08`).
    pub uncorrectable_mask: u32,
    /// Uncorrectable error severity register (`+0x0C`, `1` = fatal).
    pub uncorrectable_severity: u32,
    /// Correctable error status register (`+0x10`).
    pub correctable_status: u32,
    /// Correctable error mask register (`+0x14`).
    pub correctable_mask: u32,
    /// First error pointer from the capabilities/control register (`+0x18[4:0]`).
    pub first_error_pointer: u8,
}

impl AerStatus {
    /// True when any unmasked uncorrectable error status bit is latched.
    pub const fn has_uncorrectable(&self) -> bool {
        (self.uncorrectable_status & !self.uncorrectable_mask) != 0
    }

    /// True when any unmasked correctable error status bit is latched.
    pub const fn has_correctable(&self) -> bool {
        (self.correctable_status & !self.correctable_mask) != 0
    }

    /// Human-readable names of latched correctable error bits.
    pub fn correctable_labels(&self) -> Vec<&'static str> {
        const BITS: &[(u32, &str)] = &[
            (0, "Receiver Error"),
            (6, "Bad TLP"),
            (7, "Bad DLLP"),
            (8, "Replay Num Rollover"),
            (12, "Replay Timer Timeout"),
            (13, "Advisory Non-Fatal"),
            (14, "Corrected Internal"),
            (15, "Header Log Overflow"),
        ];
        BITS.iter()
            .filter(|&&(bit, _)| self.correctable_status & (1u32 << bit) != 0)
            .map(|&(_, label)| label)
            .collect()
    }

    /// Human-readable names of latched uncorrectable error bits.
    pub fn uncorrectable_labels(&self) -> Vec<&'static str> {
        const BITS: &[(u32, &str)] = &[
            (4, "Data Link Protocol"),
            (5, "Surprise Down"),
            (12, "Poisoned TLP"),
            (13, "Flow Control Protocol"),
            (14, "Completion Timeout"),
            (15, "Completer Abort"),
            (16, "Unexpected Completion"),
            (17, "Receiver Overflow"),
            (18, "Malformed TLP"),
            (19, "ECRC Error"),
            (20, "Unsupported Request"),
            (21, "ACS Violation"),
            (22, "Uncorrectable Internal"),
        ];
        BITS.iter()
            .filter(|&&(bit, _)| self.uncorrectable_status & (1u32 << bit) != 0)
            .map(|&(_, label)| label)
            .collect()
    }
}

/// One BAR entry from the Resizable BAR extended capability (`0x0015`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizableBarEntry {
    /// PCI BAR index (`0..=5`).
    pub bar_index: u8,
    /// Bitmask of supported sizes (`bit k` = `1 << (k + 20)` bytes, `k = 0..28`).
    pub supported_sizes_mask: u32,
    /// Active BAR size in bytes (`1 MB` .. `128 TB`), or `0` if unencoded.
    pub current_size_bytes: u64,
    /// Largest BAR size advertised as supported, in bytes.
    pub max_supported_bytes: u64,
}

impl ResizableBarEntry {
    /// True when the BAR is currently sized above the legacy 256 MB aperture.
    pub const fn is_large_bar_active(&self) -> bool {
        self.current_size_bytes > 256 * 1024 * 1024
    }
}

/// L1 PM Substates extended capability (`0x001E`) support and active state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct L1Substates {
    pub offset: u16,
    pub pci_pm_l1_2_supported: bool,
    pub pci_pm_l1_1_supported: bool,
    pub aspm_l1_2_supported: bool,
    pub aspm_l1_1_supported: bool,
    pub pci_pm_l1_2_enabled: bool,
    pub pci_pm_l1_1_enabled: bool,
    pub aspm_l1_2_enabled: bool,
    pub aspm_l1_1_enabled: bool,
}

/// Vendor-Specific (`0x000B`) or Designated Vendor-Specific (`0x0023`) header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorExtendedCap {
    pub offset: u16,
    /// `true` for DVSEC (`0x0023`), `false` for VSEC (`0x000B`).
    pub designated: bool,
    /// DVSEC vendor ID (`0x0023`), or the device's own PCI vendor ID for VSEC (`0x000B`).
    pub vendor_id: u16,
    /// Vendor-specific identifier (e.g. `0x0042` for Intel TPMI VSEC).
    pub id: u16,
    pub revision: u8,
    pub length: u16,
}

/// Full 4 KB ECAM decode combining standard header and extended diagnostics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendedSummary {
    pub header: Summary,
    pub extended_capabilities: Vec<ExtendedCapability>,
    pub aer: Option<AerStatus>,
    pub resizable_bars: Vec<ResizableBarEntry>,
    pub l1_substates: Option<L1Substates>,
    pub vendor_caps: Vec<VendorExtendedCap>,
}

fn word(config: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([config[offset], config[offset + 1]])
}

fn dword(config: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        config[offset],
        config[offset + 1],
        config[offset + 2],
        config[offset + 3],
    ])
}

/// Walks the standard PCI capability list from the header pointer.
///
/// Capability lists on real hardware are not required to stay in ascending
/// offset order, so backward links inside `0x40..0xFE` are followed; the walk
/// stops on zero, pointers below `0x40`, a revisited offset, or after 48 entries.
pub fn capabilities(config: &[u8]) -> Vec<Capability> {
    let mut found = Vec::new();
    if config.len() <= CAPABILITY_POINTER {
        return found;
    }
    let status = word(config, 0x06);
    if status & 0x10 == 0 {
        return found;
    }
    let mut offset = (config[CAPABILITY_POINTER] & 0xFC) as usize;
    while offset >= 0x40 && offset + 2 <= config.len() && found.len() < 48 {
        if found
            .iter()
            .any(|entry: &Capability| entry.offset as usize == offset)
        {
            break;
        }
        let id = config[offset];
        let next = (config[offset + 1] & 0xFC) as usize;
        found.push(Capability {
            id,
            offset: offset as u8,
        });
        if next < 0x40 {
            break;
        }
        offset = next;
    }
    found
}

/// Walks the PCIe extended capability list starting at offset `0x100` in a
/// 4 KB configuration snapshot. Returns an empty vector for 256-byte snapshots
/// or devices without extended capabilities.
pub fn extended_capabilities(config: &[u8]) -> Vec<ExtendedCapability> {
    let mut found = Vec::new();
    if config.len() < HEADER_LEN + 4 {
        return found;
    }
    let mut offset = HEADER_LEN;
    while offset >= HEADER_LEN && offset + 4 <= config.len() && found.len() < 96 {
        if found
            .iter()
            .any(|entry: &ExtendedCapability| entry.offset as usize == offset)
        {
            break;
        }
        let header = dword(config, offset);
        if header == 0 || header == u32::MAX {
            break;
        }
        let id = (header & 0xFFFF) as u16;
        let version = ((header >> 16) & 0x0F) as u8;
        let next = ((header >> 20) & 0xFFC) as usize;
        found.push(ExtendedCapability {
            id,
            version,
            offset: offset as u16,
        });
        if next < HEADER_LEN {
            break;
        }
        offset = next;
    }
    found
}

/// Decodes the PCIe capability's link registers, if the device has one.
pub fn link(config: &[u8]) -> Option<Link> {
    let entry = capabilities(config)
        .into_iter()
        .find(|entry| entry.id == PCIE_CAPABILITY)?;
    let base = entry.offset as usize;
    if base + LINK_STATUS + 2 > config.len() {
        return None;
    }
    let caps = dword(config, base + LINK_CAPABILITIES);
    let control = word(config, base + LINK_CONTROL);
    let status = word(config, base + LINK_STATUS);
    Some(Link {
        speed: Speed::from_code((status & 0x0F) as u8),
        width: (status >> 4) & 0x3F,
        max_speed: Speed::from_code((caps & 0x0F) as u8),
        max_width: ((caps >> 4) & 0x3F) as u16,
        aspm: (control & 0x03) as u8,
        l0s_supported: caps & (1 << 10) != 0,
        l1_supported: caps & (1 << 11) != 0,
    })
}

/// Decodes the standard header, its capability list and the PCIe link.
pub fn decode(config: &[u8]) -> Result<Summary> {
    if config.len() < 0x40 {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let header_type = config[0x0E];
    let (subsystem_vendor, subsystem_device) = if header_type & 0x7F == 0 {
        (word(config, 0x2C), word(config, 0x2E))
    } else {
        (0, 0)
    };
    Ok(Summary {
        vendor: word(config, 0x00),
        device: word(config, 0x02),
        subsystem_vendor,
        subsystem_device,
        revision: config[0x08],
        programming_interface: config[0x09],
        subclass: config[0x0A],
        class: config[0x0B],
        header_type,
        capabilities: capabilities(config),
        link: link(config),
    })
}

/// Decodes the PCIe Advanced Error Reporting (AER) extended capability (`0x0001`).
pub fn aer(config: &[u8]) -> Option<AerStatus> {
    let cap = extended_capabilities(config)
        .into_iter()
        .find(|entry| entry.id == EXT_CAP_AER)?;
    let base = cap.offset as usize;
    if base + 0x1C > config.len() {
        return None;
    }
    Some(AerStatus {
        offset: cap.offset,
        uncorrectable_status: dword(config, base + 0x04),
        uncorrectable_mask: dword(config, base + 0x08),
        uncorrectable_severity: dword(config, base + 0x0C),
        correctable_status: dword(config, base + 0x10),
        correctable_mask: dword(config, base + 0x14),
        first_error_pointer: (dword(config, base + 0x18) & 0x1F) as u8,
    })
}

/// Decodes all Resizable BAR entries from extended capability `0x0015`.
pub fn resizable_bars(config: &[u8]) -> Vec<ResizableBarEntry> {
    let Some(cap) = extended_capabilities(config)
        .into_iter()
        .find(|entry| entry.id == EXT_CAP_RESIZABLE_BAR)
    else {
        return Vec::new();
    };
    let base = cap.offset as usize;
    if base + 0x0C > config.len() {
        return Vec::new();
    }
    let first_ctl = dword(config, base + 0x08);
    let count = ((first_ctl >> 5) & 0x07) as usize;
    if count == 0 || count > 6 {
        return Vec::new();
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let entry_off = base + 0x04 + index * 8;
        if entry_off + 8 > config.len() {
            break;
        }
        let cap_reg = dword(config, entry_off);
        let ctl_reg = dword(config, entry_off + 4);
        let bar_index = (ctl_reg & 0x07) as u8;
        let supported_sizes_mask = cap_reg >> 4;
        let size_code = (ctl_reg >> 8) & 0x1F;
        let current_size_bytes = if size_code < 44 {
            1u64 << (size_code + 20)
        } else {
            0
        };
        let max_supported_bytes = if supported_sizes_mask != 0 {
            let highest_bit = 31 - supported_sizes_mask.leading_zeros();
            1u64 << (highest_bit + 20)
        } else {
            0
        };
        entries.push(ResizableBarEntry {
            bar_index,
            supported_sizes_mask,
            current_size_bytes,
            max_supported_bytes,
        });
    }
    entries
}

/// Decodes L1 PM Substates (`0x001E`) support and active enablement bits.
pub fn l1_substates(config: &[u8]) -> Option<L1Substates> {
    let cap = extended_capabilities(config)
        .into_iter()
        .find(|entry| entry.id == EXT_CAP_L1_SUBSTATES)?;
    let base = cap.offset as usize;
    if base + 0x0C > config.len() {
        return None;
    }
    let caps = dword(config, base + 0x04);
    let ctl1 = dword(config, base + 0x08);
    Some(L1Substates {
        offset: cap.offset,
        pci_pm_l1_2_supported: caps & (1 << 0) != 0,
        pci_pm_l1_1_supported: caps & (1 << 1) != 0,
        aspm_l1_2_supported: caps & (1 << 2) != 0,
        aspm_l1_1_supported: caps & (1 << 3) != 0,
        pci_pm_l1_2_enabled: ctl1 & (1 << 0) != 0,
        pci_pm_l1_1_enabled: ctl1 & (1 << 1) != 0,
        aspm_l1_2_enabled: ctl1 & (1 << 2) != 0,
        aspm_l1_1_enabled: ctl1 & (1 << 3) != 0,
    })
}

/// Decodes all VSEC (`0x000B`) and DVSEC (`0x0023`) headers in a 4 KB snapshot.
pub fn vendor_extended_capabilities(config: &[u8]) -> Vec<VendorExtendedCap> {
    let device_vendor = if config.len() >= 2 {
        word(config, 0x00)
    } else {
        0
    };
    let mut found = Vec::new();
    for cap in extended_capabilities(config) {
        let base = cap.offset as usize;
        if cap.id == EXT_CAP_VSEC && base + 0x08 <= config.len() {
            let hdr = dword(config, base + 0x04);
            found.push(VendorExtendedCap {
                offset: cap.offset,
                designated: false,
                vendor_id: device_vendor,
                id: (hdr & 0xFFFF) as u16,
                revision: ((hdr >> 16) & 0x0F) as u8,
                length: ((hdr >> 20) & 0xFFF) as u16,
            });
        } else if cap.id == EXT_CAP_DVSEC && base + 0x0C <= config.len() {
            let hdr1 = dword(config, base + 0x04);
            let hdr2 = dword(config, base + 0x08);
            found.push(VendorExtendedCap {
                offset: cap.offset,
                designated: true,
                vendor_id: (hdr1 & 0xFFFF) as u16,
                id: (hdr2 & 0xFFFF) as u16,
                revision: ((hdr1 >> 16) & 0x0F) as u8,
                length: ((hdr1 >> 20) & 0xFFF) as u16,
            });
        }
    }
    found
}

/// Decodes both the standard 256-byte header and 4 KB extended capabilities
/// (AER, Resizable BAR, L1 PM Substates, VSEC/DVSEC).
pub fn decode_extended(config: &[u8]) -> Result<ExtendedSummary> {
    let header = decode(config)?;
    Ok(ExtendedSummary {
        header,
        extended_capabilities: extended_capabilities(config),
        aer: aer(config),
        resizable_bars: resizable_bars(config),
        l1_substates: l1_substates(config),
        vendor_caps: vendor_extended_capabilities(config),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config space with a power management capability at 0x40 and a PCIe
    /// capability at 0x50, linked from the header pointer.
    fn sample() -> Vec<u8> {
        let mut config = vec![0u8; HEADER_LEN];
        config[0x00..0x02].copy_from_slice(&0x8086u16.to_le_bytes());
        config[0x02..0x04].copy_from_slice(&0xA70Cu16.to_le_bytes());
        config[0x08] = 0x01; // revision
        config[0x09] = 0x00; // programming interface
        config[0x0A] = 0x00; // subclass: display controller
        config[0x0B] = 0x03; // class
        config[0x0E] = 0x00; // header type: endpoint
        config[0x2C..0x2E].copy_from_slice(&0x1043u16.to_le_bytes()); // subsystem vendor
        config[0x2E..0x30].copy_from_slice(&0x8882u16.to_le_bytes()); // subsystem device
        config[0x06..0x08].copy_from_slice(&0x0010u16.to_le_bytes()); // capability list
        config[0x34] = 0x40;

        // Power management capability: id 0x01, next 0x50.
        config[0x40] = 0x01;
        config[0x41] = 0x50;

        // PCIe capability at 0x50: id 0x10, no next.
        config[0x50] = 0x10;
        config[0x51] = 0x00;
        // Link capabilities: max speed gen4, max width 16, L0s and L1.
        let caps = 4 | (16 << 4) | (1 << 10) | (1 << 11);
        config[0x50 + LINK_CAPABILITIES..0x50 + LINK_CAPABILITIES + 4]
            .copy_from_slice(&(caps as u32).to_le_bytes());
        // Link control: ASPM L1.
        config[0x50 + LINK_CONTROL..0x50 + LINK_CONTROL + 2].copy_from_slice(&2u16.to_le_bytes());
        // Link status: gen1, 4 lanes.
        let status = (1u16) | (4 << 4);
        config[0x50 + LINK_STATUS..0x50 + LINK_STATUS + 2].copy_from_slice(&status.to_le_bytes());
        config
    }

    #[test]
    fn the_capability_list_is_walked_in_order() {
        let config = sample();
        assert_eq!(
            capabilities(&config),
            vec![
                Capability {
                    id: 0x01,
                    offset: 0x40
                },
                Capability {
                    id: 0x10,
                    offset: 0x50
                },
            ]
        );
    }

    #[test]
    fn backward_capability_links_are_followed_without_breaking_cycle_protection() {
        let mut config = sample();
        // Start at 0x80 -> 0x50 (PCIe) -> 0x40 (PM) -> 0x00.
        config[0x34] = 0x80;
        config[0x80] = 0x05; // MSI
        config[0x81] = 0x50;
        config[0x51] = 0x40;
        config[0x41] = 0x00;

        assert_eq!(
            capabilities(&config),
            vec![
                Capability {
                    id: 0x05,
                    offset: 0x80
                },
                Capability {
                    id: 0x10,
                    offset: 0x50
                },
                Capability {
                    id: 0x01,
                    offset: 0x40
                },
            ]
        );
        assert!(
            link(&config).is_some(),
            "PCIe cap reached through backward link"
        );

        // Now turn 0x40 back to 0x80: cycle must stop after the three unique entries.
        config[0x41] = 0x80;
        assert_eq!(capabilities(&config).len(), 3);
    }

    #[test]
    fn a_device_without_the_list_bit_reports_no_capabilities() {
        let mut config = sample();
        config[0x06..0x08].copy_from_slice(&0u16.to_le_bytes());
        assert!(capabilities(&config).is_empty());
        assert_eq!(link(&config), None);
    }

    #[test]
    fn a_loop_in_the_list_does_not_hang_the_walk() {
        let mut config = sample();
        config[0x41] = 0x40; // next points at itself
        let list = capabilities(&config);
        assert_eq!(list.len(), 1, "the repeat is dropped");
        assert_eq!(list[0].offset, 0x40);
    }

    #[test]
    fn extended_capabilities_walk_the_4kb_region_and_handle_empty_or_cyclic_lists() {
        assert!(extended_capabilities(&sample()).is_empty());

        let mut ext = vec![0u8; EXTENDED_LEN];
        // AER (0x0001) v2 at 0x100 -> next 0x200
        let h0: u32 = 0x0001 | (2 << 16) | (0x200 << 20);
        ext[0x100..0x104].copy_from_slice(&h0.to_le_bytes());
        // Resizable BAR (0x0015) v1 at 0x200 -> next 0x140 (backward!)
        let h1: u32 = 0x0015 | (1 << 16) | (0x140 << 20);
        ext[0x200..0x204].copy_from_slice(&h1.to_le_bytes());
        // DVSEC (0x0023) v1 at 0x140 -> next 0x100 (cycle!)
        let h2: u32 = 0x0023 | (1 << 16) | (0x100 << 20);
        ext[0x140..0x144].copy_from_slice(&h2.to_le_bytes());

        assert_eq!(
            extended_capabilities(&ext),
            vec![
                ExtendedCapability {
                    id: 0x0001,
                    version: 2,
                    offset: 0x100
                },
                ExtendedCapability {
                    id: 0x0015,
                    version: 1,
                    offset: 0x200
                },
                ExtendedCapability {
                    id: 0x0023,
                    version: 1,
                    offset: 0x140
                },
            ]
        );
    }

    #[test]
    fn the_link_reports_current_and_maximum_values() {
        let link = link(&sample()).expect("pcie capability");
        assert_eq!(link.speed, Speed::Gen1);
        assert_eq!(link.width, 4);
        assert_eq!(link.max_speed, Speed::Gen4);
        assert_eq!(link.max_width, 16);
        assert_eq!(link.aspm, 2);
        assert!(link.l0s_supported && link.l1_supported);
        assert!(link.is_degraded(), "gen1 x4 under a gen4 x16 capability");
        assert_eq!(Speed::Gen4.label(), "16.0 GT/s");
    }

    #[test]
    fn a_link_at_its_capability_or_unlinked_is_not_degraded() {
        let mut config = sample();
        let status = (4u16) | (16 << 4);
        config[0x50 + LINK_STATUS..0x50 + LINK_STATUS + 2].copy_from_slice(&status.to_le_bytes());
        assert!(!link(&config).expect("pcie capability").is_degraded());

        // Width 0 (empty/untrained root port) is unlinked rather than degraded.
        config[0x50 + LINK_STATUS..0x50 + LINK_STATUS + 2].copy_from_slice(&0u16.to_le_bytes());
        assert!(!link(&config).expect("pcie capability").is_degraded());
    }

    #[test]
    fn an_unknown_speed_code_keeps_the_raw_value() {
        let mut config = sample();
        config[0x50 + LINK_STATUS] = 9;
        assert_eq!(link(&config).unwrap().speed, Speed::Unknown(9));
        assert_eq!(Speed::Unknown(9).label(), "unknown");
    }

    #[test]
    fn the_summary_reads_the_identifiers_subsystem_and_class() {
        let summary = decode(&sample()).expect("header");
        assert_eq!(summary.vendor, 0x8086);
        assert_eq!(summary.device, 0xA70C);
        assert_eq!(summary.subsystem_vendor, 0x1043);
        assert_eq!(summary.subsystem_device, 0x8882);
        assert_eq!(summary.class, 0x03);
        assert_eq!(summary.revision, 0x01);
        assert!(!summary.is_multifunction());
        assert_eq!(summary.capabilities.len(), 2);
        assert!(summary.link.is_some());
    }

    #[test]
    fn a_truncated_snapshot_is_refused() {
        assert_eq!(decode(&[0u8; 0x20]), Err(ERROR_BAD_FORMAT.0));
    }

    #[test]
    fn a_capability_pointer_near_the_end_does_not_read_past_it() {
        let mut config = sample();
        config[0x34] = 0xFC;
        assert_eq!(
            capabilities(&config),
            vec![Capability {
                id: config[0xFC],
                offset: 0xFC
            }]
        );
        assert_eq!(link(&config), None, "no room for the link registers");
    }

    #[test]
    fn aer_resizable_bar_l1ss_and_vendor_extended_caps_decode_from_4kb_snapshot() {
        let mut ext = vec![0u8; EXTENDED_LEN];
        ext[..HEADER_LEN].copy_from_slice(&sample());

        // 0x100: AER (0x0001) v2 -> next 0x200
        let h_aer: u32 = u32::from(EXT_CAP_AER) | (2 << 16) | (0x200 << 20);
        ext[0x100..0x104].copy_from_slice(&h_aer.to_le_bytes());
        // Uncorrectable: Completion Timeout (bit 14), unmasked.
        ext[0x104..0x108].copy_from_slice(&(1u32 << 14).to_le_bytes());
        // Correctable: Receiver Error (bit 0) + Bad TLP (bit 6).
        ext[0x110..0x114].copy_from_slice(&((1u32 << 0) | (1u32 << 6)).to_le_bytes());
        // First error pointer = 14.
        ext[0x118..0x11C].copy_from_slice(&14u32.to_le_bytes());

        // 0x200: Resizable BAR (0x0015) v1 -> next 0x240
        let h_rebar: u32 = u32::from(EXT_CAP_RESIZABLE_BAR) | (1 << 16) | (0x240 << 20);
        ext[0x200..0x204].copy_from_slice(&h_rebar.to_le_bytes());
        // Supports 256 MB (bit 8) through 16 GB (bit 14 -> 1<<(14+20) = 16 GiB).
        let cap_mask: u32 = ((1 << 8) | (1 << 12) | (1 << 14)) << 4;
        ext[0x204..0x208].copy_from_slice(&cap_mask.to_le_bytes());
        // BAR index 0, count = 1, active size code = 14 (16 GiB).
        let ctl: u32 = (1 << 5) | (14 << 8);
        ext[0x208..0x20C].copy_from_slice(&ctl.to_le_bytes());

        // 0x240: L1 PM Substates (0x001E) v1 -> next 0x280
        let h_l1: u32 = u32::from(EXT_CAP_L1_SUBSTATES) | (1 << 16) | (0x280 << 20);
        ext[0x240..0x244].copy_from_slice(&h_l1.to_le_bytes());
        ext[0x244..0x248].copy_from_slice(&0x1Fu32.to_le_bytes()); // all L1.1/L1.2 supported
        ext[0x248..0x24C].copy_from_slice(&0x05u32.to_le_bytes()); // PCI-PM + ASPM L1.2 enabled

        // 0x280: Intel TPMI VSEC (0x000B) -> next 0x2C0
        let h_vsec: u32 = u32::from(EXT_CAP_VSEC) | (1 << 16) | (0x2C0 << 20);
        ext[0x280..0x284].copy_from_slice(&h_vsec.to_le_bytes());
        let vsec_hdr: u32 = 0x0042 | (1 << 16) | (0x10 << 20);
        ext[0x284..0x288].copy_from_slice(&vsec_hdr.to_le_bytes());

        // 0x2C0: Intel PMT DVSEC (0x0023) -> next 0
        let h_dvsec: u32 = u32::from(EXT_CAP_DVSEC) | (1 << 16);
        ext[0x2C0..0x2C4].copy_from_slice(&h_dvsec.to_le_bytes());
        let dvsec_hdr1: u32 = 0x8086 | (1 << 16) | (0x10 << 20);
        ext[0x2C4..0x2C8].copy_from_slice(&dvsec_hdr1.to_le_bytes());
        ext[0x2C8..0x2CC].copy_from_slice(&0x0002u32.to_le_bytes());

        let decoded = decode_extended(&ext).unwrap();
        let aer_status = decoded.aer.expect("AER");
        assert!(aer_status.has_uncorrectable());
        assert!(aer_status.has_correctable());
        assert_eq!(aer_status.first_error_pointer, 14);
        assert_eq!(
            aer_status.correctable_labels(),
            vec!["Receiver Error", "Bad TLP"]
        );
        assert_eq!(
            aer_status.uncorrectable_labels(),
            vec!["Completion Timeout"]
        );

        assert_eq!(decoded.resizable_bars.len(), 1);
        let rebar = decoded.resizable_bars[0];
        assert_eq!(rebar.bar_index, 0);
        assert_eq!(rebar.current_size_bytes, 16 * 1024 * 1024 * 1024);
        assert_eq!(rebar.max_supported_bytes, 16 * 1024 * 1024 * 1024);
        assert!(rebar.is_large_bar_active());

        let l1 = decoded.l1_substates.expect("L1SS");
        assert!(l1.aspm_l1_2_supported && l1.aspm_l1_2_enabled);
        assert!(l1.aspm_l1_1_supported && !l1.aspm_l1_1_enabled);

        assert_eq!(decoded.vendor_caps.len(), 2);
        assert!(!decoded.vendor_caps[0].designated);
        assert_eq!(decoded.vendor_caps[0].vendor_id, 0x8086);
        assert_eq!(decoded.vendor_caps[0].id, 0x0042);
        assert!(decoded.vendor_caps[1].designated);
        assert_eq!(decoded.vendor_caps[1].vendor_id, 0x8086);
        assert_eq!(decoded.vendor_caps[1].id, 0x0002);
    }
}
