//! A busy desktop for machines (and sandboxes) that show few readings: hardware channels,
//! a battery and 280 processes, varied deterministically from sample to sample.
use argus_core::{
    Snapshot,
    hardware::{BatteryInfo, BatteryStats},
};
use std::sync::Arc;

/// A discharging battery, for machines without one.
pub fn bench_battery(rate: i32, voltage: u32, temperature: f32) -> BatteryStats {
    BatteryStats {
        info: Arc::new(BatteryInfo {
            id: "bench".into(),
            ..Default::default()
        }),
        percent: 82.0,
        rate: Some(rate),
        voltage: Some(voltage),
        state: "discharging",
        temperature: Some(temperature),
        ..Default::default()
    }
}

pub fn enrich_desktop_sim(s: &mut Snapshot, step: u64) {
    use argus_core::{
        ProcessBirthMs, ProcessRow,
        gpu_process::GpuEngineUsage,
        hardware::{CpuFanReading, CpuSensors, DiskInfo, DiskStats, GpuInfo, GpuStats},
    };

    // Deterministic splitmix64 step noise so consecutive samples vary realistically.
    let mix = |mut z: u64| {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let r0 = mix(step.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x1234_5678);

    s.system.cpu = 4.0 + (r0 % 3500) as f32 / 100.0;
    s.system.cpu_kernel = 1.2 + ((r0 >> 12) % 900) as f32 / 100.0;
    s.system.mem_total = 32 << 30;
    s.system.mem_used = (14 << 30) + ((r0 >> 16) % 65_536) * 4096;
    s.system.commit_limit = 48 << 30;
    s.system.commit_used = (19 << 30) + ((r0 >> 20) % 65_536) * 4096;
    s.system.cached = (6 << 30) + ((r0 >> 24) % 16_384) * 4096;
    s.system.kernel_paged = (700 << 20) + ((r0 >> 28) % 2048) * 4096;
    s.system.kernel_nonpaged = (420 << 20) + ((r0 >> 32) % 1024) * 4096;
    s.system.process_count = 280;
    s.system.thread_count = 3850 + ((r0 >> 36) % 120) as u32;
    s.system.handle_count = 142_000 + ((r0 >> 40) % 1500) as u32;
    s.hardware.cpu_mhz = Some(3200 + ((r0 >> 44) % 1600) as u32);
    s.hardware.power.package = Some(18.5 + ((r0 >> 48) % 450) as f32 / 10.0);
    s.hardware.cpu_sensors = Some(CpuSensors {
        package_celsius: Some(52.0 + ((r0 >> 52) % 240) as f32 / 10.0),
        core_voltage: Some(1.05 + ((r0 >> 56) % 250) as f32 / 1000.0),
        board_fans: vec![
            CpuFanReading {
                channel: 1,
                header: Some("CPU_FAN".into()),
                rpm: 1220.0 + (r0 % 90) as f32,
            },
            CpuFanReading {
                channel: 2,
                header: None,
                rpm: 1080.0 + ((r0 >> 8) % 70) as f32,
            },
        ],
        ..Default::default()
    });
    if s.hardware.disks.is_empty() {
        let mut info = DiskInfo::default();
        info.index = 0;
        info.model = "Contoso NVMe 1TB".into();
        info.size = 1_000_204_886_016;
        s.hardware.disks.push(DiskStats {
            info: Arc::new(info),
            read: Some(if r0 & 3 == 0 {
                ((r0 >> 10) % 4096) * 4096
            } else {
                0
            }),
            write: Some(((r0 >> 14) % 1024) * 4096),
            active: Some(((r0 >> 18) % 350) as f32 / 10.0),
            response_ms: Some(((r0 >> 22) % 85) as f32 / 10.0),
            temperature: Some(41.0 + ((r0 >> 26) % 6) as f32),
            ..Default::default()
        });
    }
    for (k, nic) in s.hardware.nics.iter_mut().enumerate() {
        nic.rx = (r0 >> (11 + k * 5)) % 250_000;
        nic.tx = (r0 >> (19 + k * 5)) % 60_000;
    }
    if s.hardware.gpus.len() < 2 {
        let gpu = |id: &str, name: &str, dedicated_total: u64| {
            let mut info = GpuInfo::default();
            info.id = id.into();
            info.name = name.into();
            info.dedicated_total = dedicated_total;
            info.shared_total = 16 << 30;
            Arc::new(info)
        };
        s.hardware.gpus = vec![
            GpuStats {
                info: gpu("101", "Contoso Integrated", 512 << 20),
                util: 3.0 + ((r0 >> 7) % 180) as f32 / 10.0,
                dedicated_used: (280 << 20) + ((r0 >> 15) % 1024) * 4096,
                shared_used: (640 << 20) + ((r0 >> 21) % 2048) * 4096,
                temperature: Some(49.0 + ((r0 >> 25) % 80) as f32 / 10.0),
                board_power: Some(6.5 + ((r0 >> 31) % 90) as f32 / 10.0),
                clock_mhz: Some(900.0 + ((r0 >> 35) % 600) as f32),
                fan_rpm: None,
                ..Default::default()
            },
            GpuStats {
                info: gpu("202", "Contoso RTX", 8 << 30),
                util: 8.0 + ((r0 >> 9) % 420) as f32 / 10.0,
                dedicated_used: (1600 << 20) + ((r0 >> 17) % 4096) * 4096,
                shared_used: (320 << 20) + ((r0 >> 27) % 1024) * 4096,
                temperature: Some(54.0 + ((r0 >> 33) % 140) as f32 / 10.0),
                board_power: Some(22.0 + ((r0 >> 37) % 450) as f32 / 10.0),
                clock_mhz: Some(1500.0 + ((r0 >> 41) % 900) as f32),
                fan_rpm: Some(1400 + ((r0 >> 45) % 400) as u32),
                ..Default::default()
            },
        ];
    }
    if s.hardware.batteries.is_empty() {
        s.hardware.batteries.push(bench_battery(
            -5000 - ((r0 >> 49) % 1200) as i32,
            12000 + ((r0 >> 53) % 250) as u32,
            35.5 + ((r0 >> 57) % 20) as f32 / 10.0,
        ));
    }

    const NAMES: &[&str] = &[
        "svchost.exe",
        "msedge.exe",
        "code.exe",
        "explorer.exe",
        "dwm.exe",
        "rust-analyzer.exe",
        "cargo.exe",
        "pwsh.exe",
        "SearchHost.exe",
        "RuntimeBroker.exe",
        "conhost.exe",
        "WindowsTerminal.exe",
        "lsass.exe",
        "csrss.exe",
        "services.exe",
        "spoolsv.exe",
        "audiodg.exe",
        "sihost.exe",
        "taskhostw.exe",
        "dllhost.exe",
    ];
    s.process_network = true;
    while s.processes.len() < 280 {
        let idx = s.processes.len();
        let pid = 1000 + idx as u32 * 4;
        let name = match idx {
            0..70 => "svchost.exe",
            70..100 => "msedge.exe",
            100..120 => "code.exe",
            _ => NAMES[idx % NAMES.len()],
        };
        let birth = 1_760_000_000_000i64 + idx as i64 * 1000;
        s.processes.push(ProcessRow {
            pid,
            create_time: ProcessBirthMs::from_raw(birth),
            instance_key: Some(format!("{pid}:{birth}").into()),
            name: name.into(),
            ..Default::default()
        });
    }
    for (j, p) in s.processes.iter_mut().enumerate() {
        let rp = mix(r0 ^ (j as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
        p.counters_pending = false;
        p.stale = false;
        p.sample_reused = false;
        let active = j < 36 || rp.is_multiple_of(16);
        p.cpu = if active {
            ((rp % 1800) as f32 / 100.0) + if j < 6 { 2.0 + j as f32 } else { 0.0 }
        } else {
            0.0
        };
        let base_pages = 512 + (j as u64 * 197) % 65_536;
        let jitter_pages = if active { (rp >> 12) % 32 } else { 0 };
        p.private_ws = (base_pages + jitter_pages) * 4096;
        p.working_set = p.private_ws + 2048 * 4096;
        p.commit = p.private_ws + 1024 * 4096;
        p.io_read = if active && (rp >> 20) & 3 == 0 {
            (rp >> 24) % 262_144
        } else {
            0
        };
        p.io_write = if active && (rp >> 22) & 7 == 0 {
            (rp >> 28) % 65_536
        } else {
            0
        };
        p.io_other = 0;
        p.gpu = if (15..22).contains(&j) {
            4.0 + ((rp >> 30) % 180) as f32 / 10.0
        } else {
            0.0
        };
        p.gpu_engines = if p.gpu > 0.0 {
            let luid = if j % 2 == 0 { 202 } else { 101 };
            vec![GpuEngineUsage {
                id: format!("{luid}:0:0").into(),
                name: "3D".into(),
                util: p.gpu,
            }]
        } else {
            Vec::new()
        };
        p.gpu_dedicated = if j < 40 {
            Some(((128 + j as u64 * 64) + ((rp >> 36) % 8)) * 4096)
        } else {
            Some(0)
        };
        p.net_sent = if (18..24).contains(&j) || (active && (rp >> 40).is_multiple_of(32)) {
            (rp >> 44) % 120_000
        } else {
            0
        };
        p.net_received = if (18..24).contains(&j) {
            (rp >> 48) % 640_000
        } else {
            0
        };
        p.disk_read = Some(if (21..26).contains(&j) && (rp & 1 == 0) {
            ((rp >> 32) % 1024) * 4096
        } else {
            0
        });
        p.disk_write = Some(if active && (rp >> 10) & 7 == 0 {
            ((rp >> 38) % 128) * 4096
        } else {
            0
        });
        p.threads = 4 + (j as u32 % 48) + if active { (rp % 3) as u32 } else { 0 };
        p.handles = 120 + (j as u32 * 13 % 1800) + if active { ((rp >> 4) % 7) as u32 } else { 0 };
        p.power = Some(p.cpu / 100.0);
    }
}
