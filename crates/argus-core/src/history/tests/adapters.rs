//! Process GPU use by adapter: recorded where a day has two or more
//! adapters, and read back alike from frames, summaries and merged minutes.
//! A process on an adapter the day does not record keeps its GPU use.

use super::*;
use crate::gpu_process::GpuEngineUsage;
use crate::hardware::{GpuInfo, GpuStats};

const DAY: i64 = 20_737;

fn gpu(luid: u64, name: &str, util: f32) -> GpuStats {
    GpuStats {
        info: Arc::new(GpuInfo {
            id: luid.to_string(),
            name: name.into(),
            ..Default::default()
        }),
        util,
        ..Default::default()
    }
}

fn engine(luid: u64, node: u32, util: f32) -> GpuEngineUsage {
    GpuEngineUsage {
        id: format!("{luid}:0:{node}").into(),
        name: "3D".into(),
        util,
    }
}

fn using(pid: u32, name: &str, engines: Vec<GpuEngineUsage>) -> ProcessRow {
    let mut p = proc(pid, name, 1., 1 << 20);
    p.gpu = engines.iter().map(|e| e.util).fold(0., f32::max);
    p.gpu_engines = engines;
    p
}

#[test]
fn four_busy_gpus_do_not_displace_the_process_npu_total() {
    use crate::gpu_process::NpuUsage;
    use crate::hardware::NpuStats;

    let dir = temp_dir("four-gpu-and-npu");
    let base = DAY * DAY_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..12 {
        let mut p = using(
            10,
            "Compute.exe",
            (1..=4).map(|id| engine(id, 0, 6.)).collect(),
        );
        // The four slots are full before the first reading, including an
        // explicit zero that must remain distinct from a missing reading.
        if i >= 5 {
            p.npu = Some(Arc::new(NpuUsage {
                util: if i == 5 { 0. } else { 60. },
                ..Default::default()
            }));
        }
        let mut s = snapshot(base + i * FRAME_MS, 5., vec![p]);
        s.hardware.gpus = (1..=4)
            .map(|id| gpu(id, &format!("Contoso GPU {id}"), 6.))
            .collect();
        s.hardware.npus.push(NpuStats {
            id: "12".into(),
            name: "Contoso NPU".into(),
            util: Some(if i >= 6 { 60. } else { 0. }),
            ..Default::default()
        });
        rec.record(&s);
    }
    drop(rec);
    forget(&dir);
    let early = frame(&dir, base).unwrap();
    assert_eq!(early.processes[0].gpu_adapters.len(), 4);
    assert_eq!(early.processes[0].npu, None);
    let idle = frame(&dir, base + 5 * FRAME_MS).unwrap();
    assert_eq!(idle.processes[0].npu, Some(0.));
    let late = frame(&dir, base + 8 * FRAME_MS).unwrap();
    assert_eq!(late.processes[0].gpu, 6.);
    assert_eq!(late.processes[0].npu, Some(60.));
    minute::merge(&dir, DAY, 20).unwrap();
    forget(&dir);
    let merged = frame(&dir, base).unwrap();
    let p = &merged.processes[0];
    assert_eq!(p.npu, Some(30.));
    assert_eq!(p.gpu, 6.);
    assert_eq!(p.gpu_untold, 6.);
    fs::remove_dir_all(dir).unwrap();
}

/// Half an hour, one sample a frame: a game on the discrete adapter that
/// touches the integrated one every other frame, and a shell on the
/// integrated adapter only.
fn record_two_adapters(dir: &Path) -> (String, String) {
    let base = DAY * DAY_MS;
    let mut rec = HistoryRecorder::new(dir.to_path_buf());
    let hw = Hardware {
        gpus: vec![gpu(1, "Contoso Graphics", 10.), gpu(2, "Contoso RTX", 90.)],
        ..Hardware::default()
    };
    for i in 0..360 {
        let mut game = vec![engine(2, 0, 80.), engine(2, 3, 20.)];
        if i % 2 == 0 {
            game.push(engine(1, 0, 4.));
        }
        let mut s = snapshot(
            base + i * FRAME_MS,
            5.,
            vec![
                using(10, "game.exe", game),
                using(11, "shell.exe", vec![engine(1, 0, 6.)]),
            ],
        );
        s.hardware = hw.clone();
        rec.record(&s);
    }
    drop(rec);
    let id = |g: &GpuStats| String::from_utf8(gpu_id(&hw, g).unwrap().to_vec()).unwrap();
    (id(&hw.gpus[0]), id(&hw.gpus[1]))
}

fn on(adapters: &[GpuAdapterUse], id: &str) -> Option<f64> {
    adapters.iter().find(|a| a.adapter == id).map(|a| a.gpu)
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

#[test]
fn frames_tell_each_adapters_processes() {
    let dir = temp_dir("adapters-frame");
    let (integrated, discrete) = record_two_adapters(&dir);
    let base = DAY * DAY_MS;
    let f = frame(&dir, base).unwrap();
    let game = f.processes.iter().find(|p| p.name == "game.exe").unwrap();
    assert_eq!(game.gpu, 80.);
    assert_eq!(game.gpu_untold, 0.);
    assert_eq!(on(&game.gpu_adapters, &discrete), Some(80.));
    assert_eq!(on(&game.gpu_adapters, &integrated), Some(4.));
    let shell = f.processes.iter().find(|p| p.name == "shell.exe").unwrap();
    assert_eq!(on(&shell.gpu_adapters, &integrated), Some(6.));
    assert_eq!(on(&shell.gpu_adapters, &discrete), None);
    let odd = frame(&dir, base + FRAME_MS).unwrap();
    let game = odd.processes.iter().find(|p| p.name == "game.exe").unwrap();
    assert_eq!(game.gpu_adapters.len(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tables_tell_adapters_alike_from_summaries_frames_and_minutes() {
    let dir = temp_dir("adapters-table");
    let (integrated, discrete) = record_two_adapters(&dir);
    let base = DAY * DAY_MS;
    // Whole minutes and an even count of frames: the game used the
    // integrated adapter in half of them.
    let end = base + 29 * MINUTE_MS;
    let check = |t: &HistoryTable| {
        let game = t.processes.iter().find(|p| p.name == "game.exe").unwrap();
        assert!(close(Some(game.gpu), 80.), "{game:?}");
        assert!(close(on(&game.gpu_adapters, &discrete), 80.), "{game:?}");
        assert!(close(on(&game.gpu_adapters, &integrated), 2.), "{game:?}");
        assert_eq!(game.gpu_untold, 0.);
        let shell = t.processes.iter().find(|p| p.name == "shell.exe").unwrap();
        assert!(close(on(&shell.gpu_adapters, &integrated), 6.), "{shell:?}");
        assert_eq!(on(&shell.gpu_adapters, &discrete), None);
    };
    let rolled = table(&dir, base, end, "gpu", 3);
    check(&rolled);
    fs::remove_file(day_path(&dir, DAY).with_extension("roll")).unwrap();
    let framed = table(&dir, base, end, "gpu", 3);
    assert_eq!(
        serde_json::to_value(&rolled).unwrap(),
        serde_json::to_value(&framed).unwrap()
    );
    minute::merge(&dir, DAY, 20).unwrap();
    forget(&dir);
    check(&table(&dir, base, end, "gpu", 3));
    let merged = frame(&dir, base).unwrap();
    let game = merged
        .processes
        .iter()
        .find(|p| p.name == "game.exe")
        .unwrap();
    assert!(close(on(&game.gpu_adapters, &integrated), 2.), "{game:?}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_adapter_keeps_no_shares() {
    let dir = temp_dir("adapters-one");
    let base = DAY * DAY_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    let hw = Hardware {
        gpus: vec![gpu(1, "Contoso Graphics", 50.)],
        ..Hardware::default()
    };
    for i in 0..3 {
        let mut s = snapshot(
            base + i * FRAME_MS,
            5.,
            vec![using(10, "game.exe", vec![engine(1, 0, 50.)])],
        );
        s.hardware = hw.clone();
        rec.record(&s);
    }
    drop(rec);
    let f = frame(&dir, base).unwrap();
    assert!(f.processes[0].gpu_adapters.is_empty());
    assert_eq!(f.processes[0].gpu_untold, 50.);
    let t = table(&dir, base, base + 2 * FRAME_MS, "gpu", 1);
    assert!(t.processes[0].gpu_adapters.is_empty());
    assert!(close(Some(t.processes[0].gpu_untold), 50.));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn use_before_a_second_adapter_stays_untold() {
    let dir = temp_dir("adapters-later");
    let base = DAY * DAY_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    let integrated = gpu(1, "Contoso Graphics", 50.);
    let discrete = gpu(2, "Contoso RTX", 80.);
    for i in 0..12 {
        let (gpus, engines) = if i < 6 {
            (vec![integrated.clone()], vec![engine(1, 0, 50.)])
        } else {
            (
                vec![integrated.clone(), discrete.clone()],
                vec![engine(2, 0, 80.)],
            )
        };
        let mut s = snapshot(
            base + i * FRAME_MS,
            5.,
            vec![using(10, "game.exe", engines)],
        );
        s.hardware.gpus = gpus;
        rec.record(&s);
    }
    drop(rec);
    let hw = Hardware {
        gpus: vec![integrated, discrete],
        ..Hardware::default()
    };
    let id = String::from_utf8(gpu_id(&hw, &hw.gpus[1]).unwrap().to_vec()).unwrap();
    let t = table(&dir, base, base + 10 * FRAME_MS, "gpu", 1);
    let game = &t.processes[0];
    assert!(close(Some(game.gpu_untold), 30.), "{game:?}");
    assert!(close(on(&game.gpu_adapters, &id), 32.), "{game:?}");
    fs::remove_dir_all(dir).unwrap();
}

fn two_gpu_hardware() -> Hardware {
    let g0 = Arc::new(GpuInfo {
        id: "101".into(),
        name: "Contoso Integrated".into(),
        history_id: Some("PCI\\VEN_8086&DEV_A780\\1".into()),
        ..Default::default()
    });
    let g1 = Arc::new(GpuInfo {
        id: "202".into(),
        name: "Contoso Discrete".into(),
        history_id: Some("PCI\\VEN_10DE&DEV_2684\\1".into()),
        ..Default::default()
    });
    Hardware {
        gpus: vec![
            GpuStats {
                info: g0,
                util: 5.0,
                ..Default::default()
            },
            GpuStats {
                info: g1,
                util: 12.0,
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

#[test]
fn a_recorded_gpu_number_requires_one_live_match_even_for_identical_models() {
    let mut hw = two_gpu_hardware();
    let name = hw.gpus[0].info.name.clone();
    Arc::get_mut(&mut hw.gpus[1].info).unwrap().name = name;
    let id = gpu_id(&hw, &hw.gpus[0]).unwrap();
    let id = std::str::from_utf8(&id).unwrap();
    assert_eq!(gpu_index(&hw, id), Some(0));
    hw.gpus.reverse();
    assert_eq!(gpu_index(&hw, id), Some(1));
    let removed = hw.gpus.pop().unwrap();
    assert_eq!(gpu_index(&hw, id), None);
    hw.gpus.extend([removed.clone(), removed]);
    assert_eq!(gpu_index(&hw, id), None);
}

#[test]
fn a_process_on_an_unrecorded_adapter_keeps_its_gpu_use_in_sealed_chunks() {
    let base = DAY * DAY_MS;
    for (tag, frame_count) in [("unsealed", 2usize), ("sealed", 5usize)] {
        let dir = temp_dir(&format!("adapters-unrecorded-{tag}"));
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..=frame_count {
            let mut idd = proc(42, "idd_display.exe", 2.0, 16 << 20);
            idd.gpu = 18.0;
            idd.gpu_engines = vec![GpuEngineUsage {
                id: "999:0:0".into(),
                name: "3D".into(),
                util: 18.0,
            }];
            let worker = proc(43, "worker.exe", 9.0, 32 << 20);
            let mut snap = snapshot(base + (i as i64) * FRAME_MS, 14.0, vec![idd, worker]);
            snap.hardware = two_gpu_hardware();
            rec.record(&snap);
        }
        drop(rec);

        for i in 0..frame_count {
            let f = frame(&dir, base + (i as i64) * FRAME_MS)
                .unwrap_or_else(|| panic!("missing frame {i} in {tag}"));
            let idd_row = f
                .processes
                .iter()
                .find(|p| p.name == "idd_display.exe")
                .expect("idd_display.exe lost");
            assert!(idd_row.gpu_adapters.is_empty());
            assert_eq!(idd_row.gpu_untold, 0.0);
            assert!((idd_row.gpu - 18.0).abs() < 0.2);
            assert!(f.processes.iter().any(|p| p.name == "worker.exe"));
        }
        let _ = fs::remove_dir_all(dir);
    }
}
