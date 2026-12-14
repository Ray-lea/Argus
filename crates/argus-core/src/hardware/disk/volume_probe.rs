//! Per-drive-letter volume mapping isolated from the sampling thread.
//!
//! Opening `\\.\X:` or calling `GetDriveTypeW` / `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`
//! can block for minutes when a removable or failing storage stack stalls.
//! `VolumeMapper` detects drive-letter changes via zero-I/O `QueryDosDeviceW`
//! symlinks and probes only new, changed, or retry-due letters on isolated
//! short-lived threads, never blocking healthy disks or other drive letters.

use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::PCWSTR;

use super::{
    Backoff, DRIVE_FIXED, DRIVE_REMOVABLE, ERROR_SEM_TIMEOUT, SLOW_STALL_THRESHOLD, access,
    discovery, volume_disks,
};
use crate::util::wide;

/// Retry interval for fast non-timeout failures (e.g. empty media or virtual drives).
const FAST_RETRY_AFTER: Duration = Duration::from_secs(15);
/// Low-frequency safety refresh for settled local volumes (e.g. dynamic extent changes).
const SETTLED_REFRESH_AFTER: Duration = Duration::from_secs(300);
/// Maximum concurrent probes per drive letter when a letter is rapidly replugged
/// while an earlier probe is still hung in the storage stack.
const MAX_IN_FLIGHT_PER_LETTER: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LetterOutcome {
    /// Not a local fixed or removable disk (network, optical, etc.).
    NotLocal,
    /// Local disk volume residing on these physical disk indices.
    Disks(Vec<u32>),
    /// Opening or querying extents failed with a Win32 error code.
    Failed { stage: &'static str, code: u32 },
}

#[derive(Debug)]
pub(super) struct VolumeReply {
    pub(super) slot: usize,
    pub(super) generation: u64,
    pub(super) outcome: LetterOutcome,
    pub(super) elapsed: Duration,
    pub(super) finished_at: Instant,
}

pub(super) type LetterProber = Arc<dyn Fn(&str) -> LetterOutcome + Send + Sync>;
pub(super) type TargetScanner = Box<dyn FnMut() -> [Option<String>; 26] + Send>;

#[derive(Default)]
struct LetterSlot {
    generation: u64,
    target: Option<String>,
    /// Generation of the probe most recently dispatched for the current target.
    dispatched_gen: Option<u64>,
    in_flight: u8,
    settled: bool,
    disks: Vec<u32>,
    backoff: Backoff,
    next_retry: Option<Instant>,
    refreshed_at: Option<Instant>,
}

pub(super) fn letter_name(slot: usize) -> String {
    format!("{}:", (b'A' + slot as u8) as char)
}

/// Zero-I/O snapshot of existing drive letters and their kernel DOS targets.
pub(super) fn native_dos_targets() -> [Option<String>; 26] {
    let mask = unsafe { GetLogicalDrives() };
    std::array::from_fn(|i| {
        if mask & (1u32 << i) == 0 {
            return None;
        }
        let letter = letter_name(i);
        // If QueryDosDeviceW unexpectedly returns None for a bit present in
        // GetLogicalDrives, still represent the letter with an empty sentinel
        // so it gets probed instead of silently vanishing.
        Some(discovery::query_dos_device(&letter).unwrap_or_default())
    })
}

/// Probes a single drive letter using a query-scoped handle (never registering
/// a PnP device handle notification).
pub(super) fn probe_letter_native(letter: &str) -> LetterOutcome {
    let root = wide(&format!(r"{letter}\"));
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
        return LetterOutcome::NotLocal;
    }
    match access::read_scoped(&format!(r"\\.\{letter}"), volume_disks) {
        Ok(indices) => LetterOutcome::Disks(indices),
        Err(code) => LetterOutcome::Failed {
            stage: "extents",
            code,
        },
    }
}

pub(super) struct VolumeMapper {
    slots: [LetterSlot; 26],
    scan_targets: TargetScanner,
    probe: LetterProber,
    map: HashMap<u32, Vec<String>>,
    map_dirty: bool,
}

impl VolumeMapper {
    pub(super) fn new() -> Self {
        Self::with_backends(Box::new(native_dos_targets), Arc::new(probe_letter_native))
    }

    pub(super) fn with_backends(scan_targets: TargetScanner, probe: LetterProber) -> Self {
        Self {
            slots: std::array::from_fn(|_| LetterSlot::default()),
            scan_targets,
            probe,
            map: HashMap::new(),
            map_dirty: false,
        }
    }

    /// Reconciles drive-letter symlinks and dispatches probes for any new,
    /// changed, or retry-due letters. Returns how many new probes started.
    ///
    /// When `paused` is true (a disk has a pending PnP query-remove), no new
    /// device handles are opened.
    pub(super) fn sync<E: Send + 'static>(
        &mut self,
        now: Instant,
        paused: bool,
        pnp_changed: bool,
        sink: &Sender<E>,
        wrap: fn(VolumeReply) -> E,
    ) -> usize {
        let targets = (self.scan_targets)();
        let mut dispatched = 0;
        for (index, next_target) in targets.into_iter().enumerate() {
            let slot = &mut self.slots[index];
            match next_target {
                None => {
                    if slot.target.is_some() || !slot.disks.is_empty() {
                        slot.generation = slot.generation.wrapping_add(1);
                        slot.target = None;
                        slot.dispatched_gen = None;
                        slot.settled = false;
                        slot.disks.clear();
                        slot.backoff.reset();
                        slot.next_retry = None;
                        slot.refreshed_at = None;
                        self.map_dirty = true;
                    }
                }
                Some(target) => {
                    let target_changed = slot.target.as_ref() != Some(&target);
                    if target_changed {
                        slot.generation = slot.generation.wrapping_add(1);
                        slot.target = Some(target);
                        slot.dispatched_gen = None;
                        slot.settled = false;
                        if !slot.disks.is_empty() {
                            slot.disks.clear();
                            self.map_dirty = true;
                        }
                        slot.backoff.reset();
                        slot.next_retry = None;
                        slot.refreshed_at = None;
                    } else if pnp_changed && !slot.settled {
                        // Hotplug or media change resets failure cooldown immediately.
                        slot.backoff.reset();
                        slot.next_retry = None;
                    }
                    if paused {
                        continue;
                    }
                    let due = if !slot.settled {
                        !slot.backoff.active(now)
                            && slot.next_retry.is_none_or(|retry| now >= retry)
                    } else {
                        slot.refreshed_at.is_some_and(|at| {
                            now.saturating_duration_since(at) >= SETTLED_REFRESH_AFTER
                        })
                    };
                    let already_for_gen = slot.dispatched_gen == Some(slot.generation);
                    if due && !already_for_gen && slot.in_flight < MAX_IN_FLIGHT_PER_LETTER {
                        let generation = slot.generation;
                        let letter = letter_name(index);
                        let probe = self.probe.clone();
                        let tx = sink.clone();
                        if std::thread::Builder::new()
                            .name(format!("argus-vol-{}", (b'A' + index as u8) as char))
                            .spawn(move || {
                                let started = Instant::now();
                                let outcome = probe(&letter);
                                let finished_at = Instant::now();
                                let elapsed = finished_at.saturating_duration_since(started);
                                let _ = tx.send(wrap(VolumeReply {
                                    slot: index,
                                    generation,
                                    outcome,
                                    elapsed,
                                    finished_at,
                                }));
                            })
                            .is_ok()
                        {
                            slot.dispatched_gen = Some(generation);
                            slot.in_flight = slot.in_flight.saturating_add(1);
                            dispatched += 1;
                        }
                    }
                }
            }
        }
        dispatched
    }

    /// Applies a completed probe reply. Returns true if it belonged to a
    /// current in-flight probe (and may have updated the volume map).
    pub(super) fn apply(&mut self, reply: VolumeReply) -> bool {
        let Some(slot) = self.slots.get_mut(reply.slot) else {
            return false;
        };
        slot.in_flight = slot.in_flight.saturating_sub(1);
        let current = reply.generation == slot.generation && slot.target.is_some();
        if slot.dispatched_gen == Some(reply.generation) {
            slot.dispatched_gen = None;
        }
        let letter = letter_name(reply.slot);
        match reply.outcome {
            LetterOutcome::NotLocal => {
                if current {
                    slot.backoff.reset();
                    slot.next_retry = None;
                    slot.settled = true;
                    slot.refreshed_at = Some(reply.finished_at);
                    if !slot.disks.is_empty() {
                        slot.disks.clear();
                        self.map_dirty = true;
                    }
                }
            }
            LetterOutcome::Disks(disks) => {
                if reply.elapsed >= SLOW_STALL_THRESHOLD {
                    crate::diagnostics::warn_with_detail(
                        "disk.volume",
                        format!("volume={letter}; stage=extents"),
                        format!("; elapsed_ms={}", reply.elapsed.as_millis()),
                    );
                }
                if current {
                    slot.backoff.reset();
                    slot.next_retry = None;
                    slot.settled = true;
                    slot.refreshed_at = Some(reply.finished_at);
                    if slot.disks != disks {
                        slot.disks = disks;
                        self.map_dirty = true;
                    }
                }
            }
            LetterOutcome::Failed { stage, code } => {
                let stalled = code == ERROR_SEM_TIMEOUT || reply.elapsed >= SLOW_STALL_THRESHOLD;
                if current {
                    let cooldown =
                        slot.backoff
                            .observe(reply.finished_at, reply.elapsed, Some(code));
                    if let Some(backoff) = cooldown {
                        slot.next_retry = None;
                        crate::diagnostics::warn_with_detail(
                            "disk.volume",
                            format!(
                                "volume={letter}; stage={stage}; backoff_s={}; {}",
                                backoff.as_secs(),
                                crate::diagnostics::code(code),
                            ),
                            format!("; elapsed_ms={}", reply.elapsed.as_millis()),
                        );
                    } else {
                        slot.next_retry = Some(reply.finished_at + FAST_RETRY_AFTER);
                    }
                    slot.settled = false;
                    if !slot.disks.is_empty() {
                        slot.disks.clear();
                        self.map_dirty = true;
                    }
                } else if stalled {
                    crate::diagnostics::warn_with_detail(
                        "disk.volume",
                        format!(
                            "volume={letter}; stage={stage}; {}",
                            crate::diagnostics::code(code),
                        ),
                        format!("; elapsed_ms={}", reply.elapsed.as_millis()),
                    );
                }
            }
        }
        current
    }

    /// Number of drive letters still awaiting their initial probe result.
    pub(super) fn pending_initial(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.target.is_some() && !slot.settled && slot.dispatched_gen.is_some())
            .count()
    }

    /// Current `physical_disk_index -> sorted drive letters` map.
    pub(super) fn volumes(&mut self) -> &HashMap<u32, Vec<String>> {
        if self.map_dirty {
            self.map.clear();
            for (i, slot) in self.slots.iter().enumerate() {
                if slot.disks.is_empty() {
                    continue;
                }
                let letter = letter_name(i);
                for &disk in &slot.disks {
                    let list = self.map.entry(disk).or_default();
                    if !list.contains(&letter) {
                        list.push(letter.clone());
                    }
                }
            }
            for list in self.map.values_mut() {
                list.sort();
            }
            self.map_dirty = false;
        }
        &self.map
    }
}

static ON_DEMAND_IN_FLIGHT: [AtomicU8; 26] = [const { AtomicU8::new(0) }; 26];

struct SlotGuard(&'static AtomicU8);

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn acquire_on_demand_slot(counter: &'static AtomicU8) -> Option<SlotGuard> {
    counter
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < MAX_IN_FLIGHT_PER_LETTER).then_some(n + 1)
        })
        .ok()
        .map(|_| SlotGuard(counter))
}

/// Probes all present local drive letters concurrently within `budget`.
/// Any stalled letter is omitted rather than blocking healthy volumes or callers
/// such as `disk_details::io::query`.
pub(crate) fn volume_map_bounded(budget: Duration) -> HashMap<u32, Vec<String>> {
    let mask = unsafe { GetLogicalDrives() };
    volume_map_bounded_with(
        budget,
        mask,
        Arc::new(probe_letter_native),
        Some(&ON_DEMAND_IN_FLIGHT),
    )
}

pub(super) fn volume_map_bounded_with(
    budget: Duration,
    present_mask: u32,
    probe: LetterProber,
    limiter: Option<&'static [AtomicU8; 26]>,
) -> HashMap<u32, Vec<String>> {
    let (tx, rx) = mpsc::channel::<(usize, LetterOutcome, Duration)>();
    let mut pending = 0usize;
    for i in 0..26 {
        if present_mask & (1 << i) == 0 {
            continue;
        }
        let guard = match limiter {
            Some(counters) => match acquire_on_demand_slot(&counters[i]) {
                Some(guard) => Some(guard),
                None => continue,
            },
            None => None,
        };
        let letter = letter_name(i);
        let probe = probe.clone();
        let tx = tx.clone();
        if std::thread::Builder::new()
            .name(format!("argus-vol-{}", (b'A' + i as u8) as char))
            .spawn(move || {
                let _guard = guard;
                let started = Instant::now();
                let outcome = probe(&letter);
                let elapsed = started.elapsed();
                if let LetterOutcome::Failed { stage, code } = outcome
                    && (code == ERROR_SEM_TIMEOUT || elapsed >= SLOW_STALL_THRESHOLD)
                {
                    crate::diagnostics::warn_with_detail(
                        "disk.volume",
                        format!(
                            "volume={letter}; stage={stage}; {}",
                            crate::diagnostics::code(code),
                        ),
                        format!("; elapsed_ms={}", elapsed.as_millis()),
                    );
                }
                let _ = tx.send((i, outcome, elapsed));
            })
            .is_ok()
        {
            pending += 1;
        }
    }
    drop(tx);
    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    let deadline = Instant::now() + budget;
    while pending > 0 {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(remaining) {
            Ok((slot, outcome, _)) => {
                pending -= 1;
                if let LetterOutcome::Disks(disks) = outcome {
                    let letter = letter_name(slot);
                    for disk in disks {
                        let list = map.entry(disk).or_default();
                        if !list.contains(&letter) {
                            list.push(letter.clone());
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
    }
    if pending > 0 {
        crate::diagnostics::warn_with_detail(
            "disk.volume",
            format!("pending={pending}; omitting stalled volumes"),
            format!("; budget_ms={}", budget.as_millis()),
        );
    }
    for list in map.values_mut() {
        list.sort();
    }
    map
}
