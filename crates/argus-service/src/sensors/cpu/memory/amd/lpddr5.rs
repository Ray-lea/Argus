//! Rembrandt and Strix Point (#1037, #1045). ZenStates-Core uses the
//! DDR5 timing register set for LPDDR5, with a separate WCK mode and tRPpb.
use super::bits;

pub(super) fn supported(family: u32, model: u32) -> bool {
    matches!((family, model), (0x19, 0x44) | (0x1a, 0x24))
}

pub(super) fn matches_channel(config: u32, clock: u32) -> bool {
    // Cross-check the firmware memory kind. Keep all three DramType bits:
    // code 6 would alias LPDDR4 when masked to two bits (zensmu #48).
    matches!(config & 7, 3 | 6)
        && matches!(bits(clock, 26, 2), 1 | 2)
        && (100..=6000).contains(&bits(clock, 0, 16))
}

#[cfg(test)]
mod tests {
    use super::super::{Dram, channel, sample, supported};

    // Register values from the LPDDR5X decoder example in zensmu #48.
    // This exercises the layout independently of the processor allowlist.
    fn registers(addr: u32) -> Option<u32> {
        Some(match addr {
            0xdf0 => 0x0003_00f0,
            0 => 1,
            4 => 0x81,
            8 | 12 => 0,
            0x100 => 0x8000_0306,
            0xd6c => 0x10d0_00f8,
            0x200 => 0x7a09_03e8,
            0x204 => 0x0812_2a1c,
            0x208 => 0x1215_3c3f,
            0x20c => 0x0800_0404,
            0x210 => 15,
            0x214 => 0x0012_0d0c,
            0x230 => 0x0030_0f42,
            0x260 | 0x264 => 280,
            _ => return None,
        })
    }

    #[test]
    fn four_mobile_channels_keep_their_numbers_and_ignore_empty_ones() {
        let mut reads = 0;
        let channels = sample(Dram::Lp5, |addr| {
            reads += 1;
            let controller = addr >> 20;
            assert!(controller < 4);
            let offset = (addr & 0xfffff).checked_sub(0x50000)?;
            if controller == 1 || controller == 2 {
                assert_eq!(offset, 0xdf0);
                return Some(1 << 19);
            }
            registers(offset)
        });
        assert_eq!(
            channels.iter().map(|t| t.controller).collect::<Vec<_>>(),
            [0, 3]
        );
        assert!(reads <= 50);
    }

    #[test]
    fn uses_per_bank_precharge_and_the_selected_ddr5_timing_set() {
        for (state, dram_type, mode) in [(0, 6, 2), (2, 3, 1)] {
            let t = channel(Dram::Lp5, |addr| match addr {
                0xd6c => Some(state),
                0x100 => Some(dram_type),
                0x200..=0x5ff => {
                    let addr = addr.checked_sub(state * 0x100)?;
                    if addr == 0x200 {
                        Some(mode << 26 | 800)
                    } else {
                        registers(addr)
                    }
                }
                _ => registers(addr),
            })
            .unwrap();
            assert_eq!(
                (t.cl, t.rcd, t.rcd_wr, t.rp, t.ras),
                (28, 18, Some(8), 18, 42)
            );
            assert_eq!(
                (t.rc, t.cwl, t.rfc, t.refi),
                (Some(63), Some(12), Some(280), Some(3906))
            );
            assert_eq!((t.rrd_s, t.rrd_l, t.faw), (Some(4), Some(4), Some(15)));
        }
    }

    #[test]
    fn only_reported_models_and_confirmed_lpddr5_channels() {
        for (family, model) in [(0x19, 0x44), (0x1a, 0x24)] {
            assert!(supported(family, model, Dram::Lp5));
            assert!(supported(family, model, Dram::Ddr5));
            assert!(!supported(family, model, Dram::Lp4));
        }
        for (family, model) in [(0x19, 0x61), (0x1a, 0x25), (0x1a, 0x70)] {
            assert!(!supported(family, model, Dram::Lp5));
        }
        for (offset, wrong) in [
            (0x100, 1),
            (0x100, 2),
            (0x200, 800),
            (0x200, 3 << 26 | 800),
            (0x208, 0x0015_3c3f),
        ] {
            assert!(
                channel(Dram::Lp5, |addr| if addr == offset {
                    Some(wrong)
                } else {
                    registers(addr)
                })
                .is_none()
            );
        }
        let mut reads = 0;
        assert!(
            channel(Dram::Lp5, |addr| {
                if addr == 0x208 {
                    reads += 1;
                    if reads > 1 {
                        return Some(0x1315_3c3f);
                    }
                }
                registers(addr)
            })
            .is_none()
        );
        assert_eq!(reads, 2);
    }
}
