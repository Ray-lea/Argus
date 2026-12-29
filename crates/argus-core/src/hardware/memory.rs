//! Installed memory modules, from the SMBIOS tables (type 17, Memory Device).

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    FIRMWARE_TABLE_PROVIDER, GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryInfo {
    /// Physically installed RAM in bytes (includes hardware-reserved memory).
    pub installed: u64,
    /// Configured speed in MT/s.
    pub speed: Option<u32>,
    pub slots_used: u32,
    pub slots_total: u32,
    /// e.g. `DIMM`, `SODIMM`; `onboard` for memory soldered to the board.
    pub form_factor: Option<String>,
    /// e.g. `DDR5`.
    pub kind: Option<String>,
    /// Firmware order, including empty devices. No serial or asset information.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<MemorySlot>,
}

/// Programmed controller timings, in DRAM clock cycles. Indices are physical
/// controller and channel numbers, independent of firmware slot ordering.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryTiming {
    pub controller: u8,
    pub channel: u8,
    pub cl: u16,
    pub rcd: u16,
    pub rcd_wr: Option<u16>,
    pub rp: u16,
    pub ras: u16,
    pub cwl: Option<u16>,
    pub rc: Option<u16>,
    pub rfc: Option<u16>,
    pub refi: Option<u32>,
    pub faw: Option<u16>,
    pub rrd_s: Option<u16>,
    pub rrd_l: Option<u16>,
}

impl MemoryTiming {
    /// Timing names and clock counts shared by the details page and a report.
    pub fn entries(&self, kind: Option<&str>) -> Vec<(&'static str, u32)> {
        let lp = matches!(kind, Some("LPDDR3" | "LPDDR4" | "LPDDR5"));
        let mut row = vec![("tCL", self.cl.into())];
        if let Some(wr) = self.rcd_wr {
            row.extend([("tRCDRD", self.rcd.into()), ("tRCDWR", wr.into())]);
        } else {
            row.push(("tRCD", self.rcd.into()));
        }
        row.extend([
            (if lp { "tRPpb" } else { "tRP" }, self.rp.into()),
            ("tRAS", self.ras.into()),
        ]);
        for (name, v) in [
            ("tCWL", self.cwl),
            ("tRC", self.rc),
            ("tRFC", self.rfc),
            ("tFAW", self.faw),
            ("tRRD_S", self.rrd_s),
            (
                if kind == Some("LPDDR3") {
                    "tRRD"
                } else {
                    "tRRD_L"
                },
                self.rrd_l,
            ),
        ] {
            if let Some(v) = v {
                row.push((name, v.into()))
            }
        }
        if let Some(v) = self.refi {
            row.push(("tREFI", v))
        }
        row
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTemperature {
    /// A 7-bit bus address, or a tagged controller location for an iMC sample.
    pub address: u8,
    pub celsius: f32,
}

impl MemoryTemperature {
    /// Reserve bit 7 for controller readings, which have no SMBus address.
    pub fn from_imc(controller: u8, channel: u8, slot: u8, celsius: f32) -> Self {
        debug_assert!(controller < 2 && channel < 4 && slot < 3);
        Self {
            address: 0x80 | (controller << 4) | (channel << 2) | slot,
            celsius,
        }
    }

    pub fn imc_location(&self) -> Option<(u8, u8, u8)> {
        let n = self.address;
        (n & 0xe0 == 0x80 && n & 3 < 3).then_some(((n >> 4) & 1, (n >> 2) & 3, n & 3))
    }

    pub fn source(&self) -> &'static str {
        if self.imc_location().is_some() {
            "iMC"
        } else if self.address >= 0x50 {
            "SPD5118"
        } else {
            "TSOD"
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySensors {
    pub timings: Vec<MemoryTiming>,
    pub temperatures: Vec<MemoryTemperature>,
    pub timing_state: super::SensorState,
    pub temperature_state: super::SensorState,
}

impl MemorySensors {
    /// The hottest module's temperature, °C; none without a sensor read.
    pub fn hottest_celsius(&self) -> Option<f32> {
        self.temperatures
            .iter()
            .map(|sensor| sensor.celsius)
            .filter(|celsius| celsius.is_finite())
            .reduce(f32::max)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySlot {
    pub locator: Option<String>,
    pub populated: bool,
    pub capacity: Option<u64>,
    pub speed: Option<u32>,
    pub configured_speed: Option<u32>,
    pub ranks: Option<u8>,
    pub data_width: Option<u16>,
    pub total_width: Option<u16>,
    pub configured_mv: Option<u16>,
}

#[cfg(windows)]
const RSMB: FIRMWARE_TABLE_PROVIDER = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));

#[cfg(windows)]
pub fn memory_info() -> MemoryInfo {
    let mut info = MemoryInfo::default();
    let mut kb = 0u64;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.is_ok() {
        info.installed = kb.saturating_mul(1024);
    }

    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    if size == 0 || size > 16 * 1024 * 1024 {
        return info;
    }
    let mut raw = Vec::new();
    if raw.try_reserve_exact(size as usize).is_err() {
        return info;
    }
    raw.resize(size as usize, 0);
    let read = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut raw)) } as usize;
    if !(8..=raw.len()).contains(&read) {
        return info;
    }
    parse_table(&raw[..read], &mut info);
    info
}

#[cfg(any(windows, test))]
fn parse_table(raw: &[u8], info: &mut MemoryInfo) {
    if raw.len() < 8 {
        return;
    }
    // RawSMBIOSData: 8-byte header, then the structure table.
    let table_len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    let table = &raw[8..][..table_len.min(raw.len() - 8)];

    let mut pos = 0usize;
    while pos + 4 <= table.len() {
        let kind = table[pos];
        let len = table[pos + 1] as usize;
        if len < 4 || pos + len > table.len() {
            break;
        }
        let formatted = &table[pos..pos + len];
        // Skip the string set, which ends with a double NUL.
        let mut end = pos + len;
        while end + 1 < table.len() && !(table[end] == 0 && table[end + 1] == 0) {
            end += 1;
        }
        if kind == 17 && len >= 0x17 {
            read_memory_device(formatted, &table[pos + len..end], info);
        }
        if kind == 127 {
            break;
        }
        pos = end + 2;
    }
    // Older firmware may only have Speed. Do not mix maximum and configured rates.
    if info.speed.is_none() {
        info.speed = info.slots.iter().filter_map(|s| s.speed).min();
    }
}

#[cfg(any(windows, test))]
fn read_memory_device(d: &[u8], strings: &[u8], info: &mut MemoryInfo) {
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| {
        d.get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let word = |o| u16_at(o).filter(|&x| x != 0 && x != u16::MAX);
    // SMBIOS 3.3+, Type 17. Extended speeds and size reserve bit 31.
    let rate = |base, extended| match u16_at(base)? {
        0 => None,
        u16::MAX => u32_at(extended).filter(|v| (1..=0x7fff_ffff).contains(v)),
        v => Some(u32::from(v)),
    };
    info.slots_total += 1;
    let size = u16_at(0x0C).unwrap_or(0);
    let locator = d[0x10]
        .checked_sub(1)
        .and_then(|index| strings.split(|&b| b == 0).nth(index as usize))
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && !s.chars().any(char::is_control)
                && ![
                    "unknown",
                    "not specified",
                    "none",
                    "default string",
                    "to be filled by o.e.m.",
                ]
                .iter()
                .any(|x| s.eq_ignore_ascii_case(x))
        })
        .map(str::to_owned);
    let mut slot = MemorySlot {
        locator,
        populated: size != 0,
        ..Default::default()
    };
    if !slot.populated {
        info.slots.push(slot);
        return;
    }
    info.slots_used += 1;
    slot.capacity = match size {
        0xffff | 0x8000 => None,
        0x7fff => u32_at(0x1c)
            .filter(|v| (1..=0x7fff_ffff).contains(v))
            .map(|v| u64::from(v) << 20),
        v if v & 0x8000 != 0 => Some(u64::from(v & 0x7fff) << 10),
        v => Some(u64::from(v) << 20),
    };
    slot.data_width = word(0x0a);
    slot.total_width = word(0x08).filter(|&v| slot.data_width.is_none_or(|w| w <= v));
    slot.speed = rate(0x15, 0x54);
    slot.configured_speed = rate(0x20, 0x58);
    slot.ranks = d.get(0x1b).map(|v| v & 15).filter(|&v| v > 0);
    slot.configured_mv = word(0x26);
    if let Some(v) = slot.configured_speed {
        info.speed = Some(info.speed.map_or(v, |cur| cur.min(v)));
    }
    info.slots.push(slot);
    if info.form_factor.is_none() {
        info.form_factor = match d[0x0E] {
            0x09 => Some("DIMM".into()),
            0x0D => Some("SODIMM".into()),
            0x0F => Some("FB-DIMM".into()),
            // Soldered to the board; the UI names it.
            0x0B => Some("onboard".into()),
            _ => None,
        };
    }
    if info.kind.is_none() {
        info.kind = match d[0x12] {
            0x18 => Some("DDR3".into()),
            0x1A => Some("DDR4".into()),
            0x1B => Some("LPDDR".into()),
            0x1C => Some("LPDDR2".into()),
            0x1D => Some("LPDDR3".into()),
            0x1E => Some("LPDDR4".into()),
            0x22 => Some("DDR5".into()),
            0x23 => Some("LPDDR5".into()),
            _ => None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_locations_are_distinct_from_bus_addresses() {
        for mc in 0..2 {
            for ch in 0..4 {
                for slot in 0..3 {
                    let sensor = MemoryTemperature::from_imc(mc, ch, slot, 42.0);
                    assert_eq!(sensor.imc_location(), Some((mc, ch, slot)));
                    assert_eq!(sensor.source(), "iMC");
                }
            }
        }
        for (address, source) in [(0x18, "TSOD"), (0x50, "SPD5118")] {
            let sensor = MemoryTemperature {
                address,
                celsius: 42.0,
            };
            assert_eq!(sensor.imc_location(), None);
            assert_eq!(sensor.source(), source);
        }
    }

    #[test]
    fn slot_fields_are_independent_and_size_units_are_preserved() {
        let mut info = MemoryInfo::default();
        let mut d = [0u8; 92];
        d[16] = 2;
        d[8] = 72;
        d[10] = 64;
        d[27] = 0x82;
        d[12..14].copy_from_slice(&0x7fffu16.to_le_bytes());
        d[28..32].copy_from_slice(&49152u32.to_le_bytes());
        d[21..23].copy_from_slice(&5600u16.to_le_bytes());
        d[32..34].copy_from_slice(&4800u16.to_le_bytes());
        d[38..40].copy_from_slice(&1100u16.to_le_bytes());
        read_memory_device(&d, b"Bank\0DIMM 1", &mut info);
        let s = &info.slots[0];
        assert_eq!(s.locator.as_deref(), Some("DIMM 1"));
        assert_eq!(
            (s.capacity, s.speed, s.configured_speed),
            (Some(48 << 30), Some(5600), Some(4800))
        );
        assert_eq!(
            (s.ranks, s.data_width, s.total_width, s.configured_mv),
            (Some(2), Some(64), Some(72), Some(1100))
        );
        for (size, capacity) in [
            (0x8010u16, Some(16384)),
            (1024, Some(1 << 30)),
            (0xffff, None),
            (0x7fff, None),
            (0, None),
        ] {
            d[12..14].copy_from_slice(&size.to_le_bytes());
            read_memory_device(&d[..23], b"", &mut info);
            let s = info.slots.last().unwrap();
            assert_eq!(s.capacity, capacity);
            assert_eq!(s.configured_mv, None);
            assert_eq!(s.populated, size != 0);
        }
        assert_eq!((info.slots_used, info.slots_total), (5, 6));
    }

    #[test]
    fn extended_rates_and_truncated_table() {
        let mut raw = [0u8; 102];
        raw[4] = 94;
        raw[8] = 17;
        raw[9] = 92;
        let d = &mut raw[8..];
        d[12] = 8;
        d[21..23].fill(255);
        d[32..34].fill(255);
        d[84..88].copy_from_slice(&84000u32.to_le_bytes());
        d[88..92].copy_from_slice(&70000u32.to_le_bytes());
        let mut info = MemoryInfo::default();
        parse_table(&raw[..99], &mut info);
        assert!(info.slots.is_empty());
        parse_table(&raw, &mut info);
        assert_eq!(info.slots[0].speed, Some(84000));
        assert_eq!(info.speed, Some(70000));
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use argus_fuzz::Fuzz;

    #[test]
    fn fuzz_smbios() {
        let mut table: Vec<u8> = Vec::new();
        for kind in [1u8, 17, 17, 127] {
            let mut d = [0u8; 92];
            d[0] = kind;
            d[1] = if kind == 127 { 4 } else { 92 };
            d[16] = 2;
            d[12] = 8;
            d[14] = 9;
            d[18] = 0x22;
            d[21..23].fill(255);
            d[84..88].copy_from_slice(&5600u32.to_le_bytes());
            table.extend(&d[..usize::from(d[1])]);
            table.extend(b"Bank 0\0DIMM 1\0\0");
        }
        let mut raw = vec![0, 3, 4, 0];
        raw.extend((table.len() as u32).to_le_bytes());
        raw.extend(table);
        let mut info = MemoryInfo::default();
        parse_table(&raw, &mut info);
        assert_eq!(info.slots.len(), 2, "the seed reads as modules");
        Fuzz::new("core-smbios", [raw]).run(|bytes| parse_table(bytes, &mut MemoryInfo::default()));
    }
}
