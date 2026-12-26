use super::*;

pub(super) fn hardware_query(section: &str) -> Query {
    let args = json!({"section": section});
    crate::automation::tools::query("get_hardware", &args, NOW, &|_| 0).unwrap()
}

#[test]
fn hardware_reads_package_and_core_sensors_without_mixing_control_temperature() {
    use argus_core::hardware::{CpuCoreSensors, CpuSensors, SensorState};

    let mut fake = machine();
    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.hardware.cpu_sensors = Some(CpuSensors {
        state: SensorState::Ready,
        package_celsius: Some(62.5),
        control_celsius: Some(72.5),
        cores: vec![CpuCoreSensors {
            core: 3,
            celsius: Some(65.),
            distance_to_limit: Some(35.),
            thermal_throttling: Some(false),
            ..Default::default()
        }],
        ..Default::default()
    });
    let result = ask(&fake, hardware_query("cpu")).unwrap();
    assert_eq!(result["sampleAgeSeconds"], 0.5);
    assert!(result.get("memory").is_none());
    let cpu = &result["cpu"];
    assert_eq!(cpu["packageCelsius"], 62.5);
    assert_eq!(cpu["controlCelsius"], 72.5);
    assert_eq!(cpu["coreSensors"][0]["core"], 3);
    assert_eq!(cpu["coreSensors"][0]["celsius"], 65.);
    assert_eq!(cpu["coreSensors"][0]["distanceToLimitCelsius"], 35.);
    assert_eq!(cpu["coreSensors"][0]["thermalThrottling"], false);
}

#[test]
fn missing_topology_is_distinct_from_a_cpu_without_efficiency_cores() {
    let mut fake = machine();
    for query in [Query::Overview, hardware_query("cpu")] {
        let answer = ask(&fake, query).unwrap();
        assert_eq!(answer["cpu"].get("cores"), Some(&Value::Null));
        assert_eq!(answer["cpu"].get("logicalProcessors"), Some(&Value::Null));
    }
    let missing = ask(&fake, hardware_query("cpu")).unwrap();
    for key in [
        "sockets",
        "performanceCores",
        "efficiencyCores",
        "lowPowerCores",
    ] {
        assert_eq!(missing["cpu"].get(key), Some(&Value::Null));
    }

    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.system.logical_cpus = 8;
    let info = Arc::make_mut(&mut sample.hardware.cpu);
    info.cores = 4;
    info.sockets = 1;
    let answer = ask(&fake, hardware_query("cpu")).unwrap();
    assert_eq!(answer["cpu"]["sockets"], 1);
    assert_eq!(answer["cpu"]["cores"], 4);
    assert_eq!(answer["cpu"]["logicalProcessors"], 8);
    assert_eq!(answer["cpu"]["efficiencyCores"], 0);
}

#[test]
fn hardware_never_reports_gpu_budget_percent_as_watts() {
    use argus_core::hardware::GpuStats;

    let mut fake = machine();
    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.hardware.gpus.push(GpuStats {
        power: Some(42.),
        ..Default::default()
    });
    let overview = ask(&fake, Query::Overview).unwrap();
    assert_eq!(overview["gpus"][0].get("watts"), Some(&Value::Null));
    assert_eq!(overview["gpus"][0]["powerBudgetPercent"], 42.);
    let result = ask(&fake, hardware_query("graphics")).unwrap();
    assert_eq!(result["gpus"][0]["powerBudgetPercent"], 42.);
    assert_eq!(result["gpus"][0]["watts"], Value::Null);
}

#[test]
fn hardware_sections_round_trip_and_only_read_the_requested_devices() {
    use crate::automation::{protocol, tools};
    let fake = machine();
    let all = ask(
        &fake,
        tools::query("get_hardware", &json!({}), NOW, &|_| 0).unwrap(),
    )
    .unwrap();
    assert_eq!(
        all["system"]["windowsVersion"],
        fake.windows_version().unwrap()
    );
    for (name, keys) in [
        ("system", &["system"][..]),
        ("cpu", &["cpu"]),
        ("memory", &["memory"]),
        ("graphics", &["gpus", "npus"]),
        ("network", &["networkAdapters"]),
        ("disks", &["disks"]),
        ("batteries", &["batteries"]),
    ] {
        let request = protocol::Request {
            protocol: protocol::PROTOCOL,
            query: hardware_query(name),
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        let decoded = protocol::read_request(&bytes).unwrap();
        assert_eq!(request, decoded);
        let one = ask(&fake, decoded.query).unwrap();
        assert_eq!(one.as_object().unwrap().len(), keys.len() + 2);
        for &key in keys {
            assert!(one.get(key).is_some());
            assert_eq!(one[key], all[key]);
        }
    }
}

#[test]
fn hardware_preserves_missing_readings_zeroes_and_sparse_topology() {
    use argus_core::hardware::{CpuSensors, CpuThread, SensorState};

    let mut fake = machine();
    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.hardware.cpu_sensors = Some(CpuSensors::unavailable(SensorState::DriverUnavailable));
    sample.system.cores = vec![None, Some(0.)];
    sample.hardware.core_mhz = vec![0, 2650];
    Arc::make_mut(&mut sample.hardware.cpu).threads = vec![CpuThread {
        group: 2,
        processor: 7,
        core: 11,
        ..Default::default()
    }];
    sample.hardware.power.package = Some(f32::NAN);
    let answer = ask(&fake, hardware_query("cpu")).unwrap();
    let cpu = &answer["cpu"];
    assert_eq!(cpu["sensorState"], "driverUnavailable");
    for key in [
        "packageCelsius",
        "thermalThrottling",
        "packageWatts",
        "baseClockMHz",
    ] {
        assert_eq!(cpu.get(key), Some(&Value::Null));
    }
    let threads = &cpu["threads"];
    assert_eq!(threads[0]["group"], 2);
    assert_eq!(threads[0]["processor"], 7);
    assert_eq!(threads[0]["core"], 11);
    assert!(threads[0]["clockMHz"].is_null());
    assert!(threads[0]["usagePercent"].is_null());
    assert_eq!(threads[1]["clockMHz"], 2650);
    assert_eq!(threads[1]["usagePercent"], 0.);
    assert!(threads[1]["core"].is_null());
    fake.snapshot = None;
    assert_eq!(
        ask(&fake, hardware_query("all")).unwrap_err().0,
        Refusal::Unavailable
    );
}

#[test]
fn hardware_reports_units_without_private_device_ids() {
    use argus_core::hardware::{
        BatteryInfo, BatteryStats, DiskStats, GpuStats, MemorySensors, MemorySlot,
        MemoryTemperature, NpuStats,
    };
    let mut fake = machine();
    let hw = &mut Arc::make_mut(fake.snapshot.as_mut().unwrap()).hardware;
    Arc::make_mut(&mut hw.memory).slots = vec![
        MemorySlot {
            populated: true,
            capacity: Some(8 << 30),
            configured_speed: Some(3200),
            ..Default::default()
        },
        MemorySlot::default(),
    ];
    hw.memory_sensors = Some(Arc::new(MemorySensors {
        temperatures: vec![MemoryTemperature {
            address: 0x51,
            celsius: 40.5,
        }],
        ..Default::default()
    }));
    hw.batteries.push(BatteryStats {
        info: Arc::new(BatteryInfo {
            id: "private-battery".into(),
            serial: "private-serial".into(),
            full_capacity: Some(42000),
            ..Default::default()
        }),
        rate: Some(-2400),
        temperature: Some(31.5),
        ..Default::default()
    });
    hw.disks.push(DiskStats {
        temperature_warning: Some(70.),
        read: Some(2048),
        ..Default::default()
    });
    let nic = Arc::get_mut(&mut hw.nics[0].info).unwrap();
    nic.id = "private-adapter".into();
    nic.receive_link_speed = 648_500_000;
    let mut gpu = GpuStats {
        board_power: Some(17.),
        ..Default::default()
    };
    Arc::make_mut(&mut gpu.info).id = "private-gpu".into();
    hw.gpus.push(gpu);
    hw.npus.push(NpuStats {
        id: "private-npu".into(),
        name: "NPU".into(),
        util: Some(9.),
    });
    let result = ask(&fake, hardware_query("all")).unwrap();
    assert!(!result.to_string().contains("private-"));
    assert_eq!(result["memory"]["slots"][0]["capacityMiB"], 8192.);
    assert_eq!(result["memory"]["slots"][0]["configuredMTps"], 3200);
    assert_eq!(result["memory"]["slots"][1]["populated"], false);
    assert_eq!(result["memory"]["temperatures"][0]["busAddress"], 0x51);
    assert_eq!(result["batteries"][0]["rateMilliwatts"], -2400);
    assert_eq!(result["batteries"][0]["fullCapacityMilliwattHours"], 42000);
    assert_eq!(result["batteries"][0]["celsius"], 31.5);
    assert_eq!(result["disks"][0]["readKiBps"], 2.);
    assert_eq!(result["disks"][0]["warningCelsius"], 70.);
    assert_eq!(result["networkAdapters"][0]["receiveLinkMbps"], 648.5);
    assert!(result["networkAdapters"][0]["sendLinkMbps"].is_null());
    assert_eq!(result["gpus"][0]["watts"], 17.);
    assert_eq!(result["npus"][0]["usagePercent"], 9.);
}

#[test]
fn incomplete_counters_are_distinct_from_an_idle_system() {
    let mut fake = machine();
    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.system.cores = vec![Some(55.), None];
    sample.system.core_kernel = vec![Some(1.), None];
    sample.system.mem_total = 8192 << 20;
    let result = ask(&fake, hardware_query("all")).unwrap();
    assert!(result["cpu"]["usagePercent"].is_null());
    assert!(result["cpu"]["kernelPercent"].is_null());
    assert_eq!(result["cpu"]["threads"][0]["usagePercent"], 55.);
    assert_eq!(result["cpu"]["sensorState"], "disabled");
    assert_eq!(result["memory"]["totalMiB"], 8192.);
    assert!(result["memory"]["commitLimitMiB"].is_null());
    assert!(result["memory"]["kernelPagedMiB"].is_null());
    let overview = ask(&fake, Query::Overview).unwrap();
    assert!(overview["cpu"]["usagePercent"].is_null());
    assert!(overview["cpu"]["kernelPercent"].is_null());
    assert_eq!(overview["memory"]["totalMiB"], 8192.);
    assert!(overview["memory"]["commitLimitMiB"].is_null());

    let sample = Arc::make_mut(fake.snapshot.as_mut().unwrap());
    sample.system.cores = vec![Some(0.), Some(0.)];
    sample.system.mem_total = 0;
    sample.system.commit_limit = 16384 << 20;
    let result = ask(&fake, hardware_query("all")).unwrap();
    assert_eq!(result["cpu"]["usagePercent"], 0.);
    assert!(result["cpu"]["kernelPercent"].is_null());
    assert!(result["memory"]["usedMiB"].is_null());
    assert_eq!(result["memory"]["commitLimitMiB"], 16384.);
    assert_eq!(result["memory"]["kernelPagedMiB"], 0.);
    let overview = ask(&fake, Query::Overview).unwrap();
    assert_eq!(overview["cpu"]["usagePercent"], 0.);
    assert!(overview["cpu"]["kernelPercent"].is_null());
    assert!(overview["memory"]["usedMiB"].is_null());
    assert!(overview["memory"]["usedPercent"].is_null());
    assert_eq!(overview["memory"]["commitLimitMiB"], 16384.);
}

#[test]
fn hardware_reports_sensor_precision_and_falls_back_to_available_package_power() {
    use argus_core::hardware::{
        CoreTemperature, CpuMetricKind, CpuSensorSource, CpuSensors, SensorState,
    };
    let mut fake = machine();
    let hw = &mut Arc::make_mut(fake.snapshot.as_mut().unwrap()).hardware;
    hw.power.package = Some(f32::NAN);
    let mut sensors = CpuSensors {
        state: SensorState::Ready,
        core_temperatures: vec![CoreTemperature {
            celsius: 65.3,
            ..Default::default()
        }],
        package_watts: Some(23.5),
        core_vid: Some(1.234),
        ..Default::default()
    };
    sensors.metric(
        CpuMetricKind::CoreCurrent,
        Some(18.7),
        CpuSensorSource::Svi3,
    );
    hw.cpu_sensors = Some(sensors);
    let result = ask(&fake, hardware_query("cpu")).unwrap();
    let cpu = &result["cpu"];
    assert_eq!(cpu["coreTemperatures"][0]["celsius"], 65.3);
    assert_eq!(cpu["requestedCoreVolts"], 1.234);
    assert_eq!(cpu["metrics"][0]["unit"], "A");
    assert_eq!(cpu["metrics"][0]["value"], 18.7);
    assert_eq!(cpu["packageWatts"], 23.5);
    assert_eq!(
        ask(&fake, Query::Overview).unwrap()["cpu"]["packageWatts"],
        23.5
    );
}
