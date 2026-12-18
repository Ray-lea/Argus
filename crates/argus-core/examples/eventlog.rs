//! Reads the Application and System logs as the event page does and prints
//! what a read took: `cargo run -p argus-core --example eventlog --release --
//! [days]` (7 by default, 0 for everything). Prints counts and timings only,
//! never the records' contents.

#[cfg(windows)]
fn main() {
    use argus_core::eventlog::{EventLevel, EventLog, EventQuery, EventReader};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    let days: i64 = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(7);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let query = EventQuery {
        since: (days > 0).then(|| now - days * 24 * 60 * 60 * 1000),
    };
    let mut reader = EventReader::new();
    for pass in ["first", "again"] {
        let started = Instant::now();
        let list = reader.read(query);
        let elapsed = started.elapsed();
        println!(
            "{pass}: {} records in {:.1} ms; truncated {:?}; unreadable {:?}",
            list.records.len(),
            elapsed.as_secs_f64() * 1000.,
            list.truncated,
            list.unreadable
        );
        if pass == "first" {
            for log in EventLog::ALL {
                let of_log = list.records.iter().filter(|r| r.log == log);
                let levels: Vec<String> = EventLevel::ALL
                    .iter()
                    .map(|level| {
                        let count = of_log.clone().filter(|r| r.level == *level).count();
                        format!("{} {count}", level.as_str())
                    })
                    .collect();
                println!("  {}: {}", log.as_str(), levels.join(", "));
            }
            let crashes = list.records.iter().filter(|r| r.is_crash()).count();
            let described = list
                .records
                .iter()
                .filter(|r| !r.message.is_empty())
                .count();
            let bytes: usize = list
                .records
                .iter()
                .map(|r| r.message.len() + r.data.iter().map(String::len).sum::<usize>())
                .sum();
            println!(
                "  crashes {crashes}; with a description {described}; text {:.1} KiB",
                bytes as f64 / 1024.
            );
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The event logs are Windows only.");
}
