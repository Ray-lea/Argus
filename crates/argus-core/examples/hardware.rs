//! Prints device telemetry (CPU, sensors, memory, disks, NICs, GPUs, NPUs, batteries) to verify the collectors.
//! `cargo run -p argus-core --example hardware --release`

use std::time::{Duration, Instant};

use argus_core::{Collector, MetaStore};

/// Prints the collectors' diagnostics lines, such as `sensor sources`, which
/// list every energy meter Windows reports.
struct Diagnostics;

impl log::Log for Diagnostics {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == "argus_diagnostics" && metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            println!("log: {}", record.args());
        }
    }

    fn flush(&self) {}
}

fn main() {
    log::set_logger(&Diagnostics).expect("diagnostics logger");
    log::set_max_level(log::LevelFilter::Info);
    let t = Instant::now();
    let mut c = Collector::new(MetaStore::new());
    println!("init: {:?}", t.elapsed());
    std::thread::sleep(Duration::from_millis(1000));
    let t = Instant::now();
    let s = c.sample();
    println!("sample: {:?}\n", t.elapsed());

    let hw = &s.hardware;
    if std::env::args().any(|s| s == "--details") {
        // Only readings, no firmware strings or hardware identifiers.
        for (i, slot) in hw.memory.slots.iter().enumerate() {
            println!(
                "slot {i}: present={} bytes={:?} configured={:?} maximum={:?} ranks={:?} data={:?} total={:?} mV={:?}",
                slot.populated,
                slot.capacity,
                slot.configured_speed,
                slot.speed,
                slot.ranks,
                slot.data_width,
                slot.total_width,
                slot.configured_mv
            );
        }
        for _ in 0..6 {
            std::thread::sleep(Duration::from_secs(1));
            let sample = c.sample();
            for (i, g) in sample.hardware.gpus.iter().enumerate() {
                println!(
                    "gpu {i}: power={:?} low_power={} details={:?}",
                    g.board_power, g.low_power, g.details
                );
            }
        }
        return;
    }
    println!("CPU {:?}", hw.cpu);
    println!(
        "  now {:?} MHz, usage {:.1}% (kernel {:.1}%)",
        hw.cpu_mhz, s.system.cpu, s.system.cpu_kernel
    );
    println!("  per-core MHz {:?}", hw.core_mhz);
    let kinds: Vec<_> = hw
        .cpu
        .threads
        .iter()
        .map(|t| match (t.low_power, t.efficient) {
            (true, _) => "L",
            (_, true) => "E",
            _ => "P",
        })
        .collect();
    println!("  threads {}", kinds.join(""));
    println!("  power {:?}", hw.power);
    println!("MEM {:?}", hw.memory);
    for d in &hw.disks {
        println!(
            "DISK {} {:?} {} GB bus={} ssd={:?} vols={:?} | active {:?}% r {:?} KB/s w {:?} KB/s resp {:?} ms temp {:?} (warn {:?})",
            d.info.index,
            d.info.model,
            d.info.size / 1_000_000_000,
            d.info.bus,
            d.info.ssd,
            d.info.volumes,
            d.active,
            d.read.map(|v| v / 1024),
            d.write.map(|v| v / 1024),
            d.response_ms,
            d.temperature,
            d.temperature_warning
        );
    }
    for n in &hw.nics {
        println!(
            "NIC {:?} ({}) kind={} link={} Mbps mac={:?} v4={:?} v6={:?} | rx {} KB/s tx {} KB/s",
            n.info.name,
            n.info.description,
            n.info.kind,
            n.info.link_speed / 1_000_000,
            n.info.mac,
            n.info.ipv4,
            n.info.ipv6,
            n.rx / 1024,
            n.tx / 1024
        );
    }
    let topology = hw.topology.totals();
    println!(
        "TOPOLOGY ports={} aligned={} physical rx={:?} tx={:?} ({} sources); all rx={:?} tx={:?}; machine tx={:?}",
        hw.topology.ports.len(),
        hw.topology.source_aligned,
        topology.physical.rx,
        topology.physical.tx,
        topology.physical.rx_known_sources,
        topology.all_ports.rx,
        topology.all_ports.tx,
        topology.machine.tx
    );
    for g in &hw.gpus {
        println!(
            "GPU metadata {}",
            serde_json::to_string(g.info.as_ref()).expect("GPU metadata")
        );
        println!(
            "GPU {:?} id={} dedicated {}/{} MB shared {}/{} MB temp {:?} (max {:?}) fan {:?} power {:?}% board {:?}/{:?} W clock {:?}/{:?} MHz {:?} mV mem {:?} MHz",
            g.info.name,
            g.info.id,
            g.dedicated_used >> 20,
            g.info.dedicated_total >> 20,
            g.shared_used >> 20,
            g.info.shared_total >> 20,
            g.temperature,
            g.info.temperature_max,
            g.fan_rpm,
            g.power,
            g.board_power,
            g.board_power_limit,
            g.clock_mhz,
            g.clock_max_mhz,
            g.voltage_mv,
            g.memory_clock_mhz
        );
        for (name, u) in g.info.engines.iter().zip(&g.engines) {
            println!("    {name:<20} {u:.1}%");
        }
        println!("    => util {:.1}%", g.util);
    }
    for npu in &hw.npus {
        println!("NPU {}", serde_json::to_string(npu).expect("NPU telemetry"));
    }
    for b in &hw.batteries {
        println!("BAT {:?}", b.info);
        println!(
            "    {:.1}% {} plugged={} capacity {:?} mWh rate {:?} mW voltage {:?} mV remaining {:?} s temp {:?}",
            b.percent,
            b.state,
            b.plugged_in,
            b.capacity,
            b.rate,
            b.voltage,
            b.remaining,
            b.temperature
        );
    }
    let t = Instant::now();
    let mut power_samples = Vec::new();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_secs(1));
        let snapshot = c.sample();
        power_samples.push((
            snapshot.hardware.power.clone(),
            snapshot
                .hardware
                .gpus
                .iter()
                .map(|gpu| (gpu.info.name.to_string(), gpu.board_power))
                .collect::<Vec<_>>(),
        ));
    }
    for (index, (cpu, gpus)) in power_samples.into_iter().enumerate() {
        println!("POWER {} CPU {:?}; GPU {:?}", index + 1, cpu, gpus);
    }
    println!(
        "
sample x10 (including 1 s waits): {:?} each",
        t.elapsed() / 10
    );
}
