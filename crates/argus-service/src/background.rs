//! Host-side workers. Sampling only hands off small process identities and
//! reads completed network frames; it never waits for a service round trip.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use argus_core::actions::{ActionError, CoreLimits, Priority};
use argus_core::collector::LocalNetworkState;
use argus_core::hardware::CpuInfo;
use argus_core::net_process::NetworkBytes;
use argus_core::process::ProcessRow;
use argus_core::rules::{self, ProcessRule, RuleActions, RuleEngine, RuleOutcome, RuleStats};
use argus_core::{ProcessBirthMs, Snapshot};

use crate::NetworkFrame;
use crate::poller::HostSnapshotPoller;
use crate::protocol::ApplyRuleOp;
use crate::util::Handle;

const TIMEOUT: Duration = Duration::from_secs(2);

trait Executor: Send + 'static {
    fn refresh(&mut self) -> u64;
    fn apply(
        &mut self,
        rule: &RuleActions,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<RuleOutcome, ActionError>;
}

struct ServiceExecutor {
    elevated: bool,
    pipe: &'static str,
    route: Result<Option<(u32, Arc<Handle>)>, u32>,
    /// A service process that speaks another protocol. It refuses rules
    /// without running them, so they run here while it keeps running.
    outdated: Option<u32>,
}

impl Executor for ServiceExecutor {
    fn refresh(&mut self) -> u64 {
        self.route = if self.elevated {
            Ok(None)
        } else {
            crate::service().pinned()
        };
        // Known from this executor's own refusal, or from another client's.
        if matches!(&self.route, Ok(Some((pid, _))) if self.outdated == Some(*pid) || crate::service().outdated(*pid))
        {
            self.route = Ok(None);
        }
        match &self.route {
            Ok(None) => 0,
            Err(_) => 1,
            Ok(Some((pid, _))) => u64::from(*pid) + 2,
        }
    }

    fn apply(
        &mut self,
        rule: &RuleActions,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<RuleOutcome, ActionError> {
        // The rule's count needs no more than that it failed.
        let server = self.route.as_ref().map_err(|_| ActionError::Failed)?;
        let Some((server, handle)) = server.as_ref() else {
            return apply_here(rule, pid, created);
        };
        let server = *server;
        match crate::pipe::call_pinned(
            self.pipe,
            handle,
            server,
            ApplyRuleOp {
                pid,
                create_time: created,
                actions: rule.clone(),
            },
            TIMEOUT,
        ) {
            Ok(result) => result.map(|limits| outcome(rule, limits.as_ref())),
            // Nothing ran. The next refresh reports a local executor, so the
            // engine checks every process again.
            Err(code @ (crate::util::INCOMPATIBLE | crate::util::CLIENT_MISMATCH)) => {
                self.outdated = Some(server);
                crate::service().mark_outdated(server, handle, code);
                self.route = Ok(None);
                apply_here(rule, pid, created)
            }
            Err(e) => {
                if crate::verified::should_invalidate(e) {
                    crate::service().invalidate_pid(server);
                }
                self.route = Err(e);
                argus_core::diagnostics::warn(
                    "process rule through privileged service",
                    argus_core::diagnostics::code(e),
                );
                Err(ActionError::Failed)
            }
        }
    }
}

/// What a rule came to in a process it left with `limits`.
fn outcome(rule: &RuleActions, limits: Option<&CoreLimits>) -> RuleOutcome {
    if rule.kept(limits) {
        RuleOutcome::Applied
    } else {
        RuleOutcome::Limited
    }
}

fn apply_here(
    rule: &RuleActions,
    pid: u32,
    created: ProcessBirthMs,
) -> Result<RuleOutcome, ActionError> {
    rules::apply_rule(rule, pid, created).map(|limits| outcome(rule, limits.as_ref()))
}

use argus_core::rules::RuleTarget as Target;

fn plugged_in() -> Option<bool> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

#[derive(Default)]
struct RuleControl {
    rules: Arc<Vec<ProcessRule>>,
    /// The processor the rules find their cores on, as the samples have it.
    processor: Option<Arc<CpuInfo>>,
    /// Counts the changes of the two.
    version: u64,
    pending: Option<Vec<Target>>,
    stats: HashMap<String, RuleStats>,
    stop: bool,
}

type RuleShared = Arc<(Mutex<RuleControl>, Condvar, AtomicBool)>;

pub struct RuleRunner {
    shared: RuleShared,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl RuleRunner {
    pub fn inactive() -> Self {
        Self {
            shared: RuleShared::default(),
            thread: Mutex::new(None),
        }
    }

    pub fn spawn(elevated: bool) -> Self {
        Self::with_executor(ServiceExecutor {
            elevated,
            pipe: crate::PIPE_NAME,
            route: Ok(None),
            outdated: None,
        })
    }

    fn with_executor(mut executor: impl Executor) -> Self {
        let shared: RuleShared = Arc::default();
        let state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("argus-rules".into())
            .spawn(move || {
                let mut engine = RuleEngine::default();
                let mut targets = Vec::new();
                let mut version = u64::MAX;
                let mut previous_executor = None;
                let mut power = None;
                let mut watch_power = false;
                loop {
                    let (rules, processor, current) = {
                        let mut control = state.0.lock().unwrap();
                        while !control.stop
                            && control.pending.is_none()
                            && control.version == version
                        {
                            if watch_power
                                || engine.launch_pending()
                                || engine.verification_pending()
                            {
                                let (guard, timeout) = state
                                    .1
                                    .wait_timeout(control, Duration::from_secs(1))
                                    .unwrap();
                                control = guard;
                                if timeout.timed_out() {
                                    break;
                                }
                            } else {
                                control = state.1.wait(control).unwrap();
                            }
                        }
                        if control.stop {
                            drop(control);
                            engine.restore(argus_core::actions::temporary_cores);
                            return;
                        }
                        if let Some(pending) = control.pending.take() {
                            targets = pending;
                        }
                        (
                            control.rules.clone(),
                            control.processor.clone(),
                            control.version,
                        )
                    };
                    if current != version {
                        watch_power = rules.iter().any(|r| {
                            r.enabled
                                && (r.schedule.power != rules::RulePower::Normal
                                    || r.schedule.plugged_in.is_some()
                                    || r.schedule.battery.is_some())
                        });
                        engine.set_rules((*rules).clone(), processor.as_deref());
                        engine.reset_executor();
                        version = current;
                    }
                    if rules.iter().any(ProcessRule::is_active) {
                        let identity = executor.refresh();
                        if previous_executor != Some(identity) {
                            engine.reset_executor();
                            previous_executor = Some(identity);
                        }
                    }
                    if watch_power {
                        power = plugged_in().or(power)
                    }
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as i64;
                    engine.apply_snapshot(
                        &targets,
                        now,
                        power,
                        |rule, pid, created| {
                            let stale = {
                                let control = state.0.lock().unwrap();
                                control.stop || control.version != current
                            };
                            if stale {
                                return Err(ActionError::NotFound);
                            }
                            executor.apply(rule, pid, created)
                        },
                        |pid, created, change| {
                            let control = state.0.lock().unwrap();
                            if control.stop || control.version != current {
                                return Err(ActionError::NotFound);
                            }
                            drop(control);
                            argus_core::actions::temporary_cores(pid, created, change)
                        },
                    );
                    engine.verify_due(now, argus_core::actions::observe_rule);
                    let mut control = state.0.lock().unwrap();
                    if control.version == current {
                        control.stats = engine.stats();
                    }
                }
            })
            .expect("spawn rule worker");
        Self {
            shared,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn set_rules(&self, rules: Vec<ProcessRule>) {
        let has_active = rules.iter().any(ProcessRule::is_active);
        let mut control = self.shared.0.lock().unwrap();
        self.shared.2.store(has_active, Ordering::Release);
        control.rules = Arc::new(rules);
        control.version += 1;
        control.stats.clear();
        if !has_active {
            control.pending = None;
        }
        self.shared.1.notify_one();
    }

    pub fn stats(&self) -> HashMap<String, RuleStats> {
        self.shared.0.lock().unwrap().stats.clone()
    }

    pub fn observe(&self, processes: &[ProcessRow], processor: &CpuInfo) {
        if !self.shared.2.load(Ordering::Acquire) {
            return;
        }
        self.know(processor);
        let own = std::process::id();
        let session = processes
            .iter()
            .find(|p| p.pid == own)
            .map(|p| p.session_id);
        self.submit(
            processes
                .iter()
                .filter(|p| p.create_time.is_known())
                .map(|p| Target {
                    pid: p.pid,
                    created: p.create_time,
                    name: p.name.clone(),
                    path: p.path.clone(),
                    observed: rules::PowerValues {
                        priority: match p.base_priority {
                            4 => Some(Priority::Idle),
                            6 => Some(Priority::BelowNormal),
                            8 => Some(Priority::Normal),
                            10 => Some(Priority::AboveNormal),
                            13 => Some(Priority::High),
                            24 => Some(Priority::Realtime),
                            _ => None,
                        },
                        efficiency: Some(p.efficiency),
                        io_priority: p.io_priority.filter(|v| v.settable()),
                        memory_priority: p.memory_priority,
                    },
                    eligible: p.pid > 4
                        && p.pid != own
                        && !p.windows_process
                        && !p.windows_core
                        && p.path.is_some()
                        && p.session_id != 0
                        && Some(p.session_id) == session,
                })
                .collect(),
        );
    }

    /// Takes up the processor with the first sample, and again should its
    /// cores change (virtual machines can be given more while they run).
    fn know(&self, processor: &CpuInfo) {
        let mut control = self.shared.0.lock().unwrap();
        let known = control.processor.as_ref().is_some_and(|known| {
            known.threads == processor.threads && known.name == processor.name
        });
        if !known {
            control.processor = Some(Arc::new(processor.clone()));
            control.version += 1;
        }
    }

    fn submit(&self, targets: Vec<Target>) {
        let mut control = self.shared.0.lock().unwrap();
        // A slow service cannot accumulate a queue of obsolete samples.
        control.pending = Some(targets);
        self.shared.1.notify_one();
    }
}

impl RuleRunner {
    /// Hosts can outlive the window. Wait for temporary limits to be
    /// restored before the application exits, even when a Host is retained.
    pub fn shutdown(&self) {
        self.shared.2.store(false, Ordering::Release);
        {
            let mut control = self.shared.0.lock().unwrap();
            control.stop = true;
            self.shared.1.notify_one();
        }
        if let Some(thread) = self.thread.lock().unwrap().take() {
            let _ = thread.join();
        }
    }
}

impl Drop for RuleRunner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Default)]
struct Rates {
    previous: Option<Arc<NetworkFrame>>,
    identities: HashMap<u32, ProcessBirthMs>,
    values: HashMap<u32, (ProcessBirthMs, NetworkBytes)>,
    old_scratch: HashMap<u32, (u64, NetworkBytes)>,
    current_scratch: HashMap<u32, ProcessBirthMs>,
}

impl Rates {
    fn publish_memory(&self) {
        use argus_core::diagnostics::memory::{self, Estimate};
        if let Some(frame) = &self.previous {
            memory::NET_FRAME.publish(Estimate::vector(&frame.counters));
            memory::NET_IDS.publish(Estimate::map(&self.identities));
            memory::NET_RATES.publish(Estimate::map(&self.values));
            memory::NET_OLD.publish(Estimate::map(&self.old_scratch));
            memory::NET_CURRENT.publish(Estimate::map(&self.current_scratch));
        } else {
            for gauge in [
                &memory::NET_FRAME,
                &memory::NET_IDS,
                &memory::NET_RATES,
                &memory::NET_OLD,
                &memory::NET_CURRENT,
            ] {
                gauge.clear();
            }
        }
    }

    fn apply(&mut self, frame: Arc<NetworkFrame>, processes: &mut [ProcessRow]) {
        let same_epoch = self
            .previous
            .as_ref()
            .filter(|p| p.epoch == frame.epoch && p.elapsed_us <= frame.elapsed_us);
        let advance = same_epoch.is_none_or(|p| {
            argus_core::net_process::rate_window_ready(Duration::from_micros(
                frame.elapsed_us - p.elapsed_us,
            ))
        });
        if same_epoch.is_none() {
            self.values.clear();
        }
        if let Some(previous) = same_epoch
            && advance
        {
            self.old_scratch.clear();
            let old_reserve = previous.counters.len() + 32;
            if self.old_scratch.capacity() > old_reserve * 2 {
                self.old_scratch.shrink_to(old_reserve);
            }
            self.old_scratch
                .extend(previous.counts().map(|c| (c.pid, (c.generation, c.bytes))));
            self.current_scratch.clear();
            let proc_reserve = processes.len() + 32;
            if self.current_scratch.capacity() > proc_reserve * 2 {
                self.current_scratch.shrink_to(proc_reserve);
            }
            self.current_scratch
                .extend(processes.iter().map(|p| (p.pid, p.create_time)));
            let elapsed = frame.elapsed_us - previous.elapsed_us;
            let prev_vals = self.values.len();
            self.values.clear();
            let val_reserve = prev_vals + 32;
            if self.values.capacity() > val_reserve * 2 {
                self.values.shrink_to(val_reserve);
            }
            for counter in frame.counts() {
                let pid = counter.pid;
                let Some(&created) = self
                    .current_scratch
                    .get(&pid)
                    .filter(|&&c| self.identities.get(&pid) == Some(&c))
                else {
                    continue;
                };
                let baseline = match self.old_scratch.get(&pid) {
                    Some(&(generation, bytes)) if generation == counter.generation => bytes,
                    _ if counter.first_us > previous.elapsed_us => NetworkBytes::default(),
                    _ => continue,
                };
                let Some(moved) = counter.bytes.checked_sub(baseline) else {
                    continue;
                };
                self.values
                    .insert(pid, (created, moved.per_second(u128::from(elapsed))));
            }
        }
        // An older service counts loopback traffic with the rest.
        let split = frame.splits_loopback();
        for p in processes.iter_mut() {
            let rate = self
                .values
                .get(&p.pid)
                .filter(|(created, _)| *created == p.create_time)
                .map_or_else(NetworkBytes::default, |(_, rate)| *rate);
            p.net_sent = rate.sent;
            p.net_received = rate.received;
            p.net_loopback_sent = split.then_some(rate.loopback_sent);
            p.net_loopback_received = split.then_some(rate.loopback_received);
        }
        if advance {
            self.identities.clear();
            let proc_reserve = processes.len() + 32;
            if self.identities.capacity() > proc_reserve * 2 {
                self.identities.shrink_to(proc_reserve);
            }
            self.identities
                .extend(processes.iter().map(|p| (p.pid, p.create_time)));
            self.previous = Some(frame);
        }
    }
}

pub struct NetworkClient {
    poller: HostSnapshotPoller<Option<Arc<NetworkFrame>>>,
    rates: Rates,
    startup: NetworkStartup,
}

enum NetworkStartup {
    Pending,
    Empty(Instant),
    Unavailable,
    Done,
}

impl NetworkStartup {
    // A cold service may still be starting on the first empty reply. Reusing
    // that reply on a fast tick must not count as another completed request.
    fn empty_reply(&mut self, received: Instant) {
        match self {
            Self::Pending => *self = Self::Empty(received),
            Self::Empty(first) if received > *first => *self = Self::Unavailable,
            _ => {}
        }
    }
}

impl NetworkClient {
    pub fn spawn() -> Self {
        let mut diagnostics = crate::pipe::Probe::default();
        Self::with_reader(move || {
            let (pid, frame) = crate::util::stage(
                "network snapshot request",
                crate::service().call_with_pid(
                    crate::PIPE_NAME,
                    crate::protocol::NetworkSnapshotOp,
                    TIMEOUT,
                ),
            )
            .ok()??;
            if frame.is_none() {
                diagnostics.collect(pid);
            }
            frame
        })
    }

    fn with_reader(mut read: impl FnMut() -> Option<NetworkFrame> + Send + 'static) -> Self {
        Self {
            poller: HostSnapshotPoller::spawn_triggered("argus-network-client", move || {
                read().map(Arc::new)
            }),
            rates: Rates::default(),
            startup: NetworkStartup::Pending,
        }
    }

    /// After the first send, give the service the rest of this interval to
    /// prepare the baseline, but only if the local attempt failed.
    pub fn local_decided(&self, state: LocalNetworkState) {
        if !matches!(
            state,
            LocalNetworkState::Starting | LocalNetworkState::Running | LocalNetworkState::Unknown
        ) {
            self.poller.trigger();
        }
    }

    /// Called only by the sampler; this never performs IPC or waits for it.
    pub fn enrich(&mut self, snapshot: &mut Snapshot, interval: Duration) {
        if snapshot.local_network == LocalNetworkState::Starting {
            return;
        }
        if snapshot.process_network {
            self.startup = NetworkStartup::Done;
            self.rates = Rates::default();
            self.rates.publish_memory();
            return;
        }
        let reply = self
            .poller
            .poll_latest()
            .filter(|cached| cached.received.elapsed() <= interval * 2 + TIMEOUT)
            .cloned();
        self.poller.trigger();
        if let Some(frame) = reply.as_ref().and_then(|cached| cached.value.as_ref()) {
            self.startup = NetworkStartup::Done;
            self.rates.apply(frame.clone(), &mut snapshot.processes);
            snapshot.process_network = true;
        } else {
            if let Some(cached) = reply {
                self.startup.empty_reply(cached.received);
            }
            self.rates = Rates::default();
        }
        self.rates.publish_memory();
    }

    /// Report an unsuccessful fallback once, after the service has answered.
    pub fn take_startup_failure(&mut self) -> bool {
        if matches!(self.startup, NetworkStartup::Unavailable) {
            self.startup = NetworkStartup::Done;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::tests::PATIENCE;
    use argus_core::actions::Priority;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc;

    fn rule(id: &str, priority: Priority) -> ProcessRule {
        ProcessRule {
            id: id.into(),
            name: "example.exe".into(),
            enabled: true,
            priority: Some(priority),
            ..Default::default()
        }
    }

    fn target(pid: u32) -> Target {
        Target {
            pid,
            created: ProcessBirthMs::from_raw(10),
            name: "EXAMPLE.EXE".into(),
            ..Default::default()
        }
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !condition() {
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn rules_run_here_while_the_service_is_outdated() {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let name = crate::pipe_server::tests::name();
        // Refuses the rule's request; a second one would find no listener and
        // fail.
        let server = crate::pipe_server::tests::idle_server(&name, crate::PROTOCOL - 1, 1);
        let service = std::process::id();
        let handle = Arc::new(Handle(
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, service) }.unwrap(),
        ));
        let mut executor = ServiceExecutor {
            elevated: false,
            pipe: Box::leak(name.into_boxed_str()),
            route: Ok(Some((service, handle))),
            outdated: None,
        };
        // No action: applying it here changes nothing, and succeeds.
        let rule = RuleActions::default();
        executor
            .apply(&rule, service, ProcessBirthMs::KERNEL_BOOT)
            .unwrap();
        assert_eq!(server.join().unwrap(), ["ApplyRule"]);
        assert!(executor.route.as_ref().unwrap().is_none());
        assert_eq!(executor.outdated, Some(service));
        executor
            .apply(&rule, service, ProcessBirthMs::KERNEL_BOOT)
            .unwrap();
    }

    struct FakeExecutor {
        backend: Arc<AtomicU64>,
        calls: mpsc::Sender<(RuleActions, u32)>,
        gate: Option<mpsc::Receiver<()>>,
    }
    impl Executor for FakeExecutor {
        fn refresh(&mut self) -> u64 {
            self.backend.load(Ordering::Relaxed)
        }
        fn apply(
            &mut self,
            rule: &RuleActions,
            pid: u32,
            _: ProcessBirthMs,
        ) -> Result<RuleOutcome, ActionError> {
            self.calls.send((rule.clone(), pid)).unwrap();
            if let Some(gate) = self.gate.take() {
                gate.recv_timeout(PATIENCE).unwrap();
            }
            if self.backend.load(Ordering::Relaxed) == 0 {
                Err(ActionError::AccessDenied)
            } else {
                Ok(RuleOutcome::Applied)
            }
        }
    }

    /// The priority asked for, and of which process.
    fn asked(calls: &mpsc::Receiver<(RuleActions, u32)>) -> (Option<Priority>, u32) {
        let (rule, pid) = calls.recv_timeout(PATIENCE).unwrap();
        (rule.priority, pid)
    }

    #[test]
    fn slow_rule_never_locks_settings_and_obsolete_samples_are_replaced() {
        let (tx, calls) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let runner = Arc::new(RuleRunner::with_executor(FakeExecutor {
            backend: Arc::new(AtomicU64::new(1)),
            calls: tx,
            gate: Some(gate),
        }));
        runner.set_rules(vec![rule("old", Priority::Idle)]);
        runner.submit(vec![target(101), target(102)]);
        assert_eq!(asked(&calls), (Some(Priority::Idle), 101));
        let (done, changed) = mpsc::channel();
        let setter = {
            let runner = runner.clone();
            std::thread::spawn(move || {
                runner.submit(vec![target(203)]);
                runner.submit(vec![target(204)]);
                runner.set_rules(vec![rule("new", Priority::High)]);
                assert!(runner.stats().is_empty());
                done.send(()).unwrap();
            })
        };
        // Before the call in flight gives up on its gate and ends.
        let responsive = changed.recv_timeout(PATIENCE / 2).is_ok();
        release.send(()).unwrap();
        assert!(responsive, "settings waited for an in-flight service call");
        setter.join().unwrap();
        assert_eq!(asked(&calls), (Some(Priority::High), 204));
        wait_for(|| runner.stats().get("new").is_some_and(|s| s.applied == 1));
        assert!(calls.try_recv().is_err());
        assert!(!runner.stats().contains_key("old"));
    }

    #[test]
    fn rules_run_once_and_retry_when_the_service_backend_changes() {
        let (tx, calls) = mpsc::channel();
        let backend = Arc::new(AtomicU64::new(0));
        let runner = RuleRunner::with_executor(FakeExecutor {
            backend: backend.clone(),
            calls: tx,
            gate: None,
        });
        runner.set_rules(vec![rule("one", Priority::Idle)]);
        runner.submit(vec![target(101)]);
        calls.recv_timeout(PATIENCE).unwrap();
        wait_for(|| runner.stats().get("one").is_some_and(|s| s.denied == 1));
        runner.submit(vec![target(101)]);
        // A backend change rechecks the same live instance, replacing the old
        // permission-denied count instead of counting it twice.
        backend.store(2, Ordering::Relaxed);
        runner.submit(vec![target(101)]);
        calls.recv_timeout(PATIENCE).unwrap();
        wait_for(|| {
            runner
                .stats()
                .get("one")
                .is_some_and(|s| s.applied == 1 && s.denied == 0)
        });
        runner.submit(vec![target(101)]);
        assert!(calls.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn cores_are_looked_up_on_the_processor_of_the_samples() {
        use argus_core::hardware::CpuThread;
        use argus_core::rules::{CoreChoice, RuleCores};
        let (tx, calls) = mpsc::channel();
        let runner = RuleRunner::with_executor(FakeExecutor {
            backend: Arc::new(AtomicU64::new(1)),
            calls: tx,
            gate: None,
        });
        let cpu = |logical: u8| {
            let mut cpu = CpuInfo::default();
            cpu.threads = (0..logical)
                .map(|processor| CpuThread {
                    processor,
                    core: processor.into(),
                    efficient: processor > 1,
                    ..Default::default()
                })
                .collect();
            cpu
        };
        runner.set_rules(vec![ProcessRule {
            priority: None,
            cores: Some(RuleCores {
                affinity: false,
                choice: CoreChoice::Efficient,
            }),
            ..rule("one", Priority::Idle)
        }]);
        let asked = || {
            let (rule, _) = calls.recv_timeout(PATIENCE).unwrap();
            let sets = rule.cores.unwrap().sets.unwrap();
            sets.iter().map(|(_, number)| number).collect::<Vec<_>>()
        };
        let processes = [process(101, 10)];
        runner.observe(&processes, &cpu(4));
        assert_eq!(asked(), [2, 3]);
        // The same processor again changes nothing; one with more cores does.
        runner.observe(&processes, &cpu(4));
        assert!(calls.recv_timeout(Duration::from_millis(50)).is_err());
        runner.observe(&processes, &cpu(5));
        assert_eq!(asked(), [2, 3, 4]);
    }

    fn process(pid: u32, created: i64) -> ProcessRow {
        ProcessRow {
            pid,
            create_time: ProcessBirthMs::from_raw(created),
            name: "example.exe".into(),
            gpu_dedicated: Some(0),
            gpu_shared: Some(0),
            threads: 1,
            handles: 1,
            session_id: 1,
            base_priority: 8,
            ..Default::default()
        }
    }

    fn frame(epoch: &str, seconds: u64, bytes: u64) -> Arc<NetworkFrame> {
        Arc::new(NetworkFrame {
            epoch: epoch.into(),
            elapsed_us: seconds * 1_000_000,
            counters: vec![(42, 1, 1, bytes, bytes * 2)],
            loopback: vec![],
        })
    }

    #[test]
    fn loopback_rates_are_separate_and_unknown_from_an_older_service() {
        let frame = |seconds: u64, loopback: bool| {
            Arc::new(NetworkFrame {
                epoch: "a".into(),
                elapsed_us: seconds * 1_000_000,
                counters: vec![(42, 1, 1, seconds * 100, seconds * 200)],
                loopback: if loopback {
                    vec![(seconds * 3000, seconds * 4000)]
                } else {
                    vec![]
                },
            })
        };
        for (loopback, expected) in [(true, (Some(3000), Some(4000))), (false, (None, None))] {
            let mut rates = Rates::default();
            // The other process moves nothing, which is a reading too.
            let mut processes = vec![process(42, 10), process(43, 10)];
            rates.apply(frame(1, loopback), &mut processes);
            assert_eq!(processes[0].net_loopback_sent, loopback.then_some(0));
            rates.apply(frame(2, loopback), &mut processes);
            let row = &processes[0];
            assert_eq!((row.net_sent, row.net_received), (100, 200));
            assert_eq!((row.net_loopback_sent, row.net_loopback_received), expected);
            assert_eq!(processes[1].net_loopback_received, loopback.then_some(0));
        }
    }

    #[test]
    fn rates_use_source_time_and_prime_after_restarts_or_pid_reuse() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        rates.apply(frame("a", 1, 5000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 2, 6000), &mut processes);
        assert_eq!(
            (processes[0].net_sent, processes[0].net_received),
            (1000, 2000)
        );
        // A fast UI refresh must neither count the same bytes twice nor flash 0.
        rates.apply(frame("a", 2, 6000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        // Hidden windows sample every five seconds.
        rates.apply(frame("a", 7, 11000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        processes[0].create_time = ProcessBirthMs::from_raw(20);
        rates.apply(frame("a", 7, 11000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 8, 90000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 9, 91000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        rates.apply(frame("b", 1, 900000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("b", 2, 901000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
    }

    #[test]
    fn half_second_samples_compute_distinct_rates_and_clear_when_idle() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        for tick in 0..10 {
            rates.apply(
                Arc::new(NetworkFrame {
                    epoch: "half-second".into(),
                    elapsed_us: 1_000_000 + tick * 500_000,
                    counters: vec![(42, 1, 1, tick * tick * 250, tick * tick * 500)],
                    loopback: vec![],
                }),
                &mut processes,
            );
            if tick >= 1 {
                assert_eq!(
                    (processes[0].net_sent, processes[0].net_received),
                    ((2 * tick - 1) * 500, (2 * tick - 1) * 1000),
                    "tick {tick}"
                );
            }
        }
        for tick in 10..14 {
            rates.apply(
                Arc::new(NetworkFrame {
                    epoch: "half-second".into(),
                    elapsed_us: 1_000_000 + tick * 500_000,
                    counters: vec![(42, 1, 1, 20250, 40500)],
                    loopback: vec![],
                }),
                &mut processes,
            );
            assert_eq!((processes[0].net_sent, processes[0].net_received), (0, 0));
        }
    }

    #[test]
    fn fast_network_frames_tolerate_clock_jitter_and_clear_on_new_epoch() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        let sample = |epoch: &str, us, bytes| {
            Arc::new(NetworkFrame {
                epoch: epoch.into(),
                elapsed_us: us,
                counters: vec![(42, 1, 0, bytes, bytes * 2)],
                loopback: vec![],
            })
        };
        rates.apply(sample("a", 1_000_000, 0), &mut processes);
        rates.apply(sample("a", 1_500_000, 500_000), &mut processes);
        rates.apply(sample("a", 1_999_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 1_999_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 2_200_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 2_500_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(sample("b", 10, 0), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
    }

    #[test]
    fn newly_active_process_counters_start_from_zero() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        rates.apply(
            Arc::new(NetworkFrame {
                epoch: "a".into(),
                elapsed_us: 1_000_000,
                counters: vec![],
                loopback: vec![],
            }),
            &mut processes,
        );
        rates.apply(
            Arc::new(NetworkFrame {
                epoch: "a".into(),
                elapsed_us: 2_000_000,
                counters: vec![(42, 1, 2_000_000, 1000, 2000)],
                loopback: vec![],
            }),
            &mut processes,
        );
        assert_eq!(
            (processes[0].net_sent, processes[0].net_received),
            (1000, 2000)
        );
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            seq: 1,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![process(42, 10)],
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: LocalNetworkState::Unknown,
        }
    }

    #[test]
    fn pending_local_network_does_not_acquire_a_service_lease() {
        let (tx, rx) = mpsc::channel();
        let mut client = NetworkClient::with_reader(move || {
            tx.send(()).unwrap();
            None
        });
        let mut s = snapshot();
        s.local_network = LocalNetworkState::Starting;
        client.enrich(&mut s, Duration::from_secs(1));
        assert!(!s.process_network);
        s.process_network = true;
        client.enrich(&mut s, Duration::from_secs(1));
        assert!(s.process_network);
        assert!(matches!(client.startup, NetworkStartup::Pending));
        s.local_network = LocalNetworkState::Running;
        client.local_decided(s.local_network);
        s.process_network = true;
        client.enrich(&mut s, Duration::from_secs(1));
        // Dropping joins the reader and drains any queued trigger.
        drop(client);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));

        let (tx, rx) = mpsc::channel();
        let client = NetworkClient::with_reader(move || {
            tx.send(()).unwrap();
            None
        });
        s.local_network = LocalNetworkState::AccessDenied;
        client.local_decided(s.local_network);
        rx.recv_timeout(PATIENCE).unwrap();
    }

    #[test]
    fn local_recovery_stops_renewing_the_service_lease() {
        let (tx, rx) = mpsc::channel();
        let mut client = NetworkClient::with_reader(move || {
            tx.send(()).unwrap();
            Some((*frame("a", 1, 5000)).clone())
        });
        let mut s = snapshot();
        s.local_network = LocalNetworkState::Stopped;
        client.enrich(&mut s, PATIENCE);
        rx.recv_timeout(PATIENCE).unwrap();
        wait_for(|| client.poller.cache().lock().unwrap().is_some());
        s.process_network = false;
        client.enrich(&mut s, PATIENCE);
        assert!(s.process_network);
        rx.recv_timeout(PATIENCE).unwrap();
        s.local_network = LocalNetworkState::Running;
        client.enrich(&mut s, Duration::from_secs(1));
        assert!(client.rates.previous.is_none());
        drop(client);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn startup_failure_waits_for_distinct_completed_empty_replies() {
        for has_frame in [false, true] {
            let mut client = NetworkClient::with_reader(|| None);
            // Hold the shared cache so enrich sees only the supplied replies.
            let cache = client.poller.cache().clone();
            let _guard = cache.lock().unwrap();
            let now = Instant::now();
            let mut sample = |seconds, value| {
                *client.poller.last_mut() = Some(crate::poller::CachedSnapshot {
                    value,
                    received: now - Duration::from_secs(seconds),
                });
                let mut s = snapshot();
                s.local_network = LocalNetworkState::AccessDenied;
                client.enrich(&mut s, Duration::from_secs(1));
                (s.process_network, client.take_startup_failure())
            };
            assert_eq!(sample(2, None), (false, false));
            assert_eq!(sample(2, None), (false, false));
            let reply = has_frame.then(|| frame("a", 1, 5000));
            assert_eq!(sample(1, reply), (has_frame, !has_frame));
            assert_eq!(sample(0, None), (false, false));
        }
    }

    #[test]
    fn network_reads_do_not_block_sampling_and_stale_frames_are_hidden() {
        let (started, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut gate = Some(gate);
        let available = Arc::new(AtomicBool::new(true));
        let flag = available.clone();
        let mut client = NetworkClient::with_reader(move || {
            if let Some(gate) = gate.take() {
                started.send(()).unwrap();
                gate.recv_timeout(PATIENCE).unwrap();
            }
            flag.load(Ordering::Relaxed)
                .then(|| (*frame("a", 1, 5000)).clone())
        });
        client.enrich(&mut snapshot(), PATIENCE);
        entered.recv_timeout(PATIENCE).unwrap();
        // The read ends only once released below: sampling never waits for it.
        for _ in 0..100 {
            client.enrich(&mut snapshot(), PATIENCE);
            assert!(!client.take_startup_failure());
        }
        release.send(()).unwrap();
        wait_for(|| {
            client
                .poller
                .cache()
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|c| c.value.is_some())
        });
        let mut s = snapshot();
        client.enrich(&mut s, PATIENCE);
        assert!(s.process_network);
        assert!(matches!(client.startup, NetworkStartup::Done));
        available.store(false, Ordering::Relaxed);
        client.enrich(&mut snapshot(), PATIENCE);
        wait_for(|| {
            client
                .poller
                .cache()
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|c| c.value.is_none())
        });
        // A concurrent cache write may make try_lock retain the previous frame
        // for one sample. Wait for the sampler to observe the completed read.
        wait_for(|| {
            let mut s = snapshot();
            client.enrich(&mut s, PATIENCE);
            !s.process_network
        });
        // A wedged server also expires without waiting for its I/O timeout.
        let stale = crate::poller::CachedSnapshot {
            value: Some(frame("a", 1, 50)),
            received: Instant::now() - Duration::from_secs(20),
        };
        *client.poller.last_mut() = Some(stale.clone());
        let cache = client.poller.cache().clone();
        let mut guard = cache.lock().unwrap();
        *guard = Some(stale);
        let mut s = snapshot();
        client.enrich(&mut s, Duration::from_secs(5));
        assert!(!s.process_network);
        drop(guard);
    }
}
