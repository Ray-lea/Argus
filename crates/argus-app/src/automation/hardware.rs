//! Detailed read-only hardware projections. Keep the allowlist here: serializing
//! a device directly would also send its identifiers and network addresses.

use argus_core::hardware::{
    BatteryStats, CpuLimitStatus, CpuSensors, DiskStats, GpuStats, NicStats,
};

use super::{
    Refused, Snapshot, Sources, Times, Value, json, kibps, latest, mib, round_opt, round1,
};
use crate::automation::protocol::HardwareSection;

pub(super) fn details(sources: &dyn Sources, section: HardwareSection) -> Result<Value, Refused> {
    use HardwareSection::*;
    let sample = latest(sources)?;
    let system = &sample.system;
    let hw = &sample.hardware;
    let mut result = json!({
        "sampledAt": Times(sources).at(sample.timestamp),
        "sampleAgeSeconds": round1((sources.now() - sample.timestamp).max(0) as f64 / 1000.),
    });
    let include = |part| section == All || section == part;
    if include(System) {
        result["system"] = json!({
            "windowsVersion": sources.windows_version(),
            "argusArchitecture": std::env::consts::ARCH,
            "uptimeSeconds": system.uptime_ms / 1000,
            "processes": system.process_count,
            "threads": system.thread_count,
            "handles": system.handle_count,
            "processIoReadKiBps": kibps(system.io_read as f64),
            "processIoWriteKiBps": kibps(system.io_write as f64),
            "processIoOtherKiBps": kibps(system.io_other as f64),
        });
    }
    if include(Cpu) {
        result["cpu"] = cpu(&sample);
    }
    if include(Memory) {
        result["memory"] = memory(&sample);
    }
    if include(Graphics) {
        result["gpus"] = hw.gpus.iter().map(gpu).collect();
        result["npus"] = hw
            .npus
            .iter()
            .map(|n| {
                json!({
                    "name": n.name,
                    "usagePercent": round_opt(n.util),
                })
            })
            .collect();
    }
    if include(Disks) {
        result["disks"] = hw.disks.iter().map(disk).collect();
    }
    if include(Network) {
        result["networkAdapters"] = hw.nics.iter().map(adapter).collect();
    }
    if include(Batteries) {
        result["batteries"] = hw.batteries.iter().map(battery).collect();
    }
    Ok(result)
}

/// A partial processor interval leaves the aggregate at its default zero.
/// Cycle counters can recover total usage without recovering kernel usage.
pub(super) fn aggregate(value: f32, counters: &[Option<f32>]) -> Option<f64> {
    if counters.is_empty() || counters.iter().any(|v| v.is_none_or(|v| !v.is_finite())) {
        return None;
    }
    round_opt(Some(value))
}

fn cpu(sample: &Snapshot) -> Value {
    let hw = &sample.hardware;
    let info = &hw.cpu;
    let system = &sample.system;
    let sensors = hw.cpu_sensors.as_ref();
    // Topology and counters use the same dense (group, processor) order.
    // Keep an entry even when one source has no readings yet.
    let count = info
        .threads
        .len()
        .max(system.cores.len())
        .max(hw.core_mhz.len())
        .max(system.core_kernel.len())
        .max(hw.cpu_idle.len());
    let threads: Vec<_> = (0..count)
        .map(|i| {
            let t = info.threads.get(i);
            let idle = hw.cpu_idle.get(i);
            json!({
                "index": i,
                "group": t.map(|t| t.group),
                "processor": t.map(|t| t.processor),
                "core": t.map(|t| t.core),
                "efficient": t.map(|t| t.efficient),
                "lowPower": t.map(|t| t.low_power),
                "usagePercent": round_opt(system.cores.get(i).copied().flatten()),
                "kernelPercent": round_opt(system.core_kernel.get(i).copied().flatten()),
                "clockMHz": hw.core_mhz.get(i).filter(|&&v| v != 0),
                "osC1Percent": round_opt(idle.and_then(|v| v.c1)),
                "osC2Percent": round_opt(idle.and_then(|v| v.c2)),
                "osC3Percent": round_opt(idle.and_then(|v| v.c3)),
            })
        })
        .collect();
    // A class of cores can be absent even when the topology is known.
    let has_cores = info.cores != 0;
    let mut result = json!({
        "name": info.name,
        "vendor": info.vendor,
        "family": info.family,
        "model": info.model,
        "stepping": info.stepping,
        "microcode": info.microcode,
        "instructions": info.instructions,
        "sockets": (info.sockets != 0).then_some(info.sockets),
        "cores": has_cores.then_some(info.cores),
        "performanceCores": has_cores.then_some(info.performance_cores),
        "efficiencyCores": has_cores.then_some(info.efficiency_cores),
        "lowPowerCores": has_cores.then_some(info.low_power_cores),
        "logicalProcessors": (system.logical_cpus != 0).then_some(system.logical_cpus),
        "threads": threads,
        "virtualizationEnabled": info.virtualization,
        "l1CacheKiB": (info.l1 != 0).then_some(info.l1 / 1024),
        "l2CacheKiB": (info.l2 != 0).then_some(info.l2 / 1024),
        "l3CacheKiB": (info.l3 != 0).then_some(info.l3 / 1024),
        "baseClockMHz": (info.base_mhz != 0).then_some(info.base_mhz),
        "baseClockSource": info.base_source,
        "clockMHz": hw.cpu_mhz,
        "usagePercent": aggregate(system.cpu, &system.cores),
        "kernelPercent": aggregate(system.cpu_kernel, &system.core_kernel),
        "packageWatts": super::package_watts(hw),
        "coresWatts": round_opt(hw.power.cores),
        "graphicsWatts": round_opt(hw.power.graphics),
        "memoryWatts": round_opt(hw.power.memory),
    });
    cpu_sensors(&mut result, sensors);
    result
}

fn limits(items: &[CpuLimitStatus]) -> Value {
    items
        .iter()
        .map(|l| {
            json!({
                "reason": l.reason.as_str(), "active": l.active, "occurred": l.occurred,
            })
        })
        .collect()
}

// Preserve millivolt precision for voltages and short power-limit windows.
fn precise(value: Option<f32>) -> Option<f64> {
    value
        .filter(|v| v.is_finite())
        .map(|v| (f64::from(v) * 1000.).round() / 1000.)
}

fn metric(m: &argus_core::hardware::CpuMetric) -> Value {
    // Share units with the Performance page, including metrics whose names
    // do not indicate whether they measure volts or amps.
    static METRICS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../../resources/cpu-metrics.json"))
            .expect("CPU metric metadata")
    });
    let kind = m.kind.as_str();
    let meta = &METRICS[kind];
    let value = if meta["digits"].as_u64().unwrap_or(1) > 1 {
        precise(Some(m.value))
    } else {
        round_opt(Some(m.value))
    };
    json!({"kind": kind, "value": value, "unit": meta["unit"], "source": m.source.as_str()})
}

fn cpu_sensors(out: &mut Value, sensors: Option<&CpuSensors>) {
    // The sampler removes the frame when collection is disabled. A pending
    // or failed sensor request has its own explicit state.
    out["sensorState"] = json!(sensors.map_or("disabled", |s| s.state.as_str()));
    let empty = CpuSensors::default();
    let s = sensors.unwrap_or(&empty);
    out["packageCelsius"] = json!(round_opt(s.package_celsius));
    out["controlCelsius"] = json!(round_opt(s.control_celsius));
    out["thermalThrottling"] = json!(s.thermal_throttling);
    out["coreVolts"] = json!(precise(s.core_voltage));
    out["requestedCoreVolts"] = json!(precise(s.core_vid));
    out["smuState"] = json!(s.smu_state.map(|v| v.as_str()));
    out["smuTableVersion"] = json!(s.smu_table_version);
    out["limits"] = limits(&s.limits);
    out["metrics"] = s.metrics.iter().map(metric).collect();
    out["coreTemperatures"] = s
        .core_temperatures
        .iter()
        .map(|t| {
            json!({
                "group": t.group, "processor": t.processor, "celsius": round_opt(Some(t.celsius)),
            })
        })
        .collect();
    out["ccdTemperatures"] = s
        .ccd_temperatures
        .iter()
        .map(|t| {
            json!({
                "index": t.index, "celsius": round_opt(Some(t.celsius)),
            })
        })
        .collect();
    out["coreSensors"] = s
        .cores
        .iter()
        .map(|c| {
            json!({
                "core": c.core, "group": c.group, "processor": c.processor,
                "efficient": c.efficient,
                "celsius": round_opt(c.celsius),
                "distanceToLimitCelsius": round_opt(c.distance_to_limit),
                "thermalThrottling": c.thermal_throttling,
                "clockMHz": round_opt(c.clock_mhz),
                "effectiveMHz": round_opt(c.effective_mhz),
                "watts": round_opt(c.watts),
                "volts": precise(c.voltage),
                "requestedVolts": precise(c.vid),
                "multiplier": precise(c.multiplier),
                "c0Percent": round_opt(c.c0_percent),
                "smuC0Percent": round_opt(c.smu_c0_percent),
                "c1Percent": round_opt(c.c1_percent),
                "c6Percent": round_opt(c.c6_percent),
                "osC1Percent": round_opt(c.os_c1_percent),
                "osC2Percent": round_opt(c.os_c2_percent),
                "osC3Percent": round_opt(c.os_c3_percent),
                "limits": limits(&c.limits),
            })
        })
        .collect();
    out["boardSensor"] = json!(s.board_sensor);
    out["boardFans"] = s
        .board_fans
        .iter()
        .map(|f| {
            json!({
                "channel": f.channel, "rpm": round_opt(Some(f.rpm)),
            })
        })
        .collect();
    out["boardMetrics"] = s
        .board_metrics
        .iter()
        .map(|m| {
            json!({
                "kind": m.kind.as_str(), "value": precise(Some(m.value)),
            })
        })
        .collect();
}

pub(super) fn memory_summary(sample: &Snapshot) -> Value {
    let sys = &sample.system;
    // GlobalMemoryStatusEx and GetPerformanceInfo can fail independently.
    let physical = |bytes| (sys.mem_total != 0).then(|| mib(bytes));
    let performance = |bytes| (sys.commit_limit != 0).then(|| mib(bytes));
    json!({
        "totalMiB": physical(sys.mem_total),
        "usedMiB": physical(sys.mem_used),
        "availableMiB": physical(sys.mem_available),
        "usedPercent": (sys.mem_total != 0).then(|| round1(sys.mem_used as f64 / sys.mem_total as f64 * 100.)),
        "committedMiB": performance(sys.commit_used),
        "commitLimitMiB": performance(sys.commit_limit),
        "cachedMiB": performance(sys.cached),
        "hottestModuleCelsius": round_opt(sample.hardware.memory_sensors.as_deref().and_then(|m| m.hottest_celsius())),
    })
}

fn memory(sample: &Snapshot) -> Value {
    let sys = &sample.system;
    let performance = |bytes| (sys.commit_limit != 0).then(|| mib(bytes));
    let info = &sample.hardware.memory;
    let sensors = sample.hardware.memory_sensors.as_deref();
    let slots: Vec<_> = info
        .slots
        .iter()
        .map(|slot| {
            json!({
                "locator": slot.locator,
                "populated": slot.populated,
                "capacityMiB": slot.capacity.map(mib),
                "ratedMTps": slot.speed,
                "configuredMTps": slot.configured_speed,
                "ranks": slot.ranks,
                "dataWidthBits": slot.data_width,
                "totalWidthBits": slot.total_width,
                "configuredMillivolts": slot.configured_mv,
            })
        })
        .collect();
    // SMBus sensor addresses and memory-controller channels do not identify
    // firmware slots. Report each in its own order.
    let temperatures: Vec<_> = sensors
        .into_iter()
        .flat_map(|s| &s.temperatures)
        .map(|t| {
            json!({
                "busAddress": t.address, "celsius": round_opt(Some(t.celsius)),
            })
        })
        .collect();
    let timings: Vec<_> = sensors
        .into_iter()
        .flat_map(|s| &s.timings)
        .map(|t| {
            json!({
                "controller": t.controller, "channel": t.channel,
                "cl": t.cl, "rcd": t.rcd, "rcdWr": t.rcd_wr, "rp": t.rp, "ras": t.ras,
                "cwl": t.cwl, "rc": t.rc, "rfc": t.rfc, "refi": t.refi,
                "faw": t.faw, "rrdS": t.rrd_s, "rrdL": t.rrd_l,
            })
        })
        .collect();
    let mut out = memory_summary(sample);
    out["installedMiB"] = json!((info.installed != 0).then(|| mib(info.installed)));
    out["kernelPagedMiB"] = json!(performance(sys.kernel_paged));
    out["kernelNonpagedMiB"] = json!(performance(sys.kernel_nonpaged));
    out["modifiedMiB"] = json!(sys.memory_lists.map(|m| mib(m.modified)));
    out["standbyMiB"] = json!(sys.memory_lists.map(|m| mib(m.standby)));
    out["freeMiB"] = json!(sys.memory_lists.map(|m| mib(m.free)));
    out["compressedResidentMiB"] = json!(sys.memory_compression.map(|m| mib(m.resident)));
    out["compressedOriginalMiB"] = json!(sys.memory_compression.map(|m| mib(m.stored)));
    out["kind"] = json!(info.kind);
    out["formFactor"] = json!(info.form_factor);
    out["speedMTps"] = json!(info.speed);
    out["slotsUsed"] = json!((info.slots_total != 0).then_some(info.slots_used));
    out["slotsTotal"] = json!((info.slots_total != 0).then_some(info.slots_total));
    out["slots"] = Value::Array(slots);
    out["timingState"] = json!(sensors.map(|s| s.timing_state.as_str()));
    out["timingsCycles"] = Value::Array(timings);
    out["temperatureState"] = json!(sensors.map(|s| s.temperature_state.as_str()));
    out["temperatures"] = Value::Array(temperatures);
    out
}

fn disk(d: &DiskStats) -> Value {
    json!({
        "index": d.info.index,
        "model": d.info.model,
        "bus": d.info.bus,
        "ssd": d.info.ssd,
        "removable": d.info.removable,
        "volumes": d.info.volumes,
        "sizeGiB": (d.info.size != 0).then(|| round1(d.info.size as f64 / (1u64 << 30) as f64)),
        "activePercent": round_opt(d.active),
        "readKiBps": d.read.map(|v| kibps(v as f64)),
        "writeKiBps": d.write.map(|v| kibps(v as f64)),
        "responseMs": round_opt(d.response_ms),
        "celsius": round_opt(d.temperature),
        "warningCelsius": round_opt(d.temperature_warning),
        "performanceVolumes": d.performance_volumes,
    })
}

fn adapter(n: &NicStats) -> Value {
    let mbps = |speed: u64| (speed != 0).then_some(speed as f64 / 1_000_000.);
    json!({
        "name": n.info.name,
        "description": n.info.description,
        "kind": n.info.kind,
        "receiveLinkMbps": mbps(n.info.receive_link_speed),
        "sendLinkMbps": mbps(n.info.transmit_link_speed),
        "receiveKiBps": kibps(n.rx as f64),
        "sendKiBps": kibps(n.tx as f64),
    })
}

fn battery(b: &BatteryStats) -> Value {
    json!({
        "name": b.info.name,
        "manufacturer": b.info.manufacturer,
        "chemistry": b.info.chemistry,
        "manufactured": b.info.manufactured,
        "designCapacityMilliwattHours": b.info.designed_capacity,
        "fullCapacityMilliwattHours": b.info.full_capacity,
        "cycleCount": b.info.cycle_count,
        "percent": round1(f64::from(b.percent)),
        "state": b.state,
        "pluggedIn": b.plugged_in,
        "critical": b.critical,
        "remainingMilliwattHours": b.capacity,
        "rateMilliwatts": b.rate,
        "millivolts": b.voltage,
        "systemRemainingSeconds": b.remaining,
        "celsius": round_opt(b.temperature),
    })
}

fn gpu(g: &GpuStats) -> Value {
    let engines: Vec<_> = g
        .info
        .engines
        .iter()
        .enumerate()
        .map(|(i, name)| {
            json!({
                "name": name, "usagePercent": round_opt(g.engines.get(i).copied()),
            })
        })
        .collect();
    let driver = g.details.as_deref().map(|d| {
        json!({
            "hotspotCelsius": round_opt(d.hotspot_c),
            "memoryCelsius": round_opt(d.memory_c),
            "coreVrCelsius": round_opt(d.core_vr_c),
            "memoryVrCelsius": round_opt(d.memory_vr_c),
            "socVrCelsius": round_opt(d.soc_vr_c),
            "fanPercent": round_opt(d.fan_percent),
            "memoryActivityPercent": round_opt(d.memory_activity),
            "effectiveMHz": round_opt(d.effective_mhz),
            "memoryMillivolts": round_opt(d.memory_mv),
            "readGBps": precise(d.read_gbps),
            "writeGBps": precise(d.write_gbps),
            "pcieGeneration": d.generation,
            "pcieLanes": d.lanes,
            "pcieTransmitKBps": d.tx_kbps,
            "pcieReceiveKBps": d.rx_kbps,
            "pcieReplays": d.replays,
            "averageWatts": round_opt(d.average_watts),
            "instantWatts": round_opt(d.instant_watts),
            "powerReadingsHeldWhileIdle": d.power_held,
            "thermalMarginCelsius": round_opt(d.thermal_margin_c),
            "policyFlags": d.policy,
            "slowdownSeconds": d.slowdown.map(|s| json!({
                "powerCap": precise(s.power_cap), "powerBrake": precise(s.power_brake),
                "softwareThermal": precise(s.software_thermal), "hardwareThermal": precise(s.hardware_thermal),
            })),
        })
    });
    let integrated = g.integrated_sensors.as_ref().map(|s| {
        json!({
            "state": s.state.as_str(),
            "celsius": round_opt(s.temperature_celsius),
            "clockMHz": round_opt(s.clock_mhz),
            "requestedVolts": precise(s.vid_volts),
            "sliceClockStopped": s.slice_clock_stopped,
            "unsliceClockMHz": round_opt(s.unslice_clock_mhz),
            "referenceClockMHz": round_opt(s.reference_clock_mhz),
            "minimumClockMHz": round_opt(s.minimum_clock_mhz),
            "maximumClockMHz": round_opt(s.maximum_clock_mhz),
            "memoryClockMHz": round_opt(s.memory_clock_mhz),
            "gtActivityPercent": round_opt(s.gt_activity_percent),
            "mediaActivityPercent": round_opt(s.media_activity_percent),
            "limits": s.limits.iter().map(|l| json!({
                "reason": l.reason.as_str(), "active": l.active, "occurred": l.occurred,
            })).collect::<Vec<_>>(),
        })
    });
    json!({
        "name": g.info.name,
        "driverVersion": g.info.driver_version,
        "driverDate": g.info.driver_date,
        "directX": g.info.direct_x.as_ref().map(|d| json!({
            "version": d.version, "featureLevel": d.feature_level,
        })),
        "lowPower": g.low_power,
        "usagePercent": round1(f64::from(g.util)),
        "usageSource": g.util_source.as_str(),
        "engines": engines,
        "dedicatedUsedMiB": mib(g.dedicated_used),
        "dedicatedTotalMiB": mib(g.info.dedicated_total),
        "sharedUsedMiB": mib(g.shared_used),
        "sharedTotalMiB": mib(g.info.shared_total),
        "celsius": round_opt(g.temperature),
        "maximumCelsius": round_opt(g.info.temperature_max),
        "fanRpm": g.fan_rpm,
        "watts": round_opt(g.board_power),
        "powerLimitWatts": round_opt(g.board_power_limit),
        "powerBudgetPercent": round_opt(g.power),
        "powerSource": g.power_source.map(|s| s.as_str()),
        "clockMHz": round_opt(g.clock_mhz),
        "maxClockMHz": round_opt(g.clock_max_mhz),
        "millivolts": g.voltage_mv,
        "memoryClockMHz": round_opt(g.memory_clock_mhz),
        "requestedCoreMillivolts": g.core_vid_mv,
        "kernelSensorSupported": g.kernel_sensor_supported,
        "kernelSensorState": g.kernel_sensor_state.map(|s| s.as_str()),
        "integratedSensors": integrated,
        "driverSensors": driver,
    })
}
