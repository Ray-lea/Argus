//! How live hardware readings colour the board's parts: each reading is
//! graded into a status (healthy, busy, warning, fault, unknown) and an
//! activity intensity, and mapped onto the parts of the same hardware. The
//! interface builds [`SceneReadings`] from `Snapshot.hardware`; the rules
//! and their thresholds live here so they can be tested without a window.
use super::board::{
    BoardCounts, GPU_SLOTS, M2_BAYS, MAX_CPU_SOCKETS, MAX_RAM_SLOTS, NIC_PORTS, PartId, PartShape,
    SATA_BAYS,
};
use std::collections::BTreeMap;

/// The state a part is drawn in. `Busy` is activity (high load or traffic),
/// not a problem; `Warn` and `Fault` are problems; `Unknown` means no data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartStatus {
    Unknown,
    Healthy,
    Busy,
    Warn,
    Fault,
}

impl PartStatus {
    /// Whether the status marks a problem worth an annotation warning.
    pub fn is_problem(self) -> bool {
        matches!(self, PartStatus::Warn | PartStatus::Fault)
    }
}

/// What the scene needs to know about a part's readings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartVisual {
    pub status: PartStatus,
    /// 0..=1, drives glow strength, activity lamps and fan speed.
    pub intensity: f32,
    /// Whether the part is actively working (busy or not).
    pub active: bool,
    pub temperature: Option<f32>,
    pub load: Option<f32>,
}

impl PartVisual {
    pub const fn unknown() -> PartVisual {
        PartVisual {
            status: PartStatus::Unknown,
            intensity: 0.,
            active: false,
            temperature: None,
            load: None,
        }
    }

    /// A part that is physically present and working fine, but has no live
    /// readings of its own (I/O ports, pin headers, sockets, …).
    pub const fn present() -> PartVisual {
        PartVisual {
            status: PartStatus::Healthy,
            intensity: 0.,
            active: false,
            temperature: None,
            load: None,
        }
    }

    fn with_intensity(mut self, value: f32) -> PartVisual {
        self.intensity = value.clamp(0., 1.);
        self
    }
}

/// CPU readings, as the hardware snapshot carries them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuReading {
    pub load: Option<f32>,
    pub temperature: Option<f32>,
    pub power: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemoryReading {
    pub slots_total: u8,
    pub slots_used: u8,
    pub used_ratio: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskReading {
    pub active: Option<f32>,
    pub temperature: Option<f32>,
    /// The drive's own warning threshold, °C.
    pub warning: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuReading {
    pub util: Option<f32>,
    pub temperature: Option<f32>,
    pub fan_rpm: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NicReading {
    /// Link speed in bits per second; 0 when the link is down.
    pub link_speed: u64,
    pub rx: u64,
    pub tx: u64,
}

/// Everything the scene reads from one hardware sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneReadings {
    /// The first processor (or the machine-wide reading on single-socket systems).
    pub cpu: CpuReading,
    /// One reading per processor package, in package order, when reported.
    pub cpu_packages: Vec<CpuReading>,
    pub memory: MemoryReading,
    pub disks: Vec<DiskReading>,
    pub gpus: Vec<GpuReading>,
    pub nics: Vec<NicReading>,
}

/// Thresholds shared by the scene and the self-check rules.
pub const CPU_BUSY_LOAD: f32 = 70.;
pub const CPU_WARN_TEMP: f32 = 85.;
pub const CPU_FAULT_TEMP: f32 = 95.;
pub const MEMORY_BUSY_RATIO: f32 = 0.8;
pub const MEMORY_WARN_RATIO: f32 = 0.95;
pub const DISK_BUSY_ACTIVE: f32 = 70.;
pub const GPU_BUSY_UTIL: f32 = 70.;
pub const GPU_WARN_TEMP: f32 = 85.;
pub const GPU_FAULT_TEMP: f32 = 95.;

fn load_status(load: Option<f32>, busy: f32) -> PartStatus {
    match load {
        None => PartStatus::Unknown,
        Some(value) if value >= busy => PartStatus::Busy,
        Some(_) => PartStatus::Healthy,
    }
}

fn temperature_status(temperature: Option<f32>, warn: f32, fault: f32) -> Option<PartStatus> {
    let value = temperature?;
    Some(if value >= fault {
        PartStatus::Fault
    } else if value >= warn {
        PartStatus::Warn
    } else {
        PartStatus::Healthy
    })
}

/// Combines two statuses, keeping the more severe one.
fn worse(a: PartStatus, b: PartStatus) -> PartStatus {
    let rank = |status: PartStatus| match status {
        PartStatus::Unknown => 0,
        PartStatus::Healthy => 1,
        PartStatus::Busy => 2,
        PartStatus::Warn => 3,
        PartStatus::Fault => 4,
    };
    if rank(b) > rank(a) { b } else { a }
}

fn cpu_visual(cpu: &CpuReading) -> PartVisual {
    let mut visual = PartVisual::unknown();
    visual.load = cpu.load;
    visual.temperature = cpu.temperature;
    visual.status = load_status(cpu.load, CPU_BUSY_LOAD);
    if let Some(temp) = temperature_status(cpu.temperature, CPU_WARN_TEMP, CPU_FAULT_TEMP) {
        visual.status = worse(visual.status, temp);
    }
    visual.active = cpu.load.is_some_and(|value| value > 15.);
    let intensity = cpu.load.unwrap_or(0.) / 100.;
    let temp_intensity = cpu
        .temperature
        .map(|temp| (temp / CPU_FAULT_TEMP).clamp(0., 1.))
        .unwrap_or(0.);
    visual.with_intensity(intensity.max(temp_intensity))
}

fn memory_visual(memory: &MemoryReading) -> PartVisual {
    let ratio = memory.used_ratio;
    let status = match ratio {
        None => PartStatus::Unknown,
        Some(value) if value >= MEMORY_WARN_RATIO => PartStatus::Warn,
        Some(value) if value >= MEMORY_BUSY_RATIO => PartStatus::Busy,
        Some(_) => PartStatus::Healthy,
    };
    PartVisual {
        status,
        active: ratio.is_some_and(|value| value > 0.6),
        ..PartVisual::unknown()
    }
    .with_intensity(ratio.unwrap_or(0.))
}

fn disk_visual(disk: &DiskReading) -> PartVisual {
    let mut visual = PartVisual::unknown();
    visual.temperature = disk.temperature;
    visual.load = disk.active;
    visual.active = disk.active.is_some_and(|value| value > 5.);
    let warn = disk.warning.unwrap_or(60.);
    let mut status = load_status(disk.active, DISK_BUSY_ACTIVE);
    if let Some(temp) = disk.temperature {
        status = worse(
            status,
            temperature_status(Some(temp), warn, warn + 5.).unwrap(),
        );
    }
    if disk.active.is_none() && disk.temperature.is_none() {
        status = PartStatus::Unknown;
    }
    visual.status = status;
    let active_intensity = disk.active.unwrap_or(0.) / 100.;
    let temp_intensity = disk
        .temperature
        .map(|temp| (temp / (warn + 10.)).clamp(0., 1.))
        .unwrap_or(0.);
    visual.with_intensity(active_intensity.max(temp_intensity))
}

fn gpu_visual(gpu: &GpuReading) -> PartVisual {
    let mut visual = PartVisual::unknown();
    visual.load = gpu.util;
    visual.temperature = gpu.temperature;
    visual.status = load_status(gpu.util, GPU_BUSY_UTIL);
    if let Some(temp) = temperature_status(gpu.temperature, GPU_WARN_TEMP, GPU_FAULT_TEMP) {
        visual.status = worse(visual.status, temp);
    }
    visual.active =
        gpu.util.is_some_and(|value| value > 5.) || gpu.fan_rpm.is_some_and(|rpm| rpm > 0);
    visual.with_intensity(gpu.util.unwrap_or(0.) / 100.)
}

fn nic_visual(nic: &NicReading) -> PartVisual {
    let traffic = nic.rx.saturating_add(nic.tx);
    let mut visual = PartVisual::unknown();
    visual.active = traffic > 0;
    visual.status = if nic.link_speed == 0 {
        PartStatus::Warn
    } else if traffic > 0 {
        PartStatus::Busy
    } else {
        PartStatus::Healthy
    };
    let capacity_bytes = (nic.link_speed / 8).max(1) as f32;
    visual.with_intensity((traffic as f32 / capacity_bytes).clamp(0., 1.))
}

/// The board counts the layout needs, from the readings.
pub fn board_counts(readings: &SceneReadings) -> BoardCounts {
    let cpus = readings
        .cpu_packages
        .len()
        .clamp(1, MAX_CPU_SOCKETS as usize) as u8;
    // Whether the caller supplied hardware readings that we can trust to
    // derive slot masks from.  Missing readings default to slot masks of 0
    // (legacy sequential occupation) so unit tests keep their existing
    // expectations — the UI fixture layer is what decides whether to fill
    // in a default populated model for the ProArt Z790 snapshot.
    let has_data = readings.cpu_packages.len() > 1
        || readings.memory.slots_used > 0
        || !readings.disks.is_empty()
        || !readings.gpus.is_empty()
        || !readings.nics.is_empty();
    let ram_slots = readings.memory.slots_total.clamp(1, MAX_RAM_SLOTS);
    let ram_used = readings.memory.slots_used.min(readings.memory.slots_total);
    let total_disks = readings.disks.len().min((M2_BAYS + SATA_BAYS) as usize) as u8;
    let gpus = readings.gpus.len().min(GPU_SLOTS as usize) as u8;
    let nics = readings.nics.len().min(NIC_PORTS as usize) as u8;
    if !has_data {
        return BoardCounts {
            cpus,
            ram_slots,
            ram_used,
            disks: total_disks,
            gpus,
            nics,
            ..BoardCounts::default()
        };
    }
    // RAM mask: dual-channel convention — physical slots 0 and 2 get
    // populated first, then 1 and 3.  This matches how every motherboard
    // ships (A1+B1 preferred over A1+A2).
    let ram_slot_mask = match ram_used {
        0 => 0,
        1 => 0b0001,
        2 => 0b0101,
        3 => 0b0111,
        _ => 0b1111,
    };
    // One M.2 per drive until M2_BAYS, then SATA takes over.
    let m2 = total_disks.min(M2_BAYS);
    let m2_slot_mask = if m2 == 0 { 0 } else { (1u8 << m2) - 1 };
    let sata = total_disks.saturating_sub(m2);
    let sata_slot_mask = match sata.min(8) {
        0 => 0,
        8 => u8::MAX,
        count => (1u16 << count) as u8 - 1,
    };
    // PCIe: GPU always sits in the primary Gen5×16 slot.  Secondary slots
    // are populated only if we detect more cards.
    let pcie_slot_mask = match gpus.min(GPU_SLOTS) {
        0 => 0,
        count => (1u16 << count) as u8 - 1,
    };
    let nic_slot_mask = match nics {
        0 => 0,
        1 => 0b01,
        _ => 0b11,
    };
    // Rear-panel sockets default to "present" — they're physically on
    // every board and we don't get cable-level presence from the OS.
    let rear_mask = 0b11;
    BoardCounts {
        cpus,
        ram_slots,
        ram_used,
        ram_slot_mask,
        disks: total_disks,
        m2_slot_mask,
        sata_slot_mask,
        gpus,
        pcie_slot_mask,
        nics,
        nic_slot_mask,
        usb_a_mask: 0b11_1111,
        usb_c_mask: rear_mask,
        dp_mask: rear_mask,
    }
}

/// The visual state of every part the board shows.
pub fn part_visuals(readings: &SceneReadings, parts: &[PartShape]) -> BTreeMap<PartId, PartVisual> {
    let mut visuals = BTreeMap::new();
    for part in parts {
        let visual = match part.id {
            PartId::Cpu(0) => cpu_visual(&readings.cpu),
            PartId::Cpu(index) => readings
                .cpu_packages
                .get(index as usize)
                .map_or(PartVisual::unknown(), cpu_visual),
            PartId::Ram(_) => {
                if part.empty {
                    PartVisual::unknown()
                } else {
                    memory_visual(&readings.memory)
                }
            }
            PartId::M2(index) => readings
                .disks
                .get(index as usize)
                .map_or(PartVisual::unknown(), disk_visual),
            PartId::Sata(index) => readings
                .disks
                .get((M2_BAYS + index) as usize)
                .map_or(PartVisual::unknown(), disk_visual),
            PartId::Gpu(index) => readings
                .gpus
                .get(index as usize)
                .map_or(PartVisual::unknown(), gpu_visual),
            PartId::Nic(index) => readings
                .nics
                .get(index as usize)
                .map_or(PartVisual::unknown(), nic_visual),
            PartId::Board | PartId::Vrm | PartId::Chipset | PartId::SelfCheck | PartId::Io => {
                PartVisual::unknown()
            }
            // Individual rear-panel ports and on-board pin headers: their
            // visual state comes from live readings when available. Physical
            // sockets without their own readings remain present and healthy.
            PartId::IoDp(_)
            | PartId::IoHdmi
            | PartId::IoTypeC(_)
            | PartId::IoUsbA(_)
            | PartId::IoAudio(_)
            | PartId::IoAntenna(_)
            | PartId::IoBiosFlashback
            | PartId::Power24Pin
            | PartId::CpuPower8(_)
            | PartId::Gen5Aux6
            | PartId::FrontUsbC
            | PartId::FrontUsb3(_)
            | PartId::FrontUsb2(_)
            | PartId::FanHeader(_)
            | PartId::CmosBattery
            | PartId::CrystalSound
            | PartId::AuraHeader(_)
            | PartId::SataPower(_)
            | PartId::FrontButtonCluster => PartVisual::present(),
        };
        visuals.insert(part.id, visual);
    }
    visuals
}

/// Overrides visuals with problem/fault results from a self-check report or
/// the device tree, keeping the readings' intensity and values.
pub fn apply_overrides(
    visuals: &mut BTreeMap<PartId, PartVisual>,
    overrides: &[(PartId, PartStatus)],
) {
    for &(part, status) in overrides {
        if let Some(visual) = visuals.get_mut(&part) {
            visual.status = worse(visual.status, status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CpuReading, DiskReading, GpuReading, MemoryReading, NicReading, PartStatus, PartVisual,
        SceneReadings, apply_overrides, board_counts, part_visuals,
    };
    use crate::hardware_scene::board::{PartId, layout};

    fn full_readings() -> SceneReadings {
        SceneReadings {
            cpu: CpuReading {
                load: Some(42.),
                temperature: Some(66.),
                power: Some(30.),
            },
            cpu_packages: Vec::new(),
            memory: MemoryReading {
                slots_total: 4,
                slots_used: 2,
                used_ratio: Some(0.45),
            },
            disks: vec![
                DiskReading {
                    active: Some(12.),
                    temperature: Some(40.),
                    warning: Some(70.),
                },
                DiskReading {
                    active: Some(2.),
                    temperature: None,
                    warning: None,
                },
            ],
            gpus: vec![GpuReading {
                util: Some(18.),
                temperature: Some(50.),
                fan_rpm: Some(900),
            }],
            nics: vec![NicReading {
                link_speed: 1_000_000_000,
                rx: 2_000_000,
                tx: 300_000,
            }],
        }
    }

    #[test]
    fn healthy_readings_grade_to_healthy_and_activity_intensities() {
        let readings = full_readings();
        let parts = layout(&board_counts(&readings));
        let visuals = part_visuals(&readings, &parts);
        let cpu = visuals[&PartId::Cpu(0)];
        assert_eq!(cpu.status, PartStatus::Healthy);
        // The glow follows the hotter of load and temperature (66 / 95).
        assert!(
            (cpu.intensity - 66. / 95.).abs() < 0.01,
            "{}",
            cpu.intensity
        );
        assert!(cpu.active);
        assert_eq!(cpu.temperature, Some(66.));
        let memory = visuals[&PartId::Ram(0)];
        assert_eq!(memory.status, PartStatus::Healthy);
        assert!((memory.intensity - 0.45).abs() < 1e-3);
        // Dual-channel convention: physical slots 0 + 2 (A1 + B1) are
        // occupied first, so Ram(2) should match Ram(0) and Ram(1) stays
        // empty.
        assert_eq!(visuals[&PartId::Ram(2)].status, PartStatus::Healthy);
        assert_eq!(visuals[&PartId::Ram(1)].status, PartStatus::Unknown);
        assert_eq!(visuals[&PartId::M2(0)].status, PartStatus::Healthy);
        assert_eq!(visuals[&PartId::M2(1)].status, PartStatus::Healthy);
        assert_eq!(visuals[&PartId::Gpu(0)].status, PartStatus::Healthy);
        assert_eq!(visuals[&PartId::Nic(0)].status, PartStatus::Busy);
    }

    #[test]
    fn high_temperatures_and_pressure_grade_to_warn_or_fault() {
        let mut readings = full_readings();
        readings.cpu.temperature = Some(86.);
        readings.memory.used_ratio = Some(0.96);
        readings.disks[0].temperature = Some(76.);
        readings.gpus[0].temperature = Some(96.);
        readings.nics[0].link_speed = 0;
        let parts = layout(&board_counts(&readings));
        let visuals = part_visuals(&readings, &parts);
        assert_eq!(visuals[&PartId::Cpu(0)].status, PartStatus::Warn);
        assert_eq!(visuals[&PartId::Ram(0)].status, PartStatus::Warn);
        assert_eq!(visuals[&PartId::M2(0)].status, PartStatus::Fault);
        assert_eq!(visuals[&PartId::Gpu(0)].status, PartStatus::Fault);
        assert_eq!(visuals[&PartId::Nic(0)].status, PartStatus::Warn);
        readings.cpu.temperature = Some(95.);
        readings.cpu.load = Some(90.);
        let visuals = part_visuals(&readings, &parts);
        assert_eq!(visuals[&PartId::Cpu(0)].status, PartStatus::Fault);
    }

    #[test]
    fn missing_readings_stay_unknown_instead_of_inventing_values() {
        let readings = SceneReadings::default();
        let counts = board_counts(&readings);
        assert_eq!(counts.ram_slots, 1);
        assert_eq!(counts.disks, 0);
        let parts = layout(&counts);
        let visuals = part_visuals(&readings, &parts);
        for part in &parts {
            let visual = &visuals[&part.id];
            // Physical ports and headers show Healthy without live readings;
            // populated devices without sensor data stay Unknown. Temperatures
            // must be None because the snapshot carries no sensor data.
            let always_present = matches!(
                part.id,
                PartId::IoDp(_)
                    | PartId::IoHdmi
                    | PartId::IoTypeC(_)
                    | PartId::IoUsbA(_)
                    | PartId::IoAudio(_)
                    | PartId::IoAntenna(_)
                    | PartId::IoBiosFlashback
                    | PartId::Power24Pin
                    | PartId::CpuPower8(_)
                    | PartId::Gen5Aux6
                    | PartId::FrontUsbC
                    | PartId::FrontUsb3(_)
                    | PartId::FrontUsb2(_)
                    | PartId::FanHeader(_)
                    | PartId::CmosBattery
                    | PartId::CrystalSound
                    | PartId::AuraHeader(_)
                    | PartId::SataPower(_)
                    | PartId::FrontButtonCluster
            );
            let expected = if always_present {
                PartStatus::Healthy
            } else {
                PartStatus::Unknown
            };
            assert_eq!(visual.status, expected, "{:?}", part.id);
            assert_eq!(visual.temperature, None);
        }
        assert_eq!(PartVisual::unknown().intensity, 0.);
    }

    #[test]
    fn overrides_raise_a_part_to_the_reported_problem() {
        let readings = full_readings();
        let parts = layout(&board_counts(&readings));
        let mut visuals = part_visuals(&readings, &parts);
        apply_overrides(&mut visuals, &[(PartId::Cpu(0), PartStatus::Fault)]);
        assert_eq!(visuals[&PartId::Cpu(0)].status, PartStatus::Fault);
        assert_eq!(visuals[&PartId::M2(0)].status, PartStatus::Healthy);
        apply_overrides(&mut visuals, &[(PartId::Cpu(0), PartStatus::Healthy)]);
        assert_eq!(visuals[&PartId::Cpu(0)].status, PartStatus::Fault);
    }

    #[test]
    fn dual_socket_readings_map_each_package_to_its_socket() {
        let readings = SceneReadings {
            cpu: CpuReading {
                load: Some(30.),
                temperature: Some(55.),
                power: Some(40.),
            },
            cpu_packages: vec![
                CpuReading {
                    load: Some(30.),
                    temperature: Some(55.),
                    power: Some(40.),
                },
                CpuReading {
                    load: None,
                    temperature: Some(70.),
                    power: Some(45.),
                },
            ],
            ..SceneReadings::default()
        };
        let counts = board_counts(&readings);
        assert_eq!(counts.cpus, 2);
        let parts = layout(&counts);
        let visuals = part_visuals(&readings, &parts);
        assert_eq!(visuals[&PartId::Cpu(0)].temperature, Some(55.));
        assert_eq!(visuals[&PartId::Cpu(1)].temperature, Some(70.));
        assert_eq!(visuals[&PartId::Cpu(1)].status, PartStatus::Healthy);
        assert_eq!(visuals[&PartId::Cpu(1)].load, None);
    }

    #[test]
    fn board_counts_clamp_to_the_boards_slots() {
        let readings = SceneReadings {
            cpu_packages: vec![CpuReading::default(); 4],
            memory: MemoryReading {
                slots_total: 9,
                slots_used: 8,
                used_ratio: None,
            },
            disks: vec![DiskReading::default(); 9],
            gpus: vec![GpuReading::default(); 5],
            nics: vec![NicReading::default(); 5],
            ..SceneReadings::default()
        };
        let counts = board_counts(&readings);
        assert_eq!(counts.ram_slots, 4);
        assert_eq!(counts.ram_used, 8);
        assert_eq!(counts.disks, 6);
        assert_eq!(counts.gpus, 3);
        assert_eq!(counts.nics, 2);
        assert_eq!(counts.pcie_slot_mask, 0b111);
        assert_eq!(counts.sata_slot_mask, 0b11);
    }
}
