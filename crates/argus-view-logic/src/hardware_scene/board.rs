//! The vector motherboard's parts and their layout: every part is a small
//! set of axis-aligned boxes (x right, y up, z toward the front edge of the
//! board), placed from the hardware that is actually present. Missing parts
//! leave an empty slot instead of inventing a device.
use super::math::Vec3;

/// The board is 24 units wide by 30 units deep, its top surface at y = 0 and
/// its back edge (where the I/O panel sits) at z = -15.
pub const BOARD_HALF: f32 = 12.;
/// The reference board is standard ATX: 244 mm wide by 305 mm deep.
pub const BOARD_DEPTH_SCALE: f32 = 1.25;
pub const BOARD_DEPTH: f32 = BOARD_HALF * 2. * BOARD_DEPTH_SCALE;
pub const MAX_RAM_SLOTS: u8 = 4;
/// M.2 bays and SATA drive trays the board can show.
pub const M2_BAYS: u8 = 4;
pub const SATA_BAYS: u8 = 2;
/// PCIe slots and network ports the board can show.
pub const GPU_SLOTS: u8 = 3;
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
    /// The rear I/O panel shell. Kept as one logical part so the panel's
    /// metallic backdrop stays a single clickable zone.
    Io,
    /// A DisplayPort connector on the rear panel. Index 0 = DP IN 1, 1 = DP IN 2.
    IoDp(u8),
    /// The single HDMI connector on the rear panel.
    IoHdmi,
    /// A USB Type-C connector on the rear panel.
    IoTypeC(u8),
    /// A USB Type-A connector on the rear panel. Indices 0..5 are SS10 ports.
    IoUsbA(u8),
    /// A 3.5 mm audio jack on the rear panel. 0 = C/SUB, 1 = Rear,
    /// 2 = Line In, 3 = Line Out, 4 = MIC In.
    IoAudio(u8),
    /// One of the two WiFi antenna holes on the rear panel.
    IoAntenna(u8),
    /// The BIOS flashback button on the rear panel.
    IoBiosFlashback,

    // --- Front-panel connectors & headers on the PCB top side -------------
    /// The 24-pin ATX main power header near the top edge.
    Power24Pin,
    /// One of the two 8-pin CPU power headers above the socket.
    CpuPower8(u8),
    /// The 6-pin PCIe Gen5 auxiliary power header.
    Gen5Aux6,
    /// The front-panel USB-C header (60 W PD 3.1).
    FrontUsbC,
    /// A front-panel USB 3.x header.
    FrontUsb3(u8),
    /// A front-panel USB 2.0 pin header.
    FrontUsb2(u8),
    /// A 4-pin PWM fan header on the board.
    FanHeader(u8),
    /// The CR2032 CMOS battery holder.
    CmosBattery,
    /// The Crystal Sound audio shielding box.
    CrystalSound,
    /// An Aura addressable RGB header (3× Gen2 + 1× Gen1).
    AuraHeader(u8),
    /// A 4-pin SATA power header.
    SataPower(u8),
    /// The on-board power / reset / POST-code button cluster near the front.
    FrontButtonCluster,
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
            PartId::IoDp(index) => format!("io_dp{index}"),
            PartId::IoHdmi => "io_hdmi".into(),
            PartId::IoTypeC(index) => format!("io_typec{index}"),
            PartId::IoUsbA(index) => format!("io_usba{index}"),
            PartId::IoAudio(index) => format!("io_audio{index}"),
            PartId::IoAntenna(index) => format!("io_antenna{index}"),
            PartId::IoBiosFlashback => "io_flashback".into(),
            PartId::Power24Pin => "power24".into(),
            PartId::CpuPower8(index) => format!("cpu_power{index}"),
            PartId::Gen5Aux6 => "gen5_aux".into(),
            PartId::FrontUsbC => "front_usbc".into(),
            PartId::FrontUsb3(index) => format!("front_usb3{index}"),
            PartId::FrontUsb2(index) => format!("front_usb2{index}"),
            PartId::FanHeader(index) => format!("fan{index}"),
            PartId::CmosBattery => "cmos_battery".into(),
            PartId::CrystalSound => "crystal_sound".into(),
            PartId::AuraHeader(index) => format!("aura{index}"),
            PartId::SataPower(index) => format!("sata_power{index}"),
            PartId::FrontButtonCluster => "front_buttons".into(),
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
            PartId::IoDp(_) => "hardware.part.ioDp",
            PartId::IoHdmi => "hardware.part.ioHdmi",
            PartId::IoTypeC(_) => "hardware.part.ioTypeC",
            PartId::IoUsbA(_) => "hardware.part.ioUsbA",
            PartId::IoAudio(index) => match index {
                0 => "hardware.part.ioAudioSub",
                1 => "hardware.part.ioAudioRear",
                2 => "hardware.part.ioAudioIn",
                3 => "hardware.part.ioAudioOut",
                4 => "hardware.part.ioMic",
                _ => "hardware.part.ioAudioIn",
            },
            PartId::IoAntenna(_) => "hardware.part.ioAntenna",
            PartId::IoBiosFlashback => "hardware.part.ioFlashback",
            PartId::Power24Pin => "hardware.part.power24",
            PartId::CpuPower8(_) => "hardware.part.cpuPower",
            PartId::Gen5Aux6 => "hardware.part.gen5Aux",
            PartId::FrontUsbC => "hardware.part.frontUsbC",
            PartId::FrontUsb3(_) => "hardware.part.frontUsb3",
            PartId::FrontUsb2(_) => "hardware.part.frontUsb2",
            PartId::FanHeader(_) => "hardware.part.fanHeader",
            PartId::CmosBattery => "hardware.part.cmosBattery",
            PartId::CrystalSound => "hardware.part.crystalSound",
            PartId::AuraHeader(_) => "hardware.part.auraHeader",
            PartId::SataPower(_) => "hardware.part.sataPower",
            PartId::FrontButtonCluster => "hardware.part.frontButtons",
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
            PartId::Io => PartKind::IoPanel,
            PartId::IoDp(_)
            | PartId::IoHdmi
            | PartId::IoTypeC(_)
            | PartId::IoUsbA(_)
            | PartId::IoAudio(_)
            | PartId::IoAntenna(_)
            | PartId::IoBiosFlashback => PartKind::IoPort,
            PartId::Power24Pin
            | PartId::CpuPower8(_)
            | PartId::Gen5Aux6
            | PartId::FrontUsbC
            | PartId::FrontUsb3(_)
            | PartId::FrontUsb2(_)
            | PartId::FanHeader(_)
            | PartId::SataPower(_) => PartKind::Connector,
            PartId::CmosBattery | PartId::CrystalSound => PartKind::Chip,
            PartId::AuraHeader(_) | PartId::FrontButtonCluster => PartKind::IoPort,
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
    /// The metallic rear I/O panel shell as a whole.
    IoPanel,
    /// An individual port or jack on the rear panel.
    IoPort,
    /// A power or data connector on the front of the board.
    Connector,
    /// A chip or shielded component (audio box, CMOS battery, etc.).
    Chip,
}

/// Coarse category used by the label sidebar's group-filter buttons.
/// 8 groups cover every annotated part on the board; non-annotated structural
/// parts (`Board`, the I/O shell) return `None` and are always painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartCategory {
    /// CPU socket + VRM regulator.
    Cpu,
    /// DDR5 RAM slots.
    Memory,
    /// M.2 and SATA drives + SATA power.
    Storage,
    /// PCIe expansion slots + GPU.
    Expansion,
    /// RJ45 network jacks.
    Network,
    /// Individual ports on the rear I/O shield (DP, HDMI, Type-C,
    /// USB-A, audio, antenna holes, flashback button).
    RearIo,
    /// Front-panel pin headers on the PCB top edge.
    FrontIo,
    /// Fixed on-board chips, power plugs, fan/addressable headers,
    /// CMOS battery, POST display.
    Onboard,
}

impl PartId {
    /// The sidebar category this part belongs to, or `None` if it's a
    /// structural element that doesn't get a label (board substrate,
    /// I/O shell, …).
    pub fn category(self) -> Option<PartCategory> {
        Some(match self {
            PartId::Board | PartId::Io => return None,
            PartId::Cpu(_) | PartId::Vrm => PartCategory::Cpu,
            PartId::Ram(_) => PartCategory::Memory,
            PartId::M2(_) | PartId::Sata(_) | PartId::SataPower(_) => PartCategory::Storage,
            PartId::Gpu(_) => PartCategory::Expansion,
            PartId::Nic(_) => PartCategory::Network,
            PartId::IoDp(_)
            | PartId::IoHdmi
            | PartId::IoTypeC(_)
            | PartId::IoUsbA(_)
            | PartId::IoAudio(_)
            | PartId::IoAntenna(_)
            | PartId::IoBiosFlashback => PartCategory::RearIo,
            PartId::FrontUsbC | PartId::FrontUsb3(_) | PartId::FrontUsb2(_) => {
                PartCategory::FrontIo
            }
            PartId::Chipset
            | PartId::SelfCheck
            | PartId::Power24Pin
            | PartId::CpuPower8(_)
            | PartId::Gen5Aux6
            | PartId::FanHeader(_)
            | PartId::CmosBattery
            | PartId::CrystalSound
            | PartId::AuraHeader(_)
            | PartId::FrontButtonCluster => PartCategory::Onboard,
        })
    }
}

impl PartCategory {
    /// All eight categories in the order the sidebar should show them.
    pub const ALL: [PartCategory; 8] = [
        PartCategory::Cpu,
        PartCategory::Memory,
        PartCategory::Storage,
        PartCategory::Expansion,
        PartCategory::Network,
        PartCategory::RearIo,
        PartCategory::FrontIo,
        PartCategory::Onboard,
    ];

    /// The translation key for this category's sidebar label, under the
    /// `hardware.scene.labelFilterCategory.` namespace.
    pub const fn locale_key(self) -> &'static str {
        match self {
            PartCategory::Cpu => "hardware.scene.labelFilterCategory.cpu",
            PartCategory::Memory => "hardware.scene.labelFilterCategory.memory",
            PartCategory::Storage => "hardware.scene.labelFilterCategory.storage",
            PartCategory::Expansion => "hardware.scene.labelFilterCategory.expansion",
            PartCategory::Network => "hardware.scene.labelFilterCategory.network",
            PartCategory::RearIo => "hardware.scene.labelFilterCategory.rearIo",
            PartCategory::FrontIo => "hardware.scene.labelFilterCategory.frontIo",
            PartCategory::Onboard => "hardware.scene.labelFilterCategory.onboard",
        }
    }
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
    /// A generic laptop shell with a neutral display.
    Laptop,
    /// A MacBook shell with its display mark.
    MacBook,
    /// A Surface Book shell with its detachable hinge geometry.
    SurfaceBook,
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
    /// A DisplayPort connector: trapezoidal shell, inner contact strip and
    /// the DP-logo label.
    IoDp,
    /// An HDMI connector: trapezoidal (D-shaped) shell with inner contacts.
    IoHdmi,
    /// A USB Type-C connector: oval shell with tongue and contact rows.
    IoTypeC,
    /// A USB Type-A connector: rectangular shell with inner tongue.
    /// `inner_color` fills the cavity (blue for SS10, dark for BIOS flashback).
    IoUsbA {
        inner_color: u32,
    },
    /// A 3.5 mm audio jack: cylindrical socket with a colour ring around it
    /// (orange C/SUB, black Rear, blue Line In, green Line Out, pink MIC).
    IoAudio {
        ring_color: u32,
    },
    /// A WiFi antenna hole in the I/O shield: gold-plated circular rim.
    IoAntenna,
    /// The BIOS flashback button: a rounded square button face with label.
    IoBiosFlashback,
    /// The ProArt vertical gold logo along the I/O shield edge.
    ProArtLogo,
    /// The Wi-Fi 6E label plate beside the antenna holes.
    WifiLabel,
    /// The metallic rear I/O shield face: brushed metal backdrop with the
    /// cut-out windows for each port.
    ProArtRearShield,

    // --- Front-panel connectors & headers on the PCB top side -------------
    /// A 24-pin ATX main power header: black plastic shroud with a latch
    /// notch and two rows of exposed pins.
    Power24Pin {
        /// Width in pins (12 typical) along the longer row.
        row_length: u8,
        /// Number of rows (2 for standard ATX).
        rows: u8,
    },
    /// An 8-pin (4+4) CPU power header on the board.
    CpuPower8,
    /// A 6-pin PCIe Gen5 auxiliary power header.
    Gen5Aux6,
    /// The front-panel USB-C 60 W PD 3.1 header on the top edge.
    FrontUsbC,
    /// A 19-pin front-panel USB 3.x header.
    FrontUsb3,
    /// A 9-pin front-panel USB 2.0 header.
    FrontUsb2,
    /// A 4-pin PWM fan header on the board (3 pins + 1 detect).
    FanHeader,
    /// A small black plastic pin header.
    PinHeader {
        pins: u8,
    },
    /// A CR2032 circular CMOS battery holder.
    CmosBattery,
    /// The ProArt Crystal Sound audio shielding box with its gold logo.
    CrystalSound,
    /// An addressable RGB / Aura header (4-pin Gen2 or Gen1).
    AuraHeader {
        gen2: bool,
    },
    /// A 4-pin SATA power cable header.
    SataPower,
    /// A cluster of on-board power / reset buttons and a POST code display.
    FrontButtonCluster,
    /// A vertical DDR5 / DDR4 memory slot: the latch tabs are on both ends.
    RamSlot,
    /// A physical PCIe slot on the PCB: a long metallic channel with a key
    /// notch that marks the x16/x8/x4 electrical width, and plastic holding
    /// pins. `dark_slot` uses a near-black metallic; ProArt Z790 pairs it
    /// with a dark M.2 and chipset colour.
    PcieSlot {
        /// `true` for the primary Gen5 slot near the CPU, black plastic.
        dark_slot: bool,
        /// `true` if this slot carries a ProArt M.2 armour bar instead of a
        /// plain PCIe colour plate on top of it.
        with_armour: bool,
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
///
/// The older `*_used` counts are still honoured for backward compatibility
/// with existing callers and snapshots; the newer bitmasks below take
/// precedence when non-zero so that layout can place individual drives,
/// modules and devices in their real physical slots (e.g. dual-channel DIMMs
/// occupy slots 0 and 2, not 0 and 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardCounts {
    pub cpus: u8,
    pub ram_slots: u8,
    pub ram_used: u8,
    /// 4-bit mask for the four DDR5 slots; bit 0 = slot A1, bit 2 = slot B1.
    /// When set, overrides `ram_used`.
    pub ram_slot_mask: u8,
    pub disks: u8,
    /// 2-bit mask for the M.2 bays (0 = top under the chipset, 1 = bottom
    /// under the PCIe slots); overrides `disks` when set.
    pub m2_slot_mask: u8,
    /// 8-bit mask for the eight SATA 6 Gb/s ports on the right edge.
    pub sata_slot_mask: u8,
    pub gpus: u8,
    /// 3-bit mask for the physical PCIe slots (0 = Gen5×16 armoured,
    /// 1 = Gen5 plain, 2 = Gen4).
    pub pcie_slot_mask: u8,
    pub nics: u8,
    /// 2-bit mask for the rear RJ45 jacks (0 = 10 GbE top, 1 = 2.5 GbE bottom).
    pub nic_slot_mask: u8,
    /// 4-bit mask for the rear SS10 USB-A ×4 (top-left, top-right,
    /// bottom-left, bottom-right).
    pub usb_a_mask: u8,
    /// 2-bit mask for the rear USB Type-C (Thunderbolt 4) ×2.
    pub usb_c_mask: u8,
    /// 2-bit mask for the rear DP IN ×2 (top, bottom).
    pub dp_mask: u8,
}

impl Default for BoardCounts {
    fn default() -> BoardCounts {
        BoardCounts {
            cpus: 1,
            ram_slots: MAX_RAM_SLOTS,
            ram_used: 0,
            ram_slot_mask: 0,
            disks: 0,
            m2_slot_mask: 0,
            sata_slot_mask: 0,
            gpus: 0,
            pcie_slot_mask: 0,
            nics: 0,
            nic_slot_mask: 0,
            usb_a_mask: 0,
            usb_c_mask: 0,
            dp_mask: 0,
        }
    }
}

impl BoardCounts {
    /// Build a sensible default for the ProArt Z790-CREATOR WIFI reference
    /// snapshot — DIMMs in slots 0 + 2 (A1 + B1 dual-channel), the primary
    /// Gen5 slot populated with a GPU, one M.2 and one SATA drive, both NICs,
    /// and every rear-panel socket populated like a real machine would look.
    pub fn proart_default() -> BoardCounts {
        BoardCounts {
            cpus: 1,
            ram_slots: MAX_RAM_SLOTS,
            ram_used: 2,
            // Dual-channel: A1 + B1.
            ram_slot_mask: 0b0101,
            disks: 2,
            // Gen5 M.2 under the chipset + a SATA drive.
            m2_slot_mask: 0b01,
            sata_slot_mask: 0b0000_0001,
            gpus: 1,
            // Gen5×16 armoured slot carries the GPU.
            pcie_slot_mask: 0b001,
            nics: 2,
            nic_slot_mask: 0b11,
            // All six SS10 Type-A, both rear Type-C and both DP IN.
            usb_a_mask: 0b11_1111,
            usb_c_mask: 0b11,
            dp_mask: 0b11,
        }
    }
}

/// Helpers that respect either mask or legacy count for each part family.
impl BoardCounts {
    pub fn ram_slot_used(self, bay: u8) -> bool {
        if self.ram_slot_mask != 0 {
            (self.ram_slot_mask >> bay.min(7)) & 1 == 1
        } else {
            bay < self.ram_used.min(self.ram_slots)
        }
    }
    pub fn m2_used(self, bay: u8) -> bool {
        if self.m2_slot_mask != 0 {
            (self.m2_slot_mask >> bay.min(7)) & 1 == 1
        } else {
            bay < self.disks.min(M2_BAYS)
        }
    }
    pub fn sata_used(self, bay: u8) -> bool {
        if self.sata_slot_mask != 0 {
            (self.sata_slot_mask >> bay.min(7)) & 1 == 1
        } else {
            let m2 = self.disks.min(M2_BAYS);
            bay < self.disks.saturating_sub(m2)
        }
    }
    pub fn pcie_used(self, bay: u8) -> bool {
        if self.pcie_slot_mask != 0 {
            (self.pcie_slot_mask >> bay.min(7)) & 1 == 1
        } else {
            bay < self.gpus.min(3)
        }
    }
    pub fn nic_used(self, bay: u8) -> bool {
        if self.nic_slot_mask != 0 {
            (self.nic_slot_mask >> bay.min(7)) & 1 == 1
        } else {
            bay < self.nics
        }
    }
    pub fn usb_a_used(self, bay: u8) -> bool {
        self.usb_a_mask != 0 && (self.usb_a_mask >> bay.min(7)) & 1 == 1
    }
    pub fn usb_c_used(self, bay: u8) -> bool {
        self.usb_c_mask != 0 && (self.usb_c_mask >> bay.min(7)) & 1 == 1
    }
    pub fn dp_used(self, bay: u8) -> bool {
        self.dp_mask != 0 && (self.dp_mask >> bay.min(7)) & 1 == 1
    }
}

/// Shared coordinates of the built-in desktop board, following the ASUS
/// ProArt Z790-CREATOR WIFI layout in the reference photos: rear I/O and the
/// tall VRM shroud on the left, CPU socket in the upper middle, four DIMM
/// slots on the right, three PCIe slots and M.2 armour across the lower half and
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
pub(super) const GPU_SLOT_Z: [f32; 3] = [3.6, 7.1, 10.0];
pub(super) const GPU_SLOT_LENGTH: f32 = 10.0;
pub(super) const CHIPSET_CENTER: (f32, f32) = (5.0, 5.0);
pub(super) const CHIPSET_SIZE: f32 = 5.2;
pub(super) const M2_CENTERS: [(f32, f32); 4] =
    [(-0.5, 1.4), (-3.5, 5.5), (-0.5, 8.7), (-0.5, 12.1)];
pub(super) const M2_SIZES: [(f32, f32); 4] = [(18.0, 1.8), (11.0, 1.5), (15.0, 1.5), (16.0, 1.5)];
#[allow(dead_code)]
pub(super) const SATA_CENTERS: [(f32, f32); 2] = [(10.4, 3.4), (10.4, 6.6)];
#[allow(dead_code)]
pub(super) const NIC_CENTERS: [(f32, f32); 2] = [(-11.45, -5.1), (-11.45, -6.4)];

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
#[allow(dead_code)]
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
    /// An Apple MacBook Pro 14-inch profile.
    MacBook,
    /// A representative generic 15.6-inch laptop.
    Laptop,
    /// A Surface Book 3 13.5-inch profile.
    SurfaceBook,
    /// A Surface Pro tablet.
    Tablet,
}

impl DeviceForm {
    /// The stable name used by test controls and state maps.
    pub fn key(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::MacBook => "macBook",
            Self::Laptop => "laptop",
            Self::SurfaceBook => "surfaceBook",
            Self::Tablet => "tablet",
        }
    }

    /// The locale key of the model's name in the scene toolbar.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Board => "hardware.scene.formBoard",
            Self::MacBook => "hardware.scene.formLaptop",
            Self::Laptop => "hardware.scene.formLaptop",
            Self::SurfaceBook => "hardware.scene.formLaptop",
            Self::Tablet => "hardware.scene.formTablet",
        }
    }

    /// The product icon name shown on the scene toolbar's model button.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Board => "ComputerIcon",
            Self::MacBook | Self::Laptop | Self::SurfaceBook => "LaptopIcon",
            Self::Tablet => "TabletIcon",
        }
    }

    /// The next model in the scene toolbar's cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Board => Self::Laptop,
            Self::Laptop => Self::Tablet,
            Self::Tablet => Self::Board,
            Self::MacBook => Self::Laptop,
            Self::SurfaceBook => Self::Tablet,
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
        if identity.contains("surface book") {
            return Self::SurfaceBook;
        }
        if identity.contains("surface pro")
            || identity.contains("surface go")
            || identity.contains("tablet")
            || identity.contains("slate")
        {
            return Self::Tablet;
        }
        if identity.contains("apple") || identity.contains("macbook") {
            return Self::MacBook;
        }
        if identity.contains("laptop") || identity.contains("notebook") {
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
        DeviceForm::MacBook => layout_clamshell(counts, LaptopProfile::MACBOOK),
        DeviceForm::Laptop => layout_clamshell(counts, LaptopProfile::GENERIC),
        DeviceForm::SurfaceBook => layout_surface_book(counts),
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
            Vec3::new(24., 0.44, BOARD_DEPTH),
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
    // slot so each stick can carry its own state.  Uses the slot mask when
    // present (e.g. A1 + B1 dual-channel, slots 0 and 2) and falls back to
    // the legacy sequential `ram_used` count for older callers.
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = ram_x(index);
        let used = counts.ram_slot_used(index);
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
    // the SATA port stacks on the right edge.  Each bay reports its own
    // occupied/empty state via `BoardCounts::m2_used` / `sata_used`, which
    // prefer the slot mask and fall back to the legacy sequential `disks`
    // count when no mask is set.
    for bay in 0..M2_BAYS {
        let used = counts.m2_used(bay);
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
    // Eight SATA 6 Gb/s connectors along the right edge, oriented so
    // the user plugs SATA power from the right side of the board.
    let sata_centers: [(f32, f32); 8] = [
        (11.4, -2.0),
        (11.4, -0.9),
        (11.4, 0.2),
        (11.4, 1.3),
        (11.4, 2.4),
        (11.4, 3.5),
        (11.4, 4.6),
        (11.4, 5.7),
    ];
    for (index, (x, z)) in sata_centers.into_iter().enumerate() {
        let used = counts.sata_used(index as u8);
        parts.push(PartShape {
            id: PartId::Sata(index as u8),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes: vec![Box3::new(
                Vec3::new(x, 0.22, z),
                Vec3::new(0.95, 0.45, 0.55),
            )],
            anchor: Vec3::new(x + 0.6, 0.9, z),
            deco: PartDeco::Sata,
            empty: !used,
        });
    }

    // Three PCIe slots and graphics cards along the front half of the board.
    // Each physical slot remains visible; a card is raised above it only
    // when the corresponding hardware slot is populated.
    for index in 0..GPU_SLOTS {
        let z = GPU_SLOT_Z[index as usize];
        let used = counts.pcie_used(index);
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
                PartDeco::PcieSlot {
                    dark_slot: index == 0,
                    with_armour: false,
                }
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

    // --- ProArt Z790 rear I/O shield: metallic backdrop with every port.
    // The panel is a horizontal strip on the board's left edge, x ≈ -11.5,
    // protruding to the left of the PCB. All ports open toward x negative,
    // so their openings project onto the z-y plane of the scene.
    let io_shield_center = Vec3::new(-11.55, 0.9, -5.75);
    let io_shield_size = Vec3::new(1.0, 1.8, 10.1);
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: vec![Box3::new(io_shield_center, io_shield_size)],
        anchor: Vec3::new(-11.2, 2.7, -8.2),
        deco: PartDeco::ProArtRearShield,
        empty: false,
    });

    // Every port box protrudes to the left of the PCB, centred on the shield's
    // outer face. IO_X is the approximate x of the port's opening.
    const IO_X: f32 = -12.1;
    // Port opening lies roughly between y=0.55 and y=1.25 on the shield face.

    // --- Upper row of IO shield (top of the horizontal strip) -------------
    // DisplayPort IN 1 — top-left on the shield.
    parts.push(PartShape {
        id: PartId::IoDp(0),
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 1.10, -10.3),
            Vec3::new(0.55, 0.58, 0.8),
        )],
        anchor: Vec3::new(IO_X - 0.5, 1.7, -10.3),
        deco: PartDeco::IoDp,
        empty: false,
    });
    // HDMI — next to DP IN 1.  HDMI sockets are physically present on every
    // board so we keep `empty: false` regardless of cable state.
    parts.push(PartShape {
        id: PartId::IoHdmi,
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 1.02, -9.5),
            Vec3::new(0.60, 0.56, 0.95),
        )],
        anchor: Vec3::new(IO_X - 0.55, 1.65, -9.5),
        deco: PartDeco::IoHdmi,
        empty: false,
    });
    // USB4 (Thunderbolt 4) Type-C 1 — top of the two Type-C ports.
    parts.push(PartShape {
        id: PartId::IoTypeC(0),
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 1.08, -8.6),
            Vec3::new(0.52, 0.58, 0.78),
        )],
        anchor: Vec3::new(IO_X - 0.5, 1.7, -8.6),
        deco: PartDeco::IoTypeC,
        empty: false,
    });

    // --- Lower row of IO shield -------------------------------------------
    // DisplayPort IN 2 — bottom-left on the shield.
    parts.push(PartShape {
        id: PartId::IoDp(1),
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 0.82, -10.3),
            Vec3::new(0.55, 0.58, 0.8),
        )],
        anchor: Vec3::new(IO_X - 0.5, 1.4, -10.3),
        deco: PartDeco::IoDp,
        empty: false,
    });
    // USB4 (Thunderbolt 4) Type-C 2 — bottom of the two Type-C ports.
    parts.push(PartShape {
        id: PartId::IoTypeC(1),
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 0.82, -8.6),
            Vec3::new(0.52, 0.58, 0.78),
        )],
        anchor: Vec3::new(IO_X - 0.5, 1.4, -8.6),
        deco: PartDeco::IoTypeC,
        empty: false,
    });

    // --- 10 GbE and 2.5 GbE RJ45 sockets on the I/O shield ----------------
    for index in 0..NIC_PORTS {
        let present = counts.nic_used(index);
        // 10 GbE on the top row, 2.5 GbE on the bottom row.
        let (y_offset, h_scale) = if index == 0 { (1.08, 1.2) } else { (0.78, 1.0) };
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![Box3::new(
                Vec3::new(IO_X, y_offset, -7.7),
                Vec3::new(0.9, 1.2 * h_scale, 1.4 * h_scale),
            )],
            anchor: Vec3::new(IO_X - 0.55, y_offset + 0.8, -7.7),
            deco: PartDeco::Socket,
            empty: !present,
        });
    }

    // --- Six SS10 (USB 3.2 Gen 2) Type-A ports on the shield --------------
    // They form a 2 × 3 matrix to the right of the RJ45 sockets.
    let usb_a_grid: [(f32, f32, u8); 6] = [
        // (z_center, y_center, index)
        (-6.60, 1.32, 0),
        (-6.05, 1.32, 1),
        (-6.60, 0.90, 2),
        (-6.05, 0.90, 3),
        (-6.60, 0.48, 4),
        (-6.05, 0.48, 5),
    ];
    for (z_center, y_center, index) in usb_a_grid {
        parts.push(PartShape {
            id: PartId::IoUsbA(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(IO_X, y_center, z_center),
                Vec3::new(0.55, 0.38, 0.85),
            )],
            anchor: Vec3::new(IO_X - 0.5, y_center + 0.42, z_center),
            deco: PartDeco::IoUsbA {
                inner_color: 0x2a7bd4,
            },
            empty: false,
        });
    }

    // --- WiFi 6E antenna holes, BIOS flashback and 5-colour audio ---------
    // Two antenna gold-plated holes stacked near the right edge of the panel.
    for (index, y_center, z_center) in [(0_u8, 1.08_f32, -5.2_f32), (1, 0.80, -5.2)] {
        parts.push(PartShape {
            id: PartId::IoAntenna(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(IO_X, y_center, z_center),
                Vec3::new(0.32, 0.55, 0.32),
            )],
            anchor: Vec3::new(IO_X - 0.4, y_center + 0.6, z_center),
            deco: PartDeco::IoAntenna,
            empty: false,
        });
    }
    // BIOS flashback button between antenna and audio jacks.
    parts.push(PartShape {
        id: PartId::IoBiosFlashback,
        role: ColorRole::Button,
        boxes: vec![Box3::new(
            Vec3::new(IO_X, 0.94, -4.4),
            Vec3::new(0.46, 0.55, 0.46),
        )],
        anchor: Vec3::new(IO_X - 0.55, 1.6, -4.4),
        deco: PartDeco::IoBiosFlashback,
        empty: false,
    });
    // 5-colour audio jacks stacked vertically at the far right edge.
    let audio_colors: [(f32, u32); 5] = [
        (-3.6, 0xff8c2a), // C/SUB — orange
        (-3.0, 0x141416), // Rear — near-black
        (-2.4, 0x2f6bd6), // Line In — blue
        (-1.8, 0x3fa84a), // Line Out — green
        (-1.2, 0xd84a7a), // MIC In — pink
    ];
    for (index, (z_center, ring_color)) in audio_colors.into_iter().enumerate() {
        parts.push(PartShape {
            id: PartId::IoAudio(index as u8),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(IO_X, 0.94, z_center),
                Vec3::new(0.42, 0.82, 0.42),
            )],
            anchor: Vec3::new(IO_X - 0.5, 1.6, z_center),
            deco: PartDeco::IoAudio { ring_color },
            empty: false,
        });
    }

    // --- Front-panel connectors & power headers on the PCB top side -------

    // 24-pin ATX main power header on the top edge, to the right of VRM shroud.
    parts.push(PartShape {
        id: PartId::Power24Pin,
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(2.8, 0.22, -11.8),
            Vec3::new(4.2, 0.4, 0.9),
        )],
        anchor: Vec3::new(2.8, 0.9, -11.8),
        deco: PartDeco::Power24Pin {
            row_length: 12,
            rows: 2,
        },
        empty: false,
    });

    // Two 8-pin (4 + 4) CPU power headers side by side above the socket.
    for (index, x) in [(0, 5.0), (1, 6.2)] {
        parts.push(PartShape {
            id: PartId::CpuPower8(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(x, 0.22, -11.8),
                Vec3::new(1.3, 0.4, 0.9),
            )],
            anchor: Vec3::new(x, 0.9, -11.8),
            deco: PartDeco::CpuPower8,
            empty: false,
        });
    }

    // 6-pin PCIe Gen5 auxiliary power header beside the power cluster.
    parts.push(PartShape {
        id: PartId::Gen5Aux6,
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(8.0, 0.22, -11.8),
            Vec3::new(1.0, 0.4, 0.9),
        )],
        anchor: Vec3::new(8.0, 0.9, -11.8),
        deco: PartDeco::Gen5Aux6,
        empty: false,
    });

    // Front-panel USB-C 60 W PD 3.1 header on the top-right corner.
    parts.push(PartShape {
        id: PartId::FrontUsbC,
        role: ColorRole::Connector,
        boxes: vec![Box3::new(
            Vec3::new(10.8, 0.22, -11.8),
            Vec3::new(1.1, 0.5, 0.9),
        )],
        anchor: Vec3::new(10.8, 0.95, -11.8),
        deco: PartDeco::FrontUsbC,
        empty: false,
    });

    // Two front-panel USB 3.x 19-pin headers along the top-right edge.
    for (index, x) in [(0, 8.8), (1, 10.1)] {
        parts.push(PartShape {
            id: PartId::FrontUsb3(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(x, 0.22, -10.5),
                Vec3::new(1.0, 0.4, 0.5),
            )],
            anchor: Vec3::new(x, 0.9, -10.5),
            deco: PartDeco::FrontUsb3,
            empty: false,
        });
    }

    // Two front-panel USB 2.0 9-pin headers further down the right edge.
    for (index, x) in [(0, 10.8), (1, 10.8)] {
        let z = if index == 0 { -6.2 } else { -4.5 };
        parts.push(PartShape {
            id: PartId::FrontUsb2(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(Vec3::new(x, 0.22, z), Vec3::new(0.9, 0.35, 0.45))],
            anchor: Vec3::new(x, 0.85, z),
            deco: PartDeco::FrontUsb2,
            empty: false,
        });
    }

    // Four PWM fan headers spread across the board.
    let fan_centers: [(f32, f32); 4] = [
        (6.8, -6.2),  // near VRM, top edge
        (10.0, -2.8), // between memory and VRM
        (-4.2, 3.0),  // upper PCIe area
        (10.0, 5.5),  // near chipset
    ];
    for (index, (x, z)) in fan_centers.into_iter().enumerate() {
        parts.push(PartShape {
            id: PartId::FanHeader(index as u8),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(x, 0.18, z),
                Vec3::new(0.55, 0.32, 0.45),
            )],
            anchor: Vec3::new(x, 0.8, z),
            deco: PartDeco::FanHeader,
            empty: false,
        });
    }

    // Four SATA power connectors (4-pin) to power the drives via the board.
    for (index, z) in [(0, 4.0), (1, 5.5), (2, 7.0), (3, 8.5)] {
        parts.push(PartShape {
            id: PartId::SataPower(index),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(
                Vec3::new(11.4, 0.22, z),
                Vec3::new(0.7, 0.4, 0.45),
            )],
            anchor: Vec3::new(11.4, 0.9, z),
            deco: PartDeco::SataPower,
            empty: false,
        });
    }

    // The Crystal Sound audio shielding box in the bottom-left corner,
    // with its gold "Crystal Sound" logo block.
    parts.push(PartShape {
        id: PartId::CrystalSound,
        role: ColorRole::Metal,
        boxes: vec![Box3::new(
            Vec3::new(-9.2, 0.30, 7.6),
            Vec3::new(2.2, 0.6, 2.2),
        )],
        anchor: Vec3::new(-9.2, 1.0, 7.6),
        deco: PartDeco::CrystalSound,
        empty: false,
    });

    // CR2032 CMOS battery holder near the chipset heatsink.
    parts.push(PartShape {
        id: PartId::CmosBattery,
        role: ColorRole::Chip,
        boxes: vec![Box3::new(
            Vec3::new(-0.4, 0.25, 8.8),
            Vec3::new(1.1, 0.5, 1.1),
        )],
        anchor: Vec3::new(-0.4, 1.0, 8.8),
        deco: PartDeco::CmosBattery,
        empty: false,
    });

    // Four Aura addressable RGB headers — three Gen2 (4-pin) plus one
    // Gen1 3-pin RGB header near the front edge.
    let aura_centers: [(f32, f32, bool); 4] = [
        (3.0, 9.5, true),  // Aura Gen2 #1
        (4.2, 9.5, true),  // Aura Gen2 #2
        (5.4, 9.5, true),  // Aura Gen2 #3
        (6.8, 9.5, false), // Aura Gen1 RGB
    ];
    for (index, (x, z, gen2)) in aura_centers.into_iter().enumerate() {
        parts.push(PartShape {
            id: PartId::AuraHeader(index as u8),
            role: ColorRole::Connector,
            boxes: vec![Box3::new(Vec3::new(x, 0.22, z), Vec3::new(0.55, 0.35, 0.4))],
            anchor: Vec3::new(x, 0.9, z),
            deco: PartDeco::AuraHeader { gen2 },
            empty: false,
        });
    }

    // Self-check button cluster near the front edge (was previously
    // represented by a single PartId::SelfCheck; now we keep the button
    // plus a separate PartId::FrontButtonCluster for the on-board buttons).
    parts.push(PartShape {
        id: PartId::FrontButtonCluster,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(9.0, 0.22, 10.5), Vec3::new(1.4, 0.45, 0.7)),
            Box3::new(Vec3::new(9.0, 0.5, 10.5), Vec3::new(1.0, 0.25, 0.4)),
        ],
        anchor: Vec3::new(9.0, 1.1, 10.5),
        deco: PartDeco::FrontButtonCluster,
        empty: false,
    });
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

    // Preserve the physical scale of each component while spacing the
    // component centres over the reference board's 305 mm depth.
    for part in &mut parts {
        part.anchor.z *= BOARD_DEPTH_SCALE;
        for volume in &mut part.boxes {
            volume.center.z *= BOARD_DEPTH_SCALE;
        }
    }
    parts
}

#[derive(Clone, Copy)]
struct LaptopProfile {
    width: f32,
    depth: f32,
    /// Base thickness; the lid adds `lid_thickness` on top when closed.
    deck_thickness: f32,
    display_width: f32,
    display_height: f32,
    lid_thickness: f32,
    hinge_style: HingeStyle,
    deco: PartDeco,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HingeStyle {
    /// One barrel hinge spanning most of the lid width.
    Barrel,
    /// Surface Book's two wide dynamic fulcrum hinges.
    Fulcrum,
}

impl LaptopProfile {
    /// A 15.6-inch 16:9 notebook: 359 x 245 x 20 mm when closed.
    const GENERIC: Self = Self {
        width: 35.9,
        depth: 24.5,
        deck_thickness: 1.4,
        display_width: 34.4,
        display_height: 19.4,
        lid_thickness: 0.6,
        hinge_style: HingeStyle::Barrel,
        deco: PartDeco::Laptop,
    };
    /// MacBook Pro 14-inch: 312.6 x 221.2 x 15.5 mm, 14.2-inch 16:10 display.
    const MACBOOK: Self = Self {
        width: 31.26,
        depth: 22.12,
        deck_thickness: 0.95,
        display_width: 30.2,
        display_height: 19.6,
        lid_thickness: 0.6,
        hinge_style: HingeStyle::Barrel,
        deco: PartDeco::MacBook,
    };
    /// Surface Book 3 13.5-inch: 312 x 232 x 23 mm, 3:2 display.
    const SURFACE_BOOK: Self = Self {
        width: 31.2,
        depth: 23.2,
        deck_thickness: 1.25,
        display_width: 30.4,
        display_height: 20.4,
        lid_thickness: 0.95,
        hinge_style: HingeStyle::Fulcrum,
        deco: PartDeco::SurfaceBook,
    };
}

/// A clamshell portable layout using model-specific outer dimensions. The
/// chassis keeps a realistic exterior (display, hinge, keyboard deck and
/// ports) while a cutaway strip along the rear of the deck exposes the
/// internal components that labels and self-checks bind to.
fn layout_clamshell(counts: &BoardCounts, profile: LaptopProfile) -> Vec<PartShape> {
    let mut parts = Vec::new();
    let (w, d, t, l) = (
        profile.width,
        profile.depth,
        profile.deck_thickness,
        profile.lid_thickness,
    );
    let (wd, hd) = (profile.display_width, profile.display_height);
    let lid_z = -d * 0.5 + l * 0.5 + 0.35;
    let lid_y = t + 0.12 + hd * 0.5;
    let mut shell = vec![
        // Base / deck.
        Box3::new(Vec3::new(0., t * 0.5, 0.), Vec3::new(w, t, d)),
        // Display lid standing at the rear edge.
        Box3::new(Vec3::new(0., lid_y, lid_z), Vec3::new(wd, hd, l)),
    ];
    match profile.hinge_style {
        HingeStyle::Barrel => shell.push(Box3::new(
            Vec3::new(0., t * 0.9, -d * 0.5 + 0.36),
            Vec3::new(wd * 0.86, 0.55, 0.62),
        )),
        HingeStyle::Fulcrum => {
            for x in [-wd * 0.30, wd * 0.30] {
                shell.push(Box3::new(
                    Vec3::new(x, t * 0.7, -d * 0.5 + 1.05),
                    Vec3::new(wd * 0.26, 1.5, 2.1),
                ));
            }
        }
    }
    parts.push(PartShape {
        id: PartId::Board,
        role: ColorRole::Chassis,
        boxes: shell,
        anchor: Vec3::new(0., t + 1.2, 0.),
        deco: profile.deco,
        empty: false,
    });

    // The exposed strip along the rear of the deck.
    let strip_z0 = -d * 0.5 + 0.4;
    let strip_depth = 3.6_f32.min(d - 6.0);
    let zc = strip_z0 + strip_depth * 0.5;
    let x_at = |fraction: f32| -w * 0.5 + 1.3 + (w - 2.6) * fraction;
    let base = t;

    let cpu_x = x_at(0.28);
    parts.push(PartShape {
        id: PartId::Cpu(0),
        role: ColorRole::Socket,
        boxes: vec![
            Box3::new(Vec3::new(cpu_x, base + 0.11, zc), Vec3::new(3.0, 0.22, 3.0)),
            Box3::new(Vec3::new(cpu_x, base + 0.36, zc), Vec3::new(1.9, 0.28, 1.9)),
        ],
        anchor: Vec3::new(cpu_x, base + 1.4, zc),
        deco: PartDeco::Pins {
            columns: 6,
            rows: 6,
        },
        empty: false,
    });
    let vrm_x = x_at(0.18);
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vec![
            Box3::new(Vec3::new(vrm_x, base + 0.32, zc), Vec3::new(1.5, 0.64, 3.0)),
            Box3::new(Vec3::new(vrm_x, base + 0.76, zc), Vec3::new(1.2, 0.24, 2.6)),
        ],
        anchor: Vec3::new(vrm_x, base + 1.4, zc),
        deco: PartDeco::Fins { count: 8 },
        empty: false,
    });
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = x_at(0.39) + index as f32 * 0.72;
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, base + 0.15, zc),
            Vec3::new(0.48, 0.3, 3.1),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, base + 0.58, zc),
                Vec3::new(0.42, 0.55, 2.8),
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
            anchor: Vec3::new(x, base + 1.4, zc),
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
        let x = x_at(0.53);
        let z = zc - 1.2 + bay as f32 * 0.8;
        let mut boxes = vec![Box3::new(
            Vec3::new(x, base + 0.11, z),
            Vec3::new(3.8, 0.22, 0.62),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, base + 0.37, z),
                Vec3::new(3.3, 0.3, 0.46),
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
            anchor: Vec3::new(x, base + 1.2, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    for bay in 0..SATA_BAYS {
        let used = disks_left > 0;
        if used {
            disks_left -= 1;
        }
        let x = x_at(0.66);
        let z = zc - 0.85 + bay as f32 * 1.7;
        let mut boxes = vec![Box3::new(
            Vec3::new(x, base + 0.18, z),
            Vec3::new(2.6, 0.36, 1.5),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, base + 0.5, z),
                Vec3::new(2.2, 0.28, 1.2),
            ));
        }
        parts.push(PartShape {
            id: PartId::Sata(bay),
            role: if used {
                ColorRole::Storage
            } else {
                ColorRole::StorageEmpty
            },
            boxes,
            anchor: Vec3::new(x, base + 1.2, z),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    if counts.gpus > 0 {
        let x = x_at(0.77);
        parts.push(PartShape {
            id: PartId::Gpu(0),
            role: ColorRole::Gpu,
            boxes: vec![Box3::new(
                Vec3::new(x, base + 0.25, zc),
                Vec3::new(3.2, 0.5, 2.9),
            )],
            anchor: Vec3::new(x, base + 1.4, zc),
            deco: PartDeco::Fan { radius: 0.9 },
            empty: false,
        });
    }
    let chipset_x = x_at(0.87);
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(chipset_x, base + 0.225, zc),
            Vec3::new(1.6, 0.45, 1.6),
        )],
        anchor: Vec3::new(chipset_x, base + 1.3, zc),
        deco: PartDeco::Fins { count: 5 },
        empty: false,
    });
    let nics = counts.nics.clamp(1, NIC_PORTS);
    for index in 0..nics {
        let x = x_at(0.08) + index as f32 * 1.25;
        parts.push(PartShape {
            id: PartId::Nic(index),
            role: ColorRole::Nic,
            boxes: vec![Box3::new(
                Vec3::new(x, base + 0.225, zc),
                Vec3::new(1.1, 0.45, 1.1),
            )],
            anchor: Vec3::new(x, base + 1.3, zc),
            deco: PartDeco::Socket,
            empty: index >= counts.nics.min(NIC_PORTS),
        });
    }
    let io_x = -w * 0.5 + 1.0;
    let mut io_boxes = vec![Box3::new(
        Vec3::new(io_x, base + 0.225, zc),
        Vec3::new(0.55, 0.45, 3.0),
    )];
    for port in 0..4 {
        io_boxes.push(Box3::new(
            Vec3::new(-w * 0.5 + 0.55, base + 0.225, zc - 1.05 + port as f32 * 0.7),
            Vec3::new(0.45, 0.35, 0.6),
        ));
    }
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(io_x, base + 1.3, zc),
        deco: PartDeco::None,
        empty: false,
    });
    let check_x = x_at(0.95);
    let check_z = zc + strip_depth * 0.25;
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(
                Vec3::new(check_x, base + 0.2, check_z),
                Vec3::new(0.9, 0.4, 0.9),
            ),
            Box3::new(
                Vec3::new(check_x, base + 0.52, check_z),
                Vec3::new(0.55, 0.25, 0.55),
            ),
        ],
        anchor: Vec3::new(check_x, base + 1.2, check_z),
        deco: PartDeco::Button,
        empty: false,
    });

    parts
}

/// Surface Book's detachable display is joined to the keyboard base by two
/// wide fulcrum hinges, which `HingeStyle::Fulcrum` places in the shell.
fn layout_surface_book(counts: &BoardCounts) -> Vec<PartShape> {
    layout_clamshell(counts, LaptopProfile::SURFACE_BOOK)
}

/// A Surface Pro style tablet with its kickstand, Type Cover and pen; the
/// internal hardware is exposed along the lower front bezel.
fn layout_tablet(counts: &BoardCounts) -> Vec<PartShape> {
    let mut parts = Vec::new();

    // Tablet, kickstand, keyboard cover and the pen along the top edge.
    parts.push(PartShape {
        id: PartId::Board,
        role: ColorRole::Chassis,
        boxes: vec![
            // 287 x 209 x 9.3 mm tablet.
            Box3::new(Vec3::new(0., 10.45, -2.5), Vec3::new(28.7, 20.9, 0.93)),
            // Kickstand folded behind the tablet.
            Box3::new(Vec3::new(0., 10.3, -3.18), Vec3::new(24.6, 13.2, 0.35)),
            // Type Cover hinge strip and keyboard deck.
            Box3::new(Vec3::new(0., 0.14, -1.15), Vec3::new(28.7, 0.28, 2.7)),
            Box3::new(Vec3::new(0., 0.14, 6.4), Vec3::new(28.7, 0.28, 12.4)),
            // Surface Slim Pen along the top edge.
            Box3::new(Vec3::new(0., 20.55, -3.3), Vec3::new(13.6, 0.55, 0.55)),
        ],
        anchor: Vec3::new(0., 2.0, -2.0),
        deco: PartDeco::Tablet,
        empty: false,
    });

    // Internal components exposed along the lower bezel strip.
    parts.push(PartShape {
        id: PartId::Cpu(0),
        role: ColorRole::Socket,
        boxes: vec![
            Box3::new(Vec3::new(-10.4, 1.6, -1.86), Vec3::new(2.2, 0.45, 0.45)),
            Box3::new(Vec3::new(-10.4, 1.95, -1.86), Vec3::new(1.5, 0.3, 0.35)),
        ],
        anchor: Vec3::new(-10.4, 2.7, -1.86),
        deco: PartDeco::Pins {
            columns: 5,
            rows: 2,
        },
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::Vrm,
        role: ColorRole::Heatsink,
        boxes: vec![
            Box3::new(Vec3::new(-12.4, 1.6, -1.86), Vec3::new(1.3, 0.55, 0.45)),
            Box3::new(Vec3::new(-12.4, 1.97, -1.86), Vec3::new(1.0, 0.2, 0.35)),
        ],
        anchor: Vec3::new(-12.4, 2.7, -1.86),
        deco: PartDeco::Fins { count: 5 },
        empty: false,
    });
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = -8.4 + index as f32 * 0.72;
        let used = index < counts.ram_used.min(slots);
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 1.6, -1.86),
            Vec3::new(0.48, 0.4, 0.45),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.88, -1.86),
                Vec3::new(0.42, 0.3, 0.4),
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
            anchor: Vec3::new(x, 2.7, -1.86),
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
        let x = -4.6 + bay as f32 * 1.75;
        let mut boxes = vec![Box3::new(
            Vec3::new(x, 1.6, -1.86),
            Vec3::new(1.55, 0.42, 0.45),
        )];
        if used {
            boxes.push(Box3::new(
                Vec3::new(x, 1.88, -1.86),
                Vec3::new(1.3, 0.32, 0.38),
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
            anchor: Vec3::new(x, 2.7, -1.86),
            deco: PartDeco::None,
            empty: !used,
        });
    }
    if counts.gpus > 0 {
        parts.push(PartShape {
            id: PartId::Gpu(0),
            role: ColorRole::Gpu,
            boxes: vec![Box3::new(
                Vec3::new(3.2, 1.6, -1.86),
                Vec3::new(2.4, 0.5, 0.5),
            )],
            anchor: Vec3::new(3.2, 2.7, -1.86),
            deco: PartDeco::Fan { radius: 0.5 },
            empty: false,
        });
    }
    parts.push(PartShape {
        id: PartId::Chipset,
        role: ColorRole::Heatsink,
        boxes: vec![Box3::new(
            Vec3::new(5.6, 1.6, -1.86),
            Vec3::new(1.4, 0.45, 0.45),
        )],
        anchor: Vec3::new(5.6, 2.7, -1.86),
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
                Vec3::new(-14.1, y, -2.5),
                Vec3::new(0.5, 0.9, 0.8),
            )],
            anchor: Vec3::new(-14.1, y + 0.8, -2.5),
            deco: PartDeco::Socket,
            empty: index >= counts.nics.min(NIC_PORTS),
        });
    }
    let mut io_boxes = vec![Box3::new(
        Vec3::new(14.1, 2.2, -2.5),
        Vec3::new(0.4, 2.6, 0.8),
    )];
    for port in 0..3 {
        io_boxes.push(Box3::new(
            Vec3::new(14.1, 1.2 + port as f32 * 0.9, -2.5),
            Vec3::new(0.4, 0.45, 0.6),
        ));
    }
    parts.push(PartShape {
        id: PartId::Io,
        role: ColorRole::Connector,
        boxes: io_boxes,
        anchor: Vec3::new(14.1, 3.8, -2.5),
        deco: PartDeco::None,
        empty: false,
    });
    parts.push(PartShape {
        id: PartId::SelfCheck,
        role: ColorRole::Button,
        boxes: vec![
            Box3::new(Vec3::new(8.0, 1.6, -1.86), Vec3::new(0.9, 0.4, 0.45)),
            Box3::new(Vec3::new(8.0, 1.92, -1.86), Vec3::new(0.55, 0.25, 0.35)),
        ],
        anchor: Vec3::new(8.0, 2.6, -1.86),
        deco: PartDeco::Button,
        empty: false,
    });

    parts
}

/// The parts that should be labelled on the board (slots without hardware
/// are left out; the first network port is always labelled).
/// Return every part that should carry a label leader, optionally
/// restricted to a single category.  Passing `None` for `category` gives
/// the full set — CPU, RAM, drives, GPU, NICs, ports and on-board chips.
pub fn annotated_parts(parts: &[PartShape], category: Option<PartCategory>) -> Vec<PartId> {
    parts
        .iter()
        .filter(|part| {
            !part.empty
                && !matches!(part.id, PartId::Board | PartId::Io | PartId::Vrm)
                && match category {
                    Some(want) => part.id.category() == Some(want),
                    None => true,
                }
        })
        .map(|part| part.id)
        .collect()
}

/// Returns the labels for the default overview or an explicit label filter.
/// The overview keeps core components visible while leaving individual ports
/// and headers available through their category filters.
pub fn annotated_parts_for_view(
    parts: &[PartShape],
    category: Option<PartCategory>,
    show_all: bool,
) -> Vec<PartId> {
    if let Some(category) = category {
        return annotated_parts(parts, Some(category));
    }
    let annotated = annotated_parts(parts, None);
    if show_all {
        return annotated;
    }
    annotated
        .into_iter()
        .filter(|id| {
            matches!(
                id,
                PartId::Cpu(_)
                    | PartId::Ram(_)
                    | PartId::M2(_)
                    | PartId::Gpu(_)
                    | PartId::Nic(_)
                    | PartId::Chipset
                    | PartId::SelfCheck
                    | PartId::Power24Pin
            )
        })
        .collect()
}

/// Backward-compatible wrapper kept for existing callers that don't care
/// about per-category filtering yet.
pub fn annotated_parts_all(parts: &[PartShape]) -> Vec<PartId> {
    annotated_parts(parts, None)
}

#[cfg(test)]
mod tests {
    use super::{
        BoardCounts, ColorRole, DeviceForm, M2_BAYS, MAX_RAM_SLOTS, PartCategory, PartDeco, PartId,
        annotated_parts, annotated_parts_for_view, layout, layout_for,
    };

    #[test]
    fn default_labels_focus_on_core_parts_and_filters_reveal_full_categories() {
        let parts = layout(&BoardCounts::default());
        let overview = annotated_parts_for_view(&parts, None, false);
        assert!(overview.contains(&PartId::Cpu(0)));
        assert!(overview.contains(&PartId::Chipset));
        assert!(overview.contains(&PartId::SelfCheck));
        assert!(
            !overview
                .iter()
                .any(|id| matches!(id, PartId::Sata(_) | PartId::SataPower(_)))
        );
        assert!(!overview.iter().any(|id| {
            matches!(
                id.category(),
                Some(PartCategory::RearIo | PartCategory::FrontIo)
            )
        }));

        let rear_io = annotated_parts_for_view(&parts, Some(PartCategory::RearIo), false);
        assert_eq!(rear_io, annotated_parts(&parts, Some(PartCategory::RearIo)));
        assert_eq!(
            annotated_parts_for_view(&parts, None, true),
            annotated_parts(&parts, None)
        );
    }

    #[test]
    fn the_layout_adapts_to_the_hardware_present() {
        let full = BoardCounts {
            cpus: 1,
            ram_slots: 4,
            ram_used: 2,
            disks: 5,
            gpus: 2,
            nics: 2,
            ..BoardCounts::default()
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
            PartId::M2(2),
            PartId::M2(3),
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
        assert!(!parts.iter().find(|p| p.id == PartId::M2(2)).unwrap().empty);
        assert!(!parts.iter().find(|p| p.id == PartId::M2(3)).unwrap().empty);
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
            3
        );
        assert_eq!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::IoUsbA(_)))
                .count(),
            6
        );
        assert_eq!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::Sata(_)))
                .count(),
            8
        );
        let board = parts.iter().find(|part| part.id == PartId::Board).unwrap();
        assert_eq!(board.boxes[0].size.x, 24.);
        assert_eq!(board.boxes[0].size.z, 30.);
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
            ..BoardCounts::default()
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
        assert!(
            parts
                .iter()
                .filter(|p| matches!(p.id, PartId::IoUsbA(_)))
                .all(|p| !p.empty),
            "rear-panel sockets are physical board components"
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
    fn proart_layout_contains_all_four_m2_slots() {
        let parts = layout(&BoardCounts::default());
        let m2: Vec<_> = parts
            .iter()
            .filter_map(|part| match part.id {
                PartId::M2(index) => Some(index),
                _ => None,
            })
            .collect();
        assert_eq!(M2_BAYS, 4);
        assert_eq!(m2, [0, 1, 2, 3]);
    }

    #[test]
    fn device_forms_detect_portable_models_from_firmware() {
        assert_eq!(
            DeviceForm::detect("Microsoft Corporation", "Surface Pro 9", "", false),
            DeviceForm::Tablet
        );
        assert_eq!(
            DeviceForm::detect("Microsoft Corporation", "Surface Book 3", "", false),
            DeviceForm::SurfaceBook
        );
        assert_eq!(
            DeviceForm::detect("Microsoft Corporation", "Surface Laptop 7", "", true),
            DeviceForm::Laptop
        );
        assert_eq!(
            DeviceForm::detect("Apple Inc.", "MacBookPro16,1", "", false),
            DeviceForm::MacBook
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
        assert_eq!(DeviceForm::MacBook.next(), DeviceForm::Laptop);
        assert_eq!(DeviceForm::SurfaceBook.next(), DeviceForm::Tablet);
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
            ..BoardCounts::default()
        };
        for (form, deco) in [
            (DeviceForm::Laptop, PartDeco::Laptop),
            (DeviceForm::MacBook, PartDeco::MacBook),
            (DeviceForm::SurfaceBook, PartDeco::SurfaceBook),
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

    #[test]
    fn portable_layouts_keep_every_part_for_the_fixture_hardware() {
        let counts = BoardCounts {
            cpus: 1,
            ram_slots: 2,
            ram_used: 2,
            disks: 2,
            gpus: 1,
            nics: 1,
            ..BoardCounts::default()
        };
        assert_eq!(layout_for(DeviceForm::Laptop, &counts).len(), 16);
        assert_eq!(layout_for(DeviceForm::MacBook, &counts).len(), 16);
        assert_eq!(layout_for(DeviceForm::SurfaceBook, &counts).len(), 16);
        assert_eq!(layout_for(DeviceForm::Tablet, &counts).len(), 14);
    }

    #[test]
    fn portable_shells_use_their_reference_outer_proportions() {
        let counts = BoardCounts::default();
        let shell = |form| {
            layout_for(form, &counts)
                .into_iter()
                .find(|part| part.id == PartId::Board)
                .unwrap()
                .boxes[0]
        };
        let macbook = shell(DeviceForm::MacBook);
        assert!((macbook.size.x - 31.26).abs() < 0.01);
        assert!((macbook.size.z - 22.12).abs() < 0.01);

        let surface_book = shell(DeviceForm::SurfaceBook);
        assert!((surface_book.size.x - 31.2).abs() < 0.01);
        assert!((surface_book.size.z - 23.2).abs() < 0.01);

        let surface_pro = shell(DeviceForm::Tablet);
        assert!((surface_pro.size.x - 28.7).abs() < 0.01);
        assert!((surface_pro.size.y - 20.9).abs() < 0.01);
    }
}
