//! Linux nct6683 assigns internal rails and the PCH sensor by source ID.
//! External VINs and thermistors require the board's wiring instead.
use super::{BoardMetric, Kind, MonitorIo, Readings, Sensor, byte, rail_voltage};

const INTERNAL: [(u8, Kind); 5] = [
    (0x60, Kind::Plus3v3Volts),
    (0x61, Kind::Standby3v3Volts),
    (0x62, Kind::AvsbVolts),
    (0x64, Kind::BatteryVolts),
    (0x31, Kind::ChipsetCelsius),
];

#[derive(Default)]
pub(in super::super) struct FixedInputs {
    slots: [Option<u8>; INTERNAL.len()],
}

impl FixedInputs {
    pub(in super::super) fn detect(io: &impl MonitorIo) -> Self {
        let mut inputs = Self::default();
        let mut seen = 0u8;
        for slot in 0..32 {
            // A partial scan cannot establish uniqueness.
            let Some(source) = byte(io, 0x1a0 + slot) else {
                return Self::default();
            };
            if let Some(i) = INTERNAL.iter().position(|&(id, _)| id == source & 0x7f) {
                inputs.slots[i] = (seen & (1 << i) == 0).then_some(slot as u8);
                seen |= 1 << i;
            }
        }
        inputs
    }

    pub(in super::super) fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    pub(in super::super) fn read(&self, io: &impl MonitorIo, result: &mut Readings) {
        let mut sensor = Sensor {
            io,
            values: &mut result.metrics,
        };
        for ((source, kind), slot) in INTERNAL.into_iter().zip(self.slots) {
            let Some(slot) = slot.map(u16::from) else {
                continue;
            };
            if sensor.values.iter().any(|metric| metric.kind == kind)
                || sensor.source(slot) != Some(source)
            {
                continue;
            }
            if kind == Kind::ChipsetCelsius {
                sensor.read_celsius(kind, slot);
                continue;
            }
            // Across EC revisions only the high voltage byte is common.
            // It represents 16 mV per step (Linux nct6683 in_from_reg).
            if let Some(raw @ 1..=254) = byte(io, 0x100 + 2 * slot)
                && let Some(value) = rail_voltage(kind, f64::from(raw) * 0.016)
            {
                sensor.values.push(BoardMetric { kind, value });
            }
        }
    }
}
