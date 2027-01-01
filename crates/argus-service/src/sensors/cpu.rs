//! CPU telemetry through embedded, signed PawnIO modules. Nothing here
//! installs/starts a driver, loads a user-supplied module, or changes MSRs.
//! Register maps: AMD OSRR 56255; Linux k10temp; Intel SDM Vol. 4;
//! LibreHardwareMonitor (SVI2 layouts). See vendor/pawnio/manifest.json.

mod board;
mod counters;
mod igpu;
mod intel;
mod intel_packages;
mod intel_threads;
mod known_smu;
pub(super) mod memory;
mod pch;
mod smn;
mod smu;
pub(super) mod smu_sample;
mod telemetry;

use crate::platform::locks::{Bus, BusLock};
use crate::util::Handle;
use argus_core::hardware::{
    CoreTemperature, CpuMetricKind, CpuSensorSource, CpuSensors, SensorState, UnsupportedCpu,
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::SystemInformation::GROUP_AFFINITY;
use windows::Win32::System::Threading::{
    GetActiveProcessorCount, GetActiveProcessorGroupCount, GetCurrentThread, SetThreadGroupAffinity,
};
use windows::core::w;

const LOAD: u32 = (41394 << 16) | (0x821 << 2);
const EXECUTE: u32 = (41394 << 16) | (0x841 << 2);
const INTEL: &[u8] = include_bytes!("../../vendor/pawnio/IntelMSR.bin");
const AMD_OLD: &[u8] = include_bytes!("../../vendor/pawnio/AMDFamily10.bin");
const AMD_ZEN: &[u8] = include_bytes!("../../vendor/pawnio/AMDFamily17.bin");
const AMD_READING_MAX_AGE: Duration = Duration::from_secs(3);

struct Module {
    handle: Handle,
}
impl Module {
    fn open(blob: &[u8]) -> Result<Self, SensorState> {
        let handle = unsafe {
            CreateFileW(
                w!(r"\\?\GLOBALROOT\Device\PawnIO"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map(Handle)
        .map_err(|error| {
            argus_core::diagnostics::warn(
                "PawnIO device CreateFileW",
                argus_core::diagnostics::code(crate::util::win(error)),
            );
            SensorState::DriverUnavailable
        })?;
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                handle.0,
                LOAD,
                Some(blob.as_ptr().cast()),
                blob.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|error| {
            argus_core::diagnostics::warn(
                "PawnIO module load",
                format!(
                    "{}; module_bytes={}",
                    argus_core::diagnostics::code(crate::util::win(error)),
                    blob.len()
                ),
            );
            SensorState::ModuleRejected
        })?;
        Ok(Self { handle })
    }

    fn read(&self, function: &[u8], input: &[u64]) -> Option<u64> {
        let mut value = [0u64];
        self.call(function, input, &mut value).then_some(value[0])
    }

    fn call(&self, function: &[u8], input: &[u64], output: &mut [u64]) -> bool {
        match self.call_once(function, input, output) {
            Ok(()) => true,
            Err((error, returned)) => {
                Self::warn_read_failure(function, output.len(), error, returned);
                false
            }
        }
    }

    /// Retries once after a brief pause when the SMU mailbox rejects a command
    /// with `SMU_CmdRejectedPrereq` (`ERROR_INTERNAL_ERROR`, 1359), which AMD
    /// APUs return transiently on `ioctl_update_pm_table`.
    fn call_retry_prereq(&self, function: &[u8], input: &[u64], output: &mut [u64]) -> bool {
        match self.call_once(function, input, output) {
            Ok(()) => true,
            Err((Some(code), _)) if retryable_smu_error(code) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                self.call(function, input, output)
            }
            Err((error, returned)) => {
                Self::warn_read_failure(function, output.len(), error, returned);
                false
            }
        }
    }

    fn call_once(
        &self,
        function: &[u8],
        input: &[u64],
        output: &mut [u64],
    ) -> Result<(), (Option<u32>, u32)> {
        // Fixed-size ABI: 32-byte NUL-padded function name, then 64-bit cells.
        // Only the fixed SMBus byte/word reads require four input cells.
        let valid_input = if function == b"ioctl_smbus_xfer" {
            memory::thermal::allowed(input) && output.len() == 1
        } else {
            input.len() <= 2
        };
        if function.len() >= 32 || !valid_input || output.len() > 512 {
            return Err((None, 0));
        }
        let mut request = [0u64; 8];
        let name = unsafe { std::slice::from_raw_parts_mut(request.as_mut_ptr().cast::<u8>(), 32) };
        name[..function.len()].copy_from_slice(function);
        request[4..4 + input.len()].copy_from_slice(input);
        let mut returned = 0;
        let result = unsafe {
            DeviceIoControl(
                self.handle.0,
                EXECUTE,
                Some(request.as_ptr().cast()),
                (32 + input.len() * 8) as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr().cast()),
                std::mem::size_of_val(output) as u32,
                Some(&mut returned),
                None,
            )
        };
        if result.is_ok() && returned as usize == std::mem::size_of_val(output) {
            Ok(())
        } else {
            Err((result.err().map(crate::util::win), returned))
        }
    }

    fn warn_read_failure(
        function: &[u8],
        expected_cells: usize,
        error: Option<u32>,
        returned: u32,
    ) {
        // The diagnostic limiter backs off repeats while retaining distinct
        // later failures (an optional MSR must not silence a later SMU error).
        let error = error.map(argus_core::diagnostics::code);
        argus_core::diagnostics::warn(
            "PawnIO module read",
            format!(
                "result={}; function={}; returned_bytes={returned}; expected_bytes={}",
                error.as_deref().unwrap_or("unexpected output size"),
                String::from_utf8_lossy(function),
                expected_cells * size_of::<u64>()
            ),
        );
    }

    fn msr(&self, register: u32) -> Option<u64> {
        self.read(b"ioctl_read_msr", &[register as u64])
    }
    fn smn(&self, register: u32) -> Option<u32> {
        self.read(b"ioctl_read_smn", &[register as u64])
            .map(|v| v as u32)
    }
}

pub(super) struct Affinity(GROUP_AFFINITY);
impl Affinity {
    pub(super) fn set(group: u16, processor: u8) -> Option<Self> {
        let next = GROUP_AFFINITY {
            Mask: 1usize.checked_shl(processor as u32)?,
            Group: group,
            Reserved: [0; 3],
        };
        let mut old = GROUP_AFFINITY::default();
        unsafe { SetThreadGroupAffinity(GetCurrentThread(), &next, Some(&mut old)) }
            .as_bool()
            .then(|| Self(old))
    }
}
impl Drop for Affinity {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadGroupAffinity(GetCurrentThread(), &self.0, None);
        }
    }
}

/// Coordinate the SMN selector with other hardware monitors. Skip this
/// sample's bus access if the mutex is still busy after 20 ms.
struct PciGuard;
impl PciGuard {
    fn acquire() -> Option<BusLock> {
        BusLock::acquire(Bus::Pci, Duration::from_millis(20))
    }
}

#[derive(Clone, Copy)]
struct Identity {
    intel: bool,
    family: u32,
    model: u32,
    thermal: u32,
}
impl Identity {
    #[cfg(target_arch = "x86_64")]
    fn current() -> Option<Self> {
        use std::arch::x86_64::__cpuid;
        let vendor = __cpuid(0);
        let intel = (vendor.ebx, vendor.edx, vendor.ecx) == (0x756e6547, 0x49656e69, 0x6c65746e);
        let amd = (vendor.ebx, vendor.edx, vendor.ecx) == (0x68747541, 0x69746e65, 0x444d4163);
        if !intel && !amd {
            return None;
        }
        let id = __cpuid(1).eax;
        let base_family = (id >> 8) & 15;
        let family = base_family
            + if base_family == 15 {
                (id >> 20) & 255
            } else {
                0
            };
        let model = ((id >> 4) & 15)
            | if matches!(base_family, 6 | 15) {
                (id >> 12) & 0xf0
            } else {
                0
            };
        Some(Self {
            intel,
            family,
            model,
            thermal: if vendor.eax >= 6 { __cpuid(6).eax } else { 0 },
        })
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn current() -> Option<Self> {
        None
    }
}

/// Why the processor's readers could not open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Closed {
    state: SensorState,
    unsupported: Option<UnsupportedCpu>,
}

impl Closed {
    pub fn frame(self) -> CpuSensors {
        CpuSensors {
            unsupported_cpu: self.unsupported,
            ..CpuSensors::unavailable(self.state)
        }
    }
}

impl From<SensorState> for Closed {
    fn from(state: SensorState) -> Self {
        Self {
            state,
            unsupported: None,
        }
    }
}

impl From<UnsupportedCpu> for Closed {
    fn from(reason: UnsupportedCpu) -> Self {
        Self {
            state: SensorState::Unsupported,
            unsupported: Some(reason),
        }
    }
}

/// The module that reads this processor, or why none does.
fn module_for(id: Option<Identity>, sockets: u32) -> Result<(Identity, &'static [u8]), Closed> {
    let id = id.ok_or(UnsupportedCpu::Vendor)?;
    let blob = match (id.intel, id.family) {
        (true, 6) => INTEL,
        (false, 0x10..=0x16) => AMD_OLD,
        (false, 0x17..=0x1a) => AMD_ZEN,
        _ => return Err(UnsupportedCpu::Family.into()),
    };
    // Only supported Intel models have a separate package path.
    // AMD's SMN module addresses node 0.
    match sockets {
        1 => Ok((id, blob)),
        2 if intel_packages::supported(id) => Ok((id, blob)),
        // Windows did not say how many there are.
        0 => Err(SensorState::Unsupported.into()),
        _ => Err(UnsupportedCpu::Sockets.into()),
    }
}

pub(super) struct CpuReader {
    module: Module,
    id: Identity,
    processors: Vec<(u16, u8)>,
    smn_temperatures: smn::Temperatures,
    energy: counters::EnergyCounter,
    dual: Option<intel_packages::Dual>,
    telemetry: telemetry::Telemetry,
    smu: smu::Smu,
    board: board::Board,
    pch: pch::Pch,
    igpu: igpu::Reader,
    intel_threads: Option<intel_threads::Readers>,
    /// Whether the core performance limit reasons are read; cleared once a
    /// read fails, so an unreadable register is not asked every sample.
    perf_limits: std::cell::Cell<bool>,
}

impl CpuReader {
    pub fn supports_package_reader() -> bool {
        Identity::current().is_some_and(|id| id.intel && id.family == 6)
    }

    pub fn open() -> Result<Self, Closed> {
        Self::open_with_cores(true)
    }

    pub fn open_package() -> Result<Self, Closed> {
        Self::open_with_cores(false)
    }

    fn open_with_cores(with_cores: bool) -> Result<Self, Closed> {
        let info = argus_core::hardware::cpu_info();
        let (id, blob) = module_for(Identity::current(), info.sockets)?;
        let dual = if info.sockets == 2 {
            Some(intel_packages::Dual::new(&info).ok_or(UnsupportedCpu::Sockets)?)
        } else {
            None
        };
        let module = Module::open(blob)?;
        let processors: Vec<_> = if dual.is_some() {
            // Use the exact group masks that passed package validation.
            info.threads
                .iter()
                .map(|t| (t.group, t.processor))
                .collect()
        } else {
            (0..unsafe { GetActiveProcessorGroupCount() })
                .flat_map(|group| {
                    (0..unsafe { GetActiveProcessorCount(group) }.min(64))
                        .map(move |processor| (group, processor as u8))
                })
                .take(256)
                .collect()
        };
        let amd_offset = if !id.intel && id.family == 0x17 {
            if ["1600X", "1700X", "1800X"]
                .iter()
                .any(|s| info.name.contains(s))
            {
                20.0
            } else if info.name.contains("2700X") {
                10.0
            } else if info.name.contains("Threadripper 19") || info.name.contains("Threadripper 29")
            {
                27.0
            } else {
                0.0
            }
        } else {
            0.0
        };
        let _affinity = Affinity::set(0, 0);
        let telemetry = telemetry::Telemetry::new(&module, id, &info, &processors);
        let intel_threads = (id.intel && with_cores).then(|| {
            intel_threads::Readers::new(std::sync::Arc::new(info.clone()), id, &processors)
        });
        Ok(Self {
            module,
            id,
            processors,
            smn_temperatures: smn::Temperatures::new(id, amd_offset),
            energy: counters::EnergyCounter::default(),
            dual,
            telemetry,
            smu: smu::Smu::default(),
            board: board::Board::default(),
            pch: pch::Pch::default(),
            igpu: igpu::Reader::new(&info),
            intel_threads,
            perf_limits: intel::perf_limit_reasons_supported(id).into(),
        })
    }

    pub fn sample(&mut self) -> CpuSensors {
        let started = Instant::now();
        let mut frame = CpuSensors::default();
        if let Some(dual) = &mut self.dual {
            // Single-package uncore, board and chipset layouts do not apply.
            dual.sample(&self.module, self.id, &mut frame);
            if let Some(readers) = &self.intel_threads {
                readers.sample(&mut frame);
            }
            return finish(frame);
        }
        let Some(_affinity) = Affinity::set(0, 0) else {
            return CpuSensors::unavailable(SensorState::NoData);
        };
        if self.id.intel {
            self.intel(&mut frame, false);
            self.telemetry
                .sample_package(&self.module, self.id, &mut frame);
            if let Some(readers) = &self.intel_threads {
                readers.sample(&mut frame);
            }
        } else {
            frame.reference_started = Some(started);
            self.telemetry.resolve_smu_mapping(&self.module);
            self.amd(&mut frame);
            self.telemetry
                .sample(&self.module, self.id, &mut frame, started);
        }
        if started.elapsed().as_millis() < 500 {
            self.igpu.sample(&mut frame);
        }
        if !self.id.intel && self.id.family >= 0x15 && started.elapsed().as_millis() < 500 {
            self.smu.sample(&mut frame, &self.telemetry.cores, self.id);
        }
        if started.elapsed().as_millis() < 500 {
            self.board.sample(&mut frame);
        }
        if self.id.intel && started.elapsed().as_millis() < 500 {
            self.pch.sample(&mut frame);
        }
        self.package_power(&mut frame);
        self.smu.confirm_ppt(&mut frame, started);
        finish(frame)
    }

    /// Package readings stay responsive even when migration to a busy core stalls.
    pub fn sample_package(&mut self) -> CpuSensors {
        let mut frame = CpuSensors::default();
        if let Some(dual) = &mut self.dual {
            dual.sample(&self.module, self.id, &mut frame);
            return finish(frame);
        }
        self.intel(&mut frame, false);
        self.telemetry
            .sample_package(&self.module, self.id, &mut frame);
        self.package_power(&mut frame);
        finish(frame)
    }

    fn package_power(&mut self, frame: &mut CpuSensors) {
        let (unit_register, energy_register) = if self.id.intel {
            (0x606, 0x611)
        } else {
            (0xc0010299, 0xc001029b)
        };
        if self.id.intel || self.id.family >= 0x17 {
            let scale = self
                .module
                .msr(unit_register)
                .map_or(0.0, |unit| energy_unit(self.id, unit as u32));
            let energy = self.module.msr(energy_register);
            let now = Instant::now();
            let interval = self.energy.interval_ms(now);
            frame.package_watts = self.energy.sample(energy, scale, now);
            if frame.package_watts.is_some() {
                frame.package_interval_ms = interval;
            }
        }
    }

    fn intel(&self, frame: &mut CpuSensors, all_cores: bool) {
        let started = Instant::now();
        for &(group, processor) in &self.processors {
            if !all_cores && (group != 0 || processor != 0) {
                continue;
            }
            if started.elapsed().as_millis() > 500 {
                break;
            }
            let Some(_affinity) = Affinity::set(group, processor) else {
                continue;
            };
            let target = self.module.msr(0x1a2).map(|v| ((v >> 16) & 255) as u32);
            if let Some(target) = target
                && self.id.thermal & 1 != 0
                && let Some(celsius) = self
                    .module
                    .msr(0x19c)
                    .and_then(|v| intel_temperature(v, target))
            {
                frame.core_temperatures.push(CoreTemperature {
                    group,
                    processor,
                    celsius,
                });
            }
            if group == 0 && processor == 0 {
                frame.metric(
                    CpuMetricKind::ThermalLimitCelsius,
                    target.and_then(|t| valid(t as f64, 50.0, 125.0)),
                    CpuSensorSource::Msr,
                );
                if self.id.thermal & (1 << 6) != 0
                    && let Some(status) = self.module.msr(0x1b1)
                {
                    frame.package_celsius =
                        target.and_then(|target| intel_temperature(status, target));
                    frame.package_source = frame.package_celsius.map(|_| CpuSensorSource::Msr);
                    frame.limits = intel::limits(status, self.id.thermal, true);
                }
                if self.perf_limits.get() {
                    match self.module.msr(0x64f) {
                        Some(value) => {
                            frame.limits = intel::with_perf_limit_reasons(
                                std::mem::take(&mut frame.limits),
                                value,
                            );
                        }
                        None => self.perf_limits.set(false),
                    }
                }
                // PERF_STATUS[47:32] VID is model specific. Never reinterpret
                // its frequency fields or use this encoding on future models.
                frame.core_vid = self
                    .module
                    .msr(0x198)
                    .and_then(|v| counters::intel_vid(self.id, v));
            }
        }
    }

    fn amd(&mut self, frame: &mut CpuSensors) {
        let pci = PciGuard::acquire();
        if self.id.family >= 0x17 {
            let read_smn = |register| pci.as_ref().and_then(|_| self.module.smn(register));
            self.smn_temperatures
                .sample(frame, Instant::now(), read_smn);
            if let Some(offset) = svi_profile(self.id.family, self.id.model)
                && let Some(flags) = read_smn(0x5a008)
                && flags != u32::MAX
                && flags & 1 == 0
            {
                frame.core_voltage = read_smn(offset)
                    .filter(|v| *v != 0 && *v != u32::MAX)
                    .and_then(|v| valid(1.55 - ((v >> 16) & 255) as f64 * 0.00625, 0.1, 1.55));
                frame.metric(
                    CpuMetricKind::CoreVoltage,
                    frame.core_voltage,
                    CpuSensorSource::Svi2,
                );
                if flags & 2 == 0 {
                    let soc_offset =
                        if matches!((self.id.family, self.id.model), (0x17, 0x71) | (0x19, 0x21)) {
                            0x5a00c
                        } else {
                            0x5a010
                        };
                    let voltage = read_smn(soc_offset)
                        .filter(|v| *v != 0 && *v != u32::MAX)
                        .and_then(|v| valid(1.55 - ((v >> 16) & 255) as f64 * 0.00625, 0.1, 1.55));
                    frame.metric(CpuMetricKind::SocVoltage, voltage, CpuSensorSource::Svi2);
                }
            }
        } else if let Some(_pci) = pci {
            let raw = if self.id.family == 0x15 && matches!(self.id.model & 0xf0, 0x60 | 0x70) {
                self.module.read(b"ioctl_read_smu", &[0xd8200ca4])
            } else {
                self.module.read(b"ioctl_read_miscctl", &[0, 0xa4])
            };
            frame.control_celsius = raw.and_then(|v| amd_temperature(v as u32, false));
            // Legacy Tctl is a control scale and may differ from die °C.
            if let Some(value) = self.module.msr(0xc0010071) {
                let svi2 =
                    (self.id.family == 0x15 && self.id.model >= 0x10) || self.id.family == 0x16;
                let vid = ((value >> 9) & 127) | if svi2 { (value >> 13) & 128 } else { 0 };
                frame.core_vid = valid(
                    1.55 - vid as f64 * if svi2 { 0.00625 } else { 0.0125 },
                    0.1,
                    1.55,
                );
            }
        }
    }
}

fn finish(mut frame: CpuSensors) -> CpuSensors {
    frame.state = if frame.package_celsius.is_some()
        || frame.control_celsius.is_some()
        || !frame.core_temperatures.is_empty()
        || !frame.ccd_temperatures.is_empty()
        || frame.core_voltage.is_some()
        || frame.core_vid.is_some()
        || frame.package_watts.is_some()
        || frame
            .integrated_gpu
            .as_ref()
            .is_some_and(|g| g.state == SensorState::Ready)
        || !frame.metrics.is_empty()
        || !frame.board_fans.is_empty()
        || !frame.board_metrics.is_empty()
        || !frame.additional_board_metrics.is_empty()
        || frame.cores.iter().any(|core| {
            core.clock_mhz.is_some() || core.effective_mhz.is_some() || core.watts.is_some()
        }) {
        SensorState::Ready
    } else {
        SensorState::NoData
    };
    frame
}

fn valid(value: f64, low: f64, high: f64) -> Option<f32> {
    (value.is_finite() && (low..=high).contains(&value)).then_some(value as f32)
}
fn retryable_smu_error(code: u32) -> bool {
    // PawnIO's RyzenSMU maps SMU_CmdRejectedPrereq (0xFD) to STATUS_INTERNAL_ERROR,
    // which Win32 surfaces as ERROR_INTERNAL_ERROR (1359) or HRESULT_FROM_WIN32(1359).
    matches!(code, 1359 | 0x8007_054f)
}
fn intel_temperature(value: u64, target: u32) -> Option<f32> {
    if value & (1 << 31) == 0 || !(50..=125).contains(&target) {
        return None;
    }
    valid(target as f64 - ((value >> 16) & 127) as f64, -20.0, 125.0)
}
fn amd_temperature(value: u32, zen: bool) -> Option<f32> {
    if value == 0 || value == u32::MAX {
        return None;
    }
    let offset = if (zen && value & (1 << 19) != 0) || value & 0x30000 == 0x30000 {
        49.0
    } else {
        0.0
    };
    valid((value >> 21) as f64 * 0.125 - offset, -20.0, 150.0)
}
fn ccd_temperature(value: u32) -> Option<f32> {
    if value == u32::MAX || value & (1 << 11) == 0 {
        return None;
    }
    valid((value & 0x7ff) as f64 * 0.125 - 49.0, -20.0, 125.0)
}
fn ccd_profile(family: u32, model: u32) -> Option<(u32, u8)> {
    match (family, model) {
        (0x17 | 0x18, 0x1 | 0x8 | 0x11 | 0x18) => Some((0x154, 4)),
        (0x17 | 0x18, 0x31 | 0x47 | 0x60 | 0x68 | 0x71)
        | (0x19, 0x0 | 0x1 | 0x8 | 0x21 | 0x50..=0x5f) => Some((0x154, 8)),
        (0x17 | 0x18, 0xa0..=0xaf) | (0x19, 0x40..=0x4f) => Some((0x300, 8)),
        (0x19, 0x60..=0x7f) | (0x1a, 0x40..=0x4f) => Some((0x308, 8)),
        (0x19, 0x10..=0x1f | 0xa0..=0xaf) => Some((0x300, 12)),
        (0x1a, 0x00..=0x1f) => Some((0x1f0, 16)),
        _ => None,
    }
}
fn svi_profile(family: u32, model: u32) -> Option<u32> {
    match (family, model) {
        (0x17, 0x1 | 0x8 | 0x11 | 0x18) => Some(0x5a00c),
        (0x17, 0x31) => Some(0x5a014),
        (0x17, 0x71) | (0x19, 0x21) => Some(0x5a010),
        _ => None,
    }
}
fn energy_unit(id: Identity, unit: u32) -> f64 {
    let exponent = (unit >> 8) & 31;
    if id.intel && matches!(id.model, 0x37 | 0x4a | 0x4d | 0x5a | 0x4c) {
        1e-6 * (1u64 << exponent) as f64
    } else {
        1.0 / (1u64 << exponent) as f64
    }
}
/// Whether a counter delta over `seconds` makes a reading. Too short a gap is
/// noise; one past `COUNTER_GAP` (sleep, a lapsed lease) rebuilds the baseline.
/// A 32-bit energy counter in 2^-16 J units wraps after 65 536 J, more than a
/// package draws over this gap below 1 kW.
fn counter_gap(seconds: f64) -> bool {
    (0.05..=super::COUNTER_GAP.as_secs_f64()).contains(&seconds)
}
fn energy_delta(before: u32, after: u32, seconds: f64, unit: f64) -> Option<f32> {
    if !counter_gap(seconds) {
        return None;
    }
    valid(
        after.wrapping_sub(before) as f64 * unit / seconds,
        0.0,
        2000.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Read-only sensor probe with an already installed driver; never elevates"]
    fn installed_sensor_probe() {
        match CpuReader::open() {
            Ok(mut reader) => {
                let _ = reader.sample();
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let frame = reader.sample();
                println!("{}", serde_json::to_string(&frame).unwrap());
                assert_eq!(frame.state, SensorState::Ready);
            }
            Err(state) => println!("Normal-permission sensor probe unavailable: {state:?}"),
        }
    }
    #[test]
    fn a_processor_without_a_module_says_why() {
        let id = |intel, family| {
            Some(Identity {
                intel,
                family,
                model: 1,
                thermal: 0,
            })
        };
        let why = |id, sockets| module_for(id, sockets).err().unwrap().unsupported;
        assert!(module_for(id(true, 6), 1).is_ok());
        assert!(module_for(id(false, 0x19), 1).is_ok());
        assert_eq!(why(None, 1), Some(UnsupportedCpu::Vendor));
        assert_eq!(why(id(true, 15), 1), Some(UnsupportedCpu::Family));
        assert_eq!(why(id(false, 0x1b), 1), Some(UnsupportedCpu::Family));
        assert_eq!(why(id(true, 6), 2), Some(UnsupportedCpu::Sockets));
        // An unknown number of processors is no property of the hardware.
        assert_eq!(why(id(true, 6), 0), None);
    }

    #[test]
    fn affinity_is_restored_without_administrator_access() {
        use windows::Win32::System::Threading::GetThreadGroupAffinity;
        let mut before = GROUP_AFFINITY::default();
        unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut before) }.unwrap();
        {
            let _guard = Affinity::set(before.Group, before.Mask.trailing_zeros() as u8).unwrap();
            let mut current = GROUP_AFFINITY::default();
            unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut current) }.unwrap();
            assert_eq!(current.Mask.count_ones(), 1);
        }
        let mut after = GROUP_AFFINITY::default();
        unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut after) }.unwrap();
        assert_eq!((before.Group, before.Mask), (after.Group, after.Mask));
    }
    #[test]
    #[ignore = "Measures only the test thread's processor migration; no driver access"]
    fn affinity_cadence_without_driver_access() {
        let processors = unsafe { GetActiveProcessorCount(0) }.min(64);
        for (pass, package_only) in [false, true, false, true].into_iter().enumerate() {
            let started = Instant::now();
            let _base = Affinity::set(0, 0).unwrap();
            for processor in 0..processors {
                let at = Instant::now();
                let core =
                    Affinity::set(0, if package_only { 0 } else { processor as u8 }).unwrap();
                let switched = at.elapsed();
                drop(core);
                println!(
                    "pass={pass} cpu={processor} switch_ms={:.3} migration_ms={:.3}",
                    switched.as_secs_f64() * 1000.,
                    at.elapsed().as_secs_f64() * 1000.
                );
            }
            println!(
                "pass={pass} package_only={package_only} total_ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
    }
    #[test]
    fn validates_sensor_bits_and_zen5_mapping() {
        assert_eq!(intel_temperature((1 << 31) | (30 << 16), 100), Some(70.0));
        assert_eq!(intel_temperature(30 << 16, 100), None);
        assert_eq!(intel_temperature(1 << 31, 0), None);
        assert_eq!(amd_temperature((992 << 21) | (1 << 19), true), Some(75.0));
        assert_eq!(amd_temperature(u32::MAX, true), None);
        assert_eq!(ccd_temperature((1 << 11) | 992), Some(75.0));
        assert_eq!(ccd_temperature(992), None);
        assert_eq!(ccd_profile(0x1a, 0x44), Some((0x308, 8)));
        assert_eq!(ccd_profile(0x1a, 0xff), None);
        assert_eq!(svi_profile(0x19, 0x61), None);
        assert_eq!(svi_profile(0x1a, 0x44), None);
        assert_eq!(svi_profile(0x19, 0x21), Some(0x5a010));
        assert!(retryable_smu_error(1359));
        assert!(retryable_smu_error(0x8007_054f));
        assert!(!retryable_smu_error(5));
    }
    #[test]
    fn energy_counter_wrap_and_sleep_are_bounded() {
        assert_eq!(energy_delta(u32::MAX - 99, 100, 1.0, 0.125), Some(25.0));
        assert_eq!(energy_delta(1, 1, 1.0, 1.0), Some(0.0));
        assert_eq!(energy_delta(1000, 0, 1.0, 0.125), None);
        let gap = crate::sensors::COUNTER_GAP.as_secs_f64();
        assert_eq!(energy_delta(0, 31, 31.0, 1.0), Some(1.0));
        assert_eq!(energy_delta(0, 1, gap + 1.0, 1.0), None);
        let core = Identity {
            intel: true,
            family: 6,
            model: 0x9e,
            thermal: 0,
        };
        let atom = Identity {
            model: 0x37,
            ..core
        };
        assert_eq!(energy_unit(core, 16 << 8), 1.0 / 65536.0);
        assert_eq!(energy_unit(atom, 16 << 8), 0.065536);
    }
}

#[cfg(test)]
mod fuzz {
    use super::telemetry::CoreSampler;
    use super::*;
    use std::hint::black_box;
    use std::time::Duration;

    /// Power tables, model-specific registers and memory controllers of a
    /// processor nobody has tested.
    #[test]
    fn fuzz_sensor_registers() {
        argus_fuzz::Fuzz::values("service-sensors")
            .longest(12 << 10)
            .run(|input| {
                let mut s = argus_fuzz::Source::new(input);
                let id = Identity {
                    intel: s.bool(),
                    family: *s.pick(&[6, 0x15, 0x16, 0x17, 0x19, 0x1a]),
                    model: s.u8().into(),
                    thermal: s.u32(),
                };
                let slots = s.below(24);
                let cores: Vec<_> = (0..s.below(20))
                    .map(|core| {
                        CoreSampler::fixture(core as u32, (core * 3 + slots) % 40, core as u8)
                    })
                    .collect();
                let table: Vec<f32> =
                    s.list(900, |s| if s.bool() { s.near(200.) } else { s.f32() });
                let mut frame = smu::fuzz(&table, &cores);
                for version in [0x620205, 0x620105, 0x540104, 0x380905, s.u32()] {
                    known_smu::decode(version, &table, &mut frame, &cores);
                    let words: Vec<u32> = table.iter().map(|v| v.to_bits()).collect();
                    black_box(smu::candidate_metrics(version, &words));
                }
                known_smu::percentages(&mut frame);
                let ids = s.list(20, |s| s.usize() % 24);
                let fuses = s.list(3, |s| s.u32());
                if let Some(lanes) = telemetry::core_slots(&ids, &fuses) {
                    assert!(lanes.iter().all(|lane| *lane < 16));
                }
                let raw = s.u64();
                telemetry::fuzz(raw, s.f64(), s.f64());
                black_box(intel::limits(raw, id.thermal, s.bool()));
                black_box((
                    counters::intel_vid(id, raw),
                    counters::amd_clock(id.family, raw, s.f32()),
                ));
                black_box((
                    counters::legacy_vid(id, raw, true),
                    counters::legacy_vid(id, raw, false),
                ));
                igpu::fuzz(|| s.option(argus_fuzz::Source::u32));
                pch::fuzz(raw);
                memory::fuzz(id.model, || s.option(argus_fuzz::Source::u64));
                let at = Instant::now();
                let mut energy = counters::EnergyCounter::default();
                let mut clock = counters::ClockCounter::default();
                let mut temperatures = smn::Temperatures::new(id, s.f32());
                for step in 0..4 {
                    let now = at + Duration::from_millis(u64::from(s.u8()) * step * 40);
                    black_box(energy.sample(
                        s.option(argus_fuzz::Source::u64),
                        s.f64(),
                        at.max(now),
                    ));
                    black_box(clock.sample(
                        s.option(argus_fuzz::Source::u64),
                        s.option(argus_fuzz::Source::u64),
                        s.option(argus_fuzz::Source::f32),
                        now,
                    ));
                    temperatures.sample(&mut frame, now, |_| s.option(argus_fuzz::Source::u32));
                }
                black_box(crate::platform::dimm::decode_ddr4_tsod(raw as u16));
                black_box(crate::platform::dimm::decode_ddr5_spd5118_temp(
                    raw as u8,
                    (raw >> 8) as u8,
                ));
                // What the pipe carries must be readable again.
                let sent = serde_json::to_vec(&frame).unwrap();
                serde_json::from_slice::<CpuSensors>(&sent).unwrap();
            });
    }
}
