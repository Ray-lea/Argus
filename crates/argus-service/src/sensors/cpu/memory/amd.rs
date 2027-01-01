//! Client Zen UMC. SMN is addressed on node zero while holding Access_PCI.
mod lpddr5;

use super::{Dram, MemoryTiming, checked};

pub(super) fn supported(family: u32, model: u32, kind: Dram) -> bool {
    // Client chiplets and APUs only. Do not probe more nodes on server parts.
    if kind == Dram::Lp5 {
        return lpddr5::supported(family, model);
    }
    matches!((family,model,kind),
        (0x17,0x01|0x08|0x11|0x18|0x20|0x60|0x68|0x71|0x90|0xa0,Dram::Ddr4) |
        (0x19,0x21|0x50,Dram::Ddr4) |
        (0x19,0x40|0x44|0x61|0x70|0x74|0x75|0x78,Dram::Ddr5) |
        (0x1a,0x20..=0x2f|0x40..=0x4f|0x60..=0x6f|0x70..=0x7f,Dram::Ddr5))
}

fn bits(v: u32, shift: u32, width: u32) -> u16 {
    ((v >> shift) & ((1 << width) - 1)) as u16
}

fn channel(kind: Dram, mut read: impl FnMut(u32) -> Option<u32>) -> Option<MemoryTiming> {
    let mut reg = |offset| read(offset).filter(|&v| v != u32::MAX);
    if reg(0xdf0)? & (1 << 19) != 0 {
        return None;
    }
    let mut ranks = 0u32;
    for cs in 0..4 {
        if reg(4 * cs)? & 1 != 0 {
            ranks |= 1 << cs
        }
    }
    if ranks == 0 {
        return None;
    }
    let ddr5 = matches!(kind, Dram::Ddr5 | Dram::Lp5);
    let state = reg(0xd6c)? & 7;
    if state > 3 {
        return None;
    }
    let bank = state * 0x100;
    let misc = reg(bank + 0x200)?;
    if misc & (if ddr5 { 0xffff } else { 0xff }) == 0 {
        return None;
    }
    if kind == Dram::Lp5 && !lpddr5::matches_channel(reg(0x100)?, misc) {
        return None;
    }
    let first = reg(bank + 0x204)?;
    let second = reg(bank + 0x208)?;
    let third = reg(bank + 0x20c);
    let faw = reg(bank + 0x210).map(|x| bits(x, 0, if ddr5 { 8 } else { 7 }));
    let cwl = reg(bank + 0x214).map(|x| bits(x, 0, 6));
    let refi = reg(bank + 0x230).map(|x| x & 0xffff);
    // DDR4 refresh registers are per DIMM, DDR5 per chip select. Ignore
    // unpopulated ranks even if firmware left plausible defaults there.
    let mut rfc = None;
    for n in 0..if ddr5 { 4 } else { 2 } {
        let mask = if ddr5 { 1 << n } else { 3 << (2 * n) };
        if ranks & mask == 0 {
            continue;
        }
        let value = reg(bank + 0x260 + n * 4).map(|x| bits(x, 0, if ddr5 { 16 } else { 11 }));
        if value.is_none() || rfc.is_some() && rfc != value {
            rfc = None;
            break;
        }
        rfc = value;
    }
    if reg(0xd6c)? & 7 != state
        || reg(bank + 0x200)? != misc
        || reg(bank + 0x204)? != first
        || (kind == Dram::Lp5 && reg(bank + 0x208)? != second)
    {
        return None;
    }
    let rcd = bits(first, 16, 6);
    let wr = bits(first, 24, 6);
    checked(
        MemoryTiming {
            cl: bits(first, 0, 6),
            ras: bits(first, 8, 7),
            rcd,
            rcd_wr: (wr != rcd).then_some(wr),
            // The LPDDR timing column is tRPpb, not all-bank tRP.
            rp: bits(second, if kind == Dram::Lp5 { 24 } else { 16 }, 6),
            rc: Some(bits(second, 0, 8)),
            rrd_s: third.map(|x| bits(x, 0, 5)),
            rrd_l: third.map(|x| bits(x, 8, 5)),
            faw,
            cwl,
            refi,
            rfc,
            ..Default::default()
        },
        kind,
    )
}

fn controllers(kind: Dram) -> std::ops::Range<u8> {
    // The mobile LPDDR layout can have four 32-bit UMC channels.
    0..if kind == Dram::Lp5 { 4 } else { 2 }
}

fn base(controller: u8) -> u32 {
    0x50000 + (u32::from(controller) << 20)
}

/// What each controller answers where `channel` decides, for the log when
/// none gives timings: whether it is enabled, its ranks, the active bank and
/// that bank's first registers.
pub(super) fn answers(kind: Dram, mut read: impl FnMut(u32) -> Option<u32>) -> String {
    let mut lines = Vec::new();
    for controller in controllers(kind) {
        let mut reg = |offset| {
            read(base(controller) + offset).map_or_else(|| "none".into(), |v| format!("{v:x}"))
        };
        let ranks = [0, 4, 8, 12].map(&mut reg).join("/");
        lines.push(format!(
            "umc{controller} df0={} cs={ranks} d6c={}",
            reg(0xdf0),
            reg(0xd6c)
        ));
        for bank in 0..4 {
            lines.push(format!(
                "bank{bank}={}/{}",
                reg(bank * 0x100 + 0x200),
                reg(bank * 0x100 + 0x204)
            ));
        }
    }
    lines.join("; ")
}

pub(super) fn sample(kind: Dram, mut read: impl FnMut(u32) -> Option<u32>) -> Vec<MemoryTiming> {
    controllers(kind)
        .filter_map(|controller| {
            let t = channel(kind, |addr| read(base(controller) + addr))?;
            Some(MemoryTiming { controller, ..t })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_name_what_each_controller_said() {
        let said = answers(Dram::Ddr5, |addr| match addr {
            0x50df0 => Some(0x30),
            0x50000 => Some(1),
            0x50d6c => Some(u32::MAX),
            0x50300 => Some(0x1930),
            _ => None,
        });
        assert!(said.starts_with(
            "umc0 df0=30 cs=1/none/none/none d6c=ffffffff; bank0=none/none; bank1=1930/none;"
        ));
        assert_eq!(said.matches("umc").count(), 2);
    }

    #[test]
    fn wrx80_replay_keeps_the_active_bank_unknown_until_confirmed() {
        // #1234: populated UMCs 0, 1 and 3 agree with the reference on bank
        // zero, but the live state register returned all ones on each UMC.
        let read = |offset: u32| {
            Some(match offset {
                0xdf0 => 0x30,
                0 => 1,
                4 => 0x201,
                8 | 12 => 0,
                0xd6c => u32::MAX,
                0x200 => 0x1930,
                0x204 => 0x16163416,
                0x208 => 0x0016004a,
                0x20c => 0x0c000804,
                0x210 => 0x22,
                0x214 => 0x000c0412,
                0x230 => 0x30c0,
                0x260 => 0x400d0230,
                0x264 => 0x21060138,
                _ => return None,
            })
        };
        assert!(channel(Dram::Ddr4, read).is_none());
        // Explicitly select the reference bank only in this offline replay.
        let t = channel(Dram::Ddr4, |offset| {
            if offset == 0xd6c {
                Some(0)
            } else {
                read(offset)
            }
        })
        .unwrap();
        assert_eq!((t.cl, t.rcd, t.rp, t.ras, t.rc), (22, 22, 22, 52, Some(74)));
        assert_eq!(
            (t.rrd_s, t.rrd_l, t.faw, t.cwl),
            (Some(4), Some(8), Some(34), Some(18))
        );
        assert_eq!((t.refi, t.rfc), (Some(12480), Some(560)));
    }

    fn register(offset: u32) -> Option<u32> {
        Some(match offset {
            0xdf0 => 0,
            0 | 4 | 12 => 0,
            8 => 1,
            0xd6c => 0x31,
            0x300 => 3000,
            0x304 => 0x20264c1e,
            0x308 => 0x00260072,
            0x30c => 0x0a08,
            0x310 => 32,
            0x314 => 28,
            0x330 => 12500,
            0x360 => 0x00c00138,
            0x364 => 300,
            0x368 => 888,
            _ => return None,
        })
    }
    #[test]
    fn active_state_and_enabled_chip_select_determine_the_bank() {
        let timing = channel(Dram::Ddr5, register).unwrap();
        assert_eq!(
            (
                timing.cl,
                timing.rcd,
                timing.rcd_wr,
                timing.rp,
                timing.ras,
                timing.rc
            ),
            (30, 38, Some(32), 38, 76, Some(114))
        );
        assert_eq!(
            (
                timing.rfc,
                timing.refi,
                timing.cwl,
                timing.faw,
                timing.rrd_s,
                timing.rrd_l
            ),
            (
                Some(888),
                Some(12500),
                Some(28),
                Some(32),
                Some(8),
                Some(10)
            )
        );
        assert_eq!(channel(Dram::Ddr4, register).unwrap().rfc, Some(300));
        let channels = sample(Dram::Ddr5, |addr| register(addr.checked_sub(0x150000)?));
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].controller, 1);
    }
    #[test]
    fn raphael_ddr5_uses_the_populated_cs_instead_of_the_default_rfc() {
        // Published Ryzen 5 7600X register values, RamSleuth issue 2.
        // The dump omits the state selector and disable register; model P0
        // on an enabled channel. CS2, not CS0, is populated.
        let t = channel(Dram::Ddr5, |addr| {
            Some(match addr {
                0xdf0 | 0xd6c | 0 | 4 | 12 => 0,
                8 => 1,
                0x200 => 0x80010bb8,
                0x204 => 0x24244c1e,
                0x208 => 0x00240092,
                0x20c => 0x17000f08,
                0x210 => 32,
                0x214 => 0x001e081c,
                0x230 => 0x0030ffff,
                0x260 | 0x264 | 0x26c => 0x00c00138,
                0x268 => 0x01e00374,
                _ => return None,
            })
        })
        .unwrap();
        assert_eq!((t.cl, t.rcd, t.rp, t.ras), (30, 36, 36, 76));
        assert_eq!((t.rc, t.cwl, t.faw), (Some(146), Some(28), Some(32)));
        assert_eq!((t.rfc, t.refi), (Some(884), Some(65535)));
    }

    #[test]
    fn reject_transitions_and_disabled_channels() {
        let mut state = 0;
        assert!(
            channel(Dram::Ddr5, |offset| if offset == 0xd6c {
                state += 1;
                Some(state)
            } else {
                register(offset)
            })
            .is_none()
        );
        for (offset, value) in [
            (0xdf0, 1 << 19),
            (8, 0),
            (0xd6c, 4),
            (0x304, u32::MAX),
            (0x300, 0),
        ] {
            assert!(
                channel(Dram::Ddr5, |addr| if addr == offset {
                    Some(value)
                } else {
                    register(addr)
                })
                .is_none()
            );
        }
        assert!(!supported(0x19, 0x11, Dram::Ddr5));
        assert!(!supported(0x19, 0x61, Dram::Ddr4));
        assert!(supported(0x19, 0x61, Dram::Ddr5));
        assert!(supported(0x1a, 0x44, Dram::Ddr5));
    }
}
