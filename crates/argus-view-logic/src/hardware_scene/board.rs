//! The vector motherboard's parts and their layout: every part is a small
//! set of axis-aligned boxes (x right, y up, z toward the front edge of the
//! board), placed from the hardware that is actually present. Missing parts
//! leave an empty slot instead of inventing a device.
use super::math::Vec3;

/// The board is 24 units square, its top surface at y = 0 and its back edge
/// (where the I/O panel sits) at z = -12.
pub const BOARD_HALF: f32 = 12.;
pub const MAX_RAM_SLOTS: u8 = 4;
/// M.2 bays and SATA drive trays the board can show.
pub const M2_BAYS: u8 = 2;
pub const SATA_BAYS: u8 = 2;
/// PCIe slots and network ports the board can show.
pub const GPU_SLOTS: u8 = 2;
pub const NIC_PORTS: u8 = 2;
/// Processor sockets the board can show (single and dual socket).
pub const MAX_CPU_SOCKETS: u8 = 2;

/// A part of the board the scene can draw, pick and annotate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PartId {
    Board,
    Cpu(u8),
    Ram(u8),
    M2(u8),
    Sata(u8),
    Gpu(u8),
    Nic(u8),
    Vrm,
    Chipset,
    SelfCheck,
    Io,
}

impl PartId {
    /// The stable name used by test controls and part state maps.
    pub fn key(self) -> String {
        match self {
            PartId::Board => "board".into(),
            PartId::Cpu(index) => format!("cpu{index}"),
            PartId::Ram(index) => format!("ram{index}"),
            PartId::M2(index) => format!("m2_{index}"),
            PartId::Sata(index) => format!("sata{index}"),
            PartId::Gpu(index) => format!("gpu{index}"),
            PartId::Nic(index) => format!("nic{index}"),
            PartId::Vrm => "vrm".into(),
            PartId::Chipset => "chipset".into(),
            PartId::SelfCheck => "selfcheck".into(),
            PartId::Io => "io".into(),
        }
    }

    /// The locale key of the part's name.
    pub fn label_key(self) -> &'static str {
        match self {
            PartId::Board => "hardware.part.board",
            PartId::Cpu(_) => "hardware.part.cpu",
            PartId::Ram(_) => "hardware.part.memory",
            PartId::M2(_) | PartId::Sata(_) => "hardware.part.disk",
            PartId::Gpu(_) => "hardware.part.gpu",
            PartId::Nic(_) => "hardware.part.nic",
            PartId::Vrm => "hardware.part.vrm",
            PartId::Chipset => "hardware.part.chipset",
            PartId::SelfCheck => "hardware.part.selfcheck",
            PartId::Io => "hardware.part.io",
        }
    }

    /// The group a part belongs to for annotations and summaries.
    pub fn kind(self) -> PartKind {
        match self {
            PartId::Board => PartKind::Board,
            PartId::Cpu(_) => PartKind::Cpu,
            PartId::Ram(_) => PartKind::Memory,
            PartId::M2(_) | PartId::Sata(_) => PartKind::Disk,
            PartId::Gpu(_) => PartKind::Gpu,
            PartId::Nic(_) => PartKind::Nic,
            PartId::Vrm => PartKind::Vrm,
            PartId::Chipset => PartKind::Chipset,
            PartId::SelfCheck => PartKind::SelfCheck,
            PartId::Io => PartKind::Io,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    Board,
    Cpu,
    Memory,
    Disk,
    Gpu,
    Nic,
    Vrm,
    Chipset,
    SelfCheck,
    Io,
}

/// The base colour family a part is drawn in before status colouring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorRole {
    Board,
    Socket,
    Chip,
    Memory,
    MemorySlot,
    Storage,
    StorageEmpty,
    Gpu,
    GpuEmpty,
    Nic,
    Heatsink,
    Metal,
    Button,
    Connector,
}

/// A box in board space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box3 {
    pub center: Vec3,
    pub size: Vec3,
}

impl Box3 {
    pub const fn new(center: Vec3, size: Vec3) -> Box3 {
        Box3 { center, size }
    }

    pub fn min(&self) -> Vec3 {
        Vec3::new(
            self.center.x - self.size.x * 0.5,
            self.center.y - self.size.y * 0.5,
            self.center.z - self.size.z * 0.5,
        )
    }

    pub fn max(&self) -> Vec3 {
        Vec3::new(
            self.center.x + self.size.x * 0.5,
            self.center.y + self.size.y * 0.5,
            self.center.z + self.size.z * 0.5,
        )
    }

    /// The eight corners, bottom ring first (y -), then the top ring (y +),
    /// each ring in (-x,-z), (+x,-z), (+x,+z), (-x,+z) order.
    pub fn corners(&self) -> [Vec3; 8] {
        let (min, max) = (self.min(), self.max());
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ]
    }
}

/// Decoration that makes a part readable beyond its boxes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PartDeco {
    None,
    /// A grid of pins or pads on the chip's top face.
    Pins {
        columns: u8,
        rows: u8,
    },
    /// Cooling fins along the box's long axis.
    Fins {
        count: u8,
    },
    /// A fan on top of the box, its spin driven by the part's activity.
    Fan {
        radius: f32,
    },
    /// A small button face with a ring.
    Button,
    /// An RJ45-style network socket with a latch.
    Socket,
    /// Small cylindrical capacitors beside a box.
    Capacitors {
        count: u8,
    },
}

/// A drawable part: its boxes, the colour family, the label anchor and its
/// decoration. Empty parts (a RAM slot, a PCIe slot without a card, an M.2
/// bay without a drive) are still shapes, with `empty` set, so the board
/// shows the slot rather than an imaginary device.
#[derive(Clone, Debug, PartialEq)]
pub struct PartShape {
    pub id: PartId,
    pub role: ColorRole,
    pub boxes: Vec<Box3>,
    pub anchor: Vec3,
    pub deco: PartDeco,
    pub empty: bool,
}

/// How many of each part the board should show, from the hardware present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardCounts {
    pub cpus: u8,
    pub ram_slots: u8,
    pub ram_used: u8,
    pub disks: u8,
    pub gpus: u8,
    pub nics: u8,
}

impl Default for BoardCounts {
    fn default() -> BoardCounts {
        BoardCounts {
            cpus: 1,
            ram_slots: MAX_RAM_SLOTS,
            ram_used: 0,
            disks: 0,
            gpus: 0,
            nics: 0,
        }
    }
}

/// RAM slot center along x, in slot order.
fn ram_x(index: u8) -> f32 {
    1.9 + index as f32 * 1.5
}

/// PCIe slot center along z, in slot order.
fn gpu_z(index: u8) -> f32 {
    6.6 + index as f32 * 3.3
}

/// Network port center along x, in port order.
fn nic_x(index: u8) -> f32 {
    -10.2 + index as f32 * 3.2
}

/// Builds the board's parts for the given hardware counts.
pub fn layout(counts: &BoardCounts) -> Vec<PartShape> {
    let mut parts = Vec::new();

    // PCB: a slab under the top surface, drawn as the board's base.
    parts.push(PartShape {
        id: PartId::Board,
        role: ColorRole::Board,
        boxes: vec![Box3::new(
            Vec3::new(0., -0.22, 0.),
            Vec3::new(24., 0.44, 24.),
        )],
        anchor: Vec3::new(0., 0., 0.),
        deco: PartDeco::None,
        empty: false,
    });

    // CPU sockets and chip packages: the single socket keeps its full size,
    // a dual-socket board stacks two smaller sockets above the M.2 bays.
    let cpus = counts.cpus.clamp(1, MAX_CPU_SOCKETS);
    for index in 0..cpus {
        let (z, socket, chip, pins) = if cpus == 1 {
            (-4.6, 5.4, 3.3, 7)
        } else if index == 0 {
            (-8.0, 4.4, 2.8, 6)
        } else {
            (-3.0, 4.4, 2.8, 6)
        };
        parts.push(PartShape {
            id: PartId::Cpu(index),
            role: ColorRole::Socket,
            boxes: vec![
                Box3::new(Vec3::new(-3.6, 0.12, z), Vec3::new(socket, 0.24, socket)),
                Box3::new(Vec3::new(-3.6, 0.42, z), Vec3::new(chip, 0.36, chip)),
            ],
            anchor: Vec3::new(-3.6, 1.1, z),
            deco: PartDeco::Pins {
                columns: pins,
                rows: pins,
            },
            empty: false,
        });
    }

    // VRM heatsink to the left of the CPU, with capacitors between them.
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vec![
            Box3::new(Vec3::new(-8.7, 0.9, -4.6), Vec3::new(2.2, 1.8, 7.4)),
            Box3::new(Vec3::new(-6.9, 0.35, -4.6), Vec3::new(0.8, 0.7, 6.2)),
        ],
        anchor: Vec3::new(-8.7, 2.3, -4.6),
        deco: PartDeco::Fins { count: 12 },
        empty: false,
    });

    // RAM slots: one part per slot so each stick can carry its own state.
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = ram_x(index);
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 0.16, -2.8),
            Vec3::new(0.62, 0.32, 11.4),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.0, -2.8),
                Vec3::new(0.5, 1.45, 10.4),
            ));
        }
        parts.push(PartShape {
            id: PartId::Ram(index),
            role: if used {
                ColorRole::Memory
            } else {
                ColorRole::MemorySlot
            },
            boxes,
            anchor: Vec3::new(x, if used { 2.1 } else { 0.6 }, -2.8),
            deco: PartDeco::None,
            empty: !used,
        });
    }

    // M.2 bays below the CPU, then SATA trays at the right edge.
    let mut disks_left = counts.disks;
    for bay in 0..M2_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let z = 0.2 + bay as f32 * 3.0;
        let mut boxes = vec![Box3::new(
            Vec3::new(-4.6, 0.14, z),
            Vec3::new(9.4, 0.28, 1.9),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(-4.6, 0.5, z),
                Vec3::new(8.6, 0.42, 1.45),
            ));
        }
        parts.push(PartShape {
            id: PartId::M2(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes,
            anchor: Vec3::new(-4.6, if used { 1.2 } else { 0.6 }, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    for bay in 0..SATA_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let z = 7.2 + bay as f32 * 3.4;
        let mut boxes = vec![Box3::new(Vec3::new(4.6, 0.5, z), Vec3::new(5.4, 0.95, 2.8))];
        if used {
            boxes.push(Box3::new(Vec3::new(4.6, 1.1, z), Vec3::new(4.6, 0.35, 2.2)));
        }
        parts.push(PartShape {
            id: PartId::Sata(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes,
            anchor: Vec3::new(4.6, if used { 1.9 } else { 1.2 }, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }

    // PCIe slots and graphics cards along the front half of the board.
    let gpus = counts.gpus.min(GPU_SLOTS);
    for index in 0..GPU_SLOTS {
        let z = gpu_z(index);
        let used = index < gpus;
        let mut boxes = vec![Box3::new(
            Vec3::new(-4.4, 0.18, z),
            Vec3::new(12.4, 0.36, 0.9),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(-4.4, 1.05, z),
                Vec3::new(11.6, 1.4, 3.0),
            ));
        }
        parts.push(PartShape {
            id: PartId::Gpu(index),
            role: if used {
                ColorRole::Gpu
            } else {
                ColorRole::GpuEmpty
            },
            boxes,
            anchor: Vec3::new(-4.4, if used { 2.4 } else { 0.9 }, z),
            deco: if used {
                PartDeco::Fan { radius: 1.05 }
            } else {
                PartDeco::None
            },
            empty: !used,
        });
    }

    // Chipset heatsink.
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(8.3, 0.55, 3.0),
            Vec3::new(3.2, 1.1, 3.2),
        )],
        anchor: Vec3::new(8.3, 1.5, 3.0),
        deco: PartDeco::Fins { count: 6 },
        empty: false,
    });

    // Network chips and sockets along the back edge.
    let nics = counts.nics.clamp(1, NIC_PORTS);
    for index in 0..nics {
        let x = nic_x(index);
        let present = index < counts.nics.min(NIC_PORTS);
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![
                Box3::new(Vec3::new(x + 0.6, 0.35, -9.8), Vec3::new(2.2, 0.7, 2.2)),
                Box3::new(Vec3::new(x, 0.8, -11.3), Vec3::new(1.9, 1.6, 1.1)),
            ],
            anchor: Vec3::new(x, 1.9, -11.3),
            deco: PartDeco::Socket,
            empty: !present,
        });
    }

    // Rear I/O shield with ports.
    let mut io_boxes = vec![Box3::new(
        Vec3::new(2.6, 1.2, -11.75),
        Vec3::new(13.4, 1.7, 0.8),
    )];
    for port in 0..5 {
        io_boxes.push(Box3::new(
            Vec3::new(-2.2 + port as f32 * 2.3, 1.15, -11.25),
            Vec3::new(1.5, 0.95, 0.5),
        ));
    }
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(2.6, 2.5, -11.75),
        deco: PartDeco::None,
        empty: false,
    });

    // Self-check button at the front edge.
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(9.6, 0.35, 9.6), Vec3::new(2.6, 0.7, 2.6)),
            Box3::new(Vec3::new(9.6, 0.85, 9.6), Vec3::new(1.4, 0.35, 1.4)),
        ],
        anchor: Vec3::new(9.6, 1.6, 9.6),
        deco: PartDeco::Button,
        empty: false,
    });

    parts
}

/// The parts that should be labelled on the board (slots without hardware
/// are left out; the first network port is always labelled).
pub fn annotated_parts(parts: &[PartShape]) -> Vec<PartId> {
    parts
        .iter()
        .filter(|part| !part.empty && !matches!(part.id, PartId::Board | PartId::Io | PartId::Vrm))
        .map(|part| part.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{BoardCounts, MAX_RAM_SLOTS, PartId, layout};

    #[test]
    fn the_layout_adapts_to_the_hardware_present() {
        let full = BoardCounts {
            cpus: 1,
            ram_slots: 4,
            ram_used: 2,
            disks: 3,
            gpus: 2,
            nics: 2,
        };
        let parts = layout(&full);
        let ids: Vec<PartId> = parts.iter().map(|part| part.id).collect();
        for expected in [
            PartId::Board,
            PartId::Cpu(0),
            PartId::Ram(0),
            PartId::Ram(3),
            PartId::M2(0),
            PartId::M2(1),
            PartId::Gpu(0),
            PartId::Gpu(1),
            PartId::Nic(0),
            PartId::Nic(1),
            PartId::Vrm,
            PartId::Chipset,
            PartId::SelfCheck,
            PartId::Io,
        ] {
            assert!(ids.contains(&expected), "missing {expected:?}");
        }
        assert!(!parts.iter().find(|p| p.id == PartId::Ram(0)).unwrap().empty);
        assert!(parts.iter().find(|p| p.id == PartId::Ram(2)).unwrap().empty);
        assert!(!parts.iter().find(|p| p.id == PartId::M2(0)).unwrap().empty);
        assert!(!parts.iter().find(|p| p.id == PartId::M2(1)).unwrap().empty);
        assert!(
            !parts
                .iter()
                .find(|p| p.id == PartId::Sata(0))
                .unwrap()
                .empty
        );
        assert!(
            parts
                .iter()
                .find(|p| p.id == PartId::Sata(1))
                .unwrap()
                .empty
        );
        assert_eq!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::Gpu(_)))
                .count(),
            2
        );
    }

    #[test]
    fn an_empty_machine_still_shows_slots_and_no_phantom_devices() {
        let parts = layout(&BoardCounts {
            cpus: 1,
            ram_slots: 2,
            ram_used: 0,
            disks: 0,
            gpus: 0,
            nics: 0,
        });
        assert_eq!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::Ram(_)))
                .count(),
            2
        );
        assert!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::Ram(_)))
                .all(|p| p.empty)
        );
        assert!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::Gpu(_) | PartId::M2(_) | PartId::Sata(_)))
                .all(|p| p.empty)
        );
        assert_eq!(MAX_RAM_SLOTS, 4);
        let nic = parts.iter().find(|p| p.id == PartId::Nic(0)).unwrap();
        assert!(
            nic.empty,
            "a network port without an adapter is not a device"
        );
    }

    #[test]
    fn dual_socket_boards_show_two_cpu_parts() {
        let parts = layout(&BoardCounts {
            cpus: 2,
            ..BoardCounts::default()
        });
        let cpus: Vec<&super::PartShape> = parts
            .iter()
            .filter(|part| matches!(part.id, PartId::Cpu(_)))
            .collect();
        assert_eq!(cpus.len(), 2);
        assert_eq!(cpus[0].id, PartId::Cpu(0));
        assert_eq!(cpus[1].id, PartId::Cpu(1));
        assert!(cpus.iter().all(|part| !part.empty));
        assert!(cpus[0].anchor.z < cpus[1].anchor.z);
    }

    #[test]
    fn part_keys_are_stable_and_unique() {
        let parts = layout(&BoardCounts::default());
        let mut keys: Vec<String> = parts.iter().map(|part| part.id.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), parts.len());
        assert_eq!(PartId::Cpu(0).key(), "cpu0");
        assert_eq!(PartId::Cpu(1).key(), "cpu1");
        assert_eq!(PartId::Ram(2).key(), "ram2");
        assert_eq!(PartId::M2(1).key(), "m2_1");
        assert_eq!(PartId::Gpu(0).key(), "gpu0");
        assert_eq!(PartId::Nic(1).key(), "nic1");
    }
}
