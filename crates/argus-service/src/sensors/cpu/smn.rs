use std::time::Instant;

use argus_core::hardware::{CcdTemperature, CpuSensors};

use super::{AMD_READING_MAX_AGE, Identity, amd_temperature, ccd_profile, ccd_temperature, valid};

const TCTL: u32 = 0x59800;

#[derive(Clone, Copy, Default)]
struct Reading {
    last: Option<(Instant, f32)>,
}

impl Reading {
    fn update(&mut self, now: Instant, celsius: Option<f32>) -> Option<f32> {
        self.last = match celsius {
            Some(value) => Some((now, value)),
            None => self
                .last
                .filter(|(at, _)| now.duration_since(*at) < AMD_READING_MAX_AGE),
        };
        self.last.map(|(_, value)| value)
    }
}

pub(super) struct Temperatures {
    tctl_offset: f32,
    ccd_offset: u32,
    control: Reading,
    ccds: Vec<Reading>,
}

impl Temperatures {
    pub(super) fn new(id: Identity, tctl_offset: f32) -> Self {
        let (ccd_offset, ccd_count) = ccd_profile(id.family, id.model).unwrap_or_default();
        Self {
            tctl_offset,
            ccd_offset,
            control: Reading::default(),
            ccds: vec![Reading::default(); usize::from(ccd_count)],
        }
    }

    pub(super) fn sample(
        &mut self,
        frame: &mut CpuSensors,
        now: Instant,
        mut read: impl FnMut(u32) -> Option<u32>,
    ) {
        let control = read(TCTL).and_then(|raw| amd_temperature(raw, true));
        frame.control_celsius = self.control.update(now, control);
        frame.package_celsius = frame
            .control_celsius
            .and_then(|v| valid((v - self.tctl_offset) as f64, -20.0, 125.0));
        for (index, ccd) in self.ccds.iter_mut().enumerate() {
            let index = index as u8;
            let register = TCTL + self.ccd_offset + u32::from(index) * 4;
            if let Some(celsius) = ccd.update(now, read(register).and_then(ccd_temperature)) {
                frame
                    .ccd_temperatures
                    .push(CcdTemperature { index, celsius });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const RAPHAEL: Identity = Identity {
        intel: false,
        family: 0x19,
        model: 0x61,
        thermal: 0,
    };

    #[test]
    fn brief_pci_contention_keeps_the_package_temperature_until_it_expires() {
        let mut temperatures = Temperatures::new(RAPHAEL, 0.);
        let start = Instant::now();
        let mut sample = |ms, raw: Option<u32>| {
            let mut frame = CpuSensors::default();
            temperatures.sample(&mut frame, start + Duration::from_millis(ms), |register| {
                if register == TCTL { raw } else { None }
            });
            (frame.package_celsius, frame.control_celsius)
        };
        assert_eq!(sample(0, None), (None, None));
        assert_eq!(sample(100, Some(480 << 21)), (Some(60.), Some(60.)));
        assert_eq!(sample(1100, None), (Some(60.), Some(60.)));
        assert_eq!(sample(3099, None), (Some(60.), Some(60.)));
        assert_eq!(sample(3100, None), (None, None));
        assert_eq!(sample(3200, Some(512 << 21)), (Some(64.), Some(64.)));
        assert_eq!(sample(3300, Some(400 << 21)), (Some(50.), Some(50.)));
    }

    #[test]
    fn each_ccd_expires_from_its_own_last_valid_register_read() {
        let mut temperatures = Temperatures::new(RAPHAEL, 0.);
        let start = Instant::now();
        let mut sample = |ms, ccd0, ccd1| {
            let mut frame = CpuSensors::default();
            temperatures.sample(&mut frame, start + Duration::from_millis(ms), |register| {
                match register - TCTL {
                    0x308 => ccd0,
                    0x30c => ccd1,
                    _ => None,
                }
            });
            frame
                .ccd_temperatures
                .into_iter()
                .map(|ccd| (ccd.index, ccd.celsius))
                .collect::<Vec<_>>()
        };
        let valid = |value: u32| Some((1 << 11) | value);
        assert_eq!(sample(0, valid(800), None), [(0, 51.)]);
        assert_eq!(
            sample(2000, Some(u32::MAX), valid(880)),
            [(0, 51.), (1, 61.)]
        );
        assert_eq!(sample(3000, Some(800), None), [(1, 61.)]);
        assert!(sample(5000, None, None).is_empty());
    }
}
