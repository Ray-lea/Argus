use super::*;
use std::cell::Cell;

struct Slot {
    id: u16,
    before: u16,
    entered: Cell<bool>,
    keys: Cell<usize>,
    ldn: Cell<u8>,
    enabled: u8,
    bars: Cell<usize>,
    addresses: Cell<usize>,
    base: [u16; 2],
    fail_restore: bool,
}

impl Slot {
    fn new(id: u16) -> Self {
        Self {
            id,
            before: 0xffff,
            entered: false.into(),
            keys: 0.into(),
            ldn: 3.into(),
            enabled: 1,
            bars: 0.into(),
            addresses: 0.into(),
            base: [0xa20; 2],
            fail_restore: false,
        }
    }
}

impl ConfigIo for Slot {
    fn read(&self, reg: u8) -> Option<u8> {
        assert!(self.entered.get());
        Some(match reg {
            0x07 => self.ldn.get(),
            0x30 if self.ldn.get() == 0x0b => self.enabled,
            _ => panic!("unexpected configuration register {reg:#x}"),
        })
    }
    fn write(&self, register: u8, value: u8) -> bool {
        assert!(self.entered.get());
        assert_eq!(register, 7);
        assert!(matches!(value, 0x0b | 3));
        if value == 3 && self.fail_restore {
            return false;
        }
        self.ldn.set(value);
        true
    }
    fn port(&self, port: u16, value: u8) -> bool {
        assert_eq!(port, 0x4e);
        assert!(matches!(value, 0x87 | 0xaa));
        self.keys.set(self.keys.get() + 1);
        self.entered.set(value != 0xaa);
        true
    }
    fn word(&self, reg: u8) -> Option<u16> {
        match reg {
            0x20 => Some(if self.entered.get() {
                self.id
            } else {
                self.before
            }),
            0x60 if self.ldn.get() == 0x0b => {
                let i = self.addresses.get();
                self.addresses.set(i + 1);
                Some(self.base[i])
            }
            _ => panic!("unexpected configuration pair {reg:#x}"),
        }
    }
    fn find_bars(&self) -> bool {
        self.bars.set(self.bars.get() + 1);
        true
    }
}

#[test]
fn pair_requires_the_exact_board_and_matching_first_chip() {
    for (name, a, b, other) in [
        ("B650E Taichi", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("B650E Taichi Lite", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("X670E Taichi", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("X670E Taichi Carrara", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("X870E Taichi", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("X870E Taichi Lite", "NCT6796DS", "NCT6686D", "NCT5585D"),
        ("X870E Nova WiFi", "NCT6796DS", "NCT5585D", "NCT6686D"),
        ("Z690 Taichi", "NCT6686D", "NCT5585D", "NCT6796DS"),
        ("Z790 Taichi", "NCT6686D", "NCT5585D", "NCT6796DS"),
        ("Z790 Taichi Lite", "NCT6686D", "NCT5585D", "NCT6796DS"),
        ("Z790 Taichi Carrara", "NCT6686D", "NCT5585D", "NCT6796DS"),
    ] {
        let pair = Pair::lookup("ASRock Inc.", name).unwrap();
        assert!(Pair::lookup("ASUS", name).is_none());
        assert!(Pair::lookup("ASRock", &format!("{name} II")).is_none());
        assert!(Target::for_pair(pair, other).is_none());
        for (first, second) in [(a, b), (b, a)] {
            let target = Target::for_pair(pair, first).unwrap();
            for (id, part) in [
                (0xc732, "NCT6683D"),
                (0xd440, "NCT6686D"),
                (0xd441, "NCT6686D"),
                (0xd42a, "NCT5585D"),
                (0xd802, "NCT6796DS"),
                (0xd42b, "NCT6798D"),
                (0xd592, "NCT6687D"),
            ] {
                let io = Slot::new(id);
                let expected = second == part;
                assert_eq!(session(&io, 0x290, target), expected.then_some((id, 0xa20)));
                assert_eq!(io.bars.get(), usize::from(expected));
                assert_eq!(io.addresses.get(), 2 * usize::from(expected));
                assert_eq!(io.ldn.get(), 3);
                assert!(!io.entered.get());
            }
        }
    }
    assert!(Pair::lookup("ASRock", "B650M-HDV/M.2").is_none());
}

#[test]
fn b550_taichi_only_pairs_the_rear_6796dr_with_the_6683_ec() {
    let pair = Pair::lookup("ASRock", "B550 Taichi").unwrap();
    assert!(Pair::lookup("ASRock", "B550 Taichi Razer Edition").is_none());
    assert!(Target::for_pair(pair, "NCT6683D").is_none());
    assert!(Target::for_pair(pair, "NCT6796DS").is_none());
    let target = Target::for_pair(pair, "NCT6796DR").unwrap();
    for id in [0xc732, 0xd440, 0xd441, 0xd42a, 0xd802] {
        let slot = Slot::new(id);
        assert_eq!(
            session(&slot, 0x290, target),
            (id == 0xc732).then_some((id, 0xa20))
        );
        assert_eq!(slot.bars.get(), usize::from(id == 0xc732));
        assert!(!slot.entered.get());
    }
}

#[test]
fn nova_same_id_requires_the_correct_primary_part_and_distinct_base() {
    let pair = Pair::lookup("ASRock", "Z790 Nova WiFi").unwrap();
    assert!(Target::for_pair(pair, "NCT5585D").is_none());
    assert!(Target::for_pair(pair, "NCT6796DR").is_none());
    let wanted = Target::for_pair(pair, "NCT6796DE").unwrap();
    assert_eq!(
        session(&Slot::new(0xd42a), 0x290, wanted),
        Some((0xd42a, 0xa20))
    );
    assert_eq!(session(&Slot::new(0xd42a), 0xa20, wanted), None);
    assert_eq!(session(&Slot::new(0xd42b), 0x290, wanted), None);
}

#[test]
fn an_open_port_receives_no_entry_or_exit_command() {
    for before in [0x8792, 0x86ff, 0xd441, 0xd42a, 0x1234] {
        let mut io = Slot::new(0xd441);
        io.before = before;
        assert_eq!(session(&io, 0x290, Target::Nct6686), None);
        assert_eq!(io.keys.get(), 0);
        assert_eq!(io.bars.get(), 0);
    }
}

#[test]
fn disabled_aliased_unstable_unaligned_or_unrestored_slots_are_skipped() {
    for (enabled, base, fail_restore) in [
        (0, [0xa20; 2], false),
        (0xff, [0xa20; 2], false),
        (1, [0x290; 2], false),
        (1, [0xa20, 0xa28], false),
        (1, [0xa21; 2], false),
        (1, [0xcf8; 2], false),
        (1, [0xa20; 2], true),
    ] {
        let io = Slot {
            enabled,
            base,
            fail_restore,
            ..Slot::new(0xd441)
        };
        assert_eq!(session(&io, 0x290, Target::Nct6686), None);
        if !fail_restore {
            assert_eq!(io.ldn.get(), 3);
        }
        assert!(!io.entered.get());
    }
}
