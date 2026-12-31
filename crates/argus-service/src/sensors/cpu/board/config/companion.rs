//! A second controller has its own slot, BAR and PawnIO session.
//! Both probes run under the same Super I/O guard and ISA bus lock.
use super::{
    BLOB, Chip, Config, ConfigIo, Module, Monitor, Ports, ProbeStatus, Vendor, answered,
    base_address, ite, ite_chip, ite_id, nct67xx, nct668x, wiring,
};
use argus_core::hardware::BoardProbeFailure;
use wiring::Pair;

const PORT: u16 = 0x4e;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Nct5585,
    Nct6683,
    Nct6686,
    Nct6796Ds,
}

impl Target {
    fn for_pair(pair: Pair, first: &str) -> Option<Self> {
        match (pair, first) {
            // The B550 routes every tachometer to the EC at 4Eh.
            (Pair::B550Taichi, "NCT6796DR") => Some(Self::Nct6683),
            (Pair::AmdTaichi, "NCT6796DS") | (Pair::IntelTaichi, "NCT5585D") => Some(Self::Nct6686),
            (Pair::X870Nova, "NCT6796DS")
            | (Pair::IntelTaichi, "NCT6686D")
            | (Pair::Z790Nova, "NCT6796DE") => Some(Self::Nct5585),
            (Pair::AmdTaichi, "NCT6686D") | (Pair::X870Nova, "NCT5585D") => Some(Self::Nct6796Ds),
            _ => None,
        }
    }

    fn accepts(self, id: u16) -> bool {
        matches!(
            (self, id),
            (Self::Nct5585, 0xd42a)
                | (Self::Nct6683, 0xc732)
                | (Self::Nct6686, 0xd440 | 0xd441)
                | (Self::Nct6796Ds, 0xd802)
        )
    }
}

fn session(io: &dyn ConfigIo, primary: u16, target: Target) -> Option<(u16, u16)> {
    // Leave an already open port (e.g. IT8792E) entirely alone. Do not
    // try other vendors or a different part on a mismatched second slot.
    let existing = io.word(0x20)?;
    if ite_id(existing) || answered(existing) {
        return None;
    }
    let mut config = Config::enter(io, PORT, Vendor::Nuvoton)?;
    let id = io.word(0x20)?;
    if !target.accepts(id) || !io.find_bars() || !io.write(0x07, 0x0b) {
        return None;
    }
    let enabled = io.read(0x30)?;
    if enabled == 0xff || enabled & 1 == 0 {
        return None;
    }
    let base = base_address(io)?;
    (base != primary && config.finish()).then_some((id, base))
}

/// Never sends a key: it can hang the board, or make an IT8883 bridge in
/// front of the chip hide it. Any other answer leaves the port alone.
pub(super) fn ite_session(io: &dyn ConfigIo, primary: u16) -> Option<(u16, ite::Profile)> {
    io.word(0x20).and_then(ite::companion)?;
    let config = Config::attach(io, PORT, Vendor::Ite)?;
    ite_chip(io, config, ite::companion).filter(|(base, _)| *base != primary)
}

fn detect_ite(primary: u16) -> Option<Chip> {
    if !wiring::gigabyte::is_vendor(&wiring::identity()?.0) {
        return None;
    }
    let module = Module::open(BLOB).ok()?;
    if !module.call(b"ioctl_select_slot", &[1], &mut []) {
        return None;
    }
    let (base, profile) = ite_session(&module, primary)?;
    Some(Chip {
        module,
        port: PORT,
        base,
        monitor: Monitor::Ite(profile),
    })
}

pub(in super::super) fn detect_companion(first: &Chip) -> Result<Option<Chip>, ProbeStatus> {
    if first.port != 0x2e {
        return Ok(None);
    }
    let name = match &first.monitor {
        Monitor::Nct67xx(chip) if chip.wiring.is_some() => chip.name,
        Monitor::Nct668x(chip) if chip.has_wiring() => chip.name,
        Monitor::Ite(_) => return Ok(detect_ite(first.base)),
        _ => return Ok(None),
    };
    if !matches!(
        name,
        "NCT6796DS" | "NCT6796DE" | "NCT6796DR" | "NCT5585D" | "NCT6686D"
    ) {
        return Ok(None);
    }
    let Some((vendor, product)) = wiring::identity() else {
        return Ok(None);
    };
    let Some(target) = Pair::lookup(&vendor, &product).and_then(|p| Target::for_pair(p, name))
    else {
        return Ok(None);
    };
    let Ok(module) = Module::open(BLOB) else {
        return Ok(None);
    };
    if !module.call(b"ioctl_select_slot", &[1], &mut []) {
        return Ok(None);
    }
    let Some((id, base)) = session(&module, first.base, target) else {
        return Ok(None);
    };
    // Access the monitor only after leaving configuration mode.
    let monitor = if matches!(target, Target::Nct6683 | Target::Nct6686) {
        let profile = nct668x::probe(
            id,
            &Ports {
                module: &module,
                base,
            },
            || Some((vendor, product)),
        )?;
        if !profile.has_wiring() {
            return Err(profile.failure(BoardProbeFailure::Firmware));
        }
        Monitor::Nct668x(profile)
    } else {
        let Some(mut profile) = nct67xx::profile(id) else {
            return Ok(None);
        };
        wiring::apply(&mut profile, PORT, &vendor, &product);
        if profile.wiring.is_none() {
            return Ok(None);
        }
        Monitor::Nct67xx(profile)
    };
    Ok(Some(Chip {
        module,
        port: PORT,
        base,
        monitor,
    }))
}

#[cfg(test)]
mod tests;
