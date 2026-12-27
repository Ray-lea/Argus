//! Compare local and service-assisted process accounts without printing
//! identifiers. On a disposable VM the same executable can host the service.
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argus_core::process::users::{Entry, Key};
use argus_core::{Collector, MetaStore};

// A new local reading can resolve additional names on its own. Count only
// a result that the service actually returned to this caller.
static ANSWERS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn lookup(keys: &[Key]) -> Vec<Entry> {
    let entries = argus_service::process_user_names(keys);
    ANSWERS.lock().unwrap().clone_from(&entries);
    entries
}

fn main() {
    if let Some(code) = argus_service::run_mode() {
        std::process::exit(code);
    }
    let mut collector = Collector::new(MetaStore::new());
    collector.set_process_user_names(true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let local = loop {
        std::thread::sleep(Duration::from_millis(500));
        let frame = collector.sample();
        if frame
            .processes
            .iter()
            .any(|p| p.pid == std::process::id() && p.user_name.is_some())
        {
            break frame;
        }
        assert!(Instant::now() < deadline, "local account lookup failed");
    };
    let key = |p: &argus_core::ProcessRow| (p.pid, p.create_time, p.session_id);
    let missing: HashSet<_> = local
        .processes
        .iter()
        .filter(|p| p.user_name.is_none())
        .map(key)
        .collect();
    collector.set_process_user_names(false);
    collector.set_process_user_names_with(true, lookup);
    let mut added = 0;
    let mut known = 0;
    let started = Instant::now();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(500));
        let frame = collector.sample();
        known = frame
            .processes
            .iter()
            .filter(|p| p.user_name.is_some())
            .count();
        let answers: HashMap<_, _> = ANSWERS.lock().unwrap().iter().cloned().collect();
        added = frame
            .processes
            .iter()
            .filter(|p| {
                missing.contains(&key(p))
                    && p.user_name.as_deref().is_some_and(|name| {
                        answers.get(&(p.pid, p.session_id)).is_some_and(|answer| {
                            name == answer.name
                                || name == format!(r"{}\{}", answer.domain, answer.name)
                        })
                    })
            })
            .count();
        if added > 0 {
            break;
        }
    }
    println!(
        "elevated={} local={} missing={} known={} supplemented={} elapsed_ms={}",
        argus_core::privilege::is_elevated(),
        local.processes.len() - missing.len(),
        missing.len(),
        known,
        added,
        started.elapsed().as_millis()
    );
    if std::env::args().any(|arg| arg == "--require-service") {
        assert!(!argus_core::privilege::is_elevated());
        assert!(added > 0);
    }
    if std::env::args().any(|arg| arg == "--expect-local") {
        assert!(known > 0 && added == 0);
    }
}
