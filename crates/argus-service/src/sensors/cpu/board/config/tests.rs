mod fintek;
mod restoration;
use super::*;

struct FakeConfig {
    id: u16,
    enabled: bool,
    base: u16,
    ldn: std::cell::Cell<u8>,
    options: std::cell::Cell<u8>,
    fail_options_read: bool,
    last_port: std::cell::Cell<u8>,
}
impl ConfigIo for FakeConfig {
    fn read(&self, register: u8) -> Option<u8> {
        match register {
            7 => Some(self.ldn.get()),
            0x30 if self.ldn.get() == 0x0b => Some(u8::from(self.enabled)),
            0x1c | 0x24 | 0x27 | 0x2a | 0x2c if self.ldn.get() == 0x0b => Some(0),
            0x28 if !self.fail_options_read => Some(self.options.get()),
            _ => None,
        }
    }
    fn write(&self, register: u8, value: u8) -> bool {
        match register {
            7 => self.ldn.set(value),
            0x28 => self.options.set(value),
            _ => panic!("unexpected config write"),
        }
        true
    }
    fn port(&self, port: u16, value: u8) -> bool {
        assert_eq!(port, 0x2e);
        assert!(matches!(value, 0x87 | 0xaa));
        self.last_port.set(value);
        true
    }
    fn word(&self, register: u8) -> Option<u16> {
        match register {
            0x20 => Some(self.id),
            0x60 if self.ldn.get() == 0x0b => Some(self.base),
            _ => None,
        }
    }
    fn find_bars(&self) -> bool {
        true
    }
}

/// An ITE chip that records every port and configuration write. It
/// answers in configuration space only in configuration mode, which the
/// four-byte key opens and register 2 closes.
#[derive(Default)]
struct IteConfig {
    id: u16,
    fail_mux: bool,
    configuring: std::cell::Cell<bool>,
    key: std::cell::Cell<u8>,
    ldn: std::cell::Cell<u8>,
    log: std::cell::RefCell<Vec<(&'static str, u8, u8)>>,
}
impl IteConfig {
    fn new(id: u16, configuring: bool) -> Self {
        let io = Self {
            id,
            ..Self::default()
        };
        io.configuring.set(configuring);
        io.ldn.set(2);
        io
    }
}
impl ConfigIo for IteConfig {
    fn read(&self, register: u8) -> Option<u8> {
        if !self.configuring.get() {
            return Some(0xff);
        }
        match register {
            7 => Some(self.ldn.get()),
            0x30 => Some(1),
            0x22 if !self.fail_mux => Some(8),
            0x25..=0x2a | 0x2c | 0x2d | 0xd3 if self.ldn.get() == 7 && !self.fail_mux => Some(0),
            _ => None,
        }
    }
    fn write(&self, register: u8, value: u8) -> bool {
        if self.configuring.get() {
            match (register, value) {
                (7, _) => self.ldn.set(value),
                (2, 2) => self.configuring.set(false),
                _ => {}
            }
        }
        self.log.borrow_mut().push(("config", register, value));
        true
    }
    fn port(&self, port: u16, value: u8) -> bool {
        self.log.borrow_mut().push(("port", port as u8, value));
        self.key.set(self.key.get() + 1);
        if self.key.get().is_multiple_of(4) {
            self.configuring.set(true);
        }
        true
    }
    fn word(&self, register: u8) -> Option<u16> {
        Some(match (self.configuring.get(), register) {
            (true, 0x20) => self.id,
            (true, 0x60) => 0x290,
            _ => 0xffff,
        })
    }
    fn find_bars(&self) -> bool {
        true
    }
}

#[test]
fn ite_restores_the_original_logical_device_even_if_gpio_reads_fail() {
    for (id, name) in [
        (0x8603, "IT8603E"),
        (0x8606, "IT8606E"),
        (0x8607, "IT8607E"),
        (0x8613, "IT8613E"),
        (0x8620, "IT8620E"),
        (0x8622, "IT8622E"),
        (0x8625, "IT8625E"),
        (0x8628, "IT8628E"),
        (0x8655, "IT8655E"),
        (0x8665, "IT8665E"),
        (0x8686, "IT8686E"),
        (0x8688, "IT8688E"),
        (0x8705, "IT8705F"),
        (0x8712, "IT8712F"),
        (0x8716, "IT8716F"),
        (0x8718, "IT8718F"),
        (0x8720, "IT8720F"),
        (0x8721, "IT8721F"),
        (0x8781, "IT8781F"),
        (0x8782, "IT8782F"),
        (0x8783, "IT8783E/F"),
        (0x8785, "IT8785E"),
        (0x8732, "IT8732F"),
        (0x8771, "IT8771E"),
        (0x8772, "IT8772E"),
        (0x8786, "IT8786E"),
    ] {
        for attached in [false, true] {
            for fail in [false, true] {
                let mut io = IteConfig::new(id, attached);
                io.fail_mux = fail;
                let mut unknown = None;
                let chip = ite_session(&io, 0x2e, &mut unknown);
                assert_eq!(
                    chip.map(|(base, p)| (base, p.name)),
                    (!fail).then_some((0x290, name))
                );
                assert_eq!(unknown, None);
                assert_eq!(io.ldn.get(), 2);
                assert_eq!(io.configuring.get(), attached);
                assert_eq!(io.key.get(), if attached { 0 } else { 4 });
                // IT8705F has no fan mux on device 7. An unreadable
                // IT8712F revision must stop before that device is selected.
                let uses_gpio = id != 0x8705 && !(id == 0x8712 && fail);
                assert_eq!(io.log.borrow().contains(&("config", 7, 7)), uses_gpio);
            }
        }
    }
}

#[test]
fn an_ite_chip_left_in_configuration_mode_gets_no_key_and_stays_in_it() {
    // IT8792E/IT8795E, IT8790E and early IT87952E, then a supported chip.
    for (id, found) in [
        (0x8733, None),
        (0x8790, None),
        (0x8695, None),
        (0x8728, Some((0x290, "IT8728F"))),
        (0x8696, Some((0x290, "IT8696E"))),
    ] {
        let io = IteConfig::new(id, true);
        let mut unknown = None;
        assert_eq!(
            ite_session(&io, 0x4e, &mut unknown).map(|(base, chip)| (base, chip.name)),
            found
        );
        assert_eq!(unknown, found.is_none().then_some(id));
        let log = io.log.borrow();
        assert!(log.iter().all(|(kind, ..)| *kind == "config"), "{log:?}");
        assert!(!log.contains(&("config", 2, 2)));
        assert!(io.configuring.get());
        assert_eq!(io.ldn.get(), 2);
    }
}

#[test]
fn a_second_ite_chip_is_only_read_if_it_answers_without_a_key() {
    // Read, at the address of the main chip, and with unreadable pins.
    for (primary, fail_mux, found) in [
        (0xa40, false, Some((0x290, "IT87952E"))),
        (0x290, false, None),
        (0xa40, true, None),
    ] {
        let mut io = IteConfig::new(0x8695, true);
        io.fail_mux = fail_mux;
        let chip = companion::ite_session(&io, primary);
        assert_eq!(chip.map(|(base, chip)| (base, chip.name)), found);
        assert!(io.log.borrow().iter().all(|(_, reg, _)| *reg == 7));
        assert_eq!(io.ldn.get(), 2);
        assert!(io.configuring.get());
    }
    // A single chip, one another program closed, an IT8883 bridge, an IT8792E.
    for (id, configuring) in [
        (0xffff, false),
        (0x8695, false),
        (0x8883, true),
        (0x8733, true),
    ] {
        let io = IteConfig::new(id, configuring);
        assert!(companion::ite_session(&io, 0xa40).is_none());
        assert!(io.log.borrow().is_empty());
    }
}

#[test]
fn an_ite_chip_out_of_configuration_mode_is_keyed_and_left_again() {
    for id in [0x8728, 0x8621] {
        let io = IteConfig::new(id, false);
        let mut unknown = None;
        let found = ite_session(&io, 0x2e, &mut unknown);
        assert_eq!(unknown, (id != 0x8728).then_some(id));
        assert_eq!(
            found.map(|(base, chip)| (base, chip.name)),
            (id == 0x8728).then_some((0x290, "IT8728F"))
        );
        let log = io.log.borrow();
        assert_eq!(
            log[..4],
            [0x87, 0x01, 0x55, 0x55].map(|v| ("port", 0x2e, v))
        );
        assert_eq!(log.last(), Some(&("config", 2, 2)));
        assert!(!io.configuring.get());
        assert_eq!(io.ldn.get(), 2);
    }
    // Nothing answers before or after the key.
    let io = IteConfig::new(0xffff, false);
    let mut unknown = None;
    assert!(ite_session(&io, 0x2e, &mut unknown).is_none());
    assert_eq!(unknown, None, "an empty bus is no chip");
    assert!(!answered(0xffff) && !answered(0) && answered(0xd592));
    assert!(!left_in_configuration(&io));
}

#[test]
fn only_ite_ids_count_as_left_in_configuration_mode() {
    for id in [0x8733, 0x8790, 0x8695, 0x8728, 0x8620] {
        assert!(ite_id(id), "{id:#x}");
    }
    for id in [0xffff, 0x0000, 0xd802, 0xc803] {
        assert!(!ite_id(id), "{id:#x}");
    }
}

#[test]
fn ite_sessions_use_its_own_keys_and_restore_the_logical_device() {
    for (port, last) in [(0x2e, 0x55), (0x4e, 0xaa)] {
        let io = IteConfig::new(0x8728, false);
        {
            let config = Config::enter(&io, port, Vendor::Ite).unwrap();
            assert!(io.write(0x07, 0x04));
            drop(config);
        }
        assert_eq!(io.ldn.get(), 2);
        let log = io.log.borrow();
        let key = [0x87, 0x01, 0x55, last].map(|v| ("port", port as u8, v));
        assert_eq!(log[..4], key);
        assert_eq!(io.key.get(), 4);
        // Restored and left through register 2, never the Nuvoton exit key.
        assert_eq!(log[log.len() - 2..], [("config", 7, 2), ("config", 2, 2)]);
        if port == 0x2e {
            assert!(!log.contains(&("port", 0x2e, 0xaa)));
        }
    }
}

#[test]
fn restores_monitor_access_latch_and_logical_device_on_success_and_failure() {
    for (fail_setup, fail_read) in [(false, false), (true, false), (false, true)] {
        let io = FakeConfig {
            id: 0xd802,
            enabled: true,
            base: 0x290,
            ldn: 4.into(),
            options: 0xb5.into(),
            fail_options_read: fail_setup,
            last_port: 0.into(),
        };
        let result = with_monitor_access(&io, 0x2e, || {
            assert!(!fail_setup);
            assert_eq!(io.options.get(), 0xa5);
            assert_eq!(io.last_port.get(), 0xaa);
            (!fail_read).then_some(())
        });
        assert_eq!(matches!(result, Err(SampleError::Setup)), fail_setup);
        assert_eq!(matches!(result, Err(SampleError::Read)), fail_read);
        assert_eq!(io.ldn.get(), 4);
        assert_eq!(io.options.get(), 0xb5);
        assert_eq!(io.last_port.get(), 0xaa);
    }
}

#[test]
fn winbond_checks_activation_and_address_without_a_latch_or_an_ite_key() {
    for id in [0x8852, 0x8861, 0xa021, 0xa230, 0xb072, 0xa513, 0xb350] {
        for (enabled, base) in [(false, 0x290), (true, 0x290), (true, 0x295), (true, 0xcf8)] {
            let io = FakeConfig {
                id,
                enabled,
                base,
                ldn: 6.into(),
                options: 0xd5.into(),
                fail_options_read: true,
                last_port: 0.into(),
            };
            let mut unknown = None;
            let detection = shared_session(&io, 0x2e, &mut unknown);
            if enabled && base == 0x290 {
                assert!(matches!(detection,Detection::Winbond(0x290, p) if p.id==id));
            } else {
                assert!(matches!(detection, Detection::Skip));
            }
            assert_eq!(unknown, None);
            assert_eq!(io.ldn.get(), 6);
            assert_eq!(io.options.get(), 0xd5);
            assert_eq!(io.last_port.get(), 0xaa);
        }
    }
}

#[test]
fn banked_monitors_require_activation_and_a_readable_mapping_latch() {
    for id in [0xc560, 0xd423, 0xd42a, 0xd802, 0xd806] {
        let io = FakeConfig {
            id,
            enabled: false,
            base: 0x290,
            ldn: 4.into(),
            options: 0xff.into(),
            fail_options_read: false,
            last_port: 0.into(),
        };
        assert!(matches!(
            shared_session(&io, 0x2e, &mut None),
            Detection::Skip
        ));
        assert_eq!(io.ldn.get(), 4);
        let io = FakeConfig {
            enabled: true,
            ..io
        };
        let result = with_monitor_access::<()>(&io, 0x2e, || panic!("invalid latch"));
        assert!(matches!(result, Err(SampleError::Setup)));
        assert_eq!(io.ldn.get(), 4);
        assert_eq!(io.options.get(), 0xff);
    }
}

#[test]
fn early_nuvoton_checks_the_monitor_and_leaves_the_latch_alone() {
    for id in [0xb470, 0xc330, 0xc450] {
        for (enabled, base) in [(false, 0x290), (true, 0x290), (true, 0xcf8)] {
            let io = FakeConfig {
                id,
                enabled,
                base,
                ldn: 4.into(),
                options: 0xb5.into(),
                fail_options_read: true,
                last_port: 0.into(),
            };
            let mut unknown = None;
            let probe = shared_session(&io, 0x2e, &mut unknown);
            if enabled && base == 0x290 {
                assert!(matches!(probe, Detection::Banked(0x290, chip) if !chip.uses_latch()));
            } else {
                assert!(matches!(probe, Detection::Skip));
            }
            assert!(unknown.is_none());
            assert_eq!(io.ldn.get(), 4);
            assert_eq!(io.options.get(), 0xb5);
            assert_eq!(io.last_port.get(), 0xaa);
        }
    }
}

#[test]
fn ec_detection_checks_activation_and_restores_the_selected_device_without_unlocking() {
    for (id, enabled, base) in [
        (0xc732, true, 0xa20),
        (0xc733, true, 0xa20),
        (0xd440, true, 0xa20),
        (0xd441, true, 0xa20),
        (0xd442, true, 0xa20),
        (0xd441, false, 0xa20),
        (0xc732, true, 0xcf8),
        (0xd590, true, 0xa20),
        (0xd592, true, 0xa20),
        (0xd592, false, 0xa20),
        (0xd592, true, 0xcf8),
        (0xd592, true, 0xa23),
        (0xd593, true, 0xa20),
    ] {
        let io = FakeConfig {
            id,
            enabled,
            base,
            ldn: 4.into(),
            options: 0xb5.into(),
            fail_options_read: true,
            last_port: 0.into(),
        };
        let mut unknown = None;
        let probe = shared_session(&io, 0x2e, &mut unknown);
        match (id, enabled, base) {
            (0xc733 | 0xd442 | 0xd593, _, _) => {
                assert!(matches!(probe, Detection::TryIte));
                assert_eq!(unknown, Some(id));
            }
            (_, true, 0xa20) => {
                assert!(matches!(probe, Detection::Ec(0xa20, chip) if chip == id))
            }
            _ => assert!(matches!(probe, Detection::Skip)),
        }
        assert_eq!(io.ldn.get(), 4);
        assert_eq!(io.options.get(), 0xb5);
        assert_eq!(io.last_port.get(), 0xaa);
    }
}
