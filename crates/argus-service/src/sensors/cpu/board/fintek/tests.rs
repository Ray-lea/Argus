use super::*;
use std::cell::Cell;

struct Io<F> {
    reg: Cell<u8>,
    read: F,
}

fn io<F: Fn(u8) -> Option<u8>>(read: F) -> Io<F> {
    Io {
        reg: Cell::new(0),
        read,
    }
}

impl<F: Fn(u8) -> Option<u8>> MonitorIo for Io<F> {
    fn index(&self, v: u8) -> bool {
        self.reg.set(v);
        true
    }
    fn data(&self) -> Option<u8> {
        (self.read)(self.reg.get())
    }
    fn bank(&self, _: u8) -> bool {
        panic!("data port write")
    }
    fn page(&self, _: u8) -> bool {
        panic!("page write")
    }
}

#[test]
fn monitor_start_bits_gate_fans_and_supplies_independently() {
    let chip = profile(0x1005).unwrap();
    for start in [0, 1, 2, 3, 4, 7, 0xff] {
        let frame = chip.read(&io(|r| {
            Some(match r {
                1 => start,
                0xa0 | 0xb0 | 0xc0 if matches!(start, 2 | 3) => 5,
                0xa1 | 0xb1 | 0xc1 if matches!(start, 2 | 3) => 0xdc,
                0x20 | 0x27 | 0x28 if matches!(start, 1 | 3) => 200,
                _ => panic!("unexpected register {r:#x}"),
            })
        }));
        assert_eq!(frame.is_some(), (1..=3).contains(&start));
        if let Some(frame) = frame {
            assert_eq!(frame.fans[2], (start & 2 != 0).then_some(1000.));
            assert_eq!(frame.metrics.len(), if start & 1 != 0 { 3 } else { 0 });
            assert!(frame.headers.iter().all(Option::is_none));
        }
    }
}

#[test]
fn fan_words_are_big_endian_and_only_present_counters_are_read() {
    for (id, count) in [
        (0x0507, 3),
        (0x0903, 3),
        (0x0541, 4),
        (0x0601, 3),
        (0x0723, 3),
        (0x0814, 3),
        (0x0901, 3),
        (0x0909, 3),
        (0x1001, 3),
        (0x1005, 3),
        (0x1007, 3),
        (0x1106, 3),
        (0x0581, 4),
        (0x0704, 2),
        (0x1010, 3),
        (0x1210, 3),
        (0x1502, 3),
        (0x1806, 3),
    ] {
        let chip = profile(id).unwrap();
        for (raw, reading) in [
            (1250u16, Some(1200.)),
            (0xfff, Some(0.)),
            (0xffff, None),
            (0, None),
            (1, None),
            (0x1000, None),
        ] {
            let frame = chip
                .read(&io(|r| {
                    if r == 1 {
                        return Some(2);
                    }
                    assert!(r >= 0xa0 && (r - 0xa0) / 16 < count && r & 0xf < 2);
                    Some(raw.to_be_bytes()[usize::from(r & 1)])
                }))
                .unwrap();
            assert!(
                frame.fans[..usize::from(count)]
                    .iter()
                    .all(|&v| v == reading)
            );
            assert!(frame.fans[usize::from(count)..].iter().all(Option::is_none));
        }
    }
    assert!(profile(0x1006).is_none());
    assert!(
        profile(0x1005)
            .unwrap()
            .read(&io(|reg| (reg != 0xa1).then_some(2)))
            .is_none()
    );
}

#[test]
fn msi_dividers_and_the_system_diode_are_specific_to_the_board() {
    for model in [
        "Z77A-GD65 (MS-7751)",
        "Z77 MPower",
        "Z68A-GD80",
        "P67A-GD80 (MS-7672)",
    ] {
        assert!(msi_board("Micro-Star International Co., Ltd.", model));
        assert!(!msi_board("ASRock", model));
        assert!(!msi_board("MSI", &format!("{model} II")));
    }
    assert!(!msi_board("MSI", "Other (MS-7751)"));
    let mut chip = profile(0x1005).unwrap();
    chip.msi = true;
    for fault in [0, 8, 0xff] {
        let result = chip
            .read(&io(|reg| {
                Some(match reg {
                    0x01 => 3,
                    0x20 => 205,
                    0x21 => 134,
                    0x23 => 119,
                    0x24 => 137,
                    0x25 => 94,
                    0x27 => 207,
                    0x28 => 190,
                    0x6f => fault,
                    0x76 if fault == 0 => 37,
                    0xa0 | 0xb0 | 0xc0 => 0x0f,
                    0xa1 | 0xb1 | 0xc1 => 0xff,
                    _ => panic!("unexpected register {reg:#x}"),
                })
            }))
            .unwrap();
        let value = |kind| {
            result
                .metrics
                .iter()
                .find(|m| m.kind == kind)
                .map(|m| m.value)
        };
        assert!((value(Kind::Plus5Volts).unwrap() - 5.00306).abs() < 0.0001);
        assert_eq!(value(Kind::Plus12Volts), Some(12.056));
        assert_eq!(value(Kind::DramVolts), Some(1.504));
        assert_eq!(value(Kind::VcoreVolts), Some(1.072));
        assert_eq!(value(Kind::MotherboardCelsius), (fault == 0).then_some(37.));
        assert_eq!(result.headers[0], Some("CPU_FAN"));
        assert_eq!(result.headers[2], Some("SYS_FAN2"));
    }
}
