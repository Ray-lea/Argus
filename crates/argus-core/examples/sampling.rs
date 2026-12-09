//! Prints one live collection sample: host metrics, devices and the busiest
//! processes. `cargo run -p argus-core --example sampling`

use std::time::Duration;

use argus_core::{Collector, MetaStore};

fn main() {
    let mut collector = Collector::new(MetaStore::inactive());
    std::thread::sleep(Duration::from_millis(1000));
    let snapshot = collector.sample();
    let system = &snapshot.system;
    println!(
        "cpu {:.1}% (kernel {:.1}%), {} logical; memory {:.1}/{:.1} GB, cached {:.1} GB; uptime {} ms",
        system.cpu,
        system.cpu_kernel,
        system.logical_cpus,
        system.mem_used as f64 / 1e9,
        system.mem_total as f64 / 1e9,
        system.cached as f64 / 1e9,
        system.uptime_ms,
    );
    let hardware = &snapshot.hardware;
    println!(
        "cpu: {} ({} cores, {} P + {} E)",
        hardware.cpu.name,
        hardware.cpu.cores,
        hardware.cpu.performance_cores,
        hardware.cpu.efficiency_cores,
    );
    for disk in &hardware.disks {
        println!(
            "disk {}: {} {:.0} GB bus={} ssd={:?} active={:?} R={:?} W={:?}",
            disk.info.index,
            disk.info.model,
            disk.info.size as f64 / 1e9,
            disk.info.bus,
            disk.info.ssd,
            disk.active,
            disk.read,
            disk.write,
        );
    }
    for gpu in &hardware.gpus {
        println!(
            "gpu: {} util={:.0}% shared={}/{}",
            gpu.info.name,
            gpu.util,
            gpu.shared_used as f64 / 1e9,
            gpu.info.shared_total as f64 / 1e9,
        );
    }
    for nic in &hardware.nics {
        println!(
            "nic {}: rx={} tx={} mac={:?} ipv4={:?}",
            nic.info.name, nic.rx, nic.tx, nic.info.mac, nic.info.ipv4,
        );
    }
    let mut processes: Vec<_> = snapshot.processes.iter().collect();
    processes.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    for row in processes.iter().take(10) {
        println!(
            "process {} {:40} cpu {:5.1}% kernel {:5.1}% ws {} MB threads {} session {}",
            row.pid,
            row.name,
            row.cpu,
            row.extra.as_ref().map_or(0., |extra| extra.cpu_kernel),
            row.working_set / (1024 * 1024),
            row.threads,
            row.session_id,
        );
    }
    println!(
        "{} processes, {} threads, {} sessions",
        snapshot.processes.len(),
        snapshot
            .processes
            .iter()
            .map(|row| u64::from(row.threads))
            .sum::<u64>(),
        snapshot.sessions.len(),
    );
}
