//! Records real collector snapshots once per second into an anonymized trace
//! for replaying into history writers.
//! cargo run -p argus-core --example snapshot_trace --release -- keys
//! cargo run -p argus-core --example snapshot_trace --release -- record <seconds> <out-file>
//! cargo run -p argus-core --example snapshot_trace --release -- check <trace-file>
//!
//! Trace file: repeated [u32 LE compressed length][zlib-compressed JSON Snapshot].
use argus_core::{Collector, MetaStore};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};

fn walk_keys(v: &Value, path: &str, out: &mut BTreeMap<String, (usize, String)>) {
    match v {
        Value::Object(map) => {
            for (k, x) in map {
                walk_keys(x, &format!("{path}.{k}"), out);
            }
        }
        Value::Array(items) => {
            for x in items {
                walk_keys(x, &format!("{path}[]"), out);
            }
        }
        Value::String(s) => {
            let e = out.entry(path.to_string()).or_insert((0, String::new()));
            e.0 += 1;
            if e.1.is_empty() {
                e.1 = s.chars().take(24).collect();
            }
        }
        _ => {}
    }
}

/// Keys whose string values are free text or identify the machine or user.
/// Values under these keys become stable pseudonyms of similar length.
const PSEUDONYM_KEYS: &[&str] = &[
    "name",
    "path",
    "description",
    "commandLine",
    "user",
    "userName",
    "account",
    "domain",
    "title",
    "serial",
    "serialNumber",
    "manufacturer",
    "model",
    "id",
    "key",
    "label",
    "mac",
    "address",
    "ip",
    "ipv4",
    "ipv6",
    "subnetMasks",
    "gateways",
    "dns",
    "guid",
    "instance",
    "instanceId",
    "interface",
    "device",
    "deviceId",
    "friendlyName",
    "publisher",
    "package",
    "packageName",
    "company",
    "product",
    "version",
    "service",
    "services",
    "window",
    "windows",
    "volume",
    "mount",
    "letter",
    "hostName",
    "hostDescription",
];

fn read_trace(path: &str) -> std::io::Result<Vec<argus_core::Snapshot>> {
    let bytes = std::fs::read(path)?;
    let mut rest = bytes.as_slice();
    let mut out = Vec::new();
    while rest.len() >= 4 {
        let len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        let Some(packed) = rest.get(4..4 + len) else {
            break;
        };
        let json = miniz_oxide::inflate::decompress_to_vec_zlib(packed)
            .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        out.push(serde_json::from_slice(&json).map_err(std::io::Error::other)?);
        rest = &rest[4 + len..];
    }
    Ok(out)
}

struct Anon {
    map: HashMap<String, String>,
}

impl Anon {
    fn pseudonym(&mut self, s: &str) -> String {
        if s.is_empty() {
            return String::new();
        }
        let n = self.map.len();
        self.map
            .entry(s.to_string())
            .or_insert_with(|| {
                let ext = if s.to_ascii_lowercase().ends_with(".exe") {
                    ".exe"
                } else {
                    ""
                };
                let base = format!("x{n:05}");
                let want = s.chars().count().saturating_sub(ext.len()).max(base.len());
                format!("{base}{}{ext}", "_".repeat(want - base.len()))
            })
            .clone()
    }

    fn scrub(&mut self, v: &mut Value, key: &str, strip: &[String]) {
        match v {
            Value::Object(map) => {
                for (k, x) in map.iter_mut() {
                    self.scrub(x, k, strip);
                }
            }
            Value::Array(items) => {
                for x in items {
                    self.scrub(x, key, strip);
                }
            }
            Value::String(s) if strip.iter().any(|k| k == key) || PSEUDONYM_KEYS.contains(&key) => {
                *s = self.pseudonym(s);
            }
            _ => {}
        }
    }
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("keys");
    if mode == "check" {
        let path = args.get(2).expect("trace file");
        let snaps = read_trace(path)?;
        let procs: usize = snaps.iter().map(|s| s.processes.len()).sum();
        let first = snaps.first().map_or(0, |s| s.timestamp);
        let last = snaps.last().map_or(0, |s| s.timestamp);
        println!(
            "{} snapshots, {:.1} s, mean {:.0} processes",
            snaps.len(),
            (last - first) as f64 / 1e3,
            procs as f64 / snaps.len().max(1) as f64
        );
        // Every remaining string value, deduplicated, for a privacy review.
        let mut keys = BTreeMap::new();
        for s in snaps.iter().take(1) {
            let v = serde_json::to_value(s).map_err(std::io::Error::other)?;
            walk_keys(&v, "", &mut keys);
        }
        for (k, (n, sample)) in keys {
            println!("{k} x{n} {sample}");
        }
        return Ok(());
    }
    let mut collector = Collector::new(MetaStore::new());
    std::thread::sleep(Duration::from_secs(1));
    if mode == "keys" {
        let _ = collector.sample();
        std::thread::sleep(Duration::from_secs(1));
        let s = collector.sample();
        let v = serde_json::to_value(&s).map_err(std::io::Error::other)?;
        let mut keys = BTreeMap::new();
        walk_keys(&v, "", &mut keys);
        for (k, (n, sample)) in keys {
            let leaf = k.rsplit('.').next().unwrap_or("");
            let covered = PSEUDONYM_KEYS.contains(&leaf);
            println!(
                "{} {k} x{n} {}",
                if covered { "ANON" } else { "keep" },
                if covered { "" } else { &sample }
            );
        }
        return Ok(());
    }
    let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(600);
    let out = args.get(3).expect("out file");
    // Extra keys to pseudonymize, comma separated (after reviewing `keys`).
    let strip: Vec<String> = args
        .get(4)
        .map(|s| s.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut file = BufWriter::new(File::create(out)?);
    let mut anon = Anon {
        map: HashMap::new(),
    };
    let start = Instant::now();
    let mut next = start + Duration::from_secs(1);
    let mut count = 0u64;
    let mut bytes = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        }
        next += Duration::from_secs(1);
        let s = collector.sample();
        let mut v = serde_json::to_value(&s).map_err(std::io::Error::other)?;
        anon.scrub(&mut v, "", &strip);
        let json = serde_json::to_vec(&v).map_err(std::io::Error::other)?;
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&json, 6);
        file.write_all(&(packed.len() as u32).to_le_bytes())?;
        file.write_all(&packed)?;
        count += 1;
        bytes += packed.len() as u64 + 4;
        if count.is_multiple_of(60) {
            file.flush()?;
            eprintln!("{count} snapshots, {:.1} MB", bytes as f64 / 1e6);
        }
    }
    file.flush()?;
    println!(
        "recorded {count} snapshots, {bytes} bytes, {} pseudonyms",
        anon.map.len()
    );
    Ok(())
}
