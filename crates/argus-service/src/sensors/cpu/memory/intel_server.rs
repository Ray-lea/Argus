//! IntelServerIMC ABI v1. Only the Haswell-EP DDR3 decoder is registered.
pub(super) mod tsod;

use super::{Dram, MemoryTiming, checked};
use argus_core::hardware::{MemorySensors, MemoryTemperature};

const HSW_EP: [u64; 4] = [1, 6, 0x3f, 1]; // ABI, family, model, layout
const CHANNELS: [u64; 2] = [0b1111, 0b0011];
const WORDS: usize = 9;

pub(super) fn sample(
    frame: &mut MemorySensors,
    mut call: impl FnMut(&[u8], &[u64], &mut [u64]) -> bool,
) {
    let mut identity = [0; 4];
    if !call(b"ioctl_identity", &[], &mut identity) || identity != HSW_EP {
        return;
    }
    let mut masks = [0; 2];
    if !call(b"ioctl_topology", &[], &mut masks)
        || masks
            .iter()
            .zip(CHANNELS)
            .any(|(&mask, max)| mask & !max != 0)
    {
        return;
    }
    for (mc, mut mask) in masks.into_iter().enumerate() {
        while mask != 0 {
            let ch = mask.trailing_zeros();
            mask &= mask - 1;
            let mut raw = [u64::MAX; WORDS];
            if call(
                b"ioctl_channel_snapshot",
                &[mc as u64, u64::from(ch)],
                &mut raw,
            ) {
                decode(mc as u8, ch as u8, &raw, frame);
            }
        }
    }
}

// TC_DBP, TC_RFTP, CHN_TEMP_CFG, MTR[0..2], DIMMTEMPSTAT[0..2].
fn decode(mc: u8, ch: u8, raw: &[u64; WORDS], frame: &mut MemorySensors) {
    let word = |i: usize| u32::try_from(raw[i]).ok().filter(|&v| v != u32::MAX);
    let mut slots = [false; 3];
    for (i, populated) in slots.iter_mut().enumerate() {
        if let Some(mtr) = word(3 + i)
            && mtr & (1 << 14) != 0
        {
            // Never interpret a DDR4 channel with this DDR3 layout.
            if mtr & (1 << 20) != 0 {
                return;
            }
            *populated = true;
        }
    }
    if !slots.contains(&true) {
        return;
    }
    // CoreFreq x86_64 SNB_EP_IMC / HSW_EP_IMC, TC_DBP and TC_RFTP.
    if let Some(dbp) = word(0) {
        let timing = MemoryTiming {
            controller: mc,
            channel: ch,
            cl: ((dbp >> 9) & 31) as u16,
            rcd: (dbp & 31) as u16,
            // Some Haswell-EP DDR3 captures have a zero legacy tRP field.
            // Bits 31:27 match the reported tRP on one system. Keep the
            // legacy field whenever present and range-check both paths.
            rp: match (dbp >> 5) & 15 {
                0 => ((dbp >> 27) & 31) as u16,
                value => value as u16,
            },
            cwl: Some(((dbp >> 14) & 31) as u16),
            ras: ((dbp >> 19) & 63) as u16,
            rfc: word(1).map(|v| ((v >> 15) & 1023) as u16),
            refi: word(1).map(|v| v & 0x7fff),
            ..Default::default()
        };
        if let Some(t) = checked(timing, Dram::Ddr3) {
            frame.timings.push(t);
        }
    }
    // Intel E5 v3 vol. 2 §§2.4.2, 2.4.8: require TSOD selection.
    if word(2).is_none_or(|cfg| cfg & (1 << 29) == 0) {
        return;
    }
    for (slot, populated) in slots.into_iter().enumerate() {
        if populated
            && let Some(temp) = word(6 + slot).map(|v| v & 255)
            && (1..=127).contains(&temp)
            && temp != 0x55
        {
            // The reset value (85 °C) cannot be distinguished from a live sample here.
            frame
                .temperatures
                .push(MemoryTemperature::from_imc(mc, ch, slot as u8, temp as f32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: [u64; WORDS] = [
        12 | (11 << 5) | (14 << 9) | (9 << 14) | (35 << 19),
        (240 << 15) | 7200,
        1 << 29,
        1 << 14,
        0,
        1 << 14,
        48,
        99,
        53,
    ];

    #[test]
    fn ddr3_uses_the_high_trp_field_only_when_the_legacy_field_is_zero() {
        let mut row = ROW;
        row[0] = 0x6d0a_5a0d;
        row[1] = 0x7e79_9c70;
        let mut f = MemorySensors::default();
        decode(0, 1, &row, &mut f);
        let t = &f.timings[0];
        assert_eq!(
            (t.cl, t.rcd, t.rp, t.ras, t.rfc),
            (13, 13, 13, 33, Some(243))
        );
        assert_eq!((t.cwl, t.refi), (Some(9), Some(7280)));

        row[0] |= 11 << 5;
        decode(0, 1, &row, &mut f);
        assert_eq!(f.timings[1].rp, 11);
    }

    #[test]
    fn invalid_trp_does_not_hide_temperatures() {
        for dbp in [0x050a_5a0d, 0x150a_5a0d, 0x6d0a_5a2d] {
            let mut row = ROW;
            row[0] = dbp;
            let mut f = MemorySensors::default();
            decode(0, 1, &row, &mut f);
            assert!(f.timings.is_empty());
            assert_eq!(f.temperatures.len(), 2);
        }
    }

    #[test]
    fn sparse_topology_preserves_physical_indices_through_a_failed_read() {
        let mut f = MemorySensors::default();
        let mut reads = Vec::new();
        sample(&mut f, |name, args, out| {
            match name {
                b"ioctl_identity" => {
                    assert!(args.is_empty());
                    out.copy_from_slice(&[1, 6, 0x3f, 1]);
                }
                b"ioctl_topology" => {
                    assert!(args.is_empty());
                    out.copy_from_slice(&[0b1010, 0b10]);
                }
                b"ioctl_channel_snapshot" => {
                    reads.push(args.to_vec());
                    out.copy_from_slice(&ROW);
                    return args != [0, 1];
                }
                _ => panic!("unexpected call"),
            }
            true
        });
        assert_eq!(reads, [[0, 1], [0, 3], [1, 1]]);
        assert_eq!(f.timings.len(), 2);
        let t = &f.timings[0];
        assert_eq!((t.controller, t.channel), (0, 3));
        assert_eq!(
            (t.cl, t.rcd, t.rp, t.ras, t.rfc),
            (14, 12, 11, 35, Some(240))
        );
        assert_eq!((t.cwl, t.refi), (Some(9), Some(7200)));
        assert_eq!(
            f.temperatures
                .iter()
                .filter_map(|s| s.imc_location())
                .collect::<Vec<_>>(),
            [(0, 3, 0), (0, 3, 2), (1, 1, 0), (1, 1, 2)]
        );
        assert_eq!(f.hottest_celsius(), Some(53.0));
    }

    #[test]
    fn one_controller_can_supply_a_single_nonzero_channel() {
        let mut f = MemorySensors::default();
        sample(&mut f, |name, args, out| {
            match name {
                b"ioctl_identity" => out.copy_from_slice(&HSW_EP),
                b"ioctl_topology" => out.copy_from_slice(&[4, 0]),
                b"ioctl_channel_snapshot" => {
                    assert_eq!(args, [0, 2]);
                    out.copy_from_slice(&ROW);
                }
                _ => panic!("unexpected call"),
            }
            true
        });
        assert_eq!(f.timings.len(), 1);
        assert_eq!(f.timings[0].channel, 2);
    }

    #[test]
    fn unknown_abi_layout_or_topology_never_triggers_reads() {
        for (id, masks) in [
            ([2, 6, 0x3f, 1], [1, 0]),
            ([1, 6, 0x3f, 2], [1, 0]),
            ([1, 6, 0, 1], [1, 0]),
            (HSW_EP, [0, 0]),
            (HSW_EP, [1, 4]),
            (HSW_EP, [16, 1]),
        ] {
            sample(&mut MemorySensors::default(), |name, _, out| {
                match name {
                    b"ioctl_identity" => out.copy_from_slice(&id),
                    b"ioctl_topology" if id == HSW_EP => out.copy_from_slice(&masks),
                    _ => panic!("unexpected query"),
                }
                true
            });
        }
    }

    #[test]
    fn missing_timing_and_slot_reads_do_not_hide_other_sensors() {
        let mut row = ROW;
        row[0] = u64::MAX;
        row[3] = u32::MAX.into();
        row[8] = 0x100002a;
        let mut f = MemorySensors::default();
        decode(0, 1, &row, &mut f);
        assert!(f.timings.is_empty());
        assert_eq!(f.temperatures.len(), 1);
        assert_eq!(f.hottest_celsius(), Some(42.0));
    }

    #[test]
    fn empty_or_ddr4_channels_are_skipped() {
        for slots in [
            [0, 0, 0],
            [1 << 14, 0, (1 << 14) | (1 << 20)],
            [u64::MAX; 3],
        ] {
            let mut row = ROW;
            row[3..6].copy_from_slice(&slots);
            let mut f = MemorySensors::default();
            decode(0, 0, &row, &mut f);
            assert!(f.timings.is_empty() && f.temperatures.is_empty());
        }
    }

    #[test]
    fn invalid_thermal_sources_do_not_hide_timings() {
        for (cfg, temp) in [(0, 42), (1 << 29, 85), (1 << 29, 255), (u64::MAX, 50)] {
            let mut row = ROW;
            row[2] = cfg;
            row[6..].fill(temp);
            let mut f = MemorySensors::default();
            decode(0, 0, &row, &mut f);
            assert_eq!(f.timings.len(), 1);
            assert!(f.temperatures.is_empty());
        }
    }
}
