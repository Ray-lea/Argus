//! Rembrandt, Phoenix/Hawk Point and Strix Point/Halo. ZenStates-Core uses the
//! DDR5 timing register set for LPDDR5, with a separate WCK mode and tRPpb.
use super::bits;

pub(super) fn supported(family: u32, model: u32) -> bool {
    // #1193 and #1185: still require the channel's own type, WCK mode,
    // populated ranks and a stable memory P-state before decoding.
    matches!(
        (family, model),
        (0x19, 0x44 | 0x74 | 0x75) | (0x1a, 0x24 | 0x70)
    )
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

    // Strix Halo LPDDR5X-8000, zensmu #48.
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
    fn phoenix_7840hs_reads_lpddr5_6400_on_umc_zero_and_two() {
        // ZenTimings #43, comment 1871368776. Replay the two published UMC
        // banks with a stable P0 selection and the other channels disabled.
        let channels = sample(Dram::Lp5, |addr| {
            let offset = addr & 0xfffff;
            if !matches!(addr >> 20, 0 | 2) {
                assert_eq!(offset, 0x50df0);
                return Some(1 << 19);
            }
            Some(match offset {
                0x50df0 | 0x50d6c => 0,
                0x50000 => 1,
                0x50004 => 0x101,
                0x50008 | 0x5000c => 0,
                0x50100 => 0x8000_0306,
                0x50200 => 0x4a09_0320,
                0x50204 => 0x070f_2211,
                0x50208 => 0x0f11_3133,
                0x5020c => 0x0600_0303,
                0x50210 => 12,
                0x50214 => 0x000a_0509,
                0x50230 => 0x0030_0c34,
                0x50260 | 0x50264 => 224,
                _ => panic!("unexpected SMN address {addr:#x}"),
            })
        });
        assert_eq!(channels.len(), 2);
        assert_eq!((channels[0].controller, channels[1].controller), (0, 2));
        for t in channels {
            assert_eq!(
                (t.cl, t.rcd, t.rcd_wr, t.rp, t.ras),
                (17, 15, Some(7), 15, 34)
            );
            assert_eq!(
                (t.rc, t.cwl, t.rfc, t.refi),
                (Some(51), Some(9), Some(224), Some(3124))
            );
        }
    }

    #[test]
    fn strix_halo_checks_all_four_umcs_and_hawk_point_requires_lpddr_mode() {
        assert!(supported(0x1a, 0x70, Dram::Lp5));
        let channels = sample(Dram::Lp5, |address| {
            registers((address & 0xfffff) - 0x50000)
        });
        assert_eq!(channels.len(), 4);
        for (i, t) in channels.iter().enumerate() {
            assert_eq!(usize::from(t.controller), i);
            assert_eq!((t.rfc, t.refi, t.rp), (Some(280), Some(3906), 18));
        }
        assert!(supported(0x19, 0x75, Dram::Lp5));
        // A nominal 7500 MT/s channel can have a rounded 938 MHz clock.
        for (clock, expected) in [(938 | (2 << 26), true), (938, false), (0, false)] {
            let timing = channel(Dram::Lp5, |addr| match addr {
                0x200 => Some(clock),
                _ => registers(addr),
            });
            assert_eq!(timing.is_some(), expected);
        }
    }

    #[test]
    fn only_reported_models_and_confirmed_lpddr5_channels() {
        for (family, model) in [
            (0x19, 0x44),
            (0x19, 0x74),
            (0x19, 0x75),
            (0x1a, 0x24),
            (0x1a, 0x70),
        ] {
            assert!(supported(family, model, Dram::Lp5));
            assert!(supported(family, model, Dram::Ddr5));
            assert!(!supported(family, model, Dram::Lp4));
        }
        for (family, model) in [(0x19, 0x61), (0x19, 0x78), (0x1a, 0x25), (0x1a, 0x71)] {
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
