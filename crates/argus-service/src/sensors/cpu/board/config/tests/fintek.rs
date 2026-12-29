use super::*;
use std::cell::{Cell, RefCell};

struct Slot {
    id: u16,
    vendor: u16,
    active: u8,
    bars: bool,
    base: [u16; 2],
    selected: Cell<u8>,
    reads: Cell<usize>,
    issued: RefCell<Vec<u8>>,
}

impl Slot {
    fn new(id: u16) -> Self {
        Self {
            id,
            vendor: 0x1934,
            active: 1,
            bars: true,
            base: [0x295; 2],
            selected: Cell::new(8),
            reads: Cell::new(0),
            issued: RefCell::new(Vec::new()),
        }
    }

    fn probe(&self) -> Detection {
        let result = shared_session(self, 0x2e, &mut None);
        assert_eq!(*self.issued.borrow(), [0x87, 0x87, 0xaa]);
        assert_eq!(self.selected.get(), 8);
        result
    }

    fn expected_ldn(&self) -> u8 {
        if matches!(self.id, 0x0507 | 0x0903) {
            2
        } else {
            4
        }
    }
}

impl ConfigIo for Slot {
    fn read(&self, reg: u8) -> Option<u8> {
        Some(match reg {
            0x07 => self.selected.get(),
            0x30 if self.selected.get() == self.expected_ldn() => self.active,
            _ => panic!("unexpected register {reg:#x}"),
        })
    }
    fn write(&self, reg: u8, value: u8) -> bool {
        assert_eq!(reg, 0x07);
        assert!(value == 8 || value == self.expected_ldn());
        self.selected.set(value);
        true
    }
    fn port(&self, port: u16, byte: u8) -> bool {
        assert_eq!(port, 0x2e);
        self.issued.borrow_mut().push(byte);
        true
    }
    fn word(&self, reg: u8) -> Option<u16> {
        Some(match reg {
            0x20 => self.id,
            0x23 => self.vendor,
            0x60 if self.selected.get() == self.expected_ldn() => {
                let i = self.reads.get();
                self.reads.set(i + 1);
                self.base[i]
            }
            _ => panic!("unexpected register {reg:#x}"),
        })
    }
    fn find_bars(&self) -> bool {
        assert_eq!(self.vendor, 0x1934);
        self.bars
    }
}

#[test]
fn fintek_offsets_are_normalized_only_after_the_raw_values_agree() {
    for id in [0x0507, 0x0903, 0x1005, 0x0541, 0x1806] {
        for base in [0x290, 0x295] {
            let mut io = Slot::new(id);
            io.base = [base; 2];
            assert!(matches!(io.probe(), Detection::Fintek(0x290, chip) if chip.id == id));
            assert_eq!(io.reads.get(), 2);
        }
    }
    for base in [
        [0x290, 0x295],
        [0x295, 0x290],
        [0x293; 2],
        [0xcfd; 2],
        [5; 2],
        [0xffff; 2],
    ] {
        let mut io = Slot::new(0x1005);
        io.base = base;
        assert!(matches!(io.probe(), Detection::Skip));
    }
    let io = Slot::new(0x1005);
    io.selected.set(4);
    assert!(base_address(&io).is_none());
}

#[test]
fn foreign_devices_and_disabled_monitors_receive_no_runtime_access() {
    for (vendor, active, bars) in [
        (0x3419, 1, true),
        (0xffff, 1, true),
        (0x1934, 0, true),
        (0x1934, 0xff, true),
        (0x1934, 1, false),
    ] {
        let mut io = Slot::new(0x1005);
        io.vendor = vendor;
        io.active = active;
        io.bars = bars;
        assert!(matches!(io.probe(), Detection::Skip));
        assert_eq!(io.reads.get(), 0);
    }
}
