//! Prints the taskbar windows (and the processes listed under "Apps" that own
//! them) and how long finding them takes.
//! `cargo run -p argus-core --example app_windows --release`

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use argus_core::{Collector, MetaStore, app_windows};

fn main() {
    let names: HashMap<u32, String> = Collector::new(MetaStore::new())
        .sample()
        .processes
        .iter()
        .map(|p| {
            (
                p.pid,
                p.description.as_deref().unwrap_or(&p.name).to_string(),
            )
        })
        .collect();

    let mut times = Vec::new();
    let mut windows = Vec::new();
    for _ in 0..50 {
        let t = Instant::now();
        windows = app_windows::windows();
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "windows(): median {:.3} ms, max {:.3} ms over {} runs",
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );

    let owners: HashSet<u32> = windows.iter().map(|w| w.pid).collect();
    println!(
        "{} taskbar windows across {} app processes (front to back):",
        windows.len(),
        owners.len()
    );
    for w in &windows {
        let name = names.get(&w.pid).map(String::as_str).unwrap_or("?");
        println!("  {:>6}  {:#x}  {}  {:?}", w.pid, w.handle, name, &*w.title);
    }
}
