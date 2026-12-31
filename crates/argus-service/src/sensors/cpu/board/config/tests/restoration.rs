use super::*;
use std::cell::{Cell, RefCell};

struct Session {
    ldn: Cell<u8>,
    options: Cell<u8>,
    keys: RefCell<Vec<u8>>,
    writes: RefCell<Vec<(u8, u8)>>,
    block_entry: Cell<bool>,
    block_selection: Cell<bool>,
}

impl Session {
    fn new(options: u8) -> Self {
        Self {
            ldn: Cell::new(7),
            options: Cell::new(options),
            keys: RefCell::new(Vec::new()),
            writes: RefCell::new(Vec::new()),
            block_entry: Cell::new(false),
            block_selection: Cell::new(false),
        }
    }
}

impl ConfigIo for Session {
    fn read(&self, reg: u8) -> Option<u8> {
        Some(match reg {
            7 => self.ldn.get(),
            0x28 if self.ldn.get() == 0x0b => self.options.get(),
            _ => panic!("unexpected read {reg:#x}"),
        })
    }
    fn write(&self, reg: u8, v: u8) -> bool {
        assert!(!self.block_entry.get(), "write after a failed key");
        self.writes.borrow_mut().push((reg, v));
        match reg {
            7 if v == 0x0b && self.block_selection.replace(false) => return false,
            7 => self.ldn.set(v),
            0x28 if self.ldn.get() == 0x0b => self.options.set(v),
            _ => panic!("write to wrong device"),
        }
        true
    }
    fn port(&self, port: u16, v: u8) -> bool {
        assert_eq!(port, 0x2e);
        self.keys.borrow_mut().push(v);
        !self.block_entry.get()
    }
    fn word(&self, _: u8) -> Option<u16> {
        unreachable!()
    }
    fn find_bars(&self) -> bool {
        unreachable!()
    }
}

#[test]
fn only_reopens_for_a_monitor_read_and_skips_unchanged_options() {
    for original in [0xa5, 0xb5] {
        let io = Session::new(original);
        let result = with_monitor_access(&io, 0x2e, || {
            assert_eq!(*io.keys.borrow(), [0x87, 0x87, 0xaa]);
            assert_eq!(io.options.get(), 0xa5);
            Some(1)
        });
        assert!(matches!(result, Ok(1)));
        assert_eq!(*io.keys.borrow(), [0x87, 0x87, 0xaa, 0x87, 0x87, 0xaa]);
        assert_eq!(io.ldn.get(), 7);
        assert_eq!(io.options.get(), original);
        assert_eq!(
            io.writes
                .borrow()
                .iter()
                .filter(|(r, _)| *r == 0x28)
                .count(),
            if original == 0xb5 { 2 } else { 0 }
        );
    }
}

#[test]
fn failed_selection_does_not_restore_options_on_a_different_device() {
    let io = Session::new(0xb5);
    let outcome = with_monitor_access(&io, 0x2e, || {
        io.ldn.set(6);
        io.block_selection.set(true);
        Some(1)
    });
    // The first attempt failed. Drop restores the latch on a fresh entry.
    assert!(matches!(outcome, Err(SampleError::Read)));
    assert_eq!(io.options.get(), 0xb5);
    assert_eq!(io.ldn.get(), 7);
}

#[test]
fn an_unanswered_entry_key_is_not_repeated_and_never_leads_to_a_write() {
    let io = Session::new(0xb5);
    io.block_entry.set(true);
    assert!(Config::enter(&io, 0x2e, Vendor::Nuvoton).is_none());
    assert_eq!(*io.keys.borrow(), [0x87]);
    assert!(io.writes.borrow().is_empty());
    io.block_entry.set(false);
    let outcome = with_monitor_access(&io, 0x2e, || {
        io.block_entry.set(true);
        Some(1)
    });
    assert!(matches!(outcome, Err(SampleError::Read)));
}
