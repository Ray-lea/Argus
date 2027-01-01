//! What the computer is made of and what its sensors read, from the latest
//! sample, and one disk's health, read when asked.

use argus_core::hardware::disk_details::{
    AtaHealth, DiskCounter, DiskDetails, NvmeHealth, PcieLinkRate, SmartHealth,
};
use argus_core::hardware::{
    BatteryStats, CpuInfo, CpuLimitStatus, CpuPower, CpuSensors, GpuStats, MemoryInfo,
    MemorySensors, NpuStats,
};
use serde_json::{Map, Value, json};

use super::{NotRead, Refused, Sources, Times, invalid, latest, round_opt, unavailable};
use crate::automation::format::{gib, mib, round1, round3};

pub(super) fn hardware(sources: &dyn Sources) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let hardware = &snapshot.hardware;
    let sensors = hardware.cpu_sensors.as_ref();
    let board = sources.board();
    Ok(json!({
        "sampledAt": Times(sources).at(snapshot.timestamp),
        "board": {
            "manufacturer": board.manufacturer,
            "product": board.product,
            "bios": board.bios,
            "sensorChip": sensors.and_then(|s| s.board_sensor.as_deref()),
            "fans": sensors.map(|s| s.board_fans.iter().map(|fan| json!({
                "channel": fan.channel,
                "header": fan.header,
                "rpm": round1(f64::from(fan.rpm)),
            })).collect::<Vec<_>>()),
            "readings": sensors.map(|s| readings(
                s.board_metrics
                    .iter()
                    .chain(&s.additional_board_metrics)
                    .map(|m| (m.kind.as_str(), "board", m.value)),
            )),
        },
        "cpu": cpu(&hardware.cpu, hardware.cpu_mhz, &hardware.power, sensors),
        "memory": memory(&hardware.memory, hardware.memory_sensors.as_deref()),
        "gpus": hardware.gpus.iter().map(gpu).collect::<Vec<_>>(),
        "npus": hardware.npus.iter().map(npu).collect::<Vec<_>>(),
        "batteries": hardware.batteries.iter().map(battery).collect::<Vec<_>>(),
        "sensorState": sensors.map(|s| s.state.as_str()),
        "note": "Sensor readings of the processor, board and memory modules need the hardware sensors turned on in Argus's settings; sensorState null means they are off. Disks are in get_overview and get_disk_health, network adapters in get_overview.",
    }))
}

/// Readings by name, which ends in their unit. Where two sources give the
/// same one, the later names its source.
fn readings<'a>(values: impl Iterator<Item = (&'a str, &'a str, f32)>) -> Value {
    let mut out = Map::new();
    for (name, source, value) in values {
        let value = json!(round3(f64::from(value)));
        if out.contains_key(name) {
            out.insert(format!("{name}.{source}"), value);
        } else {
            out.insert(name.to_owned(), value);
        }
    }
    Value::Object(out)
}

/// What holds the processor back now, and what has since it was last reset.
fn limits(limits: &[CpuLimitStatus]) -> Value {
    let named = |which: fn(&CpuLimitStatus) -> bool| {
        limits
            .iter()
            .filter(|l| which(l))
            .map(|l| l.reason.as_str())
            .collect::<Vec<_>>()
    };
    json!({"now": named(|l| l.active), "earlier": named(|l| l.occurred && !l.active)})
}

fn volts(value: Option<f32>) -> Option<f64> {
    value.map(|v| round3(f64::from(v)))
}

fn cpu(info: &CpuInfo, mhz: Option<u32>, power: &CpuPower, sensors: Option<&CpuSensors>) -> Value {
    let mut out = json!({
        "name": info.name,
        "vendor": info.vendor,
        "family": info.family,
        "model": info.model,
        "stepping": info.stepping,
        "microcode": info.microcode.map(|m| format!("0x{m:X}")),
        "sockets": info.sockets,
        "cores": info.cores,
        "performanceCores": info.performance_cores,
        "efficiencyCores": info.efficiency_cores,
        "lowPowerCores": info.low_power_cores,
        "logicalProcessors": info.logical,
        "baseMHz": info.base_mhz,
        "clockMHz": mhz,
        "l1KiB": info.l1 / 1024,
        "l2KiB": info.l2 / 1024,
        "l3KiB": info.l3 / 1024,
        "virtualizationEnabled": info.virtualization,
        "instructions": info.instructions,
        "watts": {
            "package": round_opt(power.package.or(sensors.and_then(|s| s.package_watts))),
            "cores": round_opt(power.cores),
            "graphics": round_opt(power.graphics),
            "memory": round_opt(power.memory),
        },
    });
    if let Some(s) = sensors {
        out["sensors"] = json!({
            "packageCelsius": round_opt(s.package_celsius),
            "controlCelsius": round_opt(s.control_celsius),
            "socketCelsius": s.socket_celsius.iter().map(|c| round_opt(*c)).collect::<Vec<_>>(),
            "ccdCelsius": s.ccd_temperatures.iter().map(|c| json!({
                "ccd": c.index,
                "celsius": round1(f64::from(c.celsius)),
            })).collect::<Vec<_>>(),
            "coreVolts": volts(s.core_voltage),
            "requestedCoreVolts": volts(s.core_vid),
            "thermalThrottling": s.thermal_throttling,
            "limits": limits(&s.limits),
            "readings": readings(s.metrics.iter().map(|m| (m.kind.as_str(), m.source.as_str(), m.value))),
            "cores": s.cores.iter().map(|c| json!({
                "core": c.core,
                "efficiencyCore": c.efficient,
                "celsius": round_opt(c.celsius),
                "clockMHz": round_opt(c.clock_mhz),
                "effectiveMHz": round_opt(c.effective_mhz),
                "watts": round_opt(c.watts),
                "requestedVolts": volts(c.vid),
                "thermalThrottling": c.thermal_throttling,
            })).collect::<Vec<_>>(),
        });
    }
    out
}

fn memory(info: &MemoryInfo, sensors: Option<&MemorySensors>) -> Value {
    json!({
        "installedGiB": gib(info.installed),
        "kind": info.kind,
        "formFactor": info.form_factor,
        "speedMTs": info.speed,
        "slotsUsed": info.slots_used,
        "slotsTotal": info.slots_total,
        "slots": info.slots.iter().map(|slot| json!({
            "locator": slot.locator,
            "populated": slot.populated,
            "capacityGiB": slot.capacity.map(gib),
            "ratedSpeedMTs": slot.speed,
            "configuredSpeedMTs": slot.configured_speed,
            "ranks": slot.ranks,
            "dataWidthBits": slot.data_width,
            "totalWidthBits": slot.total_width,
            "configuredVolts": slot.configured_mv.map(|mv| f64::from(mv) / 1000.),
        })).collect::<Vec<_>>(),
        // In clock cycles, for each channel of a memory controller.
        "timings": sensors.map(|s| s.timings.iter().map(|t| {
            let mut out = json!({"controller": t.controller, "channel": t.channel});
            for (name, clocks) in t.entries(info.kind.as_deref()) {
                out[name] = json!(clocks);
            }
            out
        }).collect::<Vec<_>>()),
        "timingState": sensors.map(|s| s.timing_state.as_str()),
        "moduleCelsius": sensors.map(|s| s.temperatures.iter().map(|t| json!({
            "address": format!("0x{:X}", t.address),
            "celsius": round1(f64::from(t.celsius)),
        })).collect::<Vec<_>>()),
        "temperatureState": sensors.map(|s| s.temperature_state.as_str()),
    })
}

fn gpu(g: &GpuStats) -> Value {
    let details = g.details.as_deref();
    let of = |read: fn(&argus_core::hardware::GpuDetails) -> Option<f32>| {
        round_opt(details.and_then(read))
    };
    json!({
        "name": g.info.name,
        "driverVersion": g.info.driver_version,
        "driverDate": g.info.driver_date,
        "directX": g.info.direct_x.as_ref().map(|d| json!({
            "version": d.version,
            "featureLevel": d.feature_level,
        })),
        "dedicatedTotalMiB": mib(g.info.dedicated_total),
        "dedicatedUsedMiB": mib(g.dedicated_used),
        "sharedTotalMiB": mib(g.info.shared_total),
        "sharedUsedMiB": mib(g.shared_used),
        "usagePercent": round1(f64::from(g.util)),
        "engines": g.info.engines.iter().zip(&g.engines).map(|(name, util)| json!({
            "name": name,
            "usagePercent": round1(f64::from(*util)),
        })).collect::<Vec<_>>(),
        "poweredDown": g.low_power,
        "celsius": round_opt(g.temperature),
        "limitCelsius": round_opt(g.info.temperature_max),
        "hotspotCelsius": of(|d| d.hotspot_c),
        "memoryCelsius": of(|d| d.memory_c),
        "fanRpm": g.fan_rpm,
        "fanPercent": of(|d| d.fan_percent),
        "watts": round_opt(g.board_power),
        "wattsLimit": round_opt(g.board_power_limit),
        "powerBudgetPercent": round_opt(g.power),
        "powerSource": g.power_source.map(|s| s.as_str()),
        "clockMHz": round_opt(g.clock_mhz),
        "maxClockMHz": round_opt(g.clock_max_mhz),
        "memoryClockMHz": round_opt(g.memory_clock_mhz),
        "volts": g.voltage_mv.map(|mv| f64::from(mv) / 1000.),
        "pcieGeneration": details.and_then(|d| d.generation),
        "pcieLanes": details.and_then(|d| d.lanes),
        "slowedDownSeconds": details.and_then(|d| d.slowdown).map(|s| json!({
            "powerCap": round_opt(s.power_cap),
            "softwareThermal": round_opt(s.software_thermal),
            "hardwareThermal": round_opt(s.hardware_thermal),
            "powerBrake": round_opt(s.power_brake),
        })),
    })
}

fn npu(n: &NpuStats) -> Value {
    let info = n.info.as_deref();
    json!({
        "name": n.name,
        "usagePercent": round_opt(n.util),
        "driverVersion": info.and_then(|i| i.driver_version.as_deref()),
        "driverDate": info.and_then(|i| i.driver_date.as_deref()),
        "memoryTotalMiB": info.and_then(|i| i.memory_total).map(mib),
        "memoryUsedMiB": n.memory_used.map(mib),
        "sharedTotalMiB": info.and_then(|i| i.shared_total).map(mib),
        "sharedUsedMiB": n.shared_used.map(mib),
    })
}

fn battery(b: &BatteryStats) -> Value {
    let watt_hours = |milli: Option<u32>| milli.map(|v| round1(f64::from(v) / 1000.));
    let wear = b
        .info
        .designed_capacity
        .zip(b.info.full_capacity)
        .filter(|(designed, _)| *designed > 0)
        .map(|(designed, full)| round1(f64::from(full) / f64::from(designed) * 100.));
    json!({
        "name": b.info.name,
        "manufacturer": b.info.manufacturer,
        "serialNumber": b.info.serial,
        "chemistry": b.info.chemistry,
        "manufactured": b.info.manufactured,
        "cycles": b.info.cycle_count,
        "designedWh": watt_hours(b.info.designed_capacity),
        "fullWh": watt_hours(b.info.full_capacity),
        "healthPercent": wear,
        "remainingWh": watt_hours(b.capacity),
        "percent": round1(f64::from(b.percent)),
        "state": b.state,
        "pluggedIn": b.plugged_in,
        // Into the battery; negative while it discharges.
        "watts": b.rate.map(|mw| round1(f64::from(mw) / 1000.)),
        "volts": b.voltage.map(|mv| round3(f64::from(mv) / 1000.)),
        "minutesLeft": b.remaining.map(|seconds| seconds / 60),
        "celsius": round_opt(b.temperature),
    })
}

/// Said where the details page waits to be asked (`argus_app::read_marker`).
const HELD: &str = "Argus's last session ended while a disk's details were being read, which a faulty storage driver can cause by crashing Windows. Argus reads them again only once the user agrees: ask the user to open the disk's details in Argus under Performance and choose to read anyway.";

pub(super) fn disk_health(sources: &dyn Sources, index: u32) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    if !snapshot
        .hardware
        .disks
        .iter()
        .any(|d| d.info.index == index)
    {
        return Err(invalid(format!(
            "There is no disk {index}. get_overview lists the disks with their index."
        )));
    }
    let details = sources.disk(index).map_err(|reason| {
        unavailable(match reason {
            NotRead::Held => HELD,
            NotRead::Unanswered => {
                "The disk's driver did not answer in time. Do not ask again: a driver that hangs on one read hangs on the next."
            }
        })
    })?;
    Ok(disk(&details, Times(sources)))
}

fn disk(d: &DiskDetails, time: Times<'_>) -> Value {
    let identity = d.identity.as_ref();
    let ata = d.ata_identity.as_ref();
    let nvme = d.nvme_identity.as_ref();
    let serial = identity
        .and_then(|i| i.serial_number.as_deref())
        .or_else(|| nvme.and_then(|i| i.serial_number.as_deref()))
        .or_else(|| ata.and_then(|i| i.serial_number.as_deref()))
        .or_else(|| {
            d.scsi_identity
                .as_ref()
                .and_then(|i| i.serial_number.as_deref())
        });
    json!({
        "index": d.index,
        "readAt": time.at(d.queried_at as i64),
        "model": d.drive_model(),
        "serialNumber": serial,
        "firmware": d.drive_firmware(),
        "bus": identity.map(|i| i.bus.as_str()),
        "driver": d.driver,
        "sizeGiB": d.capacity_bytes.map(gib),
        "volumes": d.volumes,
        "ssd": d.solid_state,
        "rotationRpm": ata.and_then(|i| i.rotation_rpm),
        "logicalSectorBytes": d.logical_sector_bytes,
        "physicalSectorBytes": d.physical_sector_bytes,
        "trimEnabled": d.trim_enabled,
        "pcieLink": d.pcie_link.as_ref().map(|link| json!({
            "current": link.current.map(pcie),
            "maximum": link.maximum.map(pcie),
            "tunneled": link.tunneled,
        })),
        "sataGbps": ata.map(|i| json!({"current": i.sata_current_gbps, "maximum": i.sata_maximum_gbps})),
        "usbLink": d.usb_link.map(|link| json!({
            "speed": link.speed,
            "mbps": link.total_mbps(),
            "slowerThanCapable": link.slower_than_capable(),
        })),
        "nvmeHealth": d.nvme_health.as_ref().map(nvme_health),
        "smartHealth": d.smart_health.as_ref().map(smart_health),
        // Only of drive families whose attributes Argus knows the meaning of.
        "smartSummary": d.ata_health.as_ref().map(ata_health),
        // What was asked and could not be answered, and why.
        "notRead": d.queries.iter().filter(|q| q.state.as_str() != "ready").map(|q| json!({
            "query": q.query,
            "reason": q.state.as_str(),
            "systemError": q.win32_error,
        })).collect::<Vec<_>>(),
    })
}

fn pcie(rate: PcieLinkRate) -> Value {
    json!({"generation": rate.generation, "lanes": rate.lanes})
}

/// A drive's counter: a number, or text where it is beyond what JSON readers
/// take as one.
fn count(counter: DiskCounter) -> Value {
    match u64::try_from(counter.0) {
        Ok(value) if value < 1 << 53 => json!(value),
        _ => json!(counter.0.to_string()),
    }
}

fn bytes(counter: Option<DiskCounter>) -> Option<f64> {
    counter.map(|c| round1(c.0 as f64 / (1u64 << 30) as f64))
}

fn nvme_health(h: &NvmeHealth) -> Value {
    json!({
        // 0 is none; each bit is a warning of the NVMe specification.
        "criticalWarningBits": h.critical_warning,
        "remainingLifePercent": h.remaining_life_percent,
        "percentageUsed": h.percentage_used,
        "availableSparePercent": h.available_spare_percent,
        "spareThresholdPercent": h.spare_threshold_percent,
        "celsius": round_opt(h.temperature.celsius),
        "sensorCelsius": h.temperature_sensors.iter().filter_map(|t| t.celsius).map(|c| round1(f64::from(c))).collect::<Vec<_>>(),
        "hostReadGiB": bytes(h.host_read_bytes),
        "hostWrittenGiB": bytes(h.host_written_bytes),
        "hostReadCommands": count(h.host_read_commands),
        "hostWriteCommands": count(h.host_write_commands),
        "controllerBusyMinutes": count(h.controller_busy_minutes),
        "powerOnHours": count(h.power_on_hours),
        "powerCycles": count(h.power_cycles),
        "unsafeShutdowns": count(h.unsafe_shutdowns),
        "mediaErrors": count(h.media_errors),
        "errorLogEntries": count(h.error_log_entries),
        "minutesAboveWarningTemperature": h.warning_temperature_minutes,
        "minutesAboveCriticalTemperature": h.critical_temperature_minutes,
    })
}

fn smart_health(h: &SmartHealth) -> Value {
    json!({
        "readThrough": h.source.as_str(),
        "predictsFailure": h.predict_failure,
        "celsius": round_opt(h.temperature_celsius),
        "limitCelsius": round_opt(h.temperature_limit_celsius),
        "attributes": h.attributes.iter().map(|a| json!({
            "id": a.id,
            "current": a.current,
            "worst": a.worst,
            "threshold": a.threshold,
            "failing": a.failing,
            // Six bytes, least significant first, as the drive gives them.
            "raw": a.raw,
        })).collect::<Vec<_>>(),
        "scsiCounters": h.counters.iter().map(|c| json!({
            "page": if c.write { "writeErrors" } else { "readErrors" },
            "parameter": c.parameter,
            "value": c.value,
        })).collect::<Vec<_>>(),
    })
}

fn ata_health(h: &AtaHealth) -> Value {
    let counted = |value: Option<DiskCounter>| value.map(count);
    json!({
        "remainingLifePercent": h.remaining_life_percent,
        "availableSparePercent": h.available_spare_percent,
        "spareThresholdPercent": h.spare_threshold_percent,
        "celsius": round_opt(h.temperature_celsius),
        "hostReadGiB": bytes(h.host_read_bytes),
        "hostWrittenGiB": bytes(h.host_written_bytes),
        "powerOnHours": counted(h.power_on_hours),
        "powerCycles": counted(h.power_cycles),
        "unsafeShutdowns": counted(h.unsafe_shutdowns),
        "startStops": counted(h.start_stop_count),
        "loadCycles": counted(h.load_cycle_count),
        "uncorrectableErrors": counted(h.uncorrectable_errors),
        "reallocatedSectors": counted(h.reallocated_sectors),
        "pendingSectors": counted(h.pending_sectors),
        "offlineUncorrectable": counted(h.offline_uncorrectable),
        "interfaceCrcErrors": counted(h.interface_crc_errors),
    })
}
