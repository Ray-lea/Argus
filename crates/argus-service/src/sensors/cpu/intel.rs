//! Read-only thermal and limiting status and client ring clocks.
use super::Identity;
use argus_core::hardware::{CpuLimitReason as Reason, CpuLimitStatus};

pub(super) fn ring_supported(id: Identity) -> bool {
    id.intel
        && id.family == 6
        && matches!(
            id.model,
            0x3c | 0x45
                | 0x46
                | 0x3d
                | 0x47
                | 0x4f
                | 0x56
                | 0x55
                | 0x4e
                | 0x5e
                | 0x8e
                | 0x9e
                | 0x66
                | 0x7d
                | 0x7e
                | 0x8c
                | 0x8d
                | 0xa5
                | 0xa6
                | 0xa7
                | 0x97
                | 0x9a
                | 0xb7
                | 0xba
                | 0xbf
                | 0xaa
                | 0xac
                | 0xc5
                | 0xc6
                | 0xbd
                | 0xcc
        )
}

pub(super) fn limits(status: u64, thermal_features: u32, package: bool) -> Vec<CpuLimitStatus> {
    let mut bits = vec![
        (0, Reason::Thermal),
        (2, Reason::Prochot),
        (4, Reason::CriticalTemperature),
    ];
    if thermal_features & (1 << 4) != 0 {
        bits.push((10, Reason::Power));
    }
    // HWP feedback bits exist in the per-core register, not PACKAGE_THERM_STATUS.
    if !package && thermal_features & (1 << 7) != 0 {
        bits.extend([(12, Reason::Current), (14, Reason::CrossDomain)]);
    }
    bits.into_iter()
        .map(|(bit, reason)| CpuLimitStatus {
            reason,
            active: status & (1 << bit) != 0,
            occurred: status & (1 << (bit + 1)) != 0,
        })
        .collect()
}

/// Client cores whose `MSR_CORE_PERF_LIMIT_REASONS` (0x64F) follows the bit
/// layout Intel SDM Vol. 4 gives for Skylake: Skylake through Raptor Lake.
/// Later models are left out until their layout is confirmed.
pub(super) fn perf_limit_reasons_supported(id: Identity) -> bool {
    id.intel
        && id.family == 6
        && matches!(
            id.model,
            0x4e | 0x5e // Skylake
                | 0x8e | 0x9e // Kaby Lake, Coffee Lake, Whiskey Lake, Amber Lake
                | 0xa5 | 0xa6 // Comet Lake
                | 0x7d | 0x7e // Ice Lake
                | 0x8c | 0x8d // Tiger Lake
                | 0xa7 // Rocket Lake
                | 0x97 | 0x9a | 0xbe // Alder Lake
                | 0xb7 | 0xba | 0xbf // Raptor Lake
        )
}

/// Status bits of `MSR_CORE_PERF_LIMIT_REASONS`; each is latched in the log
/// bit 16 above it. PROCHOT (0) and thermal (1) are left to the package
/// thermal status, which reports them for the whole package.
const PERF_LIMIT_BITS: [(u32, Reason); 9] = [
    (4, Reason::Residency),
    (5, Reason::AverageThermal),
    (6, Reason::VrThermal),
    (7, Reason::Current),
    (8, Reason::Other),
    (10, Reason::PowerLimit1),
    (11, Reason::PowerLimit2),
    (12, Reason::MaxTurbo),
    (13, Reason::TurboAttenuation),
];

/// Adds the reasons `MSR_CORE_PERF_LIMIT_REASONS` reports to `limits`, read
/// from the package thermal status. Its PL1 and PL2 split the package's one
/// power limit flag, which is then dropped.
pub(super) fn with_perf_limit_reasons(
    mut limits: Vec<CpuLimitStatus>,
    value: u64,
) -> Vec<CpuLimitStatus> {
    limits.retain(|flag| flag.reason != Reason::Power);
    limits.extend(PERF_LIMIT_BITS.iter().map(|&(bit, reason)| CpuLimitStatus {
        reason,
        active: value & (1 << bit) != 0,
        occurred: value & (1 << (bit + 16)) != 0,
    }));
    limits
}

pub(super) fn ring_ratio(value: u64) -> Option<f32> {
    let ratio = value & 127;
    (1..=100).contains(&ratio).then_some(ratio as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perf_limit_reasons_split_the_power_limit_and_keep_reserved_bits_hidden() {
        let package = limits(1 << 10, 1 << 4, true);
        assert!(package.iter().any(|f| f.reason == Reason::Power));
        // Active PL1 (10) and VR current (7); logged PL2 (27); reserved 14, 15, 30, 31.
        let value = (1 << 10) | (1 << 7) | (1 << 27) | (3 << 14) | (3 << 30);
        let flags = with_perf_limit_reasons(package, value);
        let find = |reason| flags.iter().find(|f| f.reason == reason).unwrap();
        assert!(!flags.iter().any(|f| f.reason == Reason::Power));
        assert!(find(Reason::PowerLimit1).active && !find(Reason::PowerLimit1).occurred);
        assert!(!find(Reason::PowerLimit2).active && find(Reason::PowerLimit2).occurred);
        assert!(find(Reason::Current).active);
        assert!(!find(Reason::Thermal).active);
        assert_eq!(flags.iter().filter(|f| f.active).count(), 2);
        assert_eq!(flags.iter().filter(|f| f.occurred).count(), 1);
        let raptor = Identity {
            intel: true,
            family: 6,
            model: 0xb7,
            thermal: 0,
        };
        assert!(perf_limit_reasons_supported(raptor));
        assert!(!perf_limit_reasons_supported(Identity {
            model: 0xc6,
            ..raptor
        }));
        assert!(!perf_limit_reasons_supported(Identity {
            intel: false,
            ..raptor
        }));
    }

    #[test]
    fn current_and_latched_limits_are_distinct_and_reserved_bits_stay_hidden() {
        let status = (1 << 3) | (1 << 10) | (1 << 12) | (1 << 15);
        let flags = limits(status, (1 << 4) | (1 << 7), false);
        let find = |reason| flags.iter().find(|f| f.reason == reason).unwrap();
        assert!(!find(Reason::Prochot).active);
        assert!(find(Reason::Prochot).occurred);
        assert!(find(Reason::Power).active);
        assert!(find(Reason::Current).active);
        assert!(find(Reason::CrossDomain).occurred);
        assert!(
            !limits(status, 0, false)
                .iter()
                .any(|f| f.reason == Reason::Power)
        );
        assert!(
            !limits(status, 1 << 7, true)
                .iter()
                .any(|f| f.reason == Reason::Current)
        );
        assert_eq!(ring_ratio(0xffff0000 | 43), Some(43.0));
        assert_eq!(ring_ratio(0), None);
        assert_eq!(ring_ratio(127), None);
    }
}
