//! What the log records for bug reports, beyond operation failures: the
//! environment at start, which sensors this PC offers (once, after the first
//! sample) and the state of the privileged features. Reviewed failure paths
//! are explicit fields; raw errors, command
//! arguments, account names, machine names and network addresses are excluded.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::{fs::File, io::Read};

use argus_core::{
    Snapshot,
    collector::LocalNetworkState,
    hardware::{GpuPowerSource, NpuPowerSource},
};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevationType,
    TokenElevationTypeDefault, TokenElevationTypeFull, TokenElevationTypeLimited,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, w};

/// One line about the system Argus runs on.
pub fn log_environment(elevated: bool) {
    log::info!(
        "environment: {}, arch {}, renderer {}, {} ({}), language {}",
        windows_version().unwrap_or("unknown"),
        std::env::consts::ARCH,
        "GPUI",
        if elevated {
            "administrator"
        } else {
            "standard user"
        },
        token_kind(),
        argus_core::i18n::locale().tag(),
    );
}

/// "Windows 11 24H2 (build 26100.4061)".
pub(crate) fn windows_version() -> Option<&'static str> {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION.get_or_init(read_windows_version).as_deref()
}

fn read_windows_version() -> Option<String> {
    const KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let text = |name: PCWSTR| {
        let mut buf = [0u16; 64];
        let mut size = size_of_val(&buf) as u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                KEY,
                name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .is_ok();
        ok.then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
    };
    let mut ubr = 0u32;
    let mut size = size_of::<u32>() as u32;
    let has_ubr = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            KEY,
            w!("UBR"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut ubr).cast()),
            Some(&mut size),
        )
    }
    .is_ok();
    let build = text(w!("CurrentBuild"))
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&build| build > 0)?;
    let name = if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let release = text(w!("DisplayVersion"))
        .filter(|v| v.len() <= 16 && v.bytes().all(|c| c.is_ascii_alphanumeric()))
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    let ubr = if has_ubr {
        format!(".{ubr}")
    } else {
        String::new()
    };
    Some(format!("{name}{release} (build {build}{ubr})"))
}

/// Whether the account has a split token (UAC) and which half Argus runs with:
/// it decides how the task manager replacement starts the interface.
fn token_kind() -> &'static str {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return "token unknown";
    }
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let mut size = 0;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut size,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(token);
    }
    if !ok {
        "token unknown"
    } else if kind == TokenElevationTypeDefault {
        "no split token"
    } else if kind == TokenElevationTypeFull {
        "elevated split token"
    } else if kind == TokenElevationTypeLimited {
        "limited split token"
    } else {
        "token unknown"
    }
}

static HARDWARE_LOGGED: AtomicBool = AtomicBool::new(false);
static POWER_RAILS_LOGGED: AtomicBool = AtomicBool::new(false);
/// Samples so far without per-process network; `u32::MAX` once it was there.
static WITHOUT_NETWORK: AtomicU32 = AtomicU32::new(0);

/// Reviewed model fields only, not arbitrary error text or device instance IDs.
/// Registry descriptions can contain control characters, so keep each label
/// bounded and escaped before including it in the shareable startup log.
fn hardware_label(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return "unavailable".into();
    }
    value
        .chars()
        .take(128)
        .flat_map(char::escape_default)
        .collect()
}

/// Which sensors this PC offers, from the first sample: the usual answer to
/// "why is there no temperature / power on my machine". Runs for every sample:
/// per-process network comes from the privileged service or the ETW session,
/// which answer a sample or more after the first, so its line follows when it
/// turns up.
pub fn log_hardware_once(s: &Snapshot) {
    let (without, from) = network_step(WITHOUT_NETWORK.load(Ordering::Relaxed), s);
    // Only the sampling thread calls this.
    WITHOUT_NETWORK.store(without, Ordering::Relaxed);
    if let Some(sample) = from {
        log::info!(
            "per-process network: yes from sample {sample}; local={:?}",
            s.local_network
        );
    }
    log_power_rails_once(s);
    if HARDWARE_LOGGED.swap(true, Ordering::Relaxed) {
        return;
    }
    let hw = &s.hardware;
    let power = match (hw.power.package, hw.power.cores) {
        (Some(_), Some(_)) => "package and cores",
        (Some(_), None) => "package",
        (None, Some(_)) => "cores",
        (None, None) => "none",
    };
    let clock = hw
        .cpu_mhz
        .map_or_else(|| "unavailable".to_owned(), |mhz| format!("{mhz} MHz"));
    let clocks_read = hw.core_mhz.iter().filter(|mhz| **mhz > 0).count();
    log::info!(
        "cpu: model=\"{}\"; family={}; model_id={}; stepping={}; {} logical; CPU power: {power}; clock: {clock}; per-processor clocks: {clocks_read}/{}",
        hardware_label(&hw.cpu.name),
        hw.cpu.family,
        hw.cpu.model,
        hw.cpu.stepping,
        hw.cpu.logical,
        hw.cpu.logical,
    );
    for (index, g) in hw.gpus.iter().enumerate() {
        let power = if g.board_power.is_some() {
            match g.power_source {
                Some(GpuPowerSource::Nvml) => "watts (NVML board)",
                Some(GpuPowerSource::AdlBoard) => "watts (ADL board)",
                Some(GpuPowerSource::AdlChip) => "watts (ADL chip)",
                Some(GpuPowerSource::AdlGfx) => "watts (ADL graphics core)",
                Some(GpuPowerSource::Igcl) => "watts (IGCL GPU)",
                Some(GpuPowerSource::IgclChip) => "watts (IGCL chip)",
                Some(GpuPowerSource::Rapl) => "watts (Intel RAPL graphics)",
                Some(GpuPowerSource::RaplMsr) => "watts (Intel RAPL graphics MSR)",
                Some(GpuPowerSource::EnergyMeter) => "watts (Windows Energy Meter GPU)",
                None => "watts (source unavailable)",
            }
        } else if g.power.is_some() {
            "percent of budget"
        } else {
            "none"
        };
        log::info!(
            "gpu: {}; model=\"{}\"; temperature: {}; power: {power}; clock: {}; intel_integrated={}; integrated={}; kernel_sensor_supported={}; low_power={}",
            index,
            hardware_label(&g.info.name),
            if g.temperature.is_some() {
                "yes"
            } else {
                "none"
            },
            if g.clock_mhz.is_some() { "yes" } else { "none" },
            g.info.intel_integrated,
            g.info.integrated,
            g.kernel_sensor_supported,
            g.low_power,
        );
    }
    for (index, n) in hw.npus.iter().enumerate() {
        let power = if n.power_watts.is_some() {
            match n.power_source {
                Some(NpuPowerSource::EnergyMeter) => "watts (Windows Energy Meter NPU)",
                None => "watts (source unavailable)",
            }
        } else {
            "none"
        };
        log::info!(
            "npu: {}; model=\"{}\"; utilization: {}; power: {power}",
            index,
            hardware_label(&n.name),
            if n.util.is_some() { "yes" } else { "none" },
        );
    }
    log::info!(
        "devices: {} disk(s), {} with temperature; {} network adapter(s); {} battery(ies); per-process network: {}; local={:?}",
        hw.disks.len(),
        hw.disks.iter().filter(|d| d.temperature.is_some()).count(),
        hw.nics.len(),
        hw.batteries.len(),
        if s.local_network == LocalNetworkState::Starting {
            "starting"
        } else if s.process_network {
            "yes"
        } else {
            "not in the first sample"
        },
        s.local_network,
    );
}

/// The Energy Meter rails often arrive a sample after the first snapshot;
/// log their summary once they first appear.
fn log_power_rails_once(s: &Snapshot) {
    let hw = &s.hardware;
    if hw.power.rails.is_empty() || POWER_RAILS_LOGGED.swap(true, Ordering::Relaxed) {
        return;
    }
    let names = hw
        .power
        .rails
        .keys()
        .map(|name| hardware_label(name))
        .collect::<Vec<_>>()
        .join(", ");
    log::info!(
        "power rails: count={}; mapped(graphics={}, npu={}, memory={}, system={}, soc={}); rails=[{names}]",
        hw.power.rails.len(),
        hw.power.graphics.is_some(),
        hw.power.npu.is_some(),
        hw.power.memory.is_some(),
        hw.power.system.is_some(),
        hw.power.soc.is_some(),
    );
}

/// The count of samples without per-process network after one more, and the
/// sample (from 1) to report it from when it turned up after the first.
fn network_step(without: u32, s: &Snapshot) -> (u32, Option<u32>) {
    // The elevated host reserves the column before ETW starts. Only the
    // sampler knows when the service has actually returned empty replies.
    let available = s.process_network && s.local_network != LocalNetworkState::Starting;
    match (without, available) {
        (u32::MAX, _) => (u32::MAX, None),
        (0, true) => (u32::MAX, None),
        (n, true) => (u32::MAX, Some(n.saturating_add(1))),
        (n, false) => (n.saturating_add(1).min(u32::MAX - 1), None),
    }
}

fn executable_fingerprint() -> std::io::Result<String> {
    let mut image = File::open(std::env::current_exe()?)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let bytes = image.read(&mut buffer)?;
        if bytes == 0 {
            return Ok(hash
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect());
        }
        hash.update(&buffer[..bytes]);
    }
}

/// The privileged service and the task manager replacement, as Argus finds
/// them at start. Both checks can take a moment, so this runs on its own thread.
pub fn log_privileged_state() {
    std::thread::spawn(|| {
        argus_core::privilege::lower_current_thread_priority();
        // Test packages can share a release number. Hash the running image,
        // including a task-manager copy, off the UI and sampling threads.
        match executable_fingerprint() {
            Ok(hash) => log::info!("running binary: sha256={hash}"),
            Err(error) => log::warn!(
                "running binary fingerprint unavailable: os error {:?}",
                error.raw_os_error()
            ),
        }
        match argus_service::status() {
            Ok(s) => log::info!(
                "privileged service: {}{}{}{}{}",
                s.state,
                // What a registered service lacks of its files.
                s.damage
                    .map(|damage| format!(" ({})", damage.log()))
                    .unwrap_or_default(),
                match &s.version {
                    Some(v) if v == env!("CARGO_PKG_VERSION") => " (same release version)",
                    Some(_) => " (other version)",
                    None => "",
                },
                // Only where the authorization record was read and says so.
                if s.other_owner() {
                    ", authorized for another account"
                } else {
                    ""
                },
                argus_service::status_issue(&s)
                    .map(|issue| format!(", error: {issue}"))
                    .unwrap_or_default(),
            ),
            Err(e) => log::warn!("privileged service status unavailable: {}", e.diagnostic()),
        }
        match argus_service::taskmgr::status() {
            Ok(s) => log::info!("task manager replacement: {}", s.summary()),
            Err(e) => log::warn!(
                "task manager replacement status unavailable: {}",
                e.diagnostic()
            ),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_labels_are_bounded_and_cannot_forge_log_lines() {
        assert_eq!(hardware_label("  Example CPU  "), "Example CPU");
        assert_eq!(hardware_label(&"x".repeat(129)).len(), 128);
        let label = hardware_label("GPU\n\r\t\"\\\u{202e}");
        assert!(!label.chars().any(char::is_control));
        assert!(label.contains("\\n"));
        assert!(label.contains("\\\""));
        assert!(label.contains("\\u{202e}"));
        assert!(!hardware_label(" \t ").is_empty());
    }

    #[test]
    fn per_process_network_is_reported_when_it_turns_up() {
        let local = Snapshot {
            local_network: LocalNetworkState::Running,
            process_network: true,
            ..Default::default()
        };
        let mut pending = Snapshot {
            local_network: LocalNetworkState::Starting,
            process_network: true,
            ..Default::default()
        };
        // There in the first sample: the devices line says so, nothing more.
        assert_eq!(network_step(0, &local), (u32::MAX, None));
        // An elevated first snapshot can show the column before a local start.
        assert_eq!(network_step(0, &pending), (1, None));
        assert_eq!(network_step(1, &local), (u32::MAX, Some(2)));
        pending.process_network = false;
        let (n, from) = network_step(0, &pending);
        assert_eq!(from, None);
        // The service is still preparing its first frame at sample two.
        pending.local_network = LocalNetworkState::AccessDenied;
        let (n, from) = network_step(n, &pending);
        assert_eq!(from, None);
        pending.process_network = true;
        let (n, from) = network_step(n, &pending);
        assert_eq!(from, Some(3));
        // Once only, whatever follows.
        assert_eq!(network_step(n, &local), (u32::MAX, None));
        pending.process_network = false;
        assert_eq!(network_step(n, &pending), (u32::MAX, None));
        // Never there: the count stops short of the "was there" mark.
        assert_eq!(network_step(u32::MAX - 1, &pending), (u32::MAX - 1, None));
    }
}
