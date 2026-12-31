//! Winbond W83627EHF and relatives (Linux w83627ehf, LHM W836XX).
//! Read the BIOS-selected fan divisors without adjusting them or the
//! corresponding thresholds. A count spans one byte, not a bank-4 word.
mod wiring;

use super::{MonitorIo, Readings, banked, valid};
use wiring::Layout;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Eh,
    Dh,
    DhP,
    Uh,
    Hg,
    HgB,
}

pub(super) struct Profile {
    pub(super) id: u16,
    pub(super) name: &'static str,
    family: Family,
    pins: u8,
    wiring: Option<Layout>,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    let (name, family) = match id & 0xfff0 {
        0x8850 => ("W83627EHF", Family::Eh),
        0x8860 => ("W83627EHG", Family::Eh),
        0xa020 => ("W83627DHG", Family::Dh),
        0xb070 => ("W83627DHG-P", Family::DhP),
        0xa230 => ("W83627UHG", Family::Uh),
        0xa510 => ("W83667HG", Family::Hg),
        0xb350 => ("W83667HG-B", Family::HgB),
        _ => return None,
    };
    Some(Profile {
        id,
        name,
        family,
        pins: 0,
        wiring: None,
    })
}

impl Profile {
    // Logical device 0Bh is selected. Fan 4 and 5 are multiplexed with
    // serial flash and GPIO. Their functions are checked again at runtime.
    pub(super) fn resolve_pins(&mut self, read: impl Fn(u8) -> Option<u8>) -> Option<()> {
        read(0x30).filter(|v| *v != 0xff && v & 1 != 0)?;
        let config = |reg| read(reg).filter(|v| *v != 0xff);
        self.pins = match self.family {
            Family::Uh => 3,
            Family::Hg | Family::HgB => {
                let mux = config(0x27).unwrap_or(0);
                7 | (u8::from(mux & 0x40 != 0) << 3) | (u8::from(mux & 0x20 != 0) << 4)
            }
            _ => {
                7 | (u8::from(config(0x29).is_some_and(|v| v & 6 == 0)) << 3)
                    | (u8::from(config(0x24).is_some_and(|v| v & 2 == 0)) << 4)
            }
        };
        Some(())
    }

    pub(super) fn allow_monitor(&mut self) -> bool {
        if let Some((vendor, product)) = super::wiring::identity() {
            return self.configure(&vendor, &product);
        }
        true
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        banked::read(io, 0x4f, || self.sample(io))
    }

    fn sample(&self, io: &impl MonitorIo) -> Option<Readings> {
        let read = |reg| banked::byte(io, reg);
        read(0x40).filter(|v| *v != 0xff && v & 1 != 0)?;
        let div1 = read(0x47)?;
        let vbat = read(0x5d)?;
        let pins = self.pins & (7 | ((div1 & 4) << 1) | ((!div1 & 2) << 3));
        let div2 = if pins & 4 != 0 { read(0x4b)? } else { 0 };
        let diode = if pins & 24 != 0 { read(0x59)? } else { 0 };
        let smi = if pins & 8 != 0 { read(0x4c)? } else { 0 };
        let shifts = divisors(div1, div2, vbat, diode, smi);
        let mut data = Readings::default();
        for (i, reg) in [0x28, 0x29, 0x2a, 0x3f, 0x553].into_iter().enumerate() {
            if pins & (1 << i) != 0 {
                data.fans[i] = rpm(read(reg)?, shifts[i]);
                data.headers[i] = self.wiring.and_then(|board| board.headers()[i]);
            }
        }
        self.sensors(io, vbat, &mut data);
        Some(data)
    }
}

fn divisors(div1: u8, div2: u8, vbat: u8, diode: u8, smi: u8) -> [u8; 5] {
    [
        ((div1 >> 4) & 3) | ((vbat >> 3) & 4),
        (div1 >> 6) | ((vbat >> 4) & 4),
        (div2 >> 6) | ((vbat >> 5) & 4),
        (diode & 3) | ((smi >> 5) & 4),
        ((diode >> 2) & 3) | ((diode >> 5) & 4),
    ]
}

fn rpm(count: u8, shift: u8) -> Option<f32> {
    match count {
        0 | 255 => Some(0.),
        _ => valid(
            1_350_000. / f64::from(u16::from(count) << shift),
            0.,
            20_000.,
        ),
    }
}

#[cfg(test)]
mod tests;
