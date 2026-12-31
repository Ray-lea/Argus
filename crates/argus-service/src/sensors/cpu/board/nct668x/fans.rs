//! Physical headers use the unmodified EC channel index. The vendor's
//! connector count limits the labels, never the underlying RPM samples.
use super::{MSI_DR, MonitorIo, Readings, Wiring, word};
use crate::sensors::cpu::board::{FAN_CHANNELS, nct67xx::fan_rpm};
use serde::Deserialize;

const SYSTEM: [&str; 7] = [
    "SYS_FAN1", "SYS_FAN2", "SYS_FAN3", "SYS_FAN4", "SYS_FAN5", "SYS_FAN6", "SYS_FAN7",
];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
enum Pump {
    #[serde(rename = "PUMP_FAN1")]
    Fan,
    #[serde(rename = "PUMP_SYS1")]
    Combo,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Spec {
    system: u8,
    pump: Option<Pump>,
}

type Names = [Option<&'static str>; FAN_CHANNELS];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Layout {
    names: Box<Names>,
    sys7_counter: bool,
}

impl Layout {
    // Only after matching manufacturer, chip, EC customer and complete
    // product. The chipset name does not identify the EC firmware.
    pub(super) fn select(
        wiring: Wiring,
        customer: u16,
        product: &str,
        spec: Option<Spec>,
        connectors: &[Option<&'static str>],
    ) -> Self {
        let product = product.trim().to_ascii_uppercase();
        let mut names = Box::new([None; FAN_CHANNELS]);
        let mut sys7_counter = false;
        match wiring {
            Wiring::Asrock | Wiring::B550Taichi | Wiring::Z590Taichi | Wiring::Z690Taichi => {
                for (slot, &header) in names.iter_mut().zip(connectors) {
                    *slot = header;
                }
            }
            Wiring::Msi => {
                if let Some(spec) = spec {
                    sys7_counter = spec.msi_headers(customer, &product, &mut names);
                }
            }
            Wiring::X870Taichi => {
                names[..4].copy_from_slice(&[
                    Some("W_PUMP"),
                    Some("CHA_FAN3"),
                    Some("CHA_FAN4"),
                    (product == "X870E TAICHI").then_some("MOS_FAN1"),
                ]);
            }
            Wiring::Z790Taichi => {
                names[..6].copy_from_slice(&[
                    Some("CPU_FAN1"),
                    Some("CHA_FAN4"),
                    Some("CPU_FAN2"),
                    Some("CHA_FAN2"),
                    Some("CHA_FAN1"),
                    (product != "Z790 TAICHI LITE").then_some("MOS_FAN1"),
                ]);
            }
            Wiring::B850iLightning => {
                names[0] = Some("CPU_FAN1");
                names[1] = Some("AIO_PUMP");
                names[3] = Some("CHA_FAN1");
            }
        }
        Self {
            names,
            sys7_counter,
        }
    }

    pub(super) fn apply(&self, io: &impl MonitorIo, result: &mut Readings) {
        result.headers = *self.names;
        if self.sys7_counter {
            // LHM #2185, #2187 and #2194: only this additional fan
            // uses a 13-bit counter instead of a direct RPM word.
            result.fans[16] = word(io, 0x852).and_then(sys_fan7);
        }
    }
}

impl Spec {
    fn msi_headers(self, customer: u16, product: &str, names: &mut Names) -> bool {
        names[0] = Some("CPU_FAN1");
        // The standard map reserves channel 1 for a pump. On boards with
        // no pump connector, the routing of the other inputs is uncertain.
        let Some(pump) = self.pump else { return false };
        names[1] = Some(match pump {
            Pump::Fan => "PUMP_FAN1",
            Pump::Combo => "PUMP_SYS1",
        });
        let reversed = customer == MSI_DR;
        for (i, name) in SYSTEM
            .into_iter()
            .take(usize::from(self.system.min(6)))
            .enumerate()
        {
            names[if reversed { 15 - i } else { 2 + i }] = Some(name);
        }
        match (reversed, product) {
            (false, "MEG Z790 GODLIKE MAX (MS-7D85)") if self.system == 7 => {
                names[8] = Some("PUMP_FAN2");
                names[9] = Some("JAF_1");
                names[16] = Some(SYSTEM[6]);
                return true;
            }
            (true, "MEG X870E GODLIKE (MS-7E48)" | "MEG X870E GODLIKE X EDITION (MS-7E48)")
                if self.system == 7 =>
            {
                names[9] = Some(SYSTEM[6]);
            }
            (true, "MEG Z890 GODLIKE (MS-7E21)") => {
                // nct6687d: the second pump tachometer is at 0x144.
                names[2] = Some("PUMP_SYS2");
            }
            _ => {}
        }
        false
    }
}

fn sys_fan7(raw: u16) -> Option<f32> {
    match raw {
        // An all-ones bus or an uninitialised counter is not a stop.
        0..=0xff | 0xffff => None,
        0xfff8 => Some(0.),
        _ => {
            let [high, low] = raw.to_be_bytes();
            fan_rpm(high, low)
        }
    }
}
