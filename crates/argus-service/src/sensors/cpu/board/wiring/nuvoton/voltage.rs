//! A board selects the ADC input and resistor pair, not arbitrary registers.
use super::{BoardMetric, Kind};
use serde::Deserialize;

// (input, resistance to the rail, resistance to ground). Keep the resistor
// ratio intact for the 15/136 and 9/82 dividers used on some ASUS boards.
#[derive(Clone, Copy, Deserialize)]
struct Divider(u8, u8, u8);

impl Divider {
    fn input(self) -> (u8, f32) {
        (self.0, 1. + f32::from(self.1) / f32::from(self.2))
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Rails {
    v5: Option<(u8, f32)>,
    v12: Option<(u8, f32)>,
    avcc: bool,
    avsb: bool,
    v33: bool,
    standby: bool,
    battery: bool,
    vcore: Option<Divider>,
    soc: Option<Divider>,
    vddio: Option<Divider>,
    dram: Option<Divider>,
}

impl Rails {
    fn inputs(&self) -> [(Kind, Option<(u8, f32)>); 11] {
        [
            (Kind::Plus5Volts, self.v5),
            (Kind::AvccVolts, self.avcc.then_some((2, 2.))),
            (Kind::AvsbVolts, self.avsb.then_some((2, 2.))),
            (Kind::Plus3v3Volts, self.v33.then_some((3, 2.))),
            (Kind::Plus12Volts, self.v12),
            (Kind::Standby3v3Volts, self.standby.then_some((7, 2.))),
            (Kind::BatteryVolts, self.battery.then_some((8, 2.))),
            (Kind::VcoreVolts, self.vcore.map(Divider::input)),
            (Kind::SocVolts, self.soc.map(Divider::input)),
            (Kind::VddioVolts, self.vddio.map(Divider::input)),
            (Kind::DramVolts, self.dram.map(Divider::input)),
        ]
    }

    pub(super) fn valid(&self, chip: &str) -> bool {
        // One voltage per pin. VIN2, for example, is AVCC *or* AVSB.
        let mut used = 0u16;
        for (_, input) in self.inputs() {
            let Some((channel, _)) = input else { continue };
            if channel >= 16 || (chip == "NCT6776F" && channel > 8) || used & (1 << channel) != 0 {
                return false;
            }
            used |= 1 << channel;
        }
        self.v5.is_none_or(|(channel, scale)| match channel {
            1 => matches!(scale, 3. | 5. | 5.02 | 5.04),
            4 => matches!(scale, 3. | 5.),
            5 | 12 => scale == 3.,
            10 => chip == "NCT6799D" && scale == 5.7,
            13 => matches!(chip, "NCT6792D" | "NCT6793D") && scale == 3.,
            _ => false,
        }) && self.v12.is_none_or(|(channel, scale)| {
            matches!(channel, 1 | 4) && matches!(scale, 6.6 | 7. | 11.98 | 12.)
                || (chip == "NCT6793D" && channel == 12 && scale == 6.6)
        }) && self.vcore.is_none_or(|d| {
            matches!(d, Divider(0, 0 | 1, 1) | Divider(0, 15, 136))
                || (matches!(chip, "NCT6796D" | "NCT6796DR") && matches!(d, Divider(13, 0, 1)))
        }) && self.soc.is_none_or(|d| {
            matches!(
                d,
                Divider(5 | 6 | 12, 0, 1) | Divider(6, 9, 82) | Divider(10, 1, 1)
            ) || matches!(
                (chip, d),
                ("NCT6795D", Divider(1, 0, 1)) | ("NCT6799D", Divider(15, 0, 1))
            )
        }) && self.vddio.is_none_or(|d| {
            matches!(
                d,
                Divider(10, 1, 1) | Divider(13, 9, 82) | Divider(14, 0, 1)
            ) || (chip == "NCT6799D" && matches!(d, Divider(10, 0, 1)))
        }) && self
            .dram
            .is_none_or(|d| matches!(d, Divider(6 | 13 | 14, 0, 1) | Divider(10 | 13, 1, 1)))
    }

    pub(super) fn append(
        &self,
        chip: &str,
        read: &impl Fn(u16) -> Option<u8>,
        values: &mut Vec<BoardMetric>,
    ) {
        for (kind, input) in self.inputs() {
            let Some((channel, scale)) = input else {
                continue;
            };
            if channel == 8 && read(0x5d).is_none_or(|v| v == 0xff || v & 1 == 0) {
                continue;
            }
            let reg = match (chip, u16::from(channel)) {
                ("NCT6776F", n @ 0..=6) => 0x20 + n,
                ("NCT6776F", n @ 7..=8) => 0x550 + n - 7,
                ("NCT6776F", _) => continue,
                (_, n) => 0x480 + n,
            };
            let Some(raw @ 1..=254) = read(reg) else {
                continue;
            };
            let volts = f64::from(raw) * 0.008 * f64::from(scale);
            if let Some(value) = super::super::rail_voltage(kind, volts) {
                values.push(BoardMetric { kind, value });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_dividers_and_double_assignments_are_rejected() {
        for data in [
            r#"{"avcc":true,"avsb":true}"#,
            r#"{"vcore":[0,1,0]}"#,
            r#"{"soc":[6,82,9]}"#,
            r#"{"vddio":[16,1,1]}"#,
            r#"{"v5":[5,3],"soc":[5,0,1]}"#,
            r#"{"dram":[10,1,1],"vddio":[10,1,1]}"#,
        ] {
            assert!(
                !serde_json::from_str::<Rails>(data)
                    .unwrap()
                    .valid("NCT6798D")
            );
        }
        let rails: Rails = serde_json::from_str(r#"{"dram":[13,1,1]}"#).unwrap();
        assert!(!rails.valid("NCT6776F"));
        assert!(rails.valid("NCT6798D"));
    }
}
