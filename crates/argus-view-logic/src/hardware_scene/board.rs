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
    /// The aluminium shell of a portable device.
    Chassis,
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
    /// A laptop shell: the screen and the keyboard deck are painted on its
    /// boxes instead of a circuit board.
    Laptop,
    /// A tablet shell: the display, kickstand and keyboard cover are painted
    /// on its boxes.
    Tablet,
    /// A processor package: the integrated heat spreader with its corner
    /// marks and inner die outline.
    CpuSocket,
    /// A memory module: heat spreader grooves and a label sticker.
    Memory,
    /// An M.2 module: label sticker and mounting screw.
    M2,
    /// A chipset heatsink: inner plate, diagonal accent and logo circle.
    Chipset,
    /// A SATA drive tray: connector notch and status LED.
    Sata,
    /// A ProArt VRM heatsink: gold geometric arcs and diagonal lines.
    ProArtVrm,
    /// The ProArt top heatsink bar with its gold rule and lettering marks.
    ProArtBar,
    /// A ProArt M.2 armour bar with gold edges and cut-corner accents.
    ProArtArmor,
    /// The ProArt chipset heatsink: silver diagonal stripes, gold frame,
    /// corner triangle and logo mark.
    ProArtChipset,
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

/// Shared coordinates of the built-in desktop board, following the ASUS
/// ProArt Z790-CREATOR WIFI layout in the reference photos: rear I/O and the
/// tall VRM shroud on the left, CPU socket in the upper middle, four DIMM
/// slots on the right, PCIe slots and M.2 armour across the lower half and
/// the ProArt chipset heatsink at the lower right.
pub(super) const CPU_SINGLE_CENTER: (f32, f32) = (-1.5, -3.8);
pub(super) const CPU_SINGLE_SOCKET: f32 = 5.4;
pub(super) const CPU_SINGLE_CHIP: f32 = 3.2;
pub(super) const CPU_DUAL_CENTERS: [(f32, f32); 2] = [(-3.2, -3.8), (0.8, -3.8)];
pub(super) const CPU_DUAL_SOCKET: f32 = 3.6;
pub(super) const CPU_DUAL_CHIP: f32 = 2.2;
pub(super) const RAM_FIRST_X: f32 = 3.5;
pub(super) const RAM_PITCH: f32 = 1.35;
pub(super) const RAM_Z: f32 = -2.9;
pub(super) const RAM_SLOT_LENGTH: f32 = 10.6;
pub(super) const GPU_SLOT_X: f32 = -3.6;
pub(super) const GPU_SLOT_Z: [f32; 2] = [3.6, 7.1];
pub(super) const GPU_SLOT_LENGTH: f32 = 10.0;
pub(super) const CHIPSET_CENTER: (f32, f32) = (5.0, 5.0);
pub(super) const CHIPSET_SIZE: f32 = 5.2;
pub(super) const M2_CENTERS: [(f32, f32); 2] = [(-0.5, 1.4), (-3.5, 5.5)];
pub(super) const M2_SIZES: [(f32, f32); 2] = [(18.0, 1.8), (11.0, 1.5)];
pub(super) const SATA_CENTERS: [(f32, f32); 2] = [(10.4, 3.4), (10.4, 6.6)];
pub(super) const NIC_CENTERS: [(f32, f32); 2] = [(-11.45, -6.2), (-11.45, -4.5)];

/// The processor socket layouts for a single or dual socket board:
/// `(x, z, socket size, chip size)`.
pub(super) fn cpu_sockets(cpus: u8) -> Vec<(f32, f32, f32, f32)> {
    if cpus.clamp(1, MAX_CPU_SOCKETS) == 1 {
        vec![(
            CPU_SINGLE_CENTER.0,
            CPU_SINGLE_CENTER.1,
            CPU_SINGLE_SOCKET,
            CPU_SINGLE_CHIP,
        )]
    } else {
        CPU_DUAL_CENTERS
            .iter()
            .map(|&(x, z)| (x, z, CPU_DUAL_SOCKET, CPU_DUAL_CHIP))
            .collect()
    }
}

/// RAM slot center along x, in slot order.
pub(super) fn ram_x(index: u8) -> f32 {
    RAM_FIRST_X + index as f32 * RAM_PITCH
}

/// Network port center along the rear I/O edge, in port order.
pub(super) fn nic_position(index: u8) -> (f32, f32) {
    NIC_CENTERS
        .get(index as usize)
        .copied()
        .unwrap_or(NIC_CENTERS[0])
}

/// The machine form the hardware center draws: a desktop motherboard or a
/// portable device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceForm {
    /// A desktop motherboard.
    #[default]
    Board,
    /// An Apple laptop (MacBook style).
    Laptop,
    /// A Surface Pro tablet.
    Tablet,
}

impl DeviceForm {
    /// The stable name used by test controls and state maps.
    pub fn key(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Laptop => "laptop",
            Self::Tablet => "tablet",
        }
    }

    /// The locale key of the model's name in the scene toolbar.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Board => "hardware.scene.formBoard",
            Self::Laptop => "hardware.scene.formLaptop",
            Self::Tablet => "hardware.scene.formTablet",
        }
    }

    /// The product icon name shown on the scene toolbar's model button.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Board => "ComputerIcon",
            Self::Laptop => "LaptopIcon",
            Self::Tablet => "TabletIcon",
        }
    }

    /// The next model in the scene toolbar's cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Board => Self::Laptop,
            Self::Laptop => Self::Tablet,
            Self::Tablet => Self::Board,
        }
    }

    /// Detects the machine form from the firmware identity strings and
    /// whether a battery is present. Tablets are named Surface, tablet or
    /// slate; laptops are Apple, MacBook, laptop or notebook models and any
    /// battery-backed machine that is not named as a desktop; desktops are
    /// named desktop, workstation or tower models, or machines without a
    /// battery.
    pub fn detect(manufacturer: &str, product: &str, family: &str, has_battery: bool) -> Self {
        let identity = [manufacturer, product, family]
            .join(" ")
            .to_ascii_lowercase();
        if identity.contains("surface") || identity.contains("tablet") || identity.contains("slate")
        {
            return Self::Tablet;
        }
        if identity.contains("apple")
            || identity.contains("macbook")
            || identity.contains("laptop")
            || identity.contains("notebook")
        {
            return Self::Laptop;
        }
        if identity.contains("desktop")
            || identity.contains("workstation")
            || identity.contains("tower")
            || identity.contains("all-in-one")
        {
            return Self::Board;
        }
        if has_battery {
            Self::Laptop
        } else {
            Self::Board
        }
    }
}

/// Builds the parts for the given machine form and hardware counts.
pub fn layout_for(form: DeviceForm, counts: &BoardCounts) -> Vec<PartShape> {
    match form {
        DeviceForm::Board => layout(counts),
        DeviceForm::Laptop => layout_laptop(counts),
        DeviceForm::Tablet => layout_tablet(counts),
    }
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

    // CPU sockets and chip packages: a single socket sits in the middle of
    // the board, a dual-socket board places two smaller sockets side by side.
    let sockets = cpu_sockets(counts.cpus);
    for (index, &(x, z, socket, chip)) in sockets.iter().enumerate() {
        parts.push(PartShape {
            id: PartId::Cpu(index as u8),
            role: ColorRole::Socket,
            boxes: vec![
                Box3::new(Vec3::new(x, 0.14, z), Vec3::new(socket, 0.28, socket)),
                Box3::new(Vec3::new(x, 0.54, z), Vec3::new(chip, 0.5, chip)),
            ],
            anchor: Vec3::new(x, 1.2, z),
            deco: PartDeco::CpuSocket,
            empty: false,
        });
    }

    // ProArt VRM heatsinks: the tall left I/O shroud, the angular blocks
    // beside the socket and the "Power Up Your Imagination" bar above it.
    let (vrm_boxes, vrm_anchor) = if sockets.len() == 1 {
        (
            vec![
                Box3::new(Vec3::new(-10.0, 1.2, -4.6), Vec3::new(2.8, 2.4, 12.4)),
                Box3::new(Vec3::new(-6.75, 0.95, -7.2), Vec3::new(3.7, 1.9, 7.6)),
                Box3::new(Vec3::new(-6.75, 0.85, -1.6), Vec3::new(3.7, 1.7, 3.6)),
                Box3::new(Vec3::new(-1.5, 0.75, -8.4), Vec3::new(5.8, 1.5, 1.6)),
            ],
            Vec3::new(-8.0, 2.9, -5.0),
        )
    } else {
        (
            vec![
                Box3::new(Vec3::new(-10.0, 1.2, -4.6), Vec3::new(2.8, 2.4, 12.4)),
                Box3::new(Vec3::new(-7.2, 0.95, -7.2), Vec3::new(2.8, 1.9, 7.6)),
                Box3::new(Vec3::new(-7.2, 0.85, -1.6), Vec3::new(2.8, 1.7, 3.6)),
                Box3::new(Vec3::new(-1.2, 0.75, -8.4), Vec3::new(6.6, 1.5, 1.6)),
            ],
            Vec3::new(-8.0, 2.9, -5.0),
        )
    };
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vrm_boxes,
        anchor: vrm_anchor,
        deco: PartDeco::ProArtVrm,
        empty: false,
    });

    // RAM slots: four long vertical slots on the right side, one part per
    // slot so each stick can carry its own state.
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = ram_x(index);
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 0.16, RAM_Z),
            Vec3::new(0.62, 0.32, RAM_SLOT_LENGTH),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.02, RAM_Z),
                Vec3::new(0.52, 1.5, RAM_SLOT_LENGTH - 1.0),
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
            anchor: Vec3::new(x, if used { 2.15 } else { 0.65 }, RAM_Z),
            deco: if used {
                PartDeco::Memory
            } else {
                PartDeco::None
            },
            empty: !used,
        });
    }

    // M.2 bays as the long ProArt armour bars across the lower half, then
    // the SATA port stacks on the right edge.
    let mut disks_left = counts.disks;
    for bay in 0..M2_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let (x, z) = M2_CENTERS[bay as usize];
        let (width, depth) = M2_SIZES[bay as usize];
        parts.push(PartShape {
            id: PartId::M2(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes: vec![Box3::new(
                Vec3::new(x, 0.5, z),
                Vec3::new(width, 1.0, depth),
            )],
            anchor: Vec3::new(x, 1.35, z),
            deco: PartDeco::ProArtArmor,
            empty: !used,
        });
    }
    for bay in 0..SATA_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let (x, z) = SATA_CENTERS[bay as usize];
        let mut boxes = vec![Box3::new(Vec3::new(x, 0.45, z), Vec3::new(1.5, 0.9, 2.4))];
        if used {
            boxes.push(Box3::new(Vec3::new(x, 0.98, z), Vec3::new(1.0, 0.35, 1.9)));
        }
        parts.push(PartShape {
            id: PartId::Sata(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes,
            anchor: Vec3::new(x, if used { 1.75 } else { 1.15 }, z),
            deco: PartDeco::Sata,
            empty: !used,
        });
    }

    // PCIe slots and graphics cards along the front half of the board.
    let gpus = counts.gpus.min(GPU_SLOTS);
    for index in 0..GPU_SLOTS {
        let z = GPU_SLOT_Z[index as usize];
        let used = index < gpus;
        let mut boxes = vec![Box3::new(
            Vec3::new(GPU_SLOT_X, 0.19, z),
            Vec3::new(GPU_SLOT_LENGTH, 0.38, 0.85),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(GPU_SLOT_X, 1.15, z),
                Vec3::new(GPU_SLOT_LENGTH - 0.8, 1.5, 2.2),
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
            anchor: Vec3::new(GPU_SLOT_X, if used { 2.4 } else { 0.9 }, z),
            deco: if used {
                PartDeco::Fan { radius: 1.05 }
            } else {
                PartDeco::None
            },
            empty: !used,
        });
    }

    // ProArt chipset heatsink at the lower right.
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(CHIPSET_CENTER.0, 0.55, CHIPSET_CENTER.1),
            Vec3::new(CHIPSET_SIZE, 1.1, CHIPSET_SIZE),
        )],
        anchor: Vec3::new(CHIPSET_CENTER.0, 1.65, CHIPSET_CENTER.1),
        deco: PartDeco::ProArtChipset,
        empty: false,
    });

    // Network sockets on the rear I/O edge.
    let nics = counts.nics.clamp(1, NIC_PORTS);
    for index in 0..nics {
        let (x, z) = nic_position(index);
        let present = index < counts.nics.min(NIC_PORTS);
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![Box3::new(Vec3::new(x, 0.75, z), Vec3::new(0.9, 1.5, 1.55))],
            anchor: Vec3::new(x + 0.4, 1.8, z),
            deco: PartDeco::Socket,
            empty: !present,
        });
    }

    // Rear I/O strip and ports along the left edge.
    let io_boxes = vec![
        Box3::new(Vec3::new(-11.55, 0.9, -4.6), Vec3::new(0.7, 1.8, 12.4)),
        Box3::new(Vec3::new(-11.75, 0.9, -10.0), Vec3::new(0.5, 1.2, 1.0)),
        Box3::new(Vec3::new(-11.75, 0.9, -8.8), Vec3::new(0.5, 1.2, 1.0)),
        Box3::new(Vec3::new(-11.75, 0.9, -7.6), Vec3::new(0.5, 1.2, 1.0)),
        Box3::new(Vec3::new(-11.75, 0.85, -3.0), Vec3::new(0.5, 1.0, 0.9)),
        Box3::new(Vec3::new(-11.75, 0.85, -1.6), Vec3::new(0.5, 1.0, 0.9)),
        Box3::new(Vec3::new(-11.75, 0.8, 0.2), Vec3::new(0.5, 0.9, 0.8)),
    ];
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(-11.5, 2.5, -4.8),
        deco: PartDeco::None,
        empty: false,
    });

    // Self-check button on the front edge.
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(7.0, 0.25, 11.0), Vec3::new(1.6, 0.5, 1.4)),
            Box3::new(Vec3::new(7.0, 0.65, 11.0), Vec3::new(0.8, 0.3, 0.7)),
        ],
        anchor: Vec3::new(7.0, 1.35, 11.0),
        deco: PartDeco::Button,
        empty: false,
    });

    parts
}

/// An open Apple laptop: an aluminium deck with the rear hardware exposed,
/// an upright display lid and the internal parts laid out like the board.
fn layout_laptop(counts: &BoardCounts) -> Vec<PartShape> {
    let mut parts = Vec::new();

    // Aluminium deck and upright display lid.
    parts.push(PartShape {
        id: PartId::Board,
        role: ColorRole::Chassis,
        boxes: vec![
            Box3::new(Vec3::new(0., 0.4, 0.), Vec3::new(22., 0.8, 15.)),
            Box3::new(Vec3::new(0., 6.8, -7.0), Vec3::new(21., 12., 0.7)),
        ],
        anchor: Vec3::new(0., 2.0, 0.),
        deco: PartDeco::Laptop,
        empty: false,
    });

    // Processor, VRM heatsink and memory along the rear of the deck.
    parts.push(PartShape {
        id: PartId::Cpu(0),
        role: ColorRole::Socket,
        boxes: vec![
            Box3::new(Vec3::new(-5.8, 0.95, -4.6), Vec3::new(3.0, 0.25, 3.0)),
            Box3::new(Vec3::new(-5.8, 1.2, -4.6), Vec3::new(1.9, 0.35, 1.9)),
        ],
        anchor: Vec3::new(-5.8, 1.9, -4.6),
        deco: PartDeco::Pins {
            columns: 6,
            rows: 6,
        },
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vec![
            Box3::new(Vec3::new(-8.9, 0.95, -4.6), Vec3::new(1.6, 0.6, 5.0)),
            Box3::new(Vec3::new(-8.0, 0.85, -4.6), Vec3::new(0.6, 0.4, 4.2)),
        ],
        anchor: Vec3::new(-8.9, 1.9, -4.6),
        deco: PartDeco::Fins { count: 8 },
        empty: false,
    });
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = -1.9 + index as f32 * 1.05;
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 0.95, -4.6),
            Vec3::new(0.5, 0.3, 5.2),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.25, -4.6),
                Vec3::new(0.4, 0.85, 4.6),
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
            anchor: Vec3::new(x, if used { 1.9 } else { 1.4 }, -4.6),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    let mut disks_left = counts.disks;
    for bay in 0..M2_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let z = -5.8 + bay as f32 * 1.9;
        let mut boxes = vec![Box3::new(
            Vec3::new(4.0, 0.95, z),
            Vec3::new(3.8, 0.25, 1.4),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(4.0, 1.25, z),
                Vec3::new(3.3, 0.35, 1.0),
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
            anchor: Vec3::new(4.0, if used { 1.8 } else { 1.4 }, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    for bay in 0..SATA_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let z = -5.7 + bay as f32 * 2.4;
        let mut boxes = vec![Box3::new(Vec3::new(8.0, 0.95, z), Vec3::new(3.2, 0.4, 1.8))];
        if used {
            boxes.push(Box3::new(Vec3::new(8.0, 1.25, z), Vec3::new(2.7, 0.3, 1.4)));
        }
        parts.push(PartShape {
            id: PartId::Sata(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes,
            anchor: Vec3::new(8.0, if used { 1.8 } else { 1.4 }, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    if counts.gpus > 0 {
        parts.push(PartShape {
            id: PartId::Gpu(0),
            role: ColorRole::Gpu,
            boxes: vec![Box3::new(
                Vec3::new(7.4, 0.95, 2.8),
                Vec3::new(4.4, 0.5, 3.4),
            )],
            anchor: Vec3::new(7.4, 1.8, 2.8),
            deco: PartDeco::Fan { radius: 0.9 },
            empty: false,
        });
    }
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(8.8, 0.95, 5.8),
            Vec3::new(2.0, 0.5, 1.8),
        )],
        anchor: Vec3::new(8.8, 1.7, 5.8),
        deco: PartDeco::Fins { count: 5 },
        empty: false,
    });
    let nics = counts.nics.clamp(1, NIC_PORTS);
    for index in 0..nics {
        let z = -2.6 + index as f32 * 2.0;
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![Box3::new(
                Vec3::new(-10.5, 0.95, z),
                Vec3::new(1.2, 0.5, 1.2),
            )],
            anchor: Vec3::new(-10.5, 1.6, z),
            deco: PartDeco::Socket,
            empty: index >= counts.nics.min(NIC_PORTS),
        });
    }
    let mut io_boxes = vec![Box3::new(
        Vec3::new(-10.6, 0.95, 2.2),
        Vec3::new(0.5, 0.45, 4.2),
    )];
    for port in 0..4 {
        io_boxes.push(Box3::new(
            Vec3::new(-10.2, 0.95, 0.8 + port as f32 * 1.0),
            Vec3::new(0.5, 0.35, 0.6),
        ));
    }
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(-10.6, 1.7, 2.2),
        deco: PartDeco::None,
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(3.6, 0.95, 0.6), Vec3::new(1.0, 0.4, 1.0)),
            Box3::new(Vec3::new(3.6, 1.15, 0.6), Vec3::new(0.6, 0.25, 0.6)),
        ],
        anchor: Vec3::new(3.6, 1.8, 0.6),
        deco: PartDeco::Button,
        empty: false,
    });

    parts
}

/// A Surface Pro style tablet with its kickstand and keyboard cover, the
/// internal hardware exposed along the lower bezel.
fn layout_tablet(counts: &BoardCounts) -> Vec<PartShape> {
    let mut parts = Vec::new();

    // Tablet, kickstand, keyboard cover and the pen along the top edge.
    parts.push(PartShape {
        id: PartId::Board,
        role: ColorRole::Chassis,
        boxes: vec![
            Box3::new(Vec3::new(0., 6.6, -2.5), Vec3::new(19., 12., 0.8)),
            Box3::new(Vec3::new(0., 4.0, -3.3), Vec3::new(12., 7.5, 0.35)),
            Box3::new(Vec3::new(0., 0.125, -1.0), Vec3::new(10., 0.25, 4.5)),
            Box3::new(Vec3::new(0., 0.125, 4.2), Vec3::new(18.5, 0.25, 7.0)),
            Box3::new(Vec3::new(6.8, 12.9, -2.5), Vec3::new(4.4, 0.3, 0.3)),
        ],
        anchor: Vec3::new(0., 2.0, -2.0),
        deco: PartDeco::Tablet,
        empty: false,
    });

    // Processor, VRM and memory along the lower bezel.
    parts.push(PartShape {
        id: PartId::Cpu(0),
        role: ColorRole::Socket,
        boxes: vec![
            Box3::new(Vec3::new(-6.6, 1.35, -1.9), Vec3::new(2.4, 0.5, 0.9)),
            Box3::new(Vec3::new(-6.6, 1.7, -1.9), Vec3::new(1.6, 0.3, 0.6)),
        ],
        anchor: Vec3::new(-6.6, 2.4, -1.9),
        deco: PartDeco::Pins {
            columns: 5,
            rows: 2,
        },
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(-8.7, 1.35, -1.9),
            Vec3::new(1.2, 0.5, 1.1),
        )],
        anchor: Vec3::new(-8.7, 2.3, -1.9),
        deco: PartDeco::Fins { count: 5 },
        empty: false,
    });
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = -3.6 + index as f32 * 0.95;
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 1.35, -1.9),
            Vec3::new(0.5, 0.45, 0.9),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.75, -1.9),
                Vec3::new(0.4, 0.35, 0.8),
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
            anchor: Vec3::new(x, 2.4, -1.9),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    let mut disks_left = counts.disks;
    for bay in 0..M2_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let x = 0.6 + bay as f32 * 2.1;
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 1.35, -1.9),
            Vec3::new(1.8, 0.45, 0.9),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.75, -1.9),
                Vec3::new(1.5, 0.35, 0.8),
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
            anchor: Vec3::new(x, 2.4, -1.9),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    if counts.gpus > 0 {
        parts.push(PartShape {
            id: PartId::Gpu(0),
            role: ColorRole::Gpu,
            boxes: vec![Box3::new(
                Vec3::new(5.2, 1.4, -1.9),
                Vec3::new(2.6, 0.5, 0.9),
            )],
            anchor: Vec3::new(5.2, 2.4, -1.9),
            deco: PartDeco::Fan { radius: 0.5 },
            empty: false,
        });
    }
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(8.2, 1.4, -1.9),
            Vec3::new(1.4, 0.5, 0.9),
        )],
        anchor: Vec3::new(8.2, 2.4, -1.9),
        deco: PartDeco::Fins { count: 4 },
        empty: false,
    });
    let nics = counts.nics.clamp(1, NIC_PORTS);
    for index in 0..nics {
        let y = 4.2 + index as f32 * 1.6;
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![Box3::new(
                Vec3::new(-9.6, y, -2.5),
                Vec3::new(0.5, 0.9, 0.8),
            )],
            anchor: Vec3::new(-9.6, y + 0.8, -2.5),
            deco: PartDeco::Socket,
            empty: index >= counts.nics.min(NIC_PORTS),
        });
    }
    let mut io_boxes = vec![Box3::new(
        Vec3::new(9.6, 2.2, -2.5),
        Vec3::new(0.4, 2.6, 0.8),
    )];
    for port in 0..3 {
        io_boxes.push(Box3::new(
            Vec3::new(9.6, 1.2 + port as f32 * 0.9, -2.5),
            Vec3::new(0.4, 0.45, 0.6),
        ));
    }
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(9.6, 3.8, -2.5),
        deco: PartDeco::None,
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(8.4, 12.0, -1.9), Vec3::new(1.0, 0.45, 0.5)),
            Box3::new(Vec3::new(8.4, 12.25, -1.9), Vec3::new(0.6, 0.25, 0.4)),
        ],
        anchor: Vec3::new(8.4, 13.0, -1.9),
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
    use super::{
        BoardCounts, ColorRole, DeviceForm, MAX_RAM_SLOTS, PartDeco, PartId, layout, layout_for,
    };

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
        assert!(cpus[0].anchor.x < cpus[1].anchor.x);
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

    #[test]
    fn device_forms_detect_portable_models_from_firmware() {
        assert_eq!(
            DeviceForm::detect("Microsoft Corporation", "Surface Pro 9", "", false),
            DeviceForm::Tablet
        );
        assert_eq!(
            DeviceForm::detect("Apple Inc.", "MacBookPro16,1", "", false),
            DeviceForm::Laptop
        );
        assert_eq!(
            DeviceForm::detect("ASUSTeK COMPUTER INC.", "ROG STRIX", "", false),
            DeviceForm::Board
        );
        assert_eq!(
            DeviceForm::detect("Contoso", "Contoso Workstation 9000", "Desktop", true),
            DeviceForm::Board
        );
        assert_eq!(
            DeviceForm::detect("Contoso", "Contoso Book 14", "", true),
            DeviceForm::Laptop
        );
        assert_eq!(
            DeviceForm::detect("Contoso", "Contoso Slate Pro", "", true),
            DeviceForm::Tablet
        );
        assert_eq!(DeviceForm::Board.next(), DeviceForm::Laptop);
        assert_eq!(DeviceForm::Laptop.next(), DeviceForm::Tablet);
        assert_eq!(DeviceForm::Tablet.next(), DeviceForm::Board);
    }

    #[test]
    fn portable_models_have_a_shell_and_the_hardware_parts() {
        let counts = BoardCounts {
            cpus: 1,
            ram_slots: 2,
            ram_used: 2,
            disks: 1,
            gpus: 1,
            nics: 1,
        };
        for (form, deco) in [
            (DeviceForm::Laptop, PartDeco::Laptop),
            (DeviceForm::Tablet, PartDeco::Tablet),
        ] {
            let parts = layout_for(form, &counts);
            let board = parts.iter().find(|part| part.id == PartId::Board).unwrap();
            assert_eq!(board.role, ColorRole::Chassis);
            assert_eq!(board.deco, deco);
            assert!(
                board.boxes.len() >= 2,
                "{form:?} needs a shell and a screen"
            );
            for expected in [
                PartId::Cpu(0),
                PartId::Ram(0),
                PartId::Ram(1),
                PartId::M2(0),
                PartId::Gpu(0),
                PartId::Nic(0),
                PartId::SelfCheck,
            ] {
                assert!(
                    parts.iter().any(|part| part.id == expected),
                    "{form:?} missing {expected:?}"
                );
            }
            assert!(
                parts
                    .iter()
                    .find(|part| part.id == PartId::Ram(0))
                    .is_some_and(|part| !part.empty)
            );
        }
    }
}
