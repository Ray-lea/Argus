//! Optional Haswell-EP TSOD extension. Keep the same slot and the same frame's
//! integer CLTT reading whenever the bus or the fractional result is unavailable.
use super::super::{Module, PciGuard};
use crate::platform::{
    dimm,
    locks::{Bus, BusLock},
};
use crate::sensors::guard::{self, Probe};
use argus_core::hardware::MemoryTemperature;
use std::time::Duration;

pub(in super::super) fn update(module: &Module, temperatures: &mut [MemoryTemperature]) {
    if !temperatures
        .iter()
        .any(|t| matches!(t.imc_location(), Some((_, 0..=1, _))))
        || !guard::admit(Probe::MemoryBus)
    {
        return;
    }
    // Match the chipset reader's lock order. The snapshot's PCI lock is gone.
    let Some(_bus) = BusLock::acquire(Bus::Smbus, Duration::from_millis(10)) else {
        return;
    };
    let Some(_pci) = PciGuard::acquire() else {
        return;
    };
    if guard::begin(Probe::MemoryBus) {
        refine(temperatures, |mc, ch, out| {
            module
                .call_once(b"ioctl_tsod_channel", &[mc.into(), ch.into()], out)
                .is_ok()
        });
    }
}

fn refine(
    temperatures: &mut [MemoryTemperature],
    mut read: impl FnMut(u8, u8, &mut [u64; 3]) -> bool,
) {
    // SMBus segment 0 covers only channels 0 and 1 on each controller.
    let mut channels = [[None; 2]; 2];
    for t in temperatures {
        let Some((mc, ch @ 0..=1, slot)) = t.imc_location() else {
            continue;
        };
        let words = channels[mc as usize][ch as usize].get_or_insert_with(|| {
            let mut words = [u64::MAX; 3];
            if read(mc, ch, &mut words) {
                words
            } else {
                [u64::MAX; 3]
            }
        });
        // DDR3 JC42.4 and TSE2004 share the ambient register format. The
        // controller returns MSB first in bits 15:8. Do not byte-swap again.
        if let Ok(raw) = u16::try_from(words[slot as usize])
            && let Some(sensor) = dimm::decode_ddr4_tsod(raw)
            && sensor.celsius.trunc() == t.celsius
        {
            t.celsius = sensor.celsius;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MemoryTemperature as Temp;

    #[test]
    fn updates_each_slot_in_place_once_per_channel() {
        let mut t = [
            Temp::from_imc(1, 1, 1, 50.),
            Temp::from_imc(0, 1, 0, 49.),
            Temp::from_imc(1, 1, 0, 48.),
            Temp::from_imc(0, 1, 1, 47.),
        ];
        let mut calls = 0;
        refine(&mut t, |mc, ch, out| {
            calls += 1;
            assert_eq!(ch, 1);
            *out = if mc == 0 {
                [0x4314, 0x42f4, u64::MAX]
            } else {
                [0x4308, 0x432c, u64::MAX]
            };
            true
        });
        assert_eq!(calls, 2);
        assert_eq!(t.map(|v| v.celsius), [50.75, 49.25, 48.5, 47.25]);
    }

    #[test]
    fn disagreement_or_unavailable_words_preserve_the_current_integer() {
        for raw in [0xffff, 0x10000, u64::MAX, 0x42f4, 0x1ff0, 0, 0x0550] {
            let mut t = [Temp::from_imc(0, 0, 0, 49.), Temp::from_imc(0, 0, 2, 47.)];
            refine(&mut t, |_, _, out| {
                *out = [raw, 0, 0x82f1];
                true
            });
            assert_eq!(t.map(|v| v.celsius), [49., 47.0625]);
        }
    }

    #[test]
    fn old_modules_and_unverified_channels_keep_the_baseline() {
        let mut calls = 0;
        let mut t = [
            Temp::from_imc(0, 0, 0, 49.),
            Temp::from_imc(0, 0, 1, 48.),
            Temp::from_imc(0, 2, 0, 47.),
            Temp {
                address: 0x18,
                celsius: 44.5,
            },
        ];
        refine(&mut t, |mc, ch, out| {
            assert_eq!((mc, ch), (0, 0));
            calls += 1;
            *out = [0x4318, 0x4308, 0];
            false
        });
        assert_eq!(calls, 1);
        assert_eq!(t.map(|v| v.celsius), [49., 48., 47., 44.5]);
    }
}
