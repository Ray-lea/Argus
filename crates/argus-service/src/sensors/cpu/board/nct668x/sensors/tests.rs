mod asrock;
mod fixed;
mod inputs;
mod msi;
use super::*;
use crate::sensors::cpu::board::nct668x;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

const MSI_NAME: &str = "Micro-Star International Co., Ltd.";
const B650E: &str = "B650E GAMING WIFI (MS-7E97)";

struct Ec {
    customer: u16,
    data: [u8; 0x854],
    page: Cell<Option<u8>>,
    index: Cell<Option<u16>>,
    fail: Option<u16>,
    reads: RefCell<Vec<u16>>,
}

impl Ec {
    fn new(customer: u16) -> Self {
        Self {
            customer,
            data: [0; 0x854],
            page: Cell::new(None),
            index: Cell::new(None),
            fail: None,
            reads: RefCell::default(),
        }
    }

    fn probe(&self, id: u16, vendor: &str, product: &str) -> nct668x::Profile {
        nct668x::probe(id, self, || Some((vendor.into(), product.into()))).unwrap()
    }
}

impl MonitorIo for Ec {
    fn page(&self, v: u8) -> bool {
        assert!(self.index.get().is_none());
        match self.page.replace(Some(v)) {
            None => assert_eq!(v, 0xff),
            Some(key) => assert_eq!(key, 0xff),
        }
        true
    }

    fn index(&self, v: u8) -> bool {
        let reg = u16::from_be_bytes([self.page.take().unwrap(), v]);
        assert!(self.index.replace(Some(reg)).is_none());
        true
    }

    fn bank(&self, _: u8) -> bool {
        panic!("EC data port must never be written")
    }

    fn data(&self) -> Option<u8> {
        let reg = self.index.take().unwrap();
        self.reads.borrow_mut().push(reg);
        if self.fail == Some(reg) {
            return None;
        }
        Some(match reg {
            0x602 => self.customer.to_be_bytes()[0],
            0x603 => self.customer.to_be_bytes()[1],
            0x100..=0x15f | 0x1a0..=0x1cf | 0x852..=0x853 => self.data[usize::from(reg)],
            _ => panic!("unexpected EC read {reg:#x}"),
        })
    }
}

fn value(metrics: &[BoardMetric], kind: Kind) -> Option<f32> {
    metrics.iter().find(|m| m.kind == kind).map(|m| m.value)
}

fn check(metrics: &[BoardMetric], expected: [Option<f32>; 8]) {
    for (kind, v) in [
        Kind::Plus12Volts,
        Kind::Plus5Volts,
        Kind::Plus3v3Volts,
        Kind::Standby3v3Volts,
        Kind::BatteryVolts,
        Kind::MotherboardCelsius,
        Kind::VrmCelsius,
        Kind::ChipsetCelsius,
    ]
    .into_iter()
    .zip(expected)
    {
        assert_eq!(value(metrics, kind), v, "{kind:?}");
    }
}

#[test]
fn the_ec_catalog_is_exact_and_requires_the_corresponding_firmware() {
    let mut names = HashSet::new();
    for g in serde_json::from_str::<Vec<Group<'_>>>(BOARDS).unwrap() {
        assert!(!g.models.is_empty() && !g._source.is_empty());
        if g.profile.uses_connectors() {
            let map = g.asrock.as_ref().unwrap();
            assert!(map.valid(g.profile));
            assert!(g.headers.is_none());
            assert!((1..=16).contains(&g.connectors.len()));
            let mut names = HashSet::new();
            for name in g.connectors.iter().flatten() {
                assert!(names.insert(name));
                assert!(
                    name.len() <= 16
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
                );
            }
            let refs = g._source.strip_prefix("ASRock:").unwrap();
            assert_eq!(refs.split(',').count(), g.models.len());
        } else {
            assert!(g.connectors.is_empty());
        }
        for name in g.models {
            assert!(!name.is_empty() && name == name.trim());
            assert!(names.insert(name.to_ascii_uppercase()));
            let (id, customer, vendor) = if g.profile == Wiring::Msi {
                (0xd592, 0x020d, MSI_NAME)
            } else if g.profile == Wiring::B550Taichi {
                (0xc732, 0x0e2c, "ASRock")
            } else if g.profile == Wiring::Z590Taichi {
                (0xd441, 0x1621, "ASRock")
            } else {
                (0xd441, 0x164a, "ASRock")
            };
            assert_eq!(
                Wiring::lookup(id, customer, vendor, name).map(|row| row.profile),
                Some(g.profile)
            );
            assert_eq!(Wiring::lookup(id, 0x0805, vendor, name), None);
            let other = if id == 0xc732 { 0xd441 } else { 0xc732 };
            assert_eq!(Wiring::lookup(other, customer, vendor, name), None);
        }
    }
    assert_eq!(names.len(), 143);
    assert!(Wiring::lookup(0xd592, 0x0201, "MSI", &B650E.to_lowercase()).is_some());
    assert!(Wiring::lookup(0xd592, 0x0201, MSI_NAME, "Other model (MS-7E97)").is_none());
    assert!(Wiring::lookup(0xd592, 0x0201, MSI_NAME, "B650E GAMING WIFI (MS-7E98)").is_none());
    assert!(Wiring::lookup(0xd592, 0x0201, "ASRock", B650E).is_none());
    assert!(Wiring::lookup(0xd592, 0x164a, MSI_NAME, B650E).is_none());
}

fn b650e_report() -> Ec {
    // LibreHardwareMonitor #2668. SYS_FAN1 is at 0x15e even on this B650E.
    let mut io = Ec::new(0x020d);
    io.data[0x1a1..=0x1a6].copy_from_slice(&[0x82, 0x89, 0x8c, 0x80, 0x80, 0x00]);
    io.data[0x1b0..=0x1b4].copy_from_slice(&[0xe6, 0xe7, 0xe8, 0xe9, 0xea]);
    io.data[0x1b8..=0x1be].copy_from_slice(&[0x60, 0x61, 0x62, 0x61, 0x62, 0x63, 0x64]);
    io.data[0x102..=0x107].copy_from_slice(&[0x22, 0x00, 0x22, 0x80, 0x24, 0x00]);
    io.data[0x120..=0x129]
        .copy_from_slice(&[0x3f, 0x80, 0x3f, 0x00, 0x40, 0x00, 0x23, 0x40, 0x44, 0x20]);
    io.data[0x130..=0x13d].copy_from_slice(&[
        0xd1, 0xc0, 0xcf, 0xc0, 0xcf, 0xc0, 0xcf, 0xc0, 0xcf, 0xc0, 0x7f, 0xc0, 0xc1, 0x40,
    ]);
    io.data[0x1c0..=0x1c3].copy_from_slice(&[0xa1, 0xa3, 0xab, 0xad]);
    io.data[0x1c4..=0x1cb].fill(0x20);
    io.data[0x1cc..=0x1cf].fill(0xb8);
    io.data[0x140..=0x141].copy_from_slice(&[0x01, 0x75]);
    io.data[0x15e..=0x15f].copy_from_slice(&[0x03, 0x2e]);
    io
}

#[test]
fn b650e_keeps_late_fans_and_uses_the_voltage_fraction() {
    let io = b650e_report();
    let profile = io.probe(0xd592, MSI_NAME, B650E);
    io.reads.borrow_mut().clear();
    let frame = profile.read(&io).unwrap();
    assert_eq!(frame.fans[0], Some(373.));
    assert_eq!(frame.fans[4..12], [None; 8]);
    assert_eq!(frame.fans[15], Some(814.));
    assert_eq!(frame.headers[15], Some("SYS_FAN1"));
    assert_eq!(frame.headers[2], None);
    assert_eq!(frame.headers[11], None);
    check(
        &frame.metrics,
        [12.192, 5.04, 3.356, 3.324, 3.092, 34., 34.5, 36.].map(Some),
    );
    assert_eq!(value(&frame.metrics, Kind::AvsbVolts), Some(3.324));
    assert_eq!(value(&frame.metrics, Kind::SocVolts), Some(1.024));
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(1.090));
    assert_eq!(value(&frame.metrics, Kind::VddioVolts), None);
    // Customer, eight enabled fans and eleven selector/word combinations.
    assert_eq!(io.reads.borrow().len(), 2 + 8 * 2 + 11 * 3);
    assert!(!io.reads.borrow().contains(&0x126));
    assert!(!io.reads.borrow().contains(&0x148));
}

#[test]
fn two_firmware_generations_keep_their_own_fan_slots() {
    // LHM #1306, MEG Z690 UNIFY.
    let mut io = b650e_report();
    io.customer = 0x0200;
    io.data[0x1c0..=0x1c9]
        .copy_from_slice(&[0xa1, 0xa3, 0xab, 0xad, 0xaf, 0xb1, 0xb3, 0xa6, 0xa7, 0xa9]);
    io.data[0x1ca..=0x1cf].fill(0x20);
    io.data[0x140..=0x14f].copy_from_slice(&[
        2, 0xaa, 12, 12, 4, 0x75, 3, 2, 2, 0x3e, 0x13, 0xf2, 2, 0x2f, 3, 10,
    ]);
    io.data[0x1a1..=0x1a3].copy_from_slice(&[2, 9, 0x31]);
    io.data[0x1a4..=0x1a6].copy_from_slice(&[0x0a, 0x0b, 0x0c]);
    io.data[0x1b2..=0x1b4].copy_from_slice(&[0x69, 0x69, 0x6a]);
    io.data[0x1b8..=0x1bc].copy_from_slice(&[0x60, 0x00, 0x00, 0x61, 0x62]);
    io.data[0x108..=0x10d].copy_from_slice(&[0x26, 0x00, 0x1f, 0x00, 0xd8, 0x00]);
    io.data[0x124..=0x129].copy_from_slice(&[0x34, 0x80, 0x34, 0xe0, 0x2a, 0x80]);
    io.data[0x138..=0x139].copy_from_slice(&[0xd0, 0x80]);
    io.data[0x102..=0x107].copy_from_slice(&[40, 128, 45, 128, 67, 0]);
    io.data[0x1b0..=0x1b1].copy_from_slice(&[0x66, 0x67]);
    io.data[0x120..=0x123].copy_from_slice(&[0x3f, 0x20, 0x3f, 0]);
    io.data[0x130..=0x131].copy_from_slice(&[0xd0, 0]);
    io.data[0x136..=0x137].copy_from_slice(&[0xd0, 0x80]);
    io.data[0x13c..=0x13d].copy_from_slice(&[0xc4, 0x80]);
    let chip = io.probe(0xd592, MSI_NAME, "MEG Z690 UNIFY (MS-7D28)");
    let frame = chip.read(&io).unwrap();
    assert_eq!(frame.fans[1], Some(3084.));
    assert_eq!(frame.fans[2], Some(1141.));
    assert_eq!(frame.headers[2], Some("SYS_FAN1"));
    assert_eq!(value(&frame.metrics, Kind::CpuSocketCelsius), Some(38.));
    assert_eq!(value(&frame.metrics, Kind::Probe1Celsius), Some(31.));
    assert_eq!(value(&frame.metrics, Kind::Probe2Celsius), None);
    assert_eq!(value(&frame.metrics, Kind::ChipsetBCelsius), None);
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(0.840));
    assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.360));
    assert_eq!(value(&frame.metrics, Kind::AvsbVolts), Some(3.336));
    assert_eq!(frame.headers[15], None);
    assert_eq!(frame.fans[15], None);
    check(
        &frame.metrics,
        [12.12, 5.04, 3.328, 3.336, 3.144, 40.5, 45.5, 67.].map(Some),
    );

    // LHM #2418, MEG X870E GODLIKE X EDITION: system fans at 0x152..0x15e.
    let mut io = b650e_report();
    io.data[0x1c9..=0x1cf].fill(0xb8);
    io.data[0x152..=0x15f]
        .copy_from_slice(&[2, 0xf8, 3, 0x7f, 3, 13, 3, 0x79, 3, 0x10, 3, 0xc0, 2, 0xf5]);
    io.data[0x1a3] = 0xb8;
    io.data[0x1a4..=0x1a6].copy_from_slice(&[0x80, 0xb9, 0x0b]);
    io.data[0x108..=0x10d].copy_from_slice(&[0x00, 0x00, 0x32, 0x00, 0xd8, 0x00]);
    io.data[0x124..=0x129].copy_from_slice(&[0x4b, 0x60, 0x2a, 0xc0, 0x45, 0xe0]);
    io.data[0x138..=0x139].copy_from_slice(&[0xd2, 0x00]);
    io.data[0x102..=0x107].copy_from_slice(&[35, 0, 45, 128, 52, 0]);
    io.data[0x120..=0x123].copy_from_slice(&[0x3e, 0xa0, 0x3e, 0xe0]);
    io.data[0x130..=0x131].copy_from_slice(&[0xce, 0]);
    io.data[0x136..=0x137].copy_from_slice(&[0xd2, 0]);
    io.data[0x13c..=0x13d].fill(0);
    let chip = io.probe(0xd592, MSI_NAME, "MEG X870E GODLIKE X EDITION (MS-7E48)");
    let frame = chip.read(&io).unwrap();
    assert_eq!(frame.fans[9], Some(760.));
    assert_eq!(frame.fans[15], Some(757.));
    assert_eq!(frame.headers[9], Some("SYS_FAN7"));
    assert_eq!(value(&frame.metrics, Kind::ChipsetBCelsius), Some(50.));
    assert_eq!(value(&frame.metrics, Kind::CpuSocketCelsius), None);
    assert_eq!(value(&frame.metrics, Kind::Probe1Celsius), None);
    assert_eq!(value(&frame.metrics, Kind::Probe2Celsius), None);
    assert_eq!(value(&frame.metrics, Kind::SocVolts), Some(1.206));
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(1.118));
    assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.368));
    assert_eq!(frame.headers[15], Some("SYS_FAN1"));
    check(
        &frame.metrics,
        [
            Some(12.024),
            Some(5.03),
            Some(3.296),
            Some(3.36),
            None,
            Some(35.),
            Some(45.5),
            Some(52.),
        ],
    );
}

#[test]
fn extra_tachometer_is_a_counter_exclusive_to_the_z790_godlike_max() {
    let name = "MEG Z790 GODLIKE MAX (MS-7D85)";
    let mut io = b650e_report();
    io.customer = 0x0200;
    let chip = io.probe(0xd592, MSI_NAME, name);
    let mut seen = 0;
    for (raw, rpm, shown) in [
        (0xfff8u16, Some(0.), false),
        (0x1503, Some(2000.), true),
        (0xffff, None, false),
        (0, None, false),
        (0x0001, None, false),
        (0xfff8, Some(0.), true),
    ] {
        io.data[0x852..=0x853].copy_from_slice(&raw.to_be_bytes());
        let sample = chip.read(&io).unwrap();
        assert_eq!(sample.headers[8], Some("PUMP_FAN2"));
        assert_eq!(sample.headers[9], Some("JAF_1"));
        assert_eq!(sample.fans[16], rpm);
        let mut sensors = argus_core::hardware::CpuSensors::default();
        sample.publish(&mut sensors, &mut seen, 0);
        let fan = sensors.board_fans.iter().find(|f| f.channel == 16);
        assert_eq!(fan.is_some(), shown);
        if let Some(fan) = fan {
            assert_eq!(fan.header_name(), Some("SYS_FAN7"));
            assert_eq!(Some(fan.rpm), rpm);
        }
    }
    io.fail = Some(0x853);
    let sample = chip.read(&io).unwrap();
    assert_eq!(sample.fans[16], None);
    assert_eq!(sample.fans[0], Some(373.));

    for (customer, product) in [
        (0x0200, "MEG Z790 GODLIKE (MS-7D85)"),
        (0x0200, "MEG Z690 UNIFY (MS-7D28)"),
        (0x020d, name),
        (0x020d, "MEG Z890 GODLIKE (MS-7E21)"),
    ] {
        io.customer = customer;
        let profile = io.probe(0xd592, MSI_NAME, product);
        io.reads.borrow_mut().clear();
        let sample = profile.read(&io).unwrap();
        assert!(!io.reads.borrow().contains(&0x852));
        assert_eq!(sample.headers[16], None);
        if product == "MEG Z890 GODLIKE (MS-7E21)" {
            assert_eq!(sample.headers[2], Some("PUMP_SYS2"));
        }
        if product == "MEG Z790 GODLIKE (MS-7D85)" {
            assert!(sample.headers.iter().all(Option::is_none));
        }
    }
}

#[test]
fn asrock_ec_headers_follow_the_board_and_do_not_assume_an_onboard_fan_on_lite() {
    let mut io = b650e_report();
    io.customer = 0x164a;
    let read = |product| {
        io.probe(0xd441, "ASRock", product)
            .read(&io)
            .unwrap()
            .headers
    };
    let taichi = read("X870E Taichi");
    assert_eq!(
        taichi[..4],
        [
            Some("W_PUMP"),
            Some("CHA_FAN3"),
            Some("CHA_FAN4"),
            Some("MOS_FAN1")
        ]
    );
    assert_eq!(read("X870E Taichi Lite")[3], None);
    assert_eq!(read("Z790 Taichi Carrara")[1], Some("CHA_FAN4"));
    assert_eq!(read("B850I Lightning WiFi")[1], Some("AIO_PUMP"));
}

#[test]
fn header_limits_apply_only_to_labels_and_only_on_the_matched_revision() {
    let mut io = b650e_report();
    io.data[0x1c9..=0x1cf].fill(0xb8);
    io.data[0x152..=0x153].copy_from_slice(&900u16.to_be_bytes());
    for (board, count) in [
        ("MPG X870E CARBON WIFI (MS-7E49)", 5),
        ("MEG X870E GODLIKE X EDITION (MS-7E48)", 7),
        ("MPG Z890M CARBON WIFI (MS-7E18)", 0),
        ("MPG X870E CARBON WIFI (MS-7E48)", 0),
    ] {
        let frame = io.probe(0xd592, MSI_NAME, board).read(&io).unwrap();
        assert_eq!(frame.fans[9], Some(900.));
        for index in 0..7 {
            let expected = (index < count).then(|| format!("SYS_FAN{}", index + 1));
            assert_eq!(frame.headers[15 - index], expected.as_deref());
        }
    }
    io.customer = 0x0200;
    let headers = |product| {
        io.probe(0xd592, MSI_NAME, product)
            .read(&io)
            .unwrap()
            .headers
    };
    let mortar = headers("MAG B650M MORTAR WIFI (MS-7D76)");
    assert_eq!(mortar[1], Some("PUMP_FAN1"));
    assert_eq!(mortar[4], Some("SYS_FAN3"));
    assert_eq!(mortar[5], None);
    let h610 = headers("PRO H610M-E DDR4 (MS-7D48)");
    assert_eq!(h610[0], Some("CPU_FAN1"));
    assert!(h610[1..].iter().all(Option::is_none));
}

#[test]
fn source_changes_faults_and_empty_values_affect_only_their_own_fields() {
    let mut io = b650e_report();
    let chip = io.probe(0xd592, MSI_NAME, B650E);
    io.data[0x1b0] = 0x67;
    io.data[0x1a1] = 0;
    io.data[0x122..=0x123].copy_from_slice(&[0x57, 0x80]); // 7 V: wrong scale
    io.data[0x1be] = 0xff;
    io.data[0x104] = 0xd8;
    io.fail = Some(0x137);
    let frame = chip.read(&io).unwrap();
    check(
        &frame.metrics,
        [None, None, Some(3.356), None, None, None, None, Some(36.)],
    );
    assert_eq!(frame.fans[15], Some(814.));
    assert!(
        !io.reads
            .borrow()
            .iter()
            .any(|reg| matches!(reg, 0x120 | 0x102 | 0x13c))
    );
    io.customer = 0x0207;
    io.reads.borrow_mut().clear();
    assert!(chip.read(&io).is_none());
    assert_eq!(*io.reads.borrow(), [0x602, 0x603]);
}

#[test]
fn an_unlisted_board_uses_only_fixed_sources_and_no_fans_keeps_the_report() {
    let mut io = b650e_report();
    let other = io.probe(0xd592, MSI_NAME, "Unlisted");
    io.reads.borrow_mut().clear();
    let frame = other.read(&io).unwrap();
    // Both VSB and AVSB are selected twice. Only VCC and VBAT are unique.
    assert_eq!(frame.metrics.len(), 2);
    assert_eq!(value(&frame.metrics, Kind::Plus3v3Volts), Some(3.344));
    assert_eq!(value(&frame.metrics, Kind::BatteryVolts), Some(3.088));
    assert_eq!(frame.fans[15], Some(814.));
    assert!(!io.reads.borrow().contains(&0x1b0));
    io.data[0x1c0..=0x1cf].fill(0);
    let chip = io.probe(0xd592, MSI_NAME, B650E);
    assert_eq!(
        chip.missing_fans(),
        Some(chip.failure(nct668x::Failure::NoInputs))
    );
    let frame = chip.read(&io).unwrap();
    assert!(frame.fans.iter().all(Option::is_none));
    assert_eq!(frame.metrics.len(), 11);
}

#[test]
fn asrock_does_not_inherit_msi_temperature_names() {
    let mut io = b650e_report();
    io.customer = 0x164a;
    let read = |model| io.probe(0xd441, "ASRock", model).read(&io).unwrap().metrics;
    let lightning = read("B850I Lightning WiFi");
    assert_eq!(value(&lightning, Kind::Probe1Celsius), Some(34.5));
    assert_eq!(value(&lightning, Kind::VrmCelsius), None);
    check(
        &read("X870E Taichi"),
        [None, None, None, None, None, None, Some(34.5), None],
    );
    check(
        &read("Z790 Taichi"),
        [None, None, None, None, None, Some(34.), Some(34.5), None],
    );
    check(
        &read("B850I Lightning WiFi"),
        [
            Some(12.192),
            Some(5.04),
            Some(3.356),
            Some(3.324),
            Some(3.092),
            Some(34.),
            None,
            None,
        ],
    );
}
