//! Additional EC assignments. The same slot can carry DRAM, Vcore or a
//! different input. A matching source alone cannot determine its scale.
use super::{Kind, MonitorIo, Sensor};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Inputs {
    #[default]
    Common,
    NoFiveVolt,
    Socket,
    Ryzen,
    RyzenSocket,
    RyzenDdr4,
    RyzenVddio,
    B850,
    X870Dual,
    Intel,
    IntelSocket,
    Z690Unify,
    Z790Godlike,
}

impl Inputs {
    pub(super) fn read(self, sensor: &mut Sensor<'_, impl MonitorIo>) {
        use Inputs::*;
        match self {
            Common | NoFiveVolt => return,
            Socket => {}
            Ryzen | RyzenSocket | RyzenDdr4 | RyzenVddio | B850 | X870Dual => {
                sensor.voltage(Kind::SocVolts, 18, 0x68, 1.);
                sensor.voltage(Kind::VcoreVolts, 20, 0x6a, 1.);
                match self {
                    RyzenVddio | B850 => {
                        sensor.voltage(Kind::VddioVolts, 19, 0x69, 2.);
                    }
                    RyzenDdr4 | X870Dual => {
                        sensor.voltage(Kind::DramVolts, 19, 0x69, 2.);
                    }
                    _ => {}
                }
            }
            Intel | IntelSocket | Z690Unify | Z790Godlike => {
                // The MEG Z690 UNIFY dump in LHM #1306 has two adjacent
                // slots configured as VIN3. Only 0x124 is Vcore.
                let id = if self == Z690Unify { 0x69 } else { 0x68 };
                sensor.voltage(Kind::VcoreVolts, 18, id, 1.);
                sensor.voltage(Kind::DramVolts, 20, 0x6a, 2.);
            }
        }
        if matches!(
            self,
            Socket | RyzenSocket | RyzenDdr4 | RyzenVddio | IntelSocket | Z690Unify | Z790Godlike
        ) {
            sensor.temperature(Kind::CpuSocketCelsius, 4, &[0x0a]);
        }
        match self {
            X870Dual => {
                // The secondary chipset is assigned a different source
                // from the PCIe thermistor found in this slot on other boards.
                sensor.temperature(Kind::ChipsetBCelsius, 5, &[0x39]);
                sensor.temperature(Kind::Probe1Celsius, 6, &[0x0b]);
                sensor.temperature(Kind::Probe2Celsius, 4, &[0x0c]);
            }
            Z690Unify | Z790Godlike => {
                sensor.temperature(Kind::Probe1Celsius, 5, &[0x0b]);
                sensor.temperature(Kind::Probe2Celsius, 6, &[0x0c]);
            }
            _ => {}
        }
    }
}
