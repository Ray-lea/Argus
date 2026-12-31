//! Super I/O configuration sessions. A chip left in configuration mode
//! receives neither an entry key nor an exit command.
mod companion;
pub(super) use companion::detect_companion;

use super::{
    BLOB, Chip, Module, Monitor, Ports, ProbeStatus, SampleError, fintek, ite, nct67xx, nct668x,
    winbond, wiring, write_port,
};

fn read_config(module: &Module, register: u8) -> Option<u8> {
    module
        .read(b"ioctl_superio_inb", &[register as u64])
        .and_then(|v| u8::try_from(v).ok())
}
fn write_config(module: &Module, register: u8, value: u8) -> bool {
    module.call(
        b"ioctl_superio_outb",
        &[register as u64, value as u64],
        &mut [],
    )
}

pub(super) trait ConfigIo {
    fn read(&self, register: u8) -> Option<u8>;
    fn write(&self, register: u8, value: u8) -> bool;
    fn port(&self, port: u16, value: u8) -> bool;
    /// A register pair, high byte first, such as the chip ID at 0x20.
    fn word(&self, register: u8) -> Option<u16>;
    /// Lets the module reach the monitoring I/O space named in configuration.
    fn find_bars(&self) -> bool;
}
impl ConfigIo for Module {
    fn read(&self, register: u8) -> Option<u8> {
        read_config(self, register)
    }
    fn write(&self, register: u8, value: u8) -> bool {
        write_config(self, register, value)
    }
    fn port(&self, port: u16, value: u8) -> bool {
        write_port(self, port, value)
    }
    fn word(&self, register: u8) -> Option<u16> {
        self.read(b"ioctl_superio_inw", &[register as u64])
            .map(|v| v as u16)
    }
    fn find_bars(&self) -> bool {
        self.call(b"ioctl_find_bars", &[], &mut [])
    }
}

/// Whether `id` is an ITE chip ID (IT86xx or IT87xx).
fn ite_id(id: u16) -> bool {
    matches!(id >> 8, 0x86 | 0x87)
}

/// Whether `id` is a chip's answer rather than an empty bus.
fn answered(id: u16) -> bool {
    !matches!(id >> 8, 0x00 | 0xff) && !matches!(id & 0xff, 0xff)
}

/// Whether an ITE chip on the selected port answers its ID without a key:
/// the firmware left it in configuration mode. IT8790E, IT8792E/IT8795E and
/// early IT87952E are left so, and entering or leaving configuration mode on
/// them hangs some boards (Linux `it87`, `FEAT_NOCONF`).
fn left_in_configuration(io: &dyn ConfigIo) -> bool {
    io.word(0x20).is_some_and(ite_id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Vendor {
    Nuvoton,
    Ite,
}

struct Config<'a> {
    io: &'a dyn ConfigIo,
    port: u16,
    vendor: Vendor,
    /// Whether this session sent the key, and so leaves configuration mode
    /// at its end. A chip found in configuration mode is left in it.
    keyed: bool,
    active: bool,
    ldn: Option<u8>,
    options: Option<u8>,
    finished: bool,
}
impl<'a> Config<'a> {
    fn enter(io: &'a dyn ConfigIo, port: u16, vendor: Vendor) -> Option<Self> {
        Self::open(io, port, vendor, true)
    }
    /// A session on a chip already in configuration mode: no key is sent
    /// and the chip stays in configuration mode afterwards.
    fn attach(io: &'a dyn ConfigIo, port: u16, vendor: Vendor) -> Option<Self> {
        Self::open(io, port, vendor, false)
    }
    fn open(io: &'a dyn ConfigIo, port: u16, vendor: Vendor, keyed: bool) -> Option<Self> {
        let mut value = Self {
            io,
            port,
            vendor,
            keyed,
            active: !keyed,
            ldn: None,
            options: None,
            finished: false,
        };
        if !value.enter_mode() {
            // No configuration was opened. Dropping it must not retry
            // the entry sequence on an unidentified device.
            value.finished = true;
            return None;
        }
        value.ldn = io.read(0x07);
        value.ldn?;
        Some(value)
    }
    fn unlock(&mut self) -> Option<()> {
        if !self.io.write(0x07, 0x0b) {
            return None;
        }
        let options = self.io.read(0x28).filter(|v| *v != 0xff)?;
        if options & 0x10 != 0 {
            self.options = Some(options);
            if !self.io.write(0x28, options & !0x10) {
                return None;
            }
        }
        Some(())
    }
    /// The key that opens configuration mode: Nuvoton's two 0x87 bytes, or
    /// ITE's four-byte sequence, whose last byte differs per port. Nothing
    /// for a chip found in configuration mode.
    fn enter_mode(&mut self) -> bool {
        if self.active {
            return true;
        }
        let key: &[u8] = match (self.vendor, self.port) {
            (Vendor::Nuvoton, _) => &[0x87, 0x87],
            (Vendor::Ite, 0x2e) => &[0x87, 0x01, 0x55, 0x55],
            (Vendor::Ite, _) => &[0x87, 0x01, 0x55, 0xaa],
        };
        self.active = key.iter().all(|byte| self.io.port(self.port, *byte));
        self.active
    }
    fn exit_mode(&mut self) -> bool {
        if !self.keyed {
            return true;
        }
        self.active = false;
        match self.vendor {
            Vendor::Nuvoton => self.io.port(self.port, 0xaa),
            // ITE leaves configuration mode through bit 1 of register 0x02.
            Vendor::Ite => self.io.write(0x02, 0x02),
        }
    }
    fn finish(&mut self) -> bool {
        // Only monitor reads temporarily leave configuration mode. Do not
        // issue the key twice while identifying a chip and its BAR.
        if !self.enter_mode() {
            return false;
        }
        let mut ok = true;
        if let Some(options) = self.options {
            ok = self.io.write(0x07, 0x0b) && self.io.write(0x28, options);
        }
        if let Some(ldn) = self.ldn {
            ok &= self.io.write(0x07, ldn);
        }
        ok &= self.exit_mode();
        self.finished = ok;
        ok
    }
}
impl Drop for Config<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.finish();
        }
    }
}

pub(super) fn with_monitor_access<T>(
    io: &dyn ConfigIo,
    port: u16,
    read: impl FnOnce() -> Option<T>,
) -> Result<T, SampleError> {
    let mut config = Config::enter(io, port, Vendor::Nuvoton).ok_or(SampleError::Setup)?;
    config.unlock().ok_or(SampleError::Setup)?;
    if !config.exit_mode() {
        return Err(SampleError::Setup);
    }
    let result = read();
    let restored = config.finish();
    result.filter(|_| restored).ok_or(SampleError::Read)
}

/// The supported chip, else the ID of the first other one in `status`. The
/// ID is the one that detection reads anyway: nothing more is asked of it.
pub(super) fn detect(status: &mut ProbeStatus) -> Option<Chip> {
    for (slot, port) in [(0, 0x2e), (1, 0x4e)] {
        let module = Module::open(BLOB).ok()?;
        if !module.call(b"ioctl_select_slot", &[slot], &mut []) {
            continue;
        }
        // An ITE chip already in configuration mode gets neither key.
        let probe = if left_in_configuration(&module) {
            Detection::TryIte
        } else {
            shared_session(&module, port, &mut status.id)
        };
        let (base, monitor) = match probe {
            Detection::Skip => continue,
            Detection::Fintek(base, mut profile) => {
                profile.detect_wiring();
                (base, Monitor::Fintek(profile))
            }
            Detection::Banked(base, profile) => (base, Monitor::Nct67xx(profile)),
            Detection::Winbond(base, mut profile) => {
                if !profile.allow_monitor() {
                    continue;
                }
                (base, Monitor::Winbond(profile))
            }
            Detection::Ec(base, id) => {
                // Only access EC ports after configuration mode has been left.
                let profile = match nct668x::probe(
                    id,
                    &Ports {
                        module: &module,
                        base,
                    },
                    wiring::identity,
                ) {
                    Ok(profile) => profile,
                    Err(problem) => {
                        *status = problem;
                        continue;
                    }
                };
                (base, Monitor::Nct668x(profile))
            }
            Detection::TryIte => {
                let Some((base, mut profile)) = ite_session(&module, port, &mut status.id) else {
                    continue;
                };
                profile.detect_wiring();
                (base, Monitor::Ite(profile))
            }
        };
        return Some(Chip {
            module,
            port,
            base,
            monitor,
        });
    }
    None
}

/// A monitoring base address read twice from configuration space: aligned to
/// its 8-port window and clear of the fixed and PCI configuration ports.
fn base_address(io: &dyn ConfigIo) -> Option<u16> {
    monitor_address(io, false)
}

fn monitor_address(io: &dyn ConfigIo, fintek: bool) -> Option<u16> {
    let base = io.word(0x60)?;
    if base != io.word(0x60)? {
        return None;
    }
    // Some Fintek parts return the index port rather than the start of
    // the block. LpcIO's find_bars accepts this exact offset too.
    let base = if fintek && base & 7 == 5 {
        base - 5
    } else {
        base
    };
    ((0x100..=0xfff0).contains(&base) && base & 7 == 0 && !(0xcf8..=0xcff).contains(&base))
        .then_some(base)
}

enum Detection {
    TryIte,
    Skip,
    Fintek(u16, fintek::Profile),
    Winbond(u16, winbond::Profile),
    Banked(u16, nct67xx::Profile),
    Ec(u16, u16),
}

/// Winbond, Nuvoton and Fintek share the 87h/87h entry and AAh exit.
fn shared_session(io: &dyn ConfigIo, port: u16, unknown: &mut Option<u16>) -> Detection {
    let Some(mut config) = Config::enter(io, port, Vendor::Nuvoton) else {
        return Detection::TryIte;
    };
    let Some(id) = io.word(0x20) else {
        return Detection::TryIte;
    };
    if let Some(chip) = fintek::profile(id) {
        if io.word(0x23) != Some(0x1934) {
            unknown.get_or_insert(id);
            return Detection::Skip;
        }
        if !io.find_bars()
            || !io.write(0x07, chip.ldn())
            || io.read(0x30).is_none_or(|v| v == 0xff || v & 1 == 0)
        {
            return Detection::Skip;
        }
        return match monitor_address(io, true) {
            Some(base) if config.finish() => Detection::Fintek(base, chip),
            _ => Detection::Skip,
        };
    }
    let mut banked = nct67xx::profile(id);
    let mut winbond = winbond::profile(id);
    if banked.is_none() && winbond.is_none() && nct668x::model(id).is_none() {
        if answered(id) {
            unknown.get_or_insert(id);
        }
        return Detection::TryIte;
    }
    // A known chip with a disabled or invalid BAR must not get another
    // vendor's key. Never enable the EC or adjust the NCT67xx latch for it.
    if !io.find_bars() || !io.write(0x07, 0x0b) {
        return Detection::Skip;
    }
    let enabled = match (&mut banked, &mut winbond) {
        (Some(chip), _) => chip.resolve_pins(|reg| io.read(reg)).is_some(),
        (_, Some(chip)) => chip.resolve_pins(|reg| io.read(reg)).is_some(),
        _ => io.read(0x30).is_some_and(|v| v != 0xff && v & 1 != 0),
    };
    if !enabled {
        return Detection::Skip;
    }
    let Some(base) = base_address(io) else {
        return Detection::Skip;
    };
    if !config.finish() {
        return Detection::Skip;
    }
    match (banked, winbond) {
        (Some(mut profile), _) => {
            // Query the board identity only after leaving configuration mode.
            wiring::detect(&mut profile, port);
            Detection::Banked(base, profile)
        }
        (_, Some(profile)) => Detection::Winbond(base, profile),
        _ => Detection::Ec(base, id),
    }
}

/// A supported ITE chip on `port`, else its ID in `unknown`.
fn ite_session(
    io: &dyn ConfigIo,
    port: u16,
    unknown: &mut Option<u16>,
) -> Option<(u16, ite::Profile)> {
    let config = if left_in_configuration(io) {
        Config::attach(io, port, Vendor::Ite)?
    } else {
        Config::enter(io, port, Vendor::Ite)?
    };
    ite_chip(io, config, |id| {
        let profile = ite::profile(id);
        if profile.is_none() && ite_id(id) {
            unknown.get_or_insert(id);
        }
        profile
    })
}

/// The environment controller is logical device 4; only an activated one
/// is used.
fn ite_chip(
    io: &dyn ConfigIo,
    mut config: Config<'_>,
    profile: impl FnOnce(u16) -> Option<ite::Profile>,
) -> Option<(u16, ite::Profile)> {
    let result = (|| {
        let profile = profile(io.word(0x20)?)?;
        if !io.find_bars() || !io.write(0x07, 0x04) {
            return None;
        }
        io.read(0x30).filter(|v| *v != 0xff && v & 1 != 0)?;
        let base = base_address(io)?;
        let profile = profile.with_pin_mux(io)?;
        Some((base, profile))
    })();
    let restored = config.finish();
    drop(config);
    result.filter(|_| restored)
}

#[cfg(test)]
mod tests;
