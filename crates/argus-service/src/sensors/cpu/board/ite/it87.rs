//! Earlier ITE tachometers can have a programmable width. Observe the
//! BIOS-selected mode and GPIO assignment, never enable or reroute a pin.
mod wiring;
use super::{
    BoardWiring, ConfigIo, FAN_DIV, FAN_MODE, FANS, Inputs, MonitorIo, Profile, Readings,
    ite_fan_rpm,
};
use crate::sensors::cpu::valid;
pub(super) use wiring::Wiring;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Counter {
    Divided,
    Configurable,
    Native,
}

pub(super) fn part(id: u16) -> Option<(&'static str, usize, Inputs, bool)> {
    use Counter::*;
    let (name, n, kind) = match id {
        0x8606 => ("IT8606E", 3, Native),
        0x8705 => ("IT8705F", 3, Configurable),
        0x8712 => ("IT8712F", 5, Configurable),
        0x8716 => ("IT8716F", 5, Configurable),
        0x8718 => ("IT8718F", 5, Configurable),
        0x8720 => ("IT8720F", 5, Configurable),
        0x8721 => ("IT8721F", 5, Configurable),
        0x8781 => ("IT8781F", 3, Configurable),
        0x8782 => ("IT8782F", 3, Configurable),
        0x8783 => ("IT8783E/F", 3, Configurable),
        0x8785 => ("IT8785E", 3, Native),
        _ => return None,
    };
    Some((name, n, Inputs::It87(kind), false))
}

fn revision_mode(id: u16, revision: u8) -> Option<Counter> {
    if revision == 0xff {
        return None;
    }
    let threshold = if id == 0x8705 { 3 } else { 8 };
    Some(if revision & 15 < threshold {
        Counter::Divided
    } else {
        Counter::Configurable
    })
}

fn routes(id: u16, read: impl Fn(u8) -> Option<u8>) -> Option<u8> {
    let gpio3 = read(0x27)?;
    if id == 0x8783 {
        return Some(
            1 | (u8::from(gpio3 & 0x80 == 0) << 1)
                | (u8::from(gpio3 & 1 == 0 && read(0x2c)? & 4 != 0) << 2),
        );
    }
    let gpio = read(if id == 0x8785 { 0x28 } else { 0x29 })?;
    let common = 1 | (u8::from(gpio & 4 == 0) << 1) | (u8::from(gpio3 & 0x80 == 0) << 2);
    let others = match id {
        // IT8718 and IT8720 assign the same GPIO2 bits with opposite polarity.
        0x8718 | 0x8720 | 0x8721 => {
            let raw = read(0x26)?;
            let cfg = if id == 0x8718 { !raw } else { raw };
            (u8::from(cfg & 0x20 != 0) << 3) | (u8::from(cfg & 0x10 != 0) << 4)
        }
        0x8712 | 0x8716 => 0x18,
        _ => 0,
    };
    Some(common | others)
}

pub(super) fn configure(mut profile: Profile, io: &dyn ConfigIo) -> Option<Profile> {
    if matches!(profile.id, 0x8705 | 0x8712) {
        let mode = revision_mode(profile.id, io.read(0x22)?)?;
        profile.inputs = Inputs::It87(mode);
        if mode == Counter::Divided {
            profile.registers = &FANS[..3];
        }
    }
    if profile.id == 0x8705 {
        // This part does not use logical device 7 for the fan pins.
        profile.pins = 7;
    } else {
        if !io.write(7, 7) {
            return None;
        }
        profile.pins = routes(profile.id, |r| io.read(r))?;
    }
    Some(profile)
}

fn divided_rpm(index: usize, count: u8, reg: u8) -> Option<f32> {
    let shift = match index {
        0 => reg & 7,
        1 => (reg >> 3) & 7,
        2 => {
            if reg & 0x40 == 0 {
                1
            } else {
                3
            }
        }
        _ => return None,
    };
    match count {
        0 => None,
        255 => Some(0.),
        _ => valid(
            1_350_000. / f64::from(u16::from(count) << shift),
            0.,
            20_000.,
        ),
    }
}

// The caller has already selected the verified ITE monitoring BAR and
// checked the vendor register. Read each counter low byte first.
pub(super) fn sample(p: &Profile, mode: Counter, io: &impl MonitorIo) -> Option<Readings> {
    let main = (io.read(0x13)? >> 4) & 7;
    let mut pins = p.pins & main;
    let mut divisor = 0;
    match mode {
        Counter::Divided => {
            if pins != 0 {
                divisor = io.read(FAN_DIV)?;
            }
        }
        Counter::Native => {}
        Counter::Configurable => {
            let ctl = io.read(FAN_MODE).filter(|v| *v != 0xff)?;
            pins &= ctl & 7;
            pins |= p.pins & ((ctl >> 1) & 0x18);
        }
    }
    if matches!(p.wiring, Some(BoardWiring::It87(Wiring::P55))) {
        pins &= 3;
    }
    let mut result = Readings::default();
    for (i, &(lo, hi, _)) in p.registers.iter().enumerate() {
        if pins & (1 << i) == 0 {
            continue;
        }
        let low = io.read(lo)?;
        result.fans[i] = if mode == Counter::Divided {
            divided_rpm(i, low, divisor)
        } else {
            ite_fan_rpm(u16::from_le_bytes([low, io.read(hi)?]))
        };
    }
    let board = match p.wiring {
        Some(BoardWiring::It87(layout)) => Some(layout),
        _ => None,
    };
    wiring::append(p.id, board, io, &mut result);
    Some(result)
}

#[cfg(test)]
mod tests;
