//! Intel TPMI (Topology Aware Register and PM Capsule Interface), Intel SDM
//! Performance Limit Reasons (PLR), and Intel PCH `PWRMBASE` thermal decoders.
//!
//! Every parser here is a pure function of raw register words or byte
//! snapshots specified in Intel public documentation (Intel SDM Vol. 4,
//! Intel TPMI Architecture Specification, and Intel PCH EDS), so it can be
//! paired with any read-only hardware transport (such as PawnIO's open-source
//! `IntelOOBMSM` / `IntelPCHThermal` modules) and tested offline.

use windows::Win32::Foundation::ERROR_BAD_FORMAT;

use crate::util::Result;

/// Intel client OOBMSM PCI slot (`00:0A.0`) on Core Ultra (Meteor Lake and newer).
pub const CLIENT_OOBMSM_BUS: u8 = 0x00;
pub const CLIENT_OOBMSM_DEVICE: u32 = 0x0A;
pub const CLIENT_OOBMSM_FUNCTION: u32 = 0x00;

/// Intel architectural Performance Limit Reasons MSR indices (Intel SDM Vol. 4).
pub const MSR_CORE_PERF_LIMIT_REASONS: u32 = 0x64F;
pub const MSR_GRAPHICS_PERF_LIMIT_REASONS: u32 = 0x650;
pub const MSR_RING_PERF_LIMIT_REASONS: u32 = 0x690;

/// Intel PCH `PWRMBASE` offset carrying the 9-bit signed PCH die temperature.
pub const PWRM_PCH_TEMP_OFFSET: u32 = 0x1560;
/// Intel PCH `PWRMBASE` offset carrying the S0ix (`SLP_S0`) residency counter.
pub const PWRM_SLP_S0_RESIDENCY_OFFSET: u32 = 0x193C;

/// Well-known Intel TPMI Feature IDs from the PM Feature Structure (PFS) table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureId {
    /// `0x00` — Running Average Power Limit (RAPL).
    Rapl,
    /// `0x01` — Power & Energy Management (PEM).
    Pem,
    /// `0x02` — Uncore Frequency Scaling (UFS).
    UncoreFreq,
    /// `0x03` — Speed Select Technology (SST-PP / SST-CP).
    Sst,
    /// `0x04` — Speed Select Turbo Frequency (SST-TF).
    SstTurboFreq,
    /// `0x05` — Power Limit / Telemetry.
    PowerLimit,
    /// `0x0C` — Performance Limit Reasons (PLR) mailbox.
    PlrMailbox,
    /// `0x80` — TPMI info / header metadata.
    Info,
    /// `0x81` — Active core mask / topology.
    CoreMask,
    /// An uncatalogued feature identifier.
    Other(u8),
}

impl FeatureId {
    pub const fn from_raw(raw: u8) -> Self {
        match raw {
            0x00 => Self::Rapl,
            0x01 => Self::Pem,
            0x02 => Self::UncoreFreq,
            0x03 => Self::Sst,
            0x04 => Self::SstTurboFreq,
            0x05 => Self::PowerLimit,
            0x0C => Self::PlrMailbox,
            0x80 => Self::Info,
            0x81 => Self::CoreMask,
            other => Self::Other(other),
        }
    }

    pub const fn raw(self) -> u8 {
        match self {
            Self::Rapl => 0x00,
            Self::Pem => 0x01,
            Self::UncoreFreq => 0x02,
            Self::Sst => 0x03,
            Self::SstTurboFreq => 0x04,
            Self::PowerLimit => 0x05,
            Self::PlrMailbox => 0x0C,
            Self::Info => 0x80,
            Self::CoreMask => 0x81,
            Self::Other(raw) => raw,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rapl => "RAPL",
            Self::Pem => "PEM",
            Self::UncoreFreq => "UFS",
            Self::Sst => "SST",
            Self::SstTurboFreq => "SST-TF",
            Self::PowerLimit => "PowerLimit",
            Self::PlrMailbox => "PLR-Mailbox",
            Self::Info => "Info",
            Self::CoreMask => "CoreMask",
            Self::Other(_) => "Unknown",
        }
    }
}

/// One decoded entry of the Intel TPMI PM Feature Structure (PFS) table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PfsEntry {
    pub feature: FeatureId,
    /// Number of feature instances (clusters/domains) exposed by this entry.
    pub instance_count: u8,
    /// Size of one instance in bytes (`entry_size_dwords * 4`).
    pub instance_size_bytes: u32,
    /// Offset of the cluster from the DVSEC BAR base, in bytes (`cap_offset_kb * 1024`).
    pub cap_offset_bytes: u32,
    /// Bit 0 of the attribute byte: software writes locked by firmware.
    pub locked: bool,
    /// Bit 1 of the attribute byte: feature disabled on this SKU/BIOS.
    pub disabled: bool,
}

impl PfsEntry {
    /// Total byte span of all instances for this feature.
    pub const fn total_bytes(&self) -> usize {
        self.instance_count as usize * self.instance_size_bytes as usize
    }
}

/// Parses an Intel TPMI PFS byte table into entries.
///
/// Standard Intel PFS entries are 8 bytes (2 DWORDs); callers with a wider
/// stride from the VSEC/DVSEC header may pass `entry_bytes` (`>= 8`, multiple of 4).
pub fn parse_pfs(bytes: &[u8], entry_bytes: usize) -> Result<Vec<PfsEntry>> {
    if entry_bytes < 8 || !entry_bytes.is_multiple_of(4) || !bytes.len().is_multiple_of(entry_bytes)
    {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let mut entries = Vec::with_capacity(bytes.len() / entry_bytes);
    for chunk in bytes.chunks_exact(entry_bytes) {
        let raw_id = chunk[0];
        let instance_count = chunk[1];
        let entry_dwords = u16::from_le_bytes([chunk[2], chunk[3]]);
        let cap_offset_kb = u16::from_le_bytes([chunk[4], chunk[5]]);
        let attrs = chunk[6];
        // Unused trailing slots in firmware tables are all 0x00 or all 0xFF.
        if (raw_id == 0xFF && instance_count == 0xFF) || (instance_count == 0 && entry_dwords == 0)
        {
            continue;
        }
        entries.push(PfsEntry {
            feature: FeatureId::from_raw(raw_id),
            instance_count,
            instance_size_bytes: u32::from(entry_dwords) * 4,
            cap_offset_bytes: u32::from(cap_offset_kb) * 1024,
            locked: attrs & 1 != 0,
            disabled: attrs & 2 != 0,
        });
    }
    Ok(entries)
}

/// Reason a domain (IA Core, Ring, or Graphics) is currently frequency-capped.
///
/// Bit positions follow Intel SDM Vol. 4 `MSR_CORE_PERF_LIMIT_REASONS` (`0x64F`):
/// bits `0..=15` indicate active limits and bits `16..=31` are sticky latched
/// flags for the same reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitReason {
    /// Bit 0: External PROCHOT# asserted.
    Prochot,
    /// Bit 1: Thermal throttling active.
    Thermal,
    /// Bit 4: Residency / package C-state limit.
    ResidencyState,
    /// Bit 5: Running Average Thermal Limit (RATL).
    RunningAverageThermal,
    /// Bit 6: Voltage regulator thermal alert (VR THERM ALERT).
    VrThermalAlert,
    /// Bit 7: Voltage regulator thermal design current (VR TDC).
    VrTdc,
    /// Bit 8: Other / autonomous utilization limit.
    Other,
    /// Bit 10: Package/platform Power Limit 1 (PL1 / sustained TDP).
    PowerLimit1,
    /// Bit 11: Package/platform Power Limit 2 (PL2 / turbo boost power).
    PowerLimit2,
    /// Bit 12: Maximum turbo ratio limit (multi-core turbo bin ceiling).
    MaxTurboLimit,
    /// Bit 13: Turbo transition attenuation.
    TurboTransitionAttenuation,
    /// Bit 14: Electrical Design Point / ICCMAX current limit (EDP).
    ElectricalDesignPoint,
    /// Bit 15: Thermal Velocity Boost (TVB) temperature ceiling.
    ThermalVelocityBoost,
}

const MSR_LIMIT_BITS: &[(u32, LimitReason)] = &[
    (0, LimitReason::Prochot),
    (1, LimitReason::Thermal),
    (4, LimitReason::ResidencyState),
    (5, LimitReason::RunningAverageThermal),
    (6, LimitReason::VrThermalAlert),
    (7, LimitReason::VrTdc),
    (8, LimitReason::Other),
    (10, LimitReason::PowerLimit1),
    (11, LimitReason::PowerLimit2),
    (12, LimitReason::MaxTurboLimit),
    (13, LimitReason::TurboTransitionAttenuation),
    (14, LimitReason::ElectricalDesignPoint),
    (15, LimitReason::ThermalVelocityBoost),
];

/// Decoded active and latched limit reasons from an Intel PLR MSR (`0x64F`/`0x650`/`0x690`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfLimitReasons {
    pub raw: u64,
    pub active: Vec<LimitReason>,
    pub latched: Vec<LimitReason>,
}

impl PerfLimitReasons {
    /// Decodes a 64-bit value read from `0x64F`, `0x650`, or `0x690`.
    pub fn from_msr(raw: u64) -> Self {
        let mut active = Vec::new();
        let mut latched = Vec::new();
        for &(bit, reason) in MSR_LIMIT_BITS {
            if raw & (1u64 << bit) != 0 {
                active.push(reason);
            }
            if raw & (1u64 << (bit + 16)) != 0 {
                latched.push(reason);
            }
        }
        Self {
            raw,
            active,
            latched,
        }
    }

    pub fn is_throttling(&self) -> bool {
        !self.active.is_empty()
    }
}

/// Decodes Intel PCH `PWRMBASE + 0x1560` thermal sensor register (`PMC_TEMP`).
///
/// Bit 9 is the validity indicator; bits `8..=0` carry a 9-bit two's-complement
/// signed integer Celsius reading per the Intel PCH PMC thermal register format.
pub fn decode_pwrm_temperature(raw: u32) -> Option<f32> {
    if raw & (1 << 9) == 0 {
        return None;
    }
    let signed = ((raw as i32) << 23) >> 23;
    (-40..=150).contains(&signed).then_some(signed as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfs_entries_decode_ids_sizes_offsets_and_skip_unused_slots() {
        let mut raw = Vec::new();
        // Entry 0: RAPL (0x00), 2 instances, 32 dwords (128 B) each, offset 4 KB, unlocked/enabled.
        raw.extend_from_slice(&[0x00, 2, 32, 0, 4, 0, 0x00, 0x00]);
        // Entry 1: PLR mailbox (0x0C), 1 instance, 8 dwords (32 B), offset 16 KB, locked.
        raw.extend_from_slice(&[0x0C, 1, 8, 0, 16, 0, 0x01, 0x00]);
        // Entry 2: unused zero slot -> skipped.
        raw.extend_from_slice(&[0x00; 8]);
        // Entry 3: unused 0xFF slot -> skipped.
        raw.extend_from_slice(&[0xFF; 8]);

        let parsed = parse_pfs(&raw, 8).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].feature, FeatureId::Rapl);
        assert_eq!(parsed[0].instance_count, 2);
        assert_eq!(parsed[0].instance_size_bytes, 128);
        assert_eq!(parsed[0].cap_offset_bytes, 4096);
        assert_eq!(parsed[0].total_bytes(), 256);
        assert!(!parsed[0].locked && !parsed[0].disabled);

        assert_eq!(parsed[1].feature, FeatureId::PlrMailbox);
        assert_eq!(parsed[1].cap_offset_bytes, 16384);
        assert!(parsed[1].locked);
    }

    #[test]
    fn pfs_parser_rejects_unaligned_or_truncated_tables() {
        assert_eq!(parse_pfs(&[0u8; 7], 8), Err(ERROR_BAD_FORMAT.0));
        assert_eq!(parse_pfs(&[0u8; 8], 4), Err(ERROR_BAD_FORMAT.0));
        assert_eq!(parse_pfs(&[0u8; 8], 10), Err(ERROR_BAD_FORMAT.0));
    }

    #[test]
    fn perf_limit_reasons_separate_live_and_latched_bits() {
        // Live: Thermal (bit 1) + PL1 (bit 10) + EDP (bit 14).
        // Latched: PROCHOT (bit 16) + PL2 (bit 27) + TVB (bit 31).
        let raw = (1u64 << 1)
            | (1u64 << 10)
            | (1u64 << 14)
            | (1u64 << 16)
            | (1u64 << 27)
            | (1u64 << 31);
        let decoded = PerfLimitReasons::from_msr(raw);
        assert!(decoded.is_throttling());
        assert_eq!(
            decoded.active,
            vec![
                LimitReason::Thermal,
                LimitReason::PowerLimit1,
                LimitReason::ElectricalDesignPoint,
            ]
        );
        assert_eq!(
            decoded.latched,
            vec![
                LimitReason::Prochot,
                LimitReason::PowerLimit2,
                LimitReason::ThermalVelocityBoost,
            ]
        );
        assert!(!PerfLimitReasons::from_msr(1u64 << 16).is_throttling());
    }

    #[test]
    fn pwrm_pch_temperature_decodes_nine_bit_signed_celsius_and_valid_bit() {
        assert_eq!(decode_pwrm_temperature(45), None);
        assert_eq!(decode_pwrm_temperature((1 << 9) | 48), Some(48.0));
        assert_eq!(decode_pwrm_temperature(1 << 9), Some(0.0));
        assert_eq!(decode_pwrm_temperature((1 << 9) | 0x1FB), Some(-5.0));
        assert_eq!(decode_pwrm_temperature((1 << 9) | 0x19C), None);
    }
}
