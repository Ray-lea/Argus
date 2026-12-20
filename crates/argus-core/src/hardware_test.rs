//! Interactive hardware self-tests run on demand from the hardware center:
//! a short CPU compute benchmark, memory copy bandwidth, a temporary-file
//! disk speed test and a DNS round-trip latency probe. Everything uses the
//! standard library with ordinary user privileges and cleans up after itself.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// The kind of hardware test a user can run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardwareTestKind {
    #[default]
    CpuBenchmark,
    MemoryBandwidth,
    DiskSpeed,
    NetworkLatency,
}

impl HardwareTestKind {
    pub const ALL: [Self; 4] = [
        Self::CpuBenchmark,
        Self::MemoryBandwidth,
        Self::DiskSpeed,
        Self::NetworkLatency,
    ];

    /// Stable key used in answer names and test state.
    pub const fn key(self) -> &'static str {
        match self {
            Self::CpuBenchmark => "cpuBenchmark",
            Self::MemoryBandwidth => "memoryBandwidth",
            Self::DiskSpeed => "diskSpeed",
            Self::NetworkLatency => "networkLatency",
        }
    }

    /// Locale key of the button that starts this test.
    pub const fn title_key(self) -> &'static str {
        match self {
            Self::CpuBenchmark => "hardware.audit.test.cpu",
            Self::MemoryBandwidth => "hardware.audit.test.memory",
            Self::DiskSpeed => "hardware.audit.test.disk",
            Self::NetworkLatency => "hardware.audit.test.network",
        }
    }
}

/// Why a test did not produce a measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardwareTestError {
    #[default]
    Failed,
    Io,
    Permission,
    NoSpace,
    Timeout,
    Unreachable,
    Unsupported,
}

impl HardwareTestError {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Failed => "hardware.audit.error.failed",
            Self::Io => "hardware.audit.error.io",
            Self::Permission => "hardware.audit.error.permission",
            Self::NoSpace => "hardware.audit.error.noSpace",
            Self::Timeout => "hardware.audit.error.timeout",
            Self::Unreachable => "hardware.audit.error.unreachable",
            Self::Unsupported => "hardware.audit.error.unsupported",
        }
    }
}

/// One test's outcome: which kind, whether it completed and validated, the
/// measurements for that kind, and why it stopped when it failed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HardwareTestResult {
    pub kind: HardwareTestKind,
    pub ok: bool,
    pub duration_ms: u64,
    /// Threads the multi-core CPU pass used.
    pub threads: Option<u32>,
    /// Millions of benchmark iterations per second, one thread.
    pub single_mops: Option<f64>,
    /// Millions of benchmark iterations per second, all threads together.
    pub multi_mops: Option<f64>,
    /// Memory copy bandwidth, decimal gigabytes per second (read + write).
    pub bandwidth_gbps: Option<f64>,
    /// Sequential disk read, decimal megabytes per second.
    pub read_mbps: Option<f64>,
    /// Sequential disk write, decimal megabytes per second.
    pub write_mbps: Option<f64>,
    /// Bytes copied or written by the test.
    pub bytes: Option<u64>,
    /// Best round-trip time to a DNS resolver, milliseconds.
    pub rtt_ms: Option<f64>,
    /// Resolvers that answered of those tried.
    pub responded: Option<u32>,
    pub attempted: Option<u32>,
    pub error: Option<HardwareTestError>,
}

impl HardwareTestResult {
    fn failed(kind: HardwareTestKind, error: HardwareTestError) -> Self {
        Self {
            kind,
            error: Some(error),
            ..HardwareTestResult::default()
        }
    }
}

impl fmt::Display for HardwareTestKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.key())
    }
}

const CPU_CHUNK: u64 = 1_000_000;
const CPU_TARGET: Duration = Duration::from_millis(250);
const MEMORY_BYTES: usize = 32 * 1024 * 1024;
const DISK_BYTES: usize = 16 * 1024 * 1024;
const DISK_CHUNK: usize = 1024 * 1024;
const NETWORK_TIMEOUT: Duration = Duration::from_millis(600);
const DNS_TARGETS: [Ipv4Addr; 4] = [
    Ipv4Addr::new(1, 1, 1, 1),
    Ipv4Addr::new(223, 5, 5, 5),
    Ipv4Addr::new(8, 8, 8, 8),
    Ipv4Addr::new(9, 9, 9, 9),
];

/// Runs one hardware test to completion.
pub fn run(kind: HardwareTestKind) -> HardwareTestResult {
    match kind {
        HardwareTestKind::CpuBenchmark => run_cpu(CPU_TARGET, CPU_CHUNK),
        HardwareTestKind::MemoryBandwidth => run_memory(MEMORY_BYTES),
        HardwareTestKind::DiskSpeed => run_disk(DISK_BYTES),
        HardwareTestKind::NetworkLatency => run_network(NETWORK_TIMEOUT),
    }
}

fn cpu_work(seed: u64, iterations: u64) -> u64 {
    let mut value = seed ^ 0x9E37_79B9_7F4A_7C15;
    for round in 0..iterations {
        value = value
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1_442_695_040_888_963_407);
        value ^= (value >> 29).wrapping_add(round);
    }
    std::hint::black_box(value)
}

fn run_cpu(target: Duration, chunk: u64) -> HardwareTestResult {
    let chunk = chunk.max(1);
    let start = Instant::now();
    let mut single_ops = 0u64;
    while start.elapsed() < target {
        let _ = cpu_work(single_ops.wrapping_add(1), chunk);
        single_ops = single_ops.saturating_add(chunk);
    }
    let single_elapsed = start.elapsed();
    if single_ops == 0 || single_elapsed.is_zero() {
        return HardwareTestResult::failed(
            HardwareTestKind::CpuBenchmark,
            HardwareTestError::Failed,
        );
    }
    let single_secs = single_elapsed.as_secs_f64();
    let single_mops = single_ops as f64 / single_secs / 1e6;

    let threads = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .clamp(1, 16) as u32;
    let multi_start = Instant::now();
    let mut completed = 0u32;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads as usize);
        for index in 0..threads {
            let seed = u64::from(index) + 1;
            match std::thread::Builder::new()
                .name(format!("argus-hwtest-{index}"))
                .spawn_scoped(scope, move || cpu_work(seed, single_ops))
            {
                Ok(handle) => handles.push(handle),
                Err(_) => return,
            }
        }
        for handle in handles {
            if handle.join().is_ok() {
                completed += 1;
            }
        }
    });
    let multi_elapsed = multi_start.elapsed();
    let duration_ms = single_elapsed.saturating_add(multi_elapsed).as_millis() as u64;
    if completed < threads || multi_elapsed.is_zero() {
        return HardwareTestResult {
            kind: HardwareTestKind::CpuBenchmark,
            ok: false,
            duration_ms,
            threads: Some(completed),
            single_mops: Some(single_mops),
            error: Some(HardwareTestError::Failed),
            ..HardwareTestResult::default()
        };
    }
    let multi_secs = multi_elapsed.as_secs_f64();
    let multi_mops = (single_ops as f64 * f64::from(completed)) / multi_secs / 1e6;
    HardwareTestResult {
        kind: HardwareTestKind::CpuBenchmark,
        ok: true,
        duration_ms,
        threads: Some(threads),
        single_mops: Some(single_mops),
        multi_mops: Some(multi_mops),
        ..HardwareTestResult::default()
    }
}

fn memory_pattern(index: u64) -> u8 {
    (index
        .wrapping_mul(31)
        .wrapping_add(7)
        .wrapping_add(index >> 8)) as u8
}

fn run_memory(bytes: usize) -> HardwareTestResult {
    let bytes = bytes.max(1);
    let mut source = Vec::new();
    let mut target = Vec::new();
    if source.try_reserve_exact(bytes).is_err() || target.try_reserve_exact(bytes).is_err() {
        return HardwareTestResult::failed(
            HardwareTestKind::MemoryBandwidth,
            HardwareTestError::Failed,
        );
    }
    source.resize(bytes, 0u8);
    for (index, value) in source.iter_mut().enumerate() {
        *value = memory_pattern(index as u64);
    }
    target.resize(bytes, 0u8);
    let start = Instant::now();
    target.copy_from_slice(&source);
    let elapsed = start.elapsed();
    let verified = target == source;
    let secs = elapsed.as_secs_f64();
    let duration_ms = elapsed.as_millis() as u64;
    if !verified || secs <= 0.0 {
        return HardwareTestResult {
            kind: HardwareTestKind::MemoryBandwidth,
            ok: false,
            duration_ms,
            bytes: Some(bytes as u64),
            error: Some(HardwareTestError::Failed),
            ..HardwareTestResult::default()
        };
    }
    let bandwidth_gbps = (2.0 * bytes as f64) / secs / 1e9;
    HardwareTestResult {
        kind: HardwareTestKind::MemoryBandwidth,
        ok: true,
        duration_ms,
        bandwidth_gbps: Some(bandwidth_gbps),
        bytes: Some(bytes as u64),
        ..HardwareTestResult::default()
    }
}

fn disk_error(error: &std::io::Error) -> HardwareTestError {
    match error.kind() {
        ErrorKind::PermissionDenied => HardwareTestError::Permission,
        _ if matches!(error.raw_os_error(), Some(39) | Some(112)) => HardwareTestError::NoSpace,
        _ => HardwareTestError::Io,
    }
}

fn run_disk(bytes: usize) -> HardwareTestResult {
    let bytes = bytes.max(1);
    let chunk = DISK_CHUNK.min(bytes);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let path =
        std::env::temp_dir().join(format!("argus-hwtest-{}-{stamp}.tmp", std::process::id()));
    let mut buffer = vec![0u8; chunk];

    let write_start = Instant::now();
    let mut written = 0usize;
    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&path)?;
        while written < bytes {
            let len = (bytes - written).min(chunk);
            for (offset, value) in buffer[..len].iter_mut().enumerate() {
                *value = memory_pattern((written + offset) as u64);
            }
            file.write_all(&buffer[..len])?;
            written += len;
        }
        file.sync_all()
    })();
    let write_elapsed = write_start.elapsed();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&path);
        return HardwareTestResult {
            kind: HardwareTestKind::DiskSpeed,
            ok: false,
            duration_ms: write_elapsed.as_millis() as u64,
            bytes: Some(written as u64),
            error: Some(disk_error(&error)),
            ..HardwareTestResult::default()
        };
    }

    let read_start = Instant::now();
    let mut read_bytes = 0usize;
    let mut verified = true;
    let read_result = (|| -> std::io::Result<()> {
        let mut file = File::open(&path)?;
        while read_bytes < bytes {
            let len = (bytes - read_bytes).min(chunk);
            file.read_exact(&mut buffer[..len])?;
            if verified {
                verified = buffer[..len]
                    .iter()
                    .enumerate()
                    .all(|(offset, value)| *value == memory_pattern((read_bytes + offset) as u64));
            }
            read_bytes += len;
        }
        Ok(())
    })();
    let read_elapsed = read_start.elapsed();
    let _ = std::fs::remove_file(&path);
    if let Err(error) = read_result {
        return HardwareTestResult {
            kind: HardwareTestKind::DiskSpeed,
            ok: false,
            duration_ms: write_elapsed.saturating_add(read_elapsed).as_millis() as u64,
            bytes: Some(bytes as u64),
            error: Some(disk_error(&error)),
            ..HardwareTestResult::default()
        };
    }
    let write_secs = write_elapsed.as_secs_f64();
    let read_secs = read_elapsed.as_secs_f64();
    let duration_ms = write_elapsed.saturating_add(read_elapsed).as_millis() as u64;
    if !verified || write_secs <= 0.0 || read_secs <= 0.0 {
        return HardwareTestResult {
            kind: HardwareTestKind::DiskSpeed,
            ok: false,
            duration_ms,
            bytes: Some(bytes as u64),
            error: Some(HardwareTestError::Failed),
            ..HardwareTestResult::default()
        };
    }
    HardwareTestResult {
        kind: HardwareTestKind::DiskSpeed,
        ok: true,
        duration_ms,
        read_mbps: Some(bytes as f64 / read_secs / 1e6),
        write_mbps: Some(bytes as f64 / write_secs / 1e6),
        bytes: Some(bytes as u64),
        ..HardwareTestResult::default()
    }
}

/// A minimal recursive DNS query for `example.com` A IN.
fn dns_query(id: u16) -> Vec<u8> {
    let mut query = Vec::with_capacity(29);
    query.extend_from_slice(&id.to_be_bytes());
    query.extend_from_slice(&[0x01, 0x00]); // standard query, recursion desired
    query.extend_from_slice(&[0x00, 0x01]); // one question
    query.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    query.extend_from_slice(&[7]);
    query.extend_from_slice(b"example");
    query.push(3);
    query.extend_from_slice(b"com");
    query.push(0);
    query.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // A, IN
    query
}

fn run_network(timeout: Duration) -> HardwareTestResult {
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        Ok(socket) => socket,
        Err(_) => {
            return HardwareTestResult::failed(
                HardwareTestKind::NetworkLatency,
                HardwareTestError::Unsupported,
            );
        }
    };
    let _ = socket.set_read_timeout(Some(timeout));
    let base_id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos() as u16)
        .unwrap_or(0x4152);
    let start = Instant::now();
    let mut responded = 0u32;
    let mut best: Option<f64> = None;
    let mut sent_any = false;
    let mut buffer = [0u8; 512];
    for (index, address) in DNS_TARGETS.iter().enumerate() {
        let target = SocketAddr::from((*address, 53));
        if socket.connect(target).is_err() {
            continue;
        }
        let id = base_id.wrapping_add(index as u16);
        let query = dns_query(id);
        if socket.send(&query).is_err() {
            continue;
        }
        sent_any = true;
        let sent = Instant::now();
        match socket.recv(&mut buffer) {
            Ok(count)
                if count >= 12
                    && buffer[0] == query[0]
                    && buffer[1] == query[1]
                    && buffer[2] & 0x80 != 0 =>
            {
                let rtt = sent.elapsed().as_secs_f64() * 1000.0;
                best = Some(best.map_or(rtt, |current| current.min(rtt)));
                responded += 1;
            }
            _ => {}
        }
    }
    let duration_ms = start.elapsed().as_millis() as u64;
    let attempted = DNS_TARGETS.len() as u32;
    match best {
        Some(rtt) => HardwareTestResult {
            kind: HardwareTestKind::NetworkLatency,
            ok: true,
            duration_ms,
            rtt_ms: Some((rtt * 100.0).round() / 100.0),
            responded: Some(responded),
            attempted: Some(attempted),
            ..HardwareTestResult::default()
        },
        None => HardwareTestResult {
            kind: HardwareTestKind::NetworkLatency,
            ok: false,
            duration_ms,
            responded: Some(0),
            attempted: Some(attempted),
            error: Some(if sent_any {
                HardwareTestError::Timeout
            } else {
                HardwareTestError::Unreachable
            }),
            ..HardwareTestResult::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HardwareTestError, HardwareTestKind, dns_query, memory_pattern, run_cpu, run_disk,
        run_memory,
    };
    use std::time::Duration;

    #[test]
    fn the_cpu_benchmark_measures_one_and_many_threads() {
        let result = run_cpu(Duration::from_millis(10), 20_000);
        assert!(result.ok, "{result:?}");
        assert_eq!(result.kind, HardwareTestKind::CpuBenchmark);
        assert!(
            result.single_mops.is_some_and(|value| value > 0.0),
            "{result:?}"
        );
        assert!(
            result.multi_mops.is_some_and(|value| value > 0.0),
            "{result:?}"
        );
        assert!(result.threads.is_some_and(|count| count >= 1), "{result:?}");
        assert!(result.error.is_none());
    }

    #[test]
    fn the_memory_test_copies_and_verifies_its_buffer() {
        let result = run_memory(1024 * 1024);
        assert!(result.ok, "{result:?}");
        assert_eq!(result.bytes, Some(1024 * 1024));
        assert!(result.bandwidth_gbps.is_some_and(|value| value > 0.0));
        assert_ne!(memory_pattern(0), memory_pattern(1));
    }

    #[test]
    fn the_disk_test_writes_reads_and_removes_its_file() {
        let result = run_disk(512 * 1024);
        assert!(result.ok, "{result:?}");
        assert_eq!(result.bytes, Some(512 * 1024));
        assert!(
            result.read_mbps.is_some_and(|value| value > 0.0),
            "{result:?}"
        );
        assert!(
            result.write_mbps.is_some_and(|value| value > 0.0),
            "{result:?}"
        );
    }

    #[test]
    fn the_dns_query_is_a_valid_a_record_question() {
        let query = dns_query(0x1234);
        assert_eq!(&query[..2], &[0x12, 0x34]);
        assert_eq!(&query[2..6], &[0x01, 0x00, 0x00, 0x01]);
        assert_eq!(&query[query.len() - 4..], &[0x00, 0x01, 0x00, 0x01]);
        assert_eq!(query.len(), 29);
        assert_eq!(query[12], 7);
        assert_eq!(&query[13..20], b"example");
    }

    #[test]
    fn test_kinds_have_stable_keys_and_error_labels() {
        let keys: Vec<_> = HardwareTestKind::ALL
            .into_iter()
            .map(HardwareTestKind::key)
            .collect();
        assert_eq!(
            keys,
            [
                "cpuBenchmark",
                "memoryBandwidth",
                "diskSpeed",
                "networkLatency"
            ]
        );
        assert_eq!(
            serde_json::to_string(&HardwareTestKind::DiskSpeed).unwrap(),
            "\"diskSpeed\""
        );
        assert_eq!(
            HardwareTestError::Timeout.key(),
            "hardware.audit.error.timeout"
        );
    }
}
