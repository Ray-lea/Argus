//! A board routes its thermistors to inputs, and firmware routes those
//! inputs to monitor slots. The slot number alone has no stable meaning.
use super::{BoardMetric, Kind};
use crate::sensors::cpu::valid;
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
#[repr(u8)]
enum Source {
    Systin = 1,
    Cputin = 2,
    Auxtin0 = 3,
    Auxtin1 = 4,
    Auxtin2 = 5,
    Auxtin3 = 6,
    Auxtin4 = 7,
    Smbus1 = 9,
    Tsensor = 10,
    Auxtin5 = 13,
    Pch = 19,
    Virtual = 31,
    Spare = 32,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Temperatures {
    board: Option<Source>,
    vrm: Option<Source>,
    chipset: Option<Source>,
    socket: Option<Source>,
    probe1: Option<Source>,
    probe2: Option<Source>,
    probe3: Option<Source>,
}

// Integer register, half-degree register, bit, source selector.
const SLOTS: [(u16, u16, u8, u16); 8] = [
    (0x73, 0x74, 7, 0x100),
    (0x75, 0x76, 7, 0x200),
    (0x77, 0x78, 7, 0x300),
    (0x79, 0x7a, 7, 0x800),
    (0x7b, 0x7c, 7, 0x900),
    (0x7d, 0x7e, 7, 0xa00),
    (0x4a0, 0x49e, 6, 0xb00),
    (0x4a2, 0x4a1, 7, 0xc00),
];

fn celsius(raw: u8, half: u8) -> Option<f32> {
    valid(f64::from(raw as i8) + f64::from(half & 1) * 0.5, 1., 125.)
}

impl Temperatures {
    fn routes(&self) -> [(Kind, Option<Source>); 7] {
        [
            (Kind::MotherboardCelsius, self.board),
            (Kind::VrmCelsius, self.vrm),
            (Kind::ChipsetCelsius, self.chipset),
            (Kind::CpuSocketCelsius, self.socket),
            (Kind::Probe1Celsius, self.probe1),
            (Kind::Probe2Celsius, self.probe2),
            (Kind::Probe3Celsius, self.probe3),
        ]
    }

    pub(super) fn valid(&self) -> bool {
        let mut seen = 0u64;
        for (_, source) in self.routes() {
            let Some(source) = source else { continue };
            let bit = 1u64 << (source as u8);
            if seen & bit != 0 {
                return false;
            }
            seen |= bit;
        }
        true
    }

    pub(super) fn append(
        &self,
        chip: &str,
        read: &impl Fn(u16) -> Option<u8>,
        values: &mut Vec<BoardMetric>,
    ) {
        let routes = self.routes();
        let mut samples = [None; 7];
        // NCT5585D and NCT6701D have fixed inputs on these boards.
        let slots = match chip {
            "NCT5585D" | "NCT6701D" => 0,
            "NCT6776F" => 3,
            "NCT6779D" | "NCT6791D" => 5,
            "NCT6798D" | "NCT6799D" => 8,
            _ => 6,
        };
        let mut remaining = routes.iter().filter(|(_, s)| s.is_some()).count();
        for &(reg, fraction, shift, selector) in &SLOTS[..slots] {
            if remaining == 0 {
                break;
            }
            let Some(id) = read(selector).filter(|&v| v != 0xff).map(|v| v & 31) else {
                continue;
            };
            let Some(index) = routes
                .iter()
                .position(|(_, source)| source.is_some_and(|s| s as u8 == id))
            else {
                continue;
            };
            if samples[index].is_some() {
                continue;
            }
            let sample = read(reg)
                .zip(read(fraction))
                .and_then(|(raw, bits)| celsius(raw, bits >> shift));
            if sample.is_some() {
                samples[index] = sample;
                remaining -= 1;
            }
        }
        for ((kind, source), sample) in routes.into_iter().zip(samples) {
            let Some(source) = source else { continue };
            if let Some(value) = sample.or_else(|| source.alternate(chip, read)) {
                values.push(BoardMetric { kind, value });
            }
        }
    }
}

impl Source {
    fn alternate(self, chip: &str, read: &impl Fn(u16) -> Option<u8>) -> Option<f32> {
        let id = self as u8;
        if chip == "NCT5585D" {
            // ASRock B860IWIFI and Z790MITX route SYSTIN to 491h.
            if self == Self::Systin {
                return celsius(read(0x491)?, 0);
            }
            if self != Self::Cputin {
                return None;
            }
            return read(0x75)
                .zip(read(0x76))
                .and_then(|(raw, bits)| celsius(raw, bits >> 7))
                .or_else(|| celsius(read(0x73)?, 0));
        }
        if chip == "NCT6776F" {
            // No bank-4 fixed inputs on this family. Check the other
            // temperature selectors instead (Linux nct6775-core).
            for (reg, selector) in [(0x27, 0x621), (0x150, 0x622), (0x250, 0x623)] {
                if read(selector).is_some_and(|v| v & 31 == id)
                    && let Some(value) = read(reg).and_then(|raw| celsius(raw, 0))
                {
                    return Some(value);
                }
            }
            return None;
        }
        // ASRock B450GAMEITX and Z390MITX use the first monitored
        // temperature at 27h. Verify its assignment before using it.
        if self == Self::Systin
            && matches!(chip, "NCT6792D" | "NCT6793D")
            && read(0x621).is_some_and(|source| source & 31 == id)
            && let Some(value) = read(0x27).and_then(|raw| celsius(raw, 0))
        {
            return Some(value);
        }
        let reg = match self {
            // A virtual temperature can be reassigned to a different monitor
            // slot. 0xff must not alias source 31.
            Self::Virtual => {
                for (reg, select) in [
                    (0x27, 0x621),
                    (0x150, 0x622),
                    (0x670, 0xc26),
                    (0x672, 0xc27),
                    (0x674, 0xc28),
                    (0x676, 0xc29),
                    (0x678, 0xc2a),
                    (0x67a, 0xc2b),
                ] {
                    if read(select).is_some_and(|v| v != 0xff && v & 31 == id)
                        && let Some(value) = read(reg).and_then(|v| celsius(v, 0))
                    {
                        return Some(value);
                    }
                }
                // ASRock B850M Steel Legend WiFi also exposes this physical
                // probe as SENSOR_1_TEMP at 4A2h (B850MSTLLGD).
                if chip == "NCT6796DS" {
                    return celsius(read(0x4a2)?, 0);
                }
                return None;
            }
            // These selectors do not follow the SYSTIN..AUXTIN3 offsets.
            Self::Spare if chip == "NCT6701D" && read(0x900)? == id => 0x7b,
            Self::Auxtin5 if chip == "NCT6796DS" => 0x4a2,
            Self::Spare | Self::Auxtin5 | Self::Tsensor => return None,
            Self::Auxtin4 if chip == "NCT6701D" && read(0x621)? == id => 0x27,
            Self::Auxtin4 => return None,
            Self::Smbus1 if read(0xc26)? & 31 == id => 0x670,
            Self::Smbus1 => return None,
            Self::Pch => 0x401,
            _ => 0x490 + u16::from(id - 1),
        };
        celsius(read(reg)?, 0)
    }
}
