//! Intel client MCHBAR. See the register references in docs/architecture/core/hardware.md.
//! No server, unknown-generation, or cross-generation offset fallback.
use super::{Dram, MemoryTiming, checked};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Sandy,
    Haswell,
    Skylake,
    Rocket,
    Tiger,
    Alder,
    Meteor,
}

impl Layout {
    pub(super) fn detect(model: u32, dram: Dram) -> Option<Self> {
        use Dram::*;
        Some(match (model, dram) {
            (0x2a | 0x3a, Ddr3) => Self::Sandy,
            (0x3c | 0x45 | 0x46 | 0x3d | 0x47, Ddr3) => Self::Haswell,
            (0x4e | 0x5e | 0x8e | 0x9e | 0xa5 | 0xa6, Ddr3 | Ddr4) => Self::Skylake,
            (0x8e | 0xa6, Lp3) => Self::Skylake, // Kaby Lake-U and Comet Lake-U
            (0xa7, Ddr4) => Self::Rocket,
            // Ice Lake U/Y (341078-004): the fields of Rocket Lake, which is
            // derived from it. Ice Lake-SP (0x6a, 0x6c) has no MCHBAR.
            (0x7d | 0x7e, Ddr4 | Lp4) => Self::Rocket,
            (0x8c | 0x8d, Ddr4 | Lp4) => Self::Tiger,
            (0x97 | 0x9a | 0xb7 | 0xba | 0xbf, Ddr4 | Ddr5 | Lp4 | Lp5) => Self::Alder,
            (0xaa | 0xac | 0xc5 | 0xc6 | 0xb5 | 0xbd, Ddr5 | Lp5) => Self::Meteor,
            _ => return None,
        })
    }
    fn split(self) -> bool {
        matches!(self, Self::Alder | Self::Meteor)
    }
    fn controllers(self) -> u8 {
        if self.split() || self == Self::Tiger {
            2
        } else {
            1
        }
    }
    fn channel(self, base: u32) -> Registers {
        use Layout::*;
        let (wide, cas, act, refresh) = match self {
            Sandy => (false, 0, 4, 0x298),
            Haswell => (false, 0x14, 4, 0x298),
            Skylake | Rocket => (false, 0x70, 4, 0x23c),
            Tiger => (true, 0x70, 8, 0x23c),
            Alder => (true, 0x70, 8, 0x43c),
            Meteor => (true, 0x70, 0x138, 0x4a0),
        };
        Registers {
            wide,
            cas: base + cas,
            act: base + act,
            refresh: base + refresh,
        }
    }
}
struct Registers {
    wide: bool,
    cas: u32,
    act: u32,
    refresh: u32,
}
fn bits(x: u64, shift: u32, width: u32) -> u16 {
    ((x >> shift) & ((1 << width) - 1)) as u16
}

fn decode(
    layout: Layout,
    dram: Dram,
    pre: u64,
    cas: u64,
    act: Option<u64>,
    refresh: Option<u64>,
) -> Option<MemoryTiming> {
    use Layout::*;
    let p = |shift, width| bits(pre, shift, width);
    let c = |shift, width| bits(cas, shift, width);
    let a = |shift, width| act.map(|v| bits(v, shift, width));
    // On LPDDR3 the shared tRP/tRCD field holds tRPpb. Bits 7:6 are
    // the extra delay for precharging all banks.
    let (cl, cwl, rcd, rp, ras) = match layout {
        Sandy => (p(8, 4), p(12, 4), p(0, 4), p(4, 4), p(16, 8)),
        Haswell => (c(0, 5), c(5, 5), p(0, 5), p(5, 5), p(10, 6)),
        Skylake => (c(16, 5), c(21, 5), p(0, 6), p(0, 6), p(8, 7)),
        Rocket => (c(16, 6), c(22, 6), p(0, 6), p(0, 6), p(9, 7)),
        Tiger => (c(16, 7), c(23, 7), p(41, 7), p(0, 7), p(33, 8)),
        Alder => (c(16, 7), c(24, 8), p(51, 8), p(0, 8), p(42, 9)),
        Meteor => (c(16, 7), c(24, 8), a(22, 8)?, p(0, 8), p(45, 9)),
    };
    let rcd_wr = match (layout, dram) {
        (Skylake | Rocket, Dram::Ddr4) => a(21, 6),
        (Alder, Dram::Lp5) => Some(p(24, 8)),
        (Meteor, Dram::Lp5) => a(32, 8),
        _ => None,
    }
    .filter(|&wr| wr != rcd);
    let (faw, rrd_s, rrd_l) = match layout {
        Sandy => (a(16, 8), None, None),
        Haswell => (a(4, 8), None, None),
        // LPDDR has one tRRD, stored in the same-group field.
        Skylake | Rocket if matches!(dram, Dram::Lp3 | Dram::Lp4) => (a(0, 7), None, a(8, 5)),
        Skylake | Rocket => (a(0, 7), a(13, 5), a(8, 5)),
        Tiger => (a(0, 8), a(14, 6), a(8, 6)),
        Alder | Meteor => (a(0, 9), a(15, 7), a(9, 6)),
    };
    let (shift, size) = match layout {
        Sandy | Haswell => (16, 9),
        Skylake | Rocket => (16, 10),
        Tiger => (17, 12),
        Alder | Meteor => (18, 13),
    };
    checked(
        MemoryTiming {
            cl,
            cwl: Some(cwl),
            rcd,
            rcd_wr,
            rp,
            ras,
            refi: refresh.map(|v| (v as u32) & ((1 << shift) - 1)),
            rfc: refresh.map(|v| bits(v, shift, size)),
            faw,
            rrd_s,
            rrd_l,
            ..Default::default()
        },
        dram,
    )
}

pub(super) fn sample(
    layout: Layout,
    kind: Dram,
    mut read: impl FnMut(u32, bool) -> Option<u64>,
) -> Vec<MemoryTiming> {
    let mut out = Vec::new();
    let mut get = |offset, wide| {
        read(offset, wide).filter(|&v| {
            v != u64::MAX && v != u64::from(u32::MAX) && (wide || v <= u32::MAX as u64)
        })
    };
    for controller in 0..layout.controllers() {
        let start = u32::from(controller) * 0x10000;
        let mad = start + if layout.split() { 0xd800 } else { 0x5000 };
        let old = matches!(layout, Layout::Sandy | Layout::Haswell);
        if !old {
            let Some(map) = get(mad, false) else { continue };
            let expected = match kind {
                Dram::Ddr4 => 0,
                Dram::Ddr3 | Dram::Ddr5 => 1,
                Dram::Lp3 | Dram::Lp5 => 2,
                Dram::Lp4 => 3,
            };
            let type_mask = if kind == Dram::Lp3 { 3 } else { 7 };
            if map & type_mask != expected {
                continue;
            }
        }
        let n = if layout.split() && kind == Dram::Ddr4 {
            1
        } else {
            2
        };
        for channel in 0..n {
            let i = u32::from(channel);
            let dimm = mad + if old { 4 } else { 12 } + 4 * i;
            let mask = if old {
                0xffff
            } else if layout == Layout::Skylake {
                0x003f003f
            } else {
                0x007f007f
            };
            let Some(config) = get(dimm, false).filter(|v| v & mask != 0) else {
                continue;
            };
            let base = start
                + if layout.split() {
                    0xe000 + 0x800 * i
                } else {
                    0x4000 + 0x400 * i
                };
            let r = layout.channel(base);
            let Some(pre) = get(base, r.wide) else {
                continue;
            };
            let Some(cas) = (if r.cas == base {
                Some(pre)
            } else {
                get(r.cas, false)
            }) else {
                continue;
            };
            let act = get(r.act, layout == Layout::Meteor);
            let refresh = get(r.refresh, false);
            // Reject a changing channel or a timing transition mid-sample.
            if get(base, r.wide) != Some(pre) || get(dimm, false) != Some(config) {
                continue;
            }
            if let Some(t) = decode(layout, kind, pre, cas, act, refresh) {
                out.push(MemoryTiming {
                    controller,
                    channel,
                    ..t
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_and_technology_both_have_to_match() {
        assert_eq!(Layout::detect(0xbf, Dram::Ddr5), Some(Layout::Alder));
        assert_eq!(Layout::detect(0xc6, Dram::Ddr5), Some(Layout::Meteor));
        // X99 and X299 use per-channel PCI functions, even on one socket.
        for model in [0x3f, 0x4f, 0x55] {
            assert_eq!(Layout::detect(model, Dram::Ddr4), None);
        }
        for m in [0x55, 0x6a, 0xff, 0x5e] {
            assert_eq!(Layout::detect(m, Dram::Ddr5), None)
        }
    }
    #[test]
    fn mobile_lpddr3_uses_per_bank_precharge_and_a_single_rrd() {
        let kind = Dram::from_name("LPDDR3").unwrap();
        let layout = Layout::detect(0x8e, kind).unwrap(); // i7-8550U, #1113
        assert_eq!(layout, Layout::Skylake);
        assert_eq!(Layout::detect(0xa6, kind), Some(layout)); // i7-10710U, #1062
        assert_eq!(Layout::detect(0x8e, Dram::Lp4), None);
        for other in [0xa5, 0x3f, 0x9e, 0x8c, 0x97] {
            assert_eq!(Layout::detect(other, kind), None);
        }
        let sample_at = |mode| {
            sample(layout, kind, |offset, wide| {
                assert!(!wide);
                match offset {
                    0x5000 => Some(mode),
                    0x500c => Some(0),
                    0x5010 => Some(8),
                    0x4400 => Some((36 << 8) | (3 << 6) | 17),
                    0x4404 => Some((21 << 21) | (7 << 13) | (5 << 8) | 24),
                    0x4470 => Some((8 << 21) | (16 << 16)),
                    0x463c => Some((180 << 16) | 4160),
                    _ => panic!("unexpected offset {offset:#x}"),
                }
            })
        };
        for mode in [0, 1, 3, u32::MAX as u64] {
            assert!(sample_at(mode).is_empty());
        }
        let rows = sample_at(2);
        assert_eq!(rows.len(), 1);
        let t = &rows[0];
        assert_eq!((t.controller, t.channel), (0, 1));
        assert_eq!((t.cl, t.rcd, t.rp, t.ras), (16, 17, 17, 36));
        assert_eq!((t.rcd_wr, t.rrd_s, t.rrd_l), (None, None, Some(5)));
        assert_eq!(
            (t.cwl, t.faw, t.rfc, t.refi),
            (Some(8), Some(24), Some(180), Some(4160))
        );
    }

    #[test]
    fn ice_lake_reads_six_bit_cas_latency_and_both_memory_types() {
        // #1341: Core i5-1035G1 with DDR4-3200. #1360 has LPDDR4.
        for (kind, mode, cl) in [(Dram::Ddr4, 0, 22), (Dram::Lp4, 3, 36)] {
            let layout = Layout::detect(0x7e, kind).unwrap();
            assert_eq!(Layout::detect(0x7d, kind), Some(layout));
            let sample_at = |mode| {
                sample(layout, kind, |offset, wide| {
                    assert!(!wide);
                    match offset {
                        0x5000 => Some(mode),
                        0x500c => Some(0),
                        0x5010 => Some(16),
                        0x4400 => Some((24 << 24) | (52 << 9) | (3 << 6) | 22),
                        0x4404 => Some((22 << 21) | (4 << 13) | (8 << 8) | 34),
                        0x4470 => Some((16 << 22) | (cl << 16) | 0x8500),
                        0x463c => Some((560 << 16) | 12480),
                        _ => panic!("unexpected offset {offset:#x}"),
                    }
                })
            };
            for other in [1, 2, 3 - mode, u32::MAX as u64] {
                assert!(sample_at(other).is_empty());
            }
            let rows = sample_at(mode);
            assert_eq!(rows.len(), 1);
            let t = &rows[0];
            assert_eq!((t.controller, t.channel), (0, 1));
            assert_eq!((u64::from(t.cl), t.rcd, t.rp, t.ras), (cl, 22, 22, 52));
            assert_eq!(
                (t.cwl, t.faw, t.rfc, t.refi),
                (Some(16), Some(34), Some(560), Some(12480))
            );
            let rrd = if kind == Dram::Ddr4 { Some(4) } else { None };
            assert_eq!((t.rrd_s, t.rrd_l), (rrd, Some(8)));
        }
        for (model, kind) in [(0x7e, Dram::Ddr5), (0x7e, Dram::Lp3), (0x6a, Dram::Ddr4)] {
            assert_eq!(Layout::detect(model, kind), None);
        }
    }

    #[test]
    fn kaby_lake_u_lpddr3_checks_each_populated_channel_independently() {
        let kind = Dram::Lp3;
        let layout = Layout::detect(0x8e, kind).unwrap();
        let timings = |second_cas| {
            sample(layout, kind, |offset, wide| {
                assert!(!wide);
                match offset {
                    0x5000 => Some(2),
                    0x500c | 0x5010 => Some(8),
                    0x4000 | 0x4400 => Some((40 << 8) | (2 << 6) | 18),
                    0x4070 => Some(16 << 16),
                    0x4470 => Some(second_cas),
                    0x4004 | 0x4404 | 0x423c | 0x463c => None,
                    _ => panic!("unexpected offset {offset:#x}"),
                }
            })
        };
        let rows = timings(17 << 16);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].channel, rows[0].cl, rows[0].rp), (0, 16, 18));
        assert_eq!((rows[1].channel, rows[1].cl, rows[1].rp), (1, 17, 18));
        let rows = timings(u32::MAX.into());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].channel, 0);
    }

    #[test]
    fn independent_controller_and_channel_addresses_and_gaps() {
        let result = sample(Layout::Alder, Dram::Ddr5, |offset, wide| match offset {
            0xd800 | 0x1d800 => Some(1),
            0x1d810 => Some(48),
            0x1e800 if wide => Some((39 << 51) | (76 << 42) | 38),
            0x1e870 => Some((40 << 16) | (38 << 24)),
            0x1e808 => Some((6 << 15) | (8 << 9) | 32),
            0x1ec3c => Some((720 << 18) | 9360),
            _ => Some(u32::MAX.into()),
        });
        assert_eq!(result.len(), 1);
        let t = &result[0];
        assert_eq!(
            (t.controller, t.channel, t.cl, t.rcd, t.rp, t.ras),
            (1, 1, 40, 39, 38, 76)
        );
        assert_eq!(
            (t.cwl, t.refi, t.rfc, t.faw, t.rrd_s, t.rrd_l),
            (Some(38), Some(9360), Some(720), Some(32), Some(6), Some(8))
        );
        assert!(sample(Layout::Alder, Dram::Ddr5, |_, _| Some(0)).is_empty());
        assert!(sample(Layout::Meteor, Dram::Ddr5, |_, _| Some(u64::MAX)).is_empty());
    }
    #[test]
    fn layouts_are_not_interchangeable() {
        use Layout::*;
        for (layout, kind, pre, cas, act, expected) in [
            (Sandy, Dram::Ddr3, 0x188999, 0, 0, (9, 9, 9, 24)),
            (
                Haswell,
                Dram::Ddr3,
                (28 << 10) | (11 << 5) | 10,
                (9 << 5) | 11,
                0,
                (11, 10, 11, 28),
            ),
            (
                Skylake,
                Dram::Ddr4,
                (39 << 8) | 19,
                (16 << 16) | (12 << 21),
                0,
                (16, 19, 19, 39),
            ),
            (
                Rocket,
                Dram::Ddr4,
                (42 << 9) | 20,
                (18 << 16) | (16 << 22),
                0,
                (18, 20, 20, 42),
            ),
            (
                Tiger,
                Dram::Ddr4,
                (22 << 41) | (52 << 33) | 21,
                22 << 16,
                0,
                (22, 22, 21, 52),
            ),
            (
                Meteor,
                Dram::Ddr5,
                (96 << 45) | 44,
                46 << 16,
                45 << 22,
                (46, 45, 44, 96),
            ),
        ] {
            let t = decode(layout, kind, pre, cas, Some(act), None).unwrap();
            assert_eq!((t.cl, t.rcd, t.rp, t.ras), expected);
        }
    }
}
