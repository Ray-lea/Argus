//! Clickable circuit zones on the built-in board: small functional blocks
//! (processor socket, VRM, memory, storage, PCIe, chipset, network, rear I/O
//! and power connector) that carry vector UI badges and run a self-check on
//! the hardware they contain.
use super::board::{BoardCounts, DeviceForm, PartId};
use super::math::Vec3;

/// The stable id of a circuit zone, used by the scene UI, test controls and
/// state maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ZoneId {
    Cpu,
    Vrm,
    Memory,
    Storage,
    Pcie,
    Chipset,
    Network,
    Io,
    Power,
}

impl ZoneId {
    /// Every zone in the order the badges are listed.
    pub const ALL: [ZoneId; 9] = [
        ZoneId::Cpu,
        ZoneId::Vrm,
        ZoneId::Memory,
        ZoneId::Storage,
        ZoneId::Pcie,
        ZoneId::Chipset,
        ZoneId::Network,
        ZoneId::Io,
        ZoneId::Power,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ZoneId::Cpu => "cpu",
            ZoneId::Vrm => "vrm",
            ZoneId::Memory => "memory",
            ZoneId::Storage => "storage",
            ZoneId::Pcie => "pcie",
            ZoneId::Chipset => "chipset",
            ZoneId::Network => "network",
            ZoneId::Io => "io",
            ZoneId::Power => "power",
        }
    }

    /// The locale key of the zone's name.
    pub fn label_key(self) -> &'static str {
        match self {
            ZoneId::Cpu => "hardware.zone.cpu",
            ZoneId::Vrm => "hardware.zone.vrm",
            ZoneId::Memory => "hardware.zone.memory",
            ZoneId::Storage => "hardware.zone.storage",
            ZoneId::Pcie => "hardware.zone.pcie",
            ZoneId::Chipset => "hardware.zone.chipset",
            ZoneId::Network => "hardware.zone.network",
            ZoneId::Io => "hardware.zone.io",
            ZoneId::Power => "hardware.zone.power",
        }
    }

    /// The product icon shown on the zone's vector badge.
    pub fn icon_name(self) -> &'static str {
        match self {
            ZoneId::Cpu => "CpuIcon",
            ZoneId::Vrm => "BoltIcon",
            ZoneId::Memory => "MemoryIcon",
            ZoneId::Storage => "DiskIcon",
            ZoneId::Pcie => "GpuIcon",
            ZoneId::Chipset => "MicrochipIcon",
            ZoneId::Network => "NetworkIcon",
            ZoneId::Io => "UsbIcon",
            ZoneId::Power => "PlugIcon",
        }
    }

    /// The scene part whose status colours the zone badge.
    pub fn part(self) -> Option<PartId> {
        match self {
            ZoneId::Cpu => Some(PartId::Cpu(0)),
            ZoneId::Vrm => Some(PartId::Vrm),
            ZoneId::Memory => Some(PartId::Ram(0)),
            ZoneId::Storage => Some(PartId::M2(0)),
            ZoneId::Pcie => Some(PartId::Gpu(0)),
            ZoneId::Chipset => Some(PartId::Chipset),
            ZoneId::Network => Some(PartId::Nic(0)),
            ZoneId::Io => Some(PartId::Io),
            ZoneId::Power => None,
        }
    }

    /// The hardware audit entry a zone check expands. Board-level blocks
    /// (VRM, chipset, I/O, power) fall back to the board entry.
    pub fn audit_part(self) -> Option<PartId> {
        match self {
            ZoneId::Cpu => Some(PartId::Cpu(0)),
            ZoneId::Memory => Some(PartId::Ram(0)),
            ZoneId::Storage => Some(PartId::M2(0)),
            ZoneId::Pcie => Some(PartId::Gpu(0)),
            ZoneId::Network => Some(PartId::Nic(0)),
            ZoneId::Vrm | ZoneId::Chipset | ZoneId::Io | ZoneId::Power => None,
        }
    }
}

/// A functional block on the board: where its vector badge floats, the
/// rectangle it highlights on the board plane, and the part it reports on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircuitZone {
    pub id: ZoneId,
    pub anchor: Vec3,
    /// `x0, z0, x1, z1` on the board plane.
    pub bounds: [f32; 4],
}

/// The circuit zones of a machine form. Only the desktop board has
/// inspectable zones; portable shells return none.
pub fn zones_for(form: DeviceForm, counts: &BoardCounts) -> Vec<CircuitZone> {
    if form != DeviceForm::Board {
        return Vec::new();
    }
    let dual = counts.cpus > 1;
    let cpu = if dual {
        CircuitZone {
            id: ZoneId::Cpu,
            anchor: Vec3::new(-3.6, 2.5, -4.4),
            bounds: [-9.3, -6.8, 2.1, -2.0],
        }
    } else {
        CircuitZone {
            id: ZoneId::Cpu,
            anchor: Vec3::new(-3.0, 2.5, -3.6),
            bounds: [-5.9, -6.5, -0.1, -0.7],
        }
    };
    let vrm = if dual {
        CircuitZone {
            id: ZoneId::Vrm,
            anchor: Vec3::new(-3.4, 3.0, -8.2),
            bounds: [-11.5, -9.3, 2.2, -6.7],
        }
    } else {
        CircuitZone {
            id: ZoneId::Vrm,
            anchor: Vec3::new(-8.7, 3.0, -4.0),
            bounds: [-9.9, -8.9, -5.6, -0.2],
        }
    };
    vec![
        cpu,
        vrm,
        CircuitZone {
            id: ZoneId::Memory,
            anchor: Vec3::new(6.7, 3.4, -2.8),
            bounds: [4.2, -8.6, 9.2, 3.0],
        },
        CircuitZone {
            id: ZoneId::Storage,
            anchor: Vec3::new(-6.0, 2.2, 1.5),
            bounds: [-10.1, -0.1, -1.9, 3.1],
        },
        CircuitZone {
            id: ZoneId::Pcie,
            anchor: Vec3::new(-3.4, 3.4, 7.4),
            bounds: [-8.9, 5.2, 2.1, 9.6],
        },
        CircuitZone {
            id: ZoneId::Chipset,
            anchor: Vec3::new(2.0, 2.5, 2.4),
            bounds: [0.1, 0.5, 3.9, 4.3],
        },
        CircuitZone {
            id: ZoneId::Network,
            anchor: Vec3::new(-6.15, 2.8, -10.5),
            bounds: [-8.5, -11.7, -3.7, -9.6],
        },
        CircuitZone {
            id: ZoneId::Io,
            anchor: Vec3::new(-0.6, 3.2, -11.0),
            bounds: [-3.9, -11.9, 2.7, -10.2],
        },
        CircuitZone {
            id: ZoneId::Power,
            anchor: Vec3::new(10.6, 2.5, -3.0),
            bounds: [9.9, -5.7, 11.3, -0.3],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::{ZoneId, zones_for};
    use crate::hardware_scene::board::{BoardCounts, DeviceForm};

    #[test]
    fn the_board_exposes_every_circuit_zone_and_portable_forms_none() {
        let zones = zones_for(DeviceForm::Board, &BoardCounts::default());
        let ids: Vec<ZoneId> = zones.iter().map(|zone| zone.id).collect();
        assert_eq!(ids, ZoneId::ALL.to_vec());
        for zone in &zones {
            let [x0, z0, x1, z1] = zone.bounds;
            assert!(x0 < x1 && z0 < z1, "{:?} bounds", zone.id);
        }
        assert!(zones_for(DeviceForm::Laptop, &BoardCounts::default()).is_empty());
        assert!(zones_for(DeviceForm::Tablet, &BoardCounts::default()).is_empty());
    }

    #[test]
    fn every_zone_has_a_label_icon_and_stable_key() {
        for zone in ZoneId::ALL {
            assert!(!zone.key().is_empty());
            assert!(zone.label_key().starts_with("hardware.zone."));
            assert!(zone.icon_name().ends_with("Icon"));
        }
    }
}
