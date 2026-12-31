//! NCT6683D, NCT6686D and NCT6687D. Linux hwmon/nct6683.c defines the EC
//! customer IDs, fan input enables and big-endian RPM pairs (#866, #976).
mod fans;
mod sensors;
mod startup;
use super::{MonitorIo, ProbeStatus, Readings};
use argus_core::hardware::BoardProbeFailure as Failure;
use sensors::Wiring;

const CUSTOMER: u16 = 0x602;
const FAN_INPUT: u16 = 0x1c0;
const FAN_RPM: u16 = 0x140;
const MSI_DR: u16 = 0x020d;

// Keep exact revisions from LibreHardwareMonitor's LpcIO, plus the
// original NCT6687D ID. A matching customer alone cannot identify a chip.
pub(super) fn model(id: u16) -> Option<&'static str> {
    match id {
        0xc732 => Some("NCT6683D"),
        0xd440 | 0xd441 => Some("NCT6686D"),
        0xd590 | 0xd592 => Some("NCT6687D"),
        _ => None,
    }
}

pub(super) struct Profile {
    pub name: &'static str,
    id: u16,
    customer: u16,
    inputs: startup::FanInputs,
    wiring: Option<sensors::Assignment>,
    fixed: sensors::FixedInputs,
}

// Same fan input and RPM layout across the firmware IDs supported by
// Linux nct6683. Voltage, temperature and control maps are not shared.
const ASROCK: [u16; 10] = [
    0x0e1b, 0x0e2c, 0x161f, 0x1621, 0x1631, 0x1633, 0x163d, 0x163e, 0x164a, 0x165f,
];
const MSI: [u16; 4] = [0x0200, 0x0201, 0x0207, MSI_DR];

/// Additional EC revisions with confirmed ASRock reports. These require
/// the stated board as well as an NCT6686D, unlike the generic Linux IDs.
fn dedicated_board(customer: u16) -> Option<&'static str> {
    match customer {
        0x1632 => Some("X670E Steel Legend"), // nct6687d #193
        0x162c => Some("W790 WS R2.0"),       // nct6687d ASRock_W790_WS_R2.conf
        _ => None,
    }
}

fn known_customer(id: u16) -> bool {
    MSI.contains(&id)
        || matches!(id, 0x0805 | 0x0a0e | 0x162b) // Intel, MiTAC, AMD
        || ASROCK.contains(&id)
}

/// EC port 1 requires the page key for each byte. Only page and index
/// are written. The data port is used exclusively for reads.
fn byte(io: &impl MonitorIo, reg: u16) -> Option<u8> {
    if !io.page(0xff) || !io.page((reg >> 8) as u8) {
        return None;
    }
    io.read(reg as u8)
}

fn word(io: &impl MonitorIo, reg: u16) -> Option<u16> {
    Some(u16::from_be_bytes([byte(io, reg)?, byte(io, reg + 1)?]))
}

pub(super) fn probe(
    id: u16,
    io: &impl MonitorIo,
    identity: impl FnOnce() -> Option<(String, String)>,
) -> Result<Profile, ProbeStatus> {
    let mut name = model(id).ok_or(ProbeStatus::failed(id, Failure::Firmware, None))?;
    let customer = word(io, CUSTOMER)
        .filter(|v| !matches!(v, 0 | 0xffff))
        .ok_or(ProbeStatus::failed(id, Failure::Read, None))?;
    let failure = |reason| ProbeStatus::failed(id, reason, Some(customer));
    let dedicated = !known_customer(customer);
    if dedicated && (!matches!(id, 0xd440 | 0xd441) || dedicated_board(customer).is_none()) {
        return Err(failure(Failure::Firmware));
    }
    let wiring =
        identity().and_then(|(vendor, product)| Wiring::lookup(id, customer, &vendor, &product));
    if dedicated && wiring.is_none() {
        return Err(failure(Failure::Firmware));
    }
    if matches!(id, 0xd590 | 0xd592) && customer == MSI_DR {
        name = "NCT6687D-R";
    }
    let inputs = startup::FanInputs::detect(io).ok_or_else(|| failure(Failure::Read))?;
    let fixed = if wiring.as_ref().is_none_or(sensors::Assignment::use_fixed) {
        sensors::FixedInputs::detect(io)
    } else {
        sensors::FixedInputs::default()
    };
    // A board may expose valid power and temperature inputs even when no
    // tachometers are enabled. Preserve the missing-fan report in that case.
    (inputs.enabled() != 0 || wiring.is_some() || !fixed.is_empty())
        .then_some(Profile {
            name,
            id,
            customer,
            inputs,
            wiring,
            fixed,
        })
        .ok_or_else(|| failure(Failure::NoInputs))
}

impl Profile {
    pub(super) fn failure(&self, reason: Failure) -> ProbeStatus {
        ProbeStatus::failed(self.id, reason, Some(self.customer))
    }

    pub(super) fn has_wiring(&self) -> bool {
        self.wiring.is_some()
    }

    pub(super) fn missing_fans(&self) -> Option<ProbeStatus> {
        (self.inputs.enabled() == 0).then(|| self.failure(Failure::NoInputs))
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        self.read_at(io, std::time::Instant::now)
    }

    fn read_at(
        &self,
        io: &impl MonitorIo,
        now: impl FnOnce() -> std::time::Instant,
    ) -> Option<Readings> {
        if word(io, CUSTOMER)? != self.customer {
            return None;
        }
        let enabled = self.inputs.refresh(io, now);
        let mut result = Readings::default();
        for (index, fan) in result.fans[..u16::BITS as usize].iter_mut().enumerate() {
            if enabled & (1 << index) != 0 {
                let rpm = word(io, FAN_RPM + 2 * index as u16)?;
                *fan = (rpm <= 20_000).then_some(f32::from(rpm));
            }
        }
        if let Some(wiring) = &self.wiring {
            wiring.read(io, &mut result);
        }
        if !self.fixed.is_empty() {
            self.fixed.read(io, &mut result);
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn probe(id: u16, io: &impl MonitorIo) -> Result<Profile, Failure> {
        super::probe(id, io, || None).map_err(|problem| problem.failure.unwrap())
    }

    #[derive(Default)]
    struct Ec {
        customer: Cell<u16>,
        page: Cell<Option<u8>>,
        index: Cell<Option<u8>>,
        failed: Cell<Option<u16>>,
        disabled: Cell<bool>,
        input_reads: Cell<usize>,
    }

    impl MonitorIo for Ec {
        fn page(&self, value: u8) -> bool {
            match self.page.replace(Some(value)) {
                None => assert_eq!(value, 0xff),
                Some(key) => assert_eq!(key, 0xff),
            }
            true
        }
        fn index(&self, value: u8) -> bool {
            assert!(self.index.replace(Some(value)).is_none());
            true
        }
        fn data(&self) -> Option<u8> {
            let reg = u16::from_be_bytes([self.page.take().unwrap(), self.index.take().unwrap()]);
            if (0x1c0..=0x1cf).contains(&reg) {
                self.input_reads.set(self.input_reads.get() + 1);
            }
            if self.failed.get() == Some(reg) {
                return None;
            }
            let id = self.customer.get().to_be_bytes();
            Some(match reg {
                0x602 => id[0],
                0x603 => id[1],
                0x1a0..=0x1bf => 0,
                0x1c0 | 0x1c2 | 0x1cf if !self.disabled.get() => 0x81,
                0x1c0..=0x1cf => 0x01,
                0x140 => 0x04,
                0x141 => 0xb0,
                0x144 | 0x145 => 0xff,
                0x15e => 0x03,
                0x15f => 0x84,
                _ => panic!("unexpected register {reg:#x}"),
            })
        }
        fn bank(&self, _: u8) -> bool {
            panic!("EC sampling wrote the data port")
        }
    }

    #[test]
    fn a_late_ec_can_enable_fans_without_a_second_lpc_probe() {
        use std::time::{Duration, Instant};
        let io = Ec::default();
        io.customer.set(MSI_DR);
        io.disabled.set(true);
        let chip = super::probe(0xd592, &io, || {
            Some(("MSI".into(), "MAG B650 TOMAHAWK WIFI (MS-7D75)".into()))
        })
        .unwrap();
        let start = Instant::now();
        let at = |secs| chip.read_at(&io, || start + Duration::from_secs(secs));
        assert_eq!(
            chip.missing_fans().unwrap().failure,
            Some(Failure::NoInputs)
        );
        io.disabled.set(false);
        assert!(at(29).unwrap().fans[0].is_none());
        assert_eq!(io.input_reads.get(), 16);
        io.customer.set(0x0200);
        assert!(at(30).is_none());
        assert_eq!(io.input_reads.get(), 16);
        io.customer.set(MSI_DR);
        // A read interrupting the final byte must not publish a partial mask.
        io.failed.set(Some(0x1cf));
        assert!(at(30).unwrap().fans[0].is_none());
        assert_eq!(io.input_reads.get(), 32);
        assert!(chip.missing_fans().is_some());
        io.failed.set(None);
        assert!(at(59).unwrap().fans[0].is_none());
        let values = at(60).unwrap();
        assert_eq!(values.fans[0], Some(1200.));
        assert_eq!(values.fans[15], Some(900.));
        assert!(chip.missing_fans().is_none());
        assert_eq!(
            chip.read_at(&io, || panic!("active EC has no retry clock"))
                .unwrap()
                .fans[15],
            Some(900.)
        );
        assert_eq!(io.input_reads.get(), 48);
    }

    #[test]
    fn a_disabled_input_table_has_a_finite_retry_budget() {
        use std::time::{Duration, Instant};
        let io = Ec::default();
        io.customer.set(MSI_DR);
        io.disabled.set(true);
        let chip = super::probe(0xd592, &io, || {
            Some(("MSI".into(), "MAG B650 TOMAHAWK WIFI (MS-7D75)".into()))
        })
        .unwrap();
        let start = Instant::now();
        for (secs, count) in [
            (1, 16),
            (30, 32),
            (60, 48),
            (90, 48),
            (119, 48),
            (120, 64),
            (900, 64),
        ] {
            assert!(
                chip.read_at(&io, || start + Duration::from_secs(secs))
                    .is_some()
            );
            assert_eq!(io.input_reads.get(), count);
            assert!(chip.missing_fans().is_some());
        }
    }

    #[test]
    fn msi_ec_uses_enabled_inputs_including_the_last_system_fan() {
        let io = Ec::default();
        for customer in [0x0200, 0x0201, 0x0207, 0x020d] {
            io.customer.set(customer);
            let chip = probe(0xd592, &io).unwrap();
            assert_eq!(
                chip.name,
                if customer == 0x020d {
                    "NCT6687D-R"
                } else {
                    "NCT6687D"
                }
            );
            assert_eq!(chip.inputs.enabled(), 0x8005);
            let readings = chip.read(&io).unwrap();
            assert_eq!(readings.fans[0], Some(1200.));
            assert_eq!(readings.fans[1], None);
            assert_eq!(readings.fans[2], None);
            assert_eq!(readings.fans[15], Some(900.));
        }
    }

    #[test]
    fn ec_model_comes_from_the_chip_and_firmware_must_be_known() {
        let io = Ec::default();
        for (id, name) in [
            (0xc732, "NCT6683D"),
            (0xd440, "NCT6686D"),
            (0xd441, "NCT6686D"),
            (0xd590, "NCT6687D"),
            (0xd592, "NCT6687D"),
        ] {
            for customer in [0x0805, 0x0a0e, 0x162b, 0x0e1b, 0x164a, 0x165f] {
                io.customer.set(customer);
                let chip = probe(id, &io).unwrap();
                assert_eq!(chip.name, name);
                assert_eq!(chip.read(&io).unwrap().fans[15], Some(900.));
            }
            io.customer.set(0x165e);
            assert_eq!(probe(id, &io).err(), Some(Failure::Firmware));
        }
        io.customer.set(MSI_DR);
        assert_eq!(probe(0xd441, &io).unwrap().name, "NCT6686D");
        assert_eq!(probe(0xd442, &io).err(), Some(Failure::Firmware));
    }

    #[test]
    fn unknown_customer_changed_device_and_short_reads_fail_closed() {
        let io = Ec::default();
        for (customer, reason, expected) in [
            (0, Failure::Read, None),
            (0xffff, Failure::Read, None),
            (0x0202, Failure::Firmware, Some(0x0202)),
        ] {
            io.customer.set(customer);
            let problem = super::probe(0xd592, &io, || unreachable!()).err().unwrap();
            assert_eq!(problem, ProbeStatus::failed(0xd592, reason, expected));
        }
        io.customer.set(0x020d);
        io.disabled.set(true);
        assert_eq!(
            super::probe(0xd592, &io, || None).err(),
            Some(ProbeStatus::failed(0xd592, Failure::NoInputs, Some(MSI_DR)))
        );
        io.disabled.set(false);
        io.failed.set(Some(0x1cf));
        assert_eq!(probe(0xd592, &io).err(), Some(Failure::Read));
        io.failed.set(None);
        let chip = probe(0xd592, &io).unwrap();
        io.failed.set(Some(0x141));
        assert!(chip.read(&io).is_none());
        io.failed.set(None);
        io.customer.set(0x0200);
        assert!(chip.read(&io).is_none());
    }
}
