//! Disk snapshots run on a worker; a slow or unavailable broker cannot stall
//! process sampling. Local elevated hosts use the same read-only query.
use std::sync::Arc;
#[cfg(test)]
use std::sync::mpsc;
use std::time::Duration;

use argus_core::Snapshot;
use argus_core::disk_process::{DiskFailure, DiskQuery, DiskSnapshot};
use argus_core::process::disk::DiskRates;

use crate::poller::HostSnapshotPoller;

const TIMEOUT: Duration = Duration::from_secs(2);
/// At most this many distinct failures are handed to the host's log per run.
const MAX_REPORTED: usize = 8;
const POLICY: crate::snapshot::Policy = crate::snapshot::Policy {
    period: Duration::from_millis(250),
    max_age: Duration::from_secs(2),
    idle: Duration::from_secs(15),
};

pub(crate) struct DiskMonitor {
    reader: crate::snapshot::Reader<Result<DiskSnapshot, DiskFailure>>,
}

impl DiskMonitor {
    pub fn new() -> Self {
        Self {
            reader: crate::snapshot::Reader::spawn("argus-service-disk", POLICY, || {
                NativeSource(None)
            }),
        }
    }

    /// The counters, or why the query failed. The service keeps no log: the
    /// failure goes back in the reply, and the host logs it
    /// (`DiskClient::new_failure`). None without a query.
    pub fn snapshot(&self) -> Option<Result<DiskSnapshot, DiskFailure>> {
        self.reader.snapshot().map(|frame| (*frame).clone())
    }

    pub fn shutdown(&self) {
        self.reader.stop();
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            reader: crate::snapshot::Reader::disabled(POLICY),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_reader(
        read: impl FnMut() -> Result<DiskSnapshot, DiskFailure> + Send + 'static,
    ) -> Self {
        Self {
            reader: crate::snapshot::Reader::spawn(
                "disk-test",
                crate::snapshot::tests::POLICY,
                move || crate::snapshot::tests::Callback(read),
            ),
        }
    }
}

struct NativeSource(Option<DiskQuery>);
impl crate::snapshot::Source for NativeSource {
    type Value = Result<DiskSnapshot, DiskFailure>;
    fn read(&mut self) -> Self::Value {
        self.0.get_or_insert_with(DiskQuery::default).read()
    }
    fn idle(&mut self) {
        self.0 = None;
    }
}

/// Why the host got no disk snapshot, in fixed words and codes fit for its
/// log: nothing about a process, a path or the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskUnavailable {
    /// The OS policy disables accounting and no live process has a counter.
    CountersDisabled,
    /// Elevated, the query in this process failed.
    Local(DiskFailure),
    /// The privileged service's query failed.
    Service(DiskFailure),
    /// The privileged service answered without a snapshot or a failure: it
    /// has no query to run.
    ServiceEmpty,
    /// The privileged service answered something else (a refusal, say).
    ServiceReply,
    /// The request to the privileged service failed (Windows error code).
    Request(u32),
}

impl std::fmt::Display for DiskUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CountersDisabled => {
                f.write_str("process disk counters unavailable: DisableDiskCounters=1")
            }
            Self::Local(failure) => write!(f, "local query: {failure}"),
            Self::Service(failure) => write!(f, "privileged service query: {failure}"),
            Self::ServiceEmpty => f.write_str("the privileged service returned no snapshot"),
            Self::ServiceReply => f.write_str("unexpected reply from the privileged service"),
            Self::Request(code) => {
                write!(
                    f,
                    "request to the privileged service failed (os error {code})"
                )
            }
        }
    }
}

/// What a read gives: a snapshot, or why not. `Err(None)`: no source at all
/// (standard user, no privileged service running), which is no failure.
type Read = Result<DiskSnapshot, Option<DiskUnavailable>>;

// Read once on the disk worker. Do not change registry values or assume
// that a pending configuration change has already changed live counters.
fn accounting_disabled() -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\I/O System"),
            w!("DisableDiskCounters"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut bytes),
        )
    };
    status.is_ok() && bytes == 4 && value == 1
}

fn checked_sample(sample: DiskSnapshot, disabled: bool) -> Read {
    if disabled
        && !sample.counters.is_empty()
        && sample.counters.iter().all(|&(_, _, r, w)| r == 0 && w == 0)
        && sample.operations.iter().all(|&(r, w)| r == 0 && w == 0)
    {
        Err(Some(DiskUnavailable::CountersDisabled))
    } else {
        Ok(sample)
    }
}

/// A read through the privileged service.
fn from_service(reply: crate::util::Result<crate::Reply>) -> Read {
    match reply {
        Ok(crate::Reply::Disk(Some(frame))) if frame.counters.len() == frame.operations.len() => {
            Ok(frame)
        }
        Ok(crate::Reply::DiskFailed(failure)) => Err(Some(DiskUnavailable::Service(failure))),
        Ok(crate::Reply::Disk(None)) => Err(Some(DiskUnavailable::ServiceEmpty)),
        Ok(_) => Err(Some(DiskUnavailable::ServiceReply)),
        Err(code) => Err(Some(DiskUnavailable::Request(code))),
    }
}

type CachedDisk = Result<Arc<DiskSnapshot>, Option<DiskUnavailable>>;

pub struct DiskClient {
    poller: HostSnapshotPoller<CachedDisk>,
    rates: DiskRates,
    last_failure: Option<DiskUnavailable>,
    /// Failures already handed out by `new_failure`.
    reported: Vec<DiskUnavailable>,
}

impl DiskClient {
    pub fn spawn() -> Self {
        let mut local = argus_core::privilege::is_elevated().then(DiskQuery::default);
        let mut disabled = None;
        Self::with_reader(move || {
            let sample = if let Some(query) = &mut local {
                query.read().map_err(|e| Some(DiskUnavailable::Local(e)))
            } else {
                match crate::service().call(
                    crate::PIPE_NAME,
                    crate::protocol::DiskSnapshotOp,
                    TIMEOUT,
                ) {
                    Ok(Some(reply)) => from_service(Ok(reply)),
                    Ok(None) => Err(None),
                    Err(code) => from_service(Err(code)),
                }
            }?;
            checked_sample(sample, *disabled.get_or_insert_with(accounting_disabled))
        })
    }

    fn with_reader(mut read: impl FnMut() -> Read + Send + 'static) -> Self {
        Self {
            poller: HostSnapshotPoller::spawn_triggered("argus-disk-client", move || {
                read().map(Arc::new)
            }),
            rates: DiskRates::default(),
            last_failure: None,
            reported: Vec::new(),
        }
    }

    /// Why the latest read gave no snapshot, the first time each reason
    /// comes up (and only a few of them per run), for the host to log once:
    /// otherwise the disk columns would just stay empty without a trace.
    pub fn new_failure(&mut self) -> Option<DiskUnavailable> {
        let failure = self.last_failure?;
        if self.reported.len() >= MAX_REPORTED || self.reported.contains(&failure) {
            return None;
        }
        self.reported.push(failure);
        Some(failure)
    }

    pub fn enrich(&mut self, snapshot: &mut Snapshot, interval: Duration) {
        // Native counters: rates from the second sample on, and totals from
        // the first while the optional columns' counters are on.
        let native = |p: &argus_core::ProcessRow| {
            p.disk_read.is_some()
                || p.extra
                    .as_ref()
                    .is_some_and(|extra| extra.disk_read_total.is_some())
        };
        if snapshot.processes.iter().any(native) {
            self.rates = DiskRates::default();
            return;
        }
        self.poller.trigger();
        let cached = self.poller.poll_latest();
        self.last_failure = cached.and_then(|c| c.value.as_ref().err().copied().flatten());
        let frame = cached
            .filter(|c| c.received.elapsed() <= interval * 2 + TIMEOUT)
            .and_then(|c| c.value.as_deref().ok());
        if let Some(frame) = frame {
            self.rates.apply(frame, &mut snapshot.processes);
        } else {
            self.rates = DiskRates::default();
            for process in &mut snapshot.processes {
                argus_core::process::disk::fill(process, None, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::tests::PATIENCE;

    #[test]
    fn disk_policy_distinguishes_unavailable_from_idle_and_live_counters() {
        let sample = |bytes, operations| DiskSnapshot {
            sampled_at_ms: 1000,
            counters: vec![(1, argus_core::ProcessBirthMs(2), bytes, 0)],
            operations: vec![(0, operations)],
        };
        assert!(checked_sample(sample(0, 0), false).is_ok());
        assert!(matches!(
            checked_sample(sample(0, 0), true),
            Err(Some(DiskUnavailable::CountersDisabled))
        ));
        assert!(checked_sample(sample(17, 0), true).is_ok());
        assert!(checked_sample(sample(0, 1), true).is_ok());
    }

    #[test]
    fn missing_source_is_unavailable_and_worker_never_blocks_sampler() {
        assert!(DiskMonitor::disabled().snapshot().is_none());
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let mut first = true;
        let mut client = DiskClient::with_reader(move || {
            if first {
                first = false;
                entered.send(()).unwrap();
                wait_release.recv_timeout(PATIENCE).unwrap();
            }
            Err(None)
        });
        let mut snapshot = Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: Vec::new(),
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        };
        client.enrich(&mut snapshot, Duration::from_secs(1));
        wait_entered.recv_timeout(PATIENCE).unwrap();
        // This must return while the worker is still waiting for release.
        client.enrich(&mut snapshot, Duration::from_secs(1));
        release.send(()).unwrap();
    }

    fn process(pid: u32, disk: Option<u64>) -> argus_core::ProcessRow {
        argus_core::ProcessRow {
            pid,
            create_time: argus_core::ProcessBirthMs::from_raw(10),
            name: "example.exe".into(),
            disk_read: disk,
            disk_write: disk,
            gpu_dedicated: Some(0),
            gpu_shared: Some(0),
            threads: 1,
            handles: 1,
            session_id: 1,
            base_priority: 8,
            extra: Some(Box::default()),
            ..Default::default()
        }
    }

    fn snapshot(processes: Vec<argus_core::ProcessRow>) -> Snapshot {
        Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes,
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        }
    }

    /// A client whose reader blocks until `gate` is dropped, so the cache
    /// holds exactly what a test puts there.
    fn gated() -> (DiskClient, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (called, calls) = mpsc::channel();
        let (gate, wait) = mpsc::channel::<()>();
        let client = DiskClient::with_reader(move || {
            let _ = called.send(());
            let _ = wait.recv_timeout(PATIENCE);
            Err(None)
        });
        (client, calls, gate)
    }

    fn cache(client: &DiskClient, sampled_at_ms: u64, bytes: u64, age: Duration) {
        use std::time::Instant;
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            value: Ok(Arc::new(DiskSnapshot {
                sampled_at_ms,
                counters: vec![(17, argus_core::ProcessBirthMs::from_raw(10), bytes, bytes)],
                operations: vec![(bytes / 4096, bytes / 4096)],
            })),
            received: Instant::now().checked_sub(age).unwrap_or_else(Instant::now),
        });
    }

    fn fail(client: &DiskClient, failure: DiskUnavailable) {
        use std::time::Instant;
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            value: Err(Some(failure)),
            received: Instant::now(),
        });
    }

    #[test]
    fn each_failure_is_reported_once_with_no_personal_data() {
        let (mut client, _calls, gate) = gated();
        let sample = |client: &mut DiskClient| {
            let mut rows = snapshot(vec![process(17, None)]);
            client.enrich(&mut rows, Duration::from_secs(1));
            assert_eq!(rows.processes[0].disk_read, None);
            client.new_failure()
        };
        // No source at all (no service, not elevated) is no failure.
        assert_eq!(sample(&mut client), None);
        fail(&client, DiskUnavailable::ServiceEmpty);
        assert_eq!(sample(&mut client), Some(DiskUnavailable::ServiceEmpty));
        assert_eq!(sample(&mut client), None);
        let local = DiskUnavailable::Local(DiskFailure::Query(0xC000_0022_u32 as i32));
        fail(&client, local);
        assert_eq!(sample(&mut client), Some(local));
        fail(&client, DiskUnavailable::ServiceEmpty);
        assert_eq!(sample(&mut client), None);
        assert_eq!(
            local.to_string(),
            "local query: query failed (NTSTATUS 0xC0000022)"
        );
        // The service's own failure, as its reply carries it.
        let service = DiskUnavailable::Service(DiskFailure::Truncated);
        fail(&client, service);
        assert_eq!(sample(&mut client), Some(service));
        assert_eq!(
            service.to_string(),
            "privileged service query: truncated record"
        );
        // A service that keeps failing in new ways fills only a few lines.
        for code in 0..20 {
            fail(&client, DiskUnavailable::Request(code));
            sample(&mut client);
        }
        assert_eq!(client.reported.len(), MAX_REPORTED);
        drop(gate);
    }

    #[test]
    fn service_snapshots_require_one_request_pair_per_process() {
        let missing = r#"{"kind":"disk","value":{"sampled_at_ms":1,"counters":[[17,10,1,2]]}}"#;
        assert!(serde_json::from_str::<crate::Reply>(missing).is_err());
        for operations in [vec![], vec![(1, 2), (3, 4)]] {
            let frame = DiskSnapshot {
                sampled_at_ms: 1,
                counters: vec![(17, argus_core::ProcessBirthMs::from_raw(10), 1, 2)],
                operations,
            };
            assert_eq!(
                from_service(Ok(crate::Reply::Disk(Some(frame)))).unwrap_err(),
                Some(DiskUnavailable::ServiceReply)
            );
        }
    }

    #[test]
    fn service_replies_map_to_snapshots_or_reasons() {
        let failure = DiskFailure::Query(0xC000_0022_u32 as i32);
        let reply = crate::operations::execute(
            crate::Operation::DiskSnapshot {},
            &crate::operations::Context::testing(),
            1,
        );
        assert_eq!(
            from_service(Ok(reply)).unwrap_err(),
            Some(DiskUnavailable::ServiceEmpty)
        );
        assert_eq!(
            from_service(Ok(crate::Reply::DiskFailed(failure))).unwrap_err(),
            Some(DiskUnavailable::Service(failure))
        );
        assert_eq!(
            from_service(Ok(crate::Reply::Done)).unwrap_err(),
            Some(DiskUnavailable::ServiceReply)
        );
        assert_eq!(
            from_service(Err(crate::util::INCOMPATIBLE)).unwrap_err(),
            Some(DiskUnavailable::Request(crate::util::INCOMPATIBLE))
        );
        let frame = DiskSnapshot {
            sampled_at_ms: 5,
            counters: vec![(17, argus_core::ProcessBirthMs::from_raw(10), 1, 2)],
            operations: vec![(3, 4)],
        };
        let Ok(back) = from_service(Ok(crate::Reply::Disk(Some(frame)))) else {
            panic!("a snapshot is a snapshot");
        };
        assert_eq!(
            back.counters,
            [(17, argus_core::ProcessBirthMs::from_raw(10), 1, 2)]
        );
        assert_eq!(back.operations, [(3, 4)]);
    }

    #[test]
    fn native_counters_skip_the_service() {
        let (mut client, calls, gate) = gated();
        let mut rows = snapshot(vec![process(17, Some(4096)), process(18, None)]);
        client.enrich(&mut rows, Duration::from_secs(1));
        assert_eq!(rows.processes[0].disk_read, Some(4096));
        assert_eq!(rows.processes[1].disk_read, None);
        // The first native sample has totals but no rates yet.
        let mut first = process(19, None);
        first.extra.as_mut().unwrap().disk_read_total = Some(0);
        let mut rows = snapshot(vec![first]);
        client.enrich(&mut rows, Duration::from_secs(1));
        assert_eq!(
            rows.processes[0].extra.as_ref().unwrap().disk_read_total,
            Some(0)
        );
        assert!(calls.recv_timeout(Duration::from_millis(100)).is_err());
        drop(gate);
    }

    #[test]
    fn service_snapshots_become_rates_until_they_go_stale() {
        let (mut client, calls, gate) = gated();
        // Each sample is a fresh collector snapshot without native counters.
        let sample = |client: &mut DiskClient| {
            let mut rows = snapshot(vec![process(17, None)]);
            client.enrich(&mut rows, Duration::from_secs(1));
            let p = &rows.processes[0];
            let extra = p.extra.as_ref().unwrap();
            (
                p.disk_read,
                p.disk_write,
                extra.disk_read_ops,
                extra.disk_read_total,
            )
        };
        // The first snapshot is only a baseline for the rates.
        cache(&client, 1000, 0, Duration::ZERO);
        assert_eq!(sample(&mut client), (None, None, None, Some(0)));
        calls.recv_timeout(PATIENCE).unwrap();
        cache(&client, 2000, 4096, Duration::ZERO);
        assert_eq!(
            sample(&mut client),
            (Some(4096), Some(4096), Some(1), Some(4096))
        );
        // Older than two intervals plus the request timeout: not reused.
        cache(&client, 3000, 8192, Duration::from_secs(5));
        assert_eq!(sample(&mut client), (None, None, None, None));
        drop(gate);
    }
}
