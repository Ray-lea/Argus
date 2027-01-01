use std::time::Instant;

use argus_core::hardware::{CcdTemperature, CpuSensorSource, CpuSensors};

use super::{AMD_READING_MAX_AGE, Identity, amd_temperature, ccd_profile, ccd_temperature, valid};
use crate::sensors::COUNTER_GAP;

const TCTL: u32 = 0x59800;

/// Consecutive failed reads (PCI bus timeout or invalid value) after which the
/// last valid value is still shown once it is older than `AMD_READING_MAX_AGE`.
/// At fast cadences that window already covers a miss. The tray and minimized
/// cadence is 5 s by default and up to 30 s (`MAX_SENSOR_POLL`), where every
/// previous value is older than that, so without this each bus contention
/// with another monitor left the whole sample without a temperature.
const HELD_MISSES: u8 = 1;

#[derive(Clone, Copy, Default)]
struct Reading {
    last: Option<(Instant, f32)>,
    misses: u8,
}

impl Reading {
    fn update(&mut self, now: Instant, celsius: Option<f32>) -> Option<f32> {
        match celsius {
            Some(value) => {
                self.last = Some((now, value));
                self.misses = 0;
            }
            None => {
                self.misses = self.misses.saturating_add(1);
                // COUNTER_GAP is one missed request at the slowest host cadence
                // (`MAX_SENSOR_POLL`) plus jitter, so a held value never dates
                // from before sleep or a stalled poll.
                self.last = self.last.filter(|(at, _)| {
                    let age = now.duration_since(*at);
                    age < AMD_READING_MAX_AGE || (self.misses <= HELD_MISSES && age < COUNTER_GAP)
                });
            }
        }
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
        frame.held_control = control.is_none() && frame.control_celsius.is_some();
        frame.package_celsius = frame
            .control_celsius
            .and_then(|v| valid((v - self.tctl_offset) as f64, -20.0, 125.0));
        frame.package_source = frame.package_celsius.map(|_| CpuSensorSource::Smn);
        for (index, ccd) in self.ccds.iter_mut().enumerate() {
            let index = index as u8;
            let register = TCTL + self.ccd_offset + u32::from(index) * 4;
            let fresh = read(register).and_then(ccd_temperature);
            if let Some(celsius) = ccd.update(now, fresh) {
                frame.held_ccd |= fresh.is_none();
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
        let mut frame = CpuSensors::default();
        temperatures.sample(
            &mut frame,
            start + Duration::from_millis(3400),
            |register| (register == TCTL).then_some(480 << 21),
        );
        assert_eq!(frame.package_celsius, Some(60.));
        assert_eq!(frame.package_source, Some(CpuSensorSource::Smn));
        let mut missing = CpuSensors::default();
        temperatures.sample(&mut missing, start + Duration::from_millis(3500), |_| None);
        assert_eq!(missing.package_celsius, Some(60.));
        assert_eq!(missing.package_source, Some(CpuSensorSource::Smn));
    }

    #[test]
    fn one_missed_sample_at_the_tray_cadence_keeps_the_package_temperature() {
        let mut temperatures = Temperatures::new(RAPHAEL, 0.);
        let start = Instant::now();
        let mut sample = |seconds, raw: Option<u32>| {
            let mut frame = CpuSensors::default();
            temperatures.sample(
                &mut frame,
                start + Duration::from_secs(seconds),
                |register| {
                    if register == TCTL { raw } else { None }
                },
            );
            frame.package_celsius
        };
        // 1 s window cadence: unchanged, consecutive misses expire at 3 s.
        assert_eq!(sample(0, Some(480 << 21)), Some(60.));
        assert_eq!(sample(1, None), Some(60.));
        assert_eq!(sample(2, None), Some(60.));
        assert_eq!(sample(3, None), None);
        // 5 s tray cadence: a single miss keeps the last value, a second
        // consecutive miss expires it, and a valid read restarts the count.
        assert_eq!(sample(10, Some(480 << 21)), Some(60.));
        assert_eq!(sample(15, None), Some(60.));
        assert_eq!(sample(20, Some(512 << 21)), Some(64.));
        assert_eq!(sample(25, None), Some(64.));
        assert_eq!(sample(30, None), None);
        assert_eq!(sample(35, Some(400 << 21)), Some(50.));
        // 30 s minimized cadence: one miss is still held.
        assert_eq!(sample(65, None), Some(50.));
        assert_eq!(sample(95, Some(480 << 21)), Some(60.));
        // Nothing survives a gap past COUNTER_GAP, such as sleep.
        assert_eq!(sample(95 + COUNTER_GAP.as_secs(), None), None);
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
