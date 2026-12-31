//! The recording the equivalence tests replay: two days and part of a third with every
//! channel unit, special values, device changes, gaps and load spikes.

use super::*;
use crate::gpu_process::GpuEngineUsage;
use crate::hardware::{
    BatteryInfo, BatteryStats, CpuFanReading, CpuPower, CpuSensors, DiskInfo, DiskStats, GpuInfo,
    GpuStats, Hardware, NicInfo, NicStats,
};
use crate::identity::ProcessBirthMs;
use std::sync::Arc;

/// Builds a rich deterministic 2-day + live-tail workload exercising all channel units,
/// special values (`0.0`, `NaN`, `-inf` late-appearing device), label rename, >10m gap,
/// multi-minute high-load event spikes, multi-adapter GPU shares, and 28 processes.
pub(super) fn generate_deterministic_snapshots() -> Vec<Snapshot> {
    let mut rng = SplitMix64(0x2026_1210_a795_5e01);
    let mut out = Vec::with_capacity(750);

    let gpu0_info = Arc::new(GpuInfo {
        id: "101".into(),
        name: "Contoso Integrated Graphics".into(),
        history_id: Some("PCI\\VEN_8086&DEV_A780\\1".into()),
        dedicated_total: 512 << 20,
        shared_total: 16 << 30,
        ..Default::default()
    });

    let gpu1_info_v1 = Arc::new(GpuInfo {
        id: "202".into(),
        name: "Contoso RTX 4060".into(),
        history_id: Some("PCI\\VEN_10DE&DEV_28E0\\1".into()),
        dedicated_total: 8 << 30,
        shared_total: 16 << 30,
        ..Default::default()
    });

    let gpu1_info_v2 = Arc::new(GpuInfo {
        id: "202".into(),
        name: "Contoso RTX 4060 Laptop".into(),
        history_id: Some("PCI\\VEN_10DE&DEV_28E0\\1".into()),
        dedicated_total: 8 << 30,
        shared_total: 16 << 30,
        ..Default::default()
    });

    let disk0_info = Arc::new(DiskInfo {
        index: 0,
        model: "Contoso NVMe 1TB".into(),
        history_id: "CONTOSO_NVME_0001".into(),
        size: 1 << 40,
        ..Default::default()
    });

    let disk1_info = Arc::new(DiskInfo {
        index: 1,
        model: "Contoso USB SSD".into(),
        history_id: "CONTOSO_USB_0002".into(),
        size: 512 << 30,
        ..Default::default()
    });

    let nic0_info = Arc::new(NicInfo {
        id: "nic0".into(),
        name: "Contoso Wi-Fi".into(),
        history_guid: "{11111111-2222-3333-4444-555555555555}".into(),
        ..Default::default()
    });

    let bat_info = Arc::new(BatteryInfo {
        id: "BAT0".into(),
        name: "Contoso Battery".into(),
        ..Default::default()
    });

    let mut push_window = |day: i64,
                           start_sec: i64,
                           frames: usize,
                           samples_per_frame: usize,
                           boot_ts: i64,
                           renamed_gpu: bool| {
        let step_ms = FRAME_MS / (samples_per_frame as i64);
        for f in 0..frames {
            // 5 full UTC minutes (60 frames) of high load, so `history::events` finds CPU,
            // temperature, memory and network events.
            let spike = (24..84).contains(&f);
            let usb_attached = f >= 18;
            let sensor_nan = f == 12 || f == 13;
            for s in 0..samples_per_frame {
                let ts =
                    day * DAY_MS + start_sec * 1000 + (f as i64) * FRAME_MS + (s as i64) * step_ms;
                let r = rng.next();
                let cpu = if spike {
                    89.0 + ((r % 700) as f32) / 100.0
                } else if f % 19 == 0 {
                    0.0
                } else {
                    6.5 + ((r % 3200) as f32) / 100.0
                };
                let cpu_kernel = (cpu * 0.25 * 100.0).round() / 100.0;
                let mem_total = 32u64 << 30;
                let mem_used = if spike {
                    (29u64 << 30) + ((f as u64 * 7 + (r % 64)) * 4096)
                } else {
                    (11u64 << 30) + ((f as u64 * 7 + (r % 64)) * 4096)
                };

                let mut disks = vec![DiskStats {
                    info: disk0_info.clone(),
                    read: Some(if f % 4 == 0 {
                        0
                    } else if spike {
                        92 * 1_048_576 + (r % 50_000)
                    } else {
                        ((r >> 8) % 128) * 4096
                    }),
                    write: Some(((r >> 16) % 512) * 4096 + (r % 17)),
                    active: Some(if spike {
                        91.25
                    } else {
                        ((r % 450) as f32) / 10.0
                    }),
                    response_ms: if sensor_nan {
                        None
                    } else {
                        Some(((r % 180) as f32) / 10.0)
                    },
                    temperature: if sensor_nan { None } else { Some(41.5) },
                    ..Default::default()
                }];
                if usb_attached {
                    disks.push(DiskStats {
                        info: disk1_info.clone(),
                        read: Some(4096 * (r % 8)),
                        write: Some(0),
                        active: Some(1.5),
                        response_ms: Some(0.4),
                        temperature: Some(36.0),
                        ..Default::default()
                    });
                }

                let mut procs = Vec::with_capacity(28);
                for idx in 0..28u32 {
                    let pr = rng.next();
                    let pid = 1000 + idx * 4;
                    let p_cpu = if idx == 0 && spike {
                        64.5
                    } else if pr.is_multiple_of(5) {
                        0.0
                    } else {
                        ((pr % 1400) as f32) / 100.0
                    };
                    let p_gpu0 = if idx < 3 { 4.0 + idx as f32 } else { 0.0 };
                    let p_gpu1 = if idx == 0 {
                        if spike { 82.0 } else { 18.5 }
                    } else if idx == 1 && f % 2 == 0 {
                        6.25
                    } else {
                        0.0
                    };
                    let mut engines = Vec::new();
                    if p_gpu0 > 0.0 {
                        engines.push(GpuEngineUsage {
                            id: "101:0:0".into(),
                            name: "3D".into(),
                            util: p_gpu0,
                        });
                    }
                    if p_gpu1 > 0.0 {
                        engines.push(GpuEngineUsage {
                            id: "202:0:0".into(),
                            name: "3D".into(),
                            util: p_gpu1,
                        });
                    }
                    procs.push(ProcessRow {
                        pid,
                        create_time: ProcessBirthMs::from_raw(
                            1_700_000_000_000 + i64::from(idx) * 1000,
                        ),
                        name: format!("worker-{idx:02}.exe").into(),
                        cpu: p_cpu,
                        gpu: p_gpu0.max(p_gpu1),
                        gpu_engines: engines,
                        private_ws: (16 + u64::from(idx) * 8) * 1_048_576
                            + ((pr % 11) * 4096)
                            + if idx == 3 { 137 } else { 0 },
                        working_set: (24 + u64::from(idx) * 8) * 1_048_576,
                        commit: (20 + u64::from(idx) * 8) * 1_048_576,
                        gpu_dedicated: (idx < 6).then_some(u64::from(idx + 1) * 32 * 1_048_576),
                        gpu_shared: Some(4 * 1_048_576),
                        disk_read: (idx < 10).then_some(if pr.is_multiple_of(3) {
                            0
                        } else {
                            ((pr >> 12) % 64) * 4096
                        }),
                        disk_write: (idx < 10).then_some(((pr >> 20) % 32) * 4096),
                        io_read: if pr.is_multiple_of(4) {
                            0
                        } else {
                            (pr >> 10) % 900_000
                        },
                        io_write: if pr.is_multiple_of(4) {
                            0
                        } else {
                            (pr >> 24) % 400_000
                        },
                        net_received: if idx == 0 && spike {
                            18 * 1_048_576
                        } else if idx < 5 {
                            (pr >> 16) % 1_500_000
                        } else {
                            0
                        },
                        net_sent: if idx < 5 { (pr >> 32) % 350_000 } else { 0 },
                        power: (idx < 8).then_some(((pr % 400) as f32) / 100.0 + 0.15),
                        threads: 4 + (idx % 24),
                        handles: 120 + idx * 17,
                        session_id: 1,
                        base_priority: 8,
                        ..ProcessRow::default()
                    });
                }

                let gpu1_util = if spike { 92.5 } else { 19.25 };
                let hw = Hardware {
                    cpu_mhz: if sensor_nan {
                        None
                    } else {
                        Some(3450 + (f as u32 % 400))
                    },
                    power: CpuPower {
                        package: if sensor_nan {
                            None
                        } else {
                            Some(28.5 + (f as f32 % 25.0))
                        },
                        ..Default::default()
                    },
                    cpu_sensors: Some(CpuSensors {
                        package_celsius: if sensor_nan {
                            None
                        } else {
                            Some(if spike {
                                93.5
                            } else {
                                54.25 + (f as f32 % 8.0)
                            })
                        },
                        core_voltage: if sensor_nan { None } else { Some(1.125) },
                        board_sensor: Some("ContosoEC".into()),
                        board_fans: vec![CpuFanReading {
                            channel: 0,
                            header: None,
                            rpm: if f % 11 == 0 {
                                0.0
                            } else {
                                2150.0 + (f as f32 % 120.0)
                            },
                        }],
                        ..Default::default()
                    }),
                    disks,
                    nics: vec![NicStats {
                        info: nic0_info.clone(),
                        rx: if spike {
                            20 * 1_048_576 + (r % 100_000)
                        } else if f % 6 == 0 {
                            0
                        } else {
                            (r >> 12) % 800_000
                        },
                        tx: (r >> 28) % 250_000,
                        ..Default::default()
                    }],
                    gpus: vec![
                        GpuStats {
                            info: gpu0_info.clone(),
                            util: 8.75,
                            dedicated_used: 128 << 20,
                            shared_used: 512 << 20,
                            temperature: Some(49.0),
                            board_power: Some(6.5),
                            clock_mhz: Some(1200.0),
                            fan_rpm: None,
                            ..Default::default()
                        },
                        GpuStats {
                            info: if renamed_gpu {
                                gpu1_info_v2.clone()
                            } else {
                                gpu1_info_v1.clone()
                            },
                            util: gpu1_util,
                            dedicated_used: (2u64 << 30) + (f as u64 * 65536),
                            shared_used: 256 << 20,
                            temperature: if sensor_nan { None } else { Some(63.5) },
                            board_power: Some(if spike { 95.25 } else { 32.75 }),
                            clock_mhz: Some(1980.0),
                            fan_rpm: Some(2400),
                            ..Default::default()
                        },
                    ],
                    batteries: vec![BatteryStats {
                        info: bat_info.clone(),
                        percent: 82.5 - (f as f32 * 0.05),
                        rate: Some(if f % 2 == 0 { -14_500 } else { 18_200 }),
                        voltage: Some(15_420),
                        temperature: Some(31.25),
                        state: if f % 2 == 0 {
                            "discharging"
                        } else {
                            "charging"
                        },
                        ..Default::default()
                    }],
                    ..Default::default()
                };

                out.push(Snapshot {
                    seq: out.len() as u64 + 1,
                    timestamp: ts,
                    system: SystemStats {
                        cpu,
                        cpu_kernel,
                        mem_used,
                        mem_total,
                        commit_used: mem_used + (2 << 30),
                        commit_limit: 40 << 30,
                        cached: 6 << 30,
                        kernel_paged: 512 << 20,
                        kernel_nonpaged: 256 << 20,
                        process_count: 180 + (f as u32 % 7),
                        thread_count: 2400 + (f as u32 % 30),
                        handle_count: 75_000 + (f as u32 * 3),
                        uptime_ms: (ts - boot_ts).max(1_000) as u64,
                        ..Default::default()
                    },
                    hardware: hw,
                    processes: procs,
                    sessions: Vec::new(),
                    leaks: Vec::new(),
                    windows: Vec::new(),
                    process_network: true,
                    local_network: Default::default(),
                });
            }
        }
    };

    let boot1 = (EQ_DAY0 - 1) * DAY_MS;
    // Day 0 (`EQ_DAY0`): 110 frames (includes 5m spike), then a 12-minute gap (720s, triggers gap event),
    // then 100 frames (crosses 15-minute summary roll boundaries + GPU label rename).
    push_window(EQ_DAY0, 600, 110, 2, boot1, false);
    push_window(EQ_DAY0, 600 + 110 * 5 + 720, 100, 2, boot1, true);

    // Day 1 (`EQ_DAY0 + 1`): 80 frames.
    push_window(EQ_DAY0 + 1, 120, 80, 2, boot1, true);

    // Day 2 (`EQ_DAY0 + 2`): the open day, 25 frames of 1-second samples, which stay in the
    // live samples.
    push_window(EQ_DAY0 + 2, 300, 25, 5, boot1, true);

    out
}
