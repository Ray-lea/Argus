//! Winbond and Nuvoton share the bank selector and vendor ID. Only the
//! selector is written, including restoration after an unsuccessful read.
use super::{MonitorIo, Readings};

pub(super) const BANK: u8 = 0x4e;

pub(super) fn byte(io: &impl MonitorIo, register: u16) -> Option<u8> {
    let [bank, index] = register.to_be_bytes();
    if !io.select_bank(BANK, bank) {
        return None;
    }
    io.read(index)
}

pub(super) fn read(
    io: &impl MonitorIo,
    vendor: u16,
    sample: impl FnOnce() -> Option<Readings>,
) -> Option<Readings> {
    let saved = io.read(BANK)?;
    let result = match byte(io, 0x8000 | vendor) {
        Some(0x5c) if byte(io, vendor) == Some(0xa3) => sample(),
        _ => None,
    };
    if !io.select_bank(BANK, saved) {
        return None;
    }
    result
}
