//! NCT668x EC port 1, read only. Each channel has a source selector at
//! 0x1a0 + slot and a big-endian word at 0x100 + 2 * slot. The high
//! selector bit is not part of the source ID (Linux nct6683).
mod asrock;
mod fixed;
mod inputs;

use super::{ASROCK, MSI, MonitorIo, Readings, byte, fans, word};
use crate::sensors::cpu::board::wiring::{Vendor, rail_voltage};
use crate::sensors::cpu::valid;
use argus_core::hardware::{BoardMetric, BoardMetricKind as Kind};
pub(super) use fixed::FixedInputs;
use inputs::Inputs;
use serde::Deserialize;

const BOARDS: &str = include_str!("../../../../../vendor/cpu-layouts/nct668x-boards.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group<'a> {
    profile: Wiring,
    #[serde(rename = "source")]
    _source: &'a str,
    headers: Option<fans::Spec>,
    #[serde(default, borrow)]
    connectors: Vec<Option<&'a str>>,
    asrock: Option<asrock::Inputs>,
    #[serde(default)]
    inputs: Inputs,
    #[serde(borrow)]
    models: Vec<&'a str>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Wiring {
    Msi,
    Asrock,
    B550Taichi,
    Z590Taichi,
    Z690Taichi,
    Z790Taichi,
    X870Taichi,
    B850iLightning,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Assignment {
    profile: Wiring,
    headers: fans::Layout,
    inputs: Inputs,
    asrock: Option<asrock::Inputs>,
}

impl Wiring {
    fn uses_connectors(self) -> bool {
        matches!(
            self,
            Self::Asrock | Self::B550Taichi | Self::Z590Taichi | Self::Z690Taichi
        )
    }

    pub(super) fn lookup(
        chip: u16,
        customer: u16,
        vendor: &str,
        product: &str,
    ) -> Option<Assignment> {
        let vendor = Vendor::from_smbios(vendor)?;
        match (chip, vendor) {
            (0xd590 | 0xd592, Vendor::Msi) if MSI.contains(&customer) => {}
            (0xc732, Vendor::Asrock) if ASROCK.contains(&customer) => {}
            (0xd440 | 0xd441, Vendor::Asrock)
                if ASROCK.contains(&customer)
                    || super::dedicated_board(customer)
                        .is_some_and(|name| product.trim().eq_ignore_ascii_case(name)) => {}
            _ => return None,
        }
        let groups: Vec<Group<'static>> = serde_json::from_str(BOARDS).ok()?;
        groups.into_iter().find_map(|g| {
            let belongs = matches!(g.profile, Self::Msi) == (vendor == Vendor::Msi);
            if !belongs
                || (g.profile == Self::B550Taichi) != (chip == 0xc732)
                || (g.profile == Self::Z590Taichi && customer != 0x1621)
                || !g
                    .models
                    .iter()
                    .any(|m| product.trim().eq_ignore_ascii_case(m))
            {
                return None;
            }
            if g.asrock.as_ref().is_some_and(|map| !map.valid(g.profile))
                || (g.profile.uses_connectors() && g.asrock.is_none())
            {
                return None;
            }
            Some(Assignment {
                profile: g.profile,
                headers: fans::Layout::select(
                    g.profile,
                    customer,
                    product,
                    g.headers,
                    &g.connectors,
                ),
                inputs: g.inputs,
                asrock: g.asrock,
            })
        })
    }
}

impl Assignment {
    pub(super) fn use_fixed(&self) -> bool {
        self.asrock.as_ref().is_some_and(asrock::Inputs::uses_vcc)
    }

    pub(super) fn read(&self, io: &impl MonitorIo, result: &mut Readings) {
        self.headers.apply(io, result);
        let mut sensor = Sensor {
            io,
            values: &mut result.metrics,
        };
        // B850I also has an earlier layout with VCC in slot 24.
        if let Some(map) = &self.asrock
            && (self.profile != Wiring::B850iLightning || sensor.source(24) != Some(0x60))
        {
            map.read(&mut sensor);
            return;
        }
        if matches!(self.profile, Wiring::Msi | Wiring::B850iLightning) {
            sensor.voltage(Kind::Plus12Volts, 16, 0x66, 12.);
            // nct6687d #17 and #54: the default scale gives 6.93 V
            // or zero. Neither board has a confirmed +5 V divider.
            if self.inputs != Inputs::NoFiveVolt {
                sensor.voltage(Kind::Plus5Volts, 17, 0x67, 5.);
            }
            sensor.voltage(Kind::Plus3v3Volts, 24, 0x60, 1.);
            sensor.voltage(Kind::BatteryVolts, 30, 0x64, 1.);
            // VSB and AVSB can be routed to the earlier pair of slots.
            if self.inputs != Inputs::B850 || !sensor.voltage(Kind::Standby3v3Volts, 25, 0x61, 1.) {
                sensor.voltage(Kind::Standby3v3Volts, 27, 0x61, 1.);
            }
        }
        match self.profile {
            Wiring::Asrock | Wiring::B550Taichi | Wiring::Z590Taichi | Wiring::Z690Taichi => {}
            Wiring::Msi => {
                if self.inputs != Inputs::B850 || !sensor.voltage(Kind::AvsbVolts, 26, 0x62, 1.) {
                    sensor.voltage(Kind::AvsbVolts, 28, 0x62, 1.);
                }
                sensor.temperature(Kind::MotherboardCelsius, 1, &[2]);
                sensor.temperature(Kind::VrmCelsius, 2, &[9]);
                sensor.temperature(Kind::ChipsetCelsius, 3, &[0x0c, 0x31, 0x38]);
                self.inputs.read(&mut sensor);
            }
            Wiring::Z790Taichi | Wiring::X870Taichi | Wiring::B850iLightning => {
                if self.profile != Wiring::X870Taichi {
                    sensor.thermistor(Kind::MotherboardCelsius, 1);
                }
                if self.profile == Wiring::B850iLightning {
                    sensor.thermistor(Kind::Probe1Celsius, 2);
                    sensor.voltage(Kind::VcoreVolts, 18, 0x68, 1.);
                    sensor.voltage(Kind::DramVolts, 20, 0x6a, 2.);
                } else {
                    sensor.thermistor(Kind::VrmCelsius, 2);
                }
            }
        }
    }
}

struct Sensor<'a, I> {
    io: &'a I,
    values: &'a mut Vec<BoardMetric>,
}

impl<I: MonitorIo> Sensor<'_, I> {
    fn source(&self, slot: u16) -> Option<u8> {
        byte(self.io, 0x1a0 + slot).map(|v| v & 0x7f)
    }

    fn voltage(&mut self, kind: Kind, slot: u16, expected: u8, multiplier: f64) -> bool {
        if self.source(slot) != Some(expected) {
            return false;
        }
        // The upper 12 bits are millivolts at the input. A filled bus must
        // not turn into an apparently valid unscaled 4.095 V reading.
        let Some(mv @ 1..=4094) = word(self.io, 0x100 + 2 * slot).map(|v| v >> 4) else {
            return false;
        };
        let Some(value) = rail_voltage(kind, f64::from(mv) * multiplier / 1000.) else {
            return false;
        };
        self.values.push(BoardMetric { kind, value });
        true
    }

    fn temperature(&mut self, kind: Kind, slot: u16, expected: &[u8]) {
        if self.source(slot).is_some_and(|id| expected.contains(&id)) {
            self.read_celsius(kind, slot);
        }
    }

    fn thermistor(&mut self, kind: Kind, slot: u16) {
        if matches!(self.source(slot), Some(2..=0x18)) {
            self.read_celsius(kind, slot);
        }
    }

    fn read_celsius(&mut self, kind: Kind, slot: u16) {
        let Some(raw) = word(self.io, 0x100 + 2 * slot) else {
            return;
        };
        let [high, low] = raw.to_be_bytes();
        let celsius = f64::from(high as i8) + 0.5 * f64::from(low >> 7);
        if let Some(value) = valid(celsius, 1., 125.) {
            self.values.push(BoardMetric { kind, value });
        }
    }
}

#[cfg(test)]
mod tests;
