//! ASRock NCT6683D and NCT6686D. Slots are offsets from the firmware's monitor
//! table divided by two. The dividers apply to external VINs only.
use super::{BoardMetric, Kind, MonitorIo, Sensor, Wiring, byte, rail_voltage};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    vcc: Option<u8>,
    v5: Option<u8>,
    v12: Option<u8>,
    vcore: Option<u8>,
    soc: Option<u8>,
    dram: Option<u8>,
    board: Option<u8>,
    vrm: Option<u8>,
    #[serde(default)]
    probes: Vec<u8>,
}

impl Inputs {
    pub(super) fn uses_vcc(&self) -> bool {
        self.vcc.is_some()
    }

    pub(super) fn valid(&self, profile: Wiring) -> bool {
        let slots = [
            self.vcc, self.v5, self.v12, self.vcore, self.soc, self.dram, self.board, self.vrm,
        ];
        let mut used = 0u32;
        // VCC on a second chip cannot identify the EC's own layout. Only
        // the verified Taichi configurations have split voltage maps.
        let split = matches!(
            profile,
            Wiring::Z590Taichi | Wiring::Z690Taichi | Wiring::Z790Taichi | Wiring::X870Taichi
        );
        if self.probes.len() > 3
            || (!split && self.vcc.is_none() && slots[1..6].iter().any(Option::is_some))
        {
            return false;
        }
        for slot in slots
            .into_iter()
            .flatten()
            .chain(self.probes.iter().copied())
        {
            if slot >= 32 || used & (1 << slot) != 0 {
                return false;
            }
            used |= 1 << slot;
        }
        true
    }

    pub(super) fn read(&self, sensor: &mut Sensor<'_, impl MonitorIo>) {
        // A different placement of VCC identifies a different voltage map.
        // Board temperature and fan inputs are independent of this check.
        if self
            .vcc
            .is_none_or(|vcc| sensor.source(vcc.into()) == Some(0x60))
        {
            for (kind, slot, multiplier) in [
                (Kind::Plus5Volts, self.v5, 5.02),  // 402 / 100 + 1
                (Kind::Plus12Volts, self.v12, 12.), // 110 / 10 + 1
                (Kind::VcoreVolts, self.vcore, 1.),
                (Kind::SocVolts, self.soc, 1.),
                (Kind::DramVolts, self.dram, 1.),
            ] {
                let Some(slot) = slot.map(u16::from) else {
                    continue;
                };
                if !matches!(sensor.source(slot), Some(0x66..=0x76)) {
                    continue;
                }
                // These profiles specify the high byte, 16 mV per step.
                if let Some(raw @ 1..=254) = byte(sensor.io, 0x100 + 2 * slot)
                    && let Some(value) = rail_voltage(kind, f64::from(raw) * 0.016 * multiplier)
                {
                    sensor.values.push(BoardMetric { kind, value });
                }
            }
        }
        if let Some(slot) = self.board {
            sensor.thermistor(Kind::MotherboardCelsius, slot.into());
        }
        if let Some(slot) = self.vrm {
            sensor.thermistor(Kind::VrmCelsius, slot.into());
        }
        let probes = [
            Kind::Probe1Celsius,
            Kind::Probe2Celsius,
            Kind::Probe3Celsius,
        ];
        for (kind, &slot) in probes.into_iter().zip(&self.probes) {
            sensor.thermistor(kind, slot.into());
        }
    }
}
