//! What checking the signatures of the running programs costs: the first
//! look at every file, the whole reads of those that carry a signature, and
//! a second run that finds the results of the first in the cache file.
//! Prints counts and times, no paths.
//!
//! `cargo run -p argus-core --example signatures`

#[cfg(windows)]
fn main() {
    use std::collections::{BTreeMap, HashSet};
    use std::time::Instant;

    use argus_core::{Collector, MetaStore, SignatureStore};

    let snapshot = Collector::new(MetaStore::new()).sample();
    let paths: HashSet<String> = snapshot
        .processes
        .iter()
        .filter_map(|p| Some(p.path.as_deref()?.to_lowercase()))
        .collect();
    println!(
        "{} processes, {} files",
        snapshot.processes.len(),
        paths.len()
    );
    let cache = std::env::temp_dir().join(format!("argus-signatures-{}.json", std::process::id()));
    for run in ["first", "second"] {
        let store = SignatureStore::new(Some(cache.clone()));
        let started = Instant::now();
        let mut states: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
        let mut times: Vec<f64> = Vec::new();
        for path in &paths {
            let from = Instant::now();
            let state = store.check(path).state;
            let took = from.elapsed().as_secs_f64() * 1000.;
            let (count, total) = states.entry(state.as_str()).or_default();
            *count += 1;
            *total += took;
            times.push(took);
        }
        times.sort_by(f64::total_cmp);
        let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
        println!(
            "{run}: {:.0} ms; median {:.2}, p95 {:.1}, max {:.0} ms",
            started.elapsed().as_secs_f64() * 1000.,
            at(0.5),
            at(0.95),
            at(1.)
        );
        for (state, (count, total)) in states {
            println!("  {state}: {count} files, {total:.0} ms");
        }
        // The background thread writes the cache file as it closes.
        store.set_enabled(true);
        drop(store);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let size = std::fs::metadata(&cache).map_or(0, |file| file.len());
    println!("cache file: {size} bytes");
    let _ = std::fs::remove_file(cache);
}

#[cfg(not(windows))]
fn main() {}
