//! Per-process storage counters, separate from general file/network/device I/O.
//! Newer Windows exposes a numeric trailer in the ordinary process query;
//! older systems use SystemFullProcessInformation through the broker.

use std::collections::HashMap;
use std::mem::{offset_of, size_of};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use windows::Wdk::System::SystemInformation::SYSTEM_INFORMATION_CLASS;
use windows::Win32::System::SystemInformation::{GetSystemTimePreciseAsFileTime, GetTickCount64};

use crate::identity::{NtBirthTicks, ProcessBirthMs, ticks_to_unix_ms};
use crate::nt::{SystemProcessInformation, SystemThreadInformation, query_system_information};
use crate::process::ProcessRow;
use crate::util::{AlignedBuf, filetime_ticks};

pub const MAX_PROCESSES: usize = 8192;
// SYSTEM_EXTENDED_THREAD_INFORMATION adds seven pointer-sized fields.
const THREAD_BYTES: usize = size_of::<SystemThreadInformation>() + 7 * size_of::<usize>();
const HEADER_BYTES: usize = size_of::<SystemProcessInformation>();
const DISK_BYTES: usize = 5 * size_of::<u64>();
/// Longer gaps re-establish the baseline instead of averaging over them. Past
/// the slowest background cadence (30 s), whose samples come a few to a few
/// hundred milliseconds late or early: exactly 30 s dropped about every other.
const MAX_INTERVAL_MS: u64 = 35_000;

/// One process instance's disk counters: bytes read and written, and the
/// read and write requests when the source reports them. Cumulative, or per
/// second between two cumulative readings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskCounts {
    pub read: u64,
    pub written: u64,
    /// None from a privileged service built before it reported requests.
    pub operations: Option<(u64, u64)>,
}

impl DiskCounts {
    pub(crate) const fn new(read: u64, written: u64, reads: u64, writes: u64) -> Self {
        Self {
            read,
            written,
            operations: Some((reads, writes)),
        }
    }

    /// The counts since `previous`, `ms` milliseconds earlier, per second:
    /// bytes rounded down, requests to the nearest. None across a reset of
    /// the byte counters; requests stay unknown across a reset of theirs.
    fn per_second_since(self, previous: Self, ms: f64) -> Option<Self> {
        let bytes =
            |now: u64, before: u64| Some((now.checked_sub(before)? as f64 * 1000. / ms) as u64);
        let requests = |now: u64, before: u64| {
            Some((now.checked_sub(before)? as f64 * 1000. / ms).round() as u64)
        };
        Some(Self {
            read: bytes(self.read, previous.read)?,
            written: bytes(self.written, previous.written)?,
            operations: self.operations.zip(previous.operations).and_then(
                |((reads, writes), (r, w))| Some((requests(reads, r)?, requests(writes, w)?)),
            ),
        })
    }
}

/// Per-second counts between two cumulative readings of one process
/// instance, `secs` apart. None without both readings, across a counter
/// reset or over an interval too long to trust.
pub(crate) fn interval_rates(
    previous: Option<DiskCounts>,
    current: Option<DiskCounts>,
    secs: Option<f64>,
) -> Option<DiskCounts> {
    let (before, now) = previous.zip(current)?;
    let secs = secs.filter(|s| *s > 0.0 && *s * 1000.0 <= MAX_INTERVAL_MS as f64)?;
    now.per_second_since(before, secs * 1000.)
}

/// A process's disk columns: over a valid interval its rates, and while the
/// row carries the optional columns' counters, its cumulative counts.
pub fn fill(process: &mut ProcessRow, totals: Option<DiskCounts>, rates: Option<DiskCounts>) {
    process.disk_read = rates.map(|r| r.read);
    process.disk_write = rates.map(|r| r.written);
    let Some(extra) = process.extra.as_mut() else {
        return;
    };
    let requests = rates.and_then(|r| r.operations);
    extra.disk_read_ops = requests.map(|r| r.0);
    extra.disk_write_ops = requests.map(|r| r.1);
    extra.disk_read_total = totals.map(|t| t.read);
    extra.disk_write_total = totals.map(|t| t.written);
    let requests = totals.and_then(|t| t.operations);
    extra.disk_read_ops_total = requests.map(|r| r.0);
    extra.disk_write_ops_total = requests.map(|r| r.1);
}

pub(crate) fn standard_supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        #[repr(C)]
        struct Version {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            service_pack: [u16; 128],
        }
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn RtlGetVersion(version: *mut Version) -> i32;
        }
        let mut version = Version {
            size: size_of::<Version>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        (unsafe { RtlGetVersion(&mut version) }) >= 0
            && version.major == 10
            && version.build >= 26100
    })
}

/// The Windows 11 24H2+ trailer precedes ImageName, after ordinary 80-byte
/// thread records. Require numeric space before the string, not just spare
/// allocation capacity: on older layouts that space contains the name itself.
pub(crate) fn standard_counters(
    buf: &AlignedBuf,
    returned: usize,
    process: &SystemProcessInformation,
) -> Option<DiskCounts> {
    if returned > buf.len() {
        return None;
    }
    let base = buf.as_ptr() as usize;
    let offset = (process as *const _ as usize).checked_sub(base)?;
    let length = if process.next_entry_offset == 0 {
        returned.checked_sub(offset)?
    } else {
        process.next_entry_offset as usize
    };
    let end = offset.checked_add(length)?;
    if end > returned {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(offset), length) };
    standard_trailer(
        bytes,
        base + offset,
        process.number_of_threads as usize,
        process.image_name.buffer as usize,
        process.image_name.maximum_length as usize,
    )
}

fn standard_trailer(
    record: &[u8],
    base: usize,
    threads: usize,
    name: usize,
    name_bytes: usize,
) -> Option<DiskCounts> {
    let offset =
        HEADER_BYTES.checked_add(threads.checked_mul(size_of::<SystemThreadInformation>())?)?;
    let name_offset = name.checked_sub(base)?;
    if name_offset < offset.checked_add(DISK_BYTES)?
        || name_offset.checked_add(name_bytes)? > record.len()
    {
        return None;
    }
    disk_counts(record.get(offset..offset + DISK_BYTES)?)
}

/// PROCESS_DISK_COUNTERS: bytes read and written, then read, write and
/// flush requests. Flushes are not shown.
fn disk_counts(counters: &[u8]) -> Option<DiskCounts> {
    let at = |index: usize| {
        Some(u64::from_le_bytes(
            counters.get(index * 8..index * 8 + 8)?.try_into().ok()?,
        ))
    };
    Some(DiskCounts::new(at(0)?, at(1)?, at(2)?, at(3)?))
}

/// PID, creation time (Unix ms), cumulative disk bytes read/written. No paths,
/// command lines, SIDs or other variable-length process metadata cross IPC.
pub type DiskCounter = (u32, ProcessBirthMs, u64, u64);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskSnapshot {
    /// Monotonic boot time, shared across callers and service restarts.
    pub sampled_at_ms: u64,
    pub counters: Vec<DiskCounter>,
    /// Cumulative read and write requests of each process in `counters`, in
    /// the same order. A privileged service built before it sent them leaves
    /// this empty, and the hosts of that time ignore it, so the protocol
    /// stays as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<(u64, u64)>,
}

impl DiskSnapshot {
    /// Each process instance's counts, with requests when the snapshot has
    /// them for every process.
    fn counts(&self) -> impl Iterator<Item = ((u32, ProcessBirthMs), DiskCounts)> + '_ {
        let operations = (self.operations.len() == self.counters.len()).then_some(&self.operations);
        self.counters
            .iter()
            .enumerate()
            .map(move |(i, &(pid, created, read, written))| {
                let counts = DiskCounts {
                    read,
                    written,
                    operations: operations.map(|all| all[i]),
                };
                ((pid, created), counts)
            })
    }
}

/// Why a full process information query gave no counters, in fixed words and
/// codes fit for a log. The privileged service hands it to the host, which
/// keeps the only log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiskFailure {
    /// The query failed with this NTSTATUS.
    Query(i32),
    /// The kernel reported more data than the buffer holds.
    Length,
    /// A record's offset to the next is not UTF-16 aligned.
    Misaligned,
    /// A record, its thread array or its disk counters end past the data.
    Truncated,
    /// A process ID beyond 32 bits.
    ProcessId,
    /// More than `MAX_PROCESSES` processes.
    TooMany,
}

impl std::fmt::Display for DiskFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Query(status) => write!(f, "query failed (NTSTATUS 0x{:08X})", *status as u32),
            Self::Length => f.write_str("returned length exceeds the buffer"),
            Self::Misaligned => f.write_str("misaligned record"),
            Self::Truncated => f.write_str("truncated record"),
            Self::ProcessId => f.write_str("process ID out of range"),
            Self::TooMany => f.write_str("too many processes"),
        }
    }
}

pub struct DiskQuery {
    buf: AlignedBuf,
}

impl Default for DiskQuery {
    fn default() -> Self {
        Self {
            buf: AlignedBuf::with_capacity(2 * 1024 * 1024),
        }
    }
}

impl DiskQuery {
    /// Never panics: it also runs in the privileged service.
    pub fn read(&mut self) -> Result<DiskSnapshot, DiskFailure> {
        let sampled_at_ms = unsafe { GetTickCount64() };
        let len = query_system_information(SYSTEM_INFORMATION_CLASS(148), &mut self.buf)
            .map_err(|status| DiskFailure::Query(status.0))?;
        if len > self.buf.len() {
            return Err(DiskFailure::Length);
        }
        // Only bytes returned by the kernel are inspected; each record and
        // extension is bounded again below before reading fixed numeric fields.
        let bytes = unsafe { std::slice::from_raw_parts(self.buf.as_ptr(), len) };
        let (counters, operations) = decode(bytes)?;
        if self.buf.len() > (len * 4).max(4 * 1024 * 1024) {
            self.buf.reset_to((len * 2).max(2 * 1024 * 1024));
        }
        Ok(DiskSnapshot {
            sampled_at_ms,
            counters,
            operations,
        })
    }
}

/// Each process's counters and, in the same order, its read and write requests.
type Decoded = (Vec<DiskCounter>, Vec<(u64, u64)>);

fn decode(bytes: &[u8]) -> Result<Decoded, DiskFailure> {
    use DiskFailure::Truncated;
    let u32_at =
        |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let u64_at =
        |b: &[u8], at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    let mut counters = Vec::new();
    let mut operations = Vec::new();
    let mut offset = 0;
    loop {
        let remaining = bytes.get(offset..).ok_or(Truncated)?;
        let next = u32_at(remaining, 0).ok_or(Truncated)? as usize;
        let record = if next == 0 {
            remaining
        } else {
            // Windows 10 packs the variable UTF-16 tail without padding the
            // next record to 8 bytes. Numeric fields below are read as bytes.
            if !next.is_multiple_of(2) {
                return Err(DiskFailure::Misaligned);
            }
            remaining.get(..next).ok_or(Truncated)?
        };
        let threads = u32_at(record, 4).ok_or(Truncated)? as usize;
        let extension = threads
            .checked_mul(THREAD_BYTES)
            .and_then(|bytes| HEADER_BYTES.checked_add(bytes))
            .ok_or(Truncated)?;
        let disk = extension
            .checked_add(DISK_BYTES)
            .and_then(|end| record.get(extension..end))
            .ok_or(Truncated)?;
        let pid = u64_at(
            record,
            offset_of!(SystemProcessInformation, unique_process_id),
        )
        .ok_or(Truncated)?;
        let pid = u32::try_from(pid).map_err(|_| DiskFailure::ProcessId)?;
        if pid != 0 {
            if counters.len() == MAX_PROCESSES {
                return Err(DiskFailure::TooMany);
            }
            let created = u64_at(record, offset_of!(SystemProcessInformation, create_time))
                .ok_or(Truncated)? as i64;
            let counts = disk_counts(disk).ok_or(Truncated)?;
            counters.push((
                pid,
                NtBirthTicks(created).to_birth_ms(),
                counts.read,
                counts.written,
            ));
            operations.push(counts.operations.ok_or(Truncated)?);
        }
        if next == 0 {
            return Ok((counters, operations));
        }
        offset = offset.checked_add(next).ok_or(Truncated)?;
    }
}

#[derive(Default)]
pub struct DiskRates {
    previous: Option<DiskSnapshot>,
    /// Each process instance's counts in the latest snapshot and, over a
    /// valid interval, its rates.
    values: HashMap<(u32, ProcessBirthMs), (DiskCounts, Option<DiskCounts>)>,
}

impl DiskRates {
    pub fn apply(&mut self, frame: &DiskSnapshot, processes: &mut [ProcessRow]) {
        // The tick count is system-wide, so the offset maps a snapshot's
        // clock onto the wall clock that creation times use.
        let wall_ms = ticks_to_unix_ms(filetime_ticks(unsafe { GetSystemTimePreciseAsFileTime() }));
        let offset = wall_ms - unsafe { GetTickCount64() } as i64;
        self.apply_with(frame, processes, offset);
    }

    fn apply_with(&mut self, frame: &DiskSnapshot, processes: &mut [ProcessRow], wall_offset: i64) {
        if self
            .previous
            .as_ref()
            .is_none_or(|p| p.sampled_at_ms != frame.sampled_at_ms)
        {
            self.values.clear();
            let reserve = frame.counters.len() + 32;
            if self.values.capacity() > reserve * 2 {
                self.values.shrink_to(reserve);
            }
            let interval = self.previous.as_ref().and_then(|previous| {
                let elapsed = frame.sampled_at_ms.checked_sub(previous.sampled_at_ms)?;
                (1..=MAX_INTERVAL_MS).contains(&elapsed).then(|| {
                    let old: HashMap<_, _> = previous.counts().collect();
                    // The clock is read before each query: a process missing
                    // from the previous snapshot but created after that read
                    // did all of its I/O since. Coarse ticks can only defer
                    // one to the next.
                    let taken = previous.sampled_at_ms as i64 + wall_offset;
                    (old, taken, elapsed as f64)
                })
            });
            for (key, now) in frame.counts() {
                let rates = interval.as_ref().and_then(|(old, taken, elapsed)| {
                    let before = match old.get(&key) {
                        Some(&before) => before,
                        None if key.1.raw() > *taken => DiskCounts {
                            operations: now.operations.map(|_| (0, 0)),
                            ..DiskCounts::default()
                        },
                        None => return None,
                    };
                    now.per_second_since(before, *elapsed)
                });
                self.values.insert(key, (now, rates));
            }
            self.previous = Some(frame.clone());
        }
        for process in processes {
            let value = self.values.get(&(process.pid, process.create_time));
            fill(process, value.map(|v| v.0), value.and_then(|v| v.1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_trailer_cannot_read_image_names_or_unreturned_allocation_space() {
        let offset = HEADER_BYTES + 2 * size_of::<SystemThreadInformation>();
        let mut bytes = vec![0; offset + DISK_BYTES + 24];
        for (index, value) in [4096_u64, 8192, 3, 5, 7].into_iter().enumerate() {
            let at = offset + index * 8;
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        let base = 0x1000;
        // Flushes (the fifth counter) are not shown.
        assert_eq!(
            standard_trailer(&bytes, base, 2, base + offset + DISK_BYTES, 24),
            Some(DiskCounts::new(4096, 8192, 3, 5))
        );
        assert_eq!(standard_trailer(&bytes, base, 2, base + offset, 24), None);
        assert_eq!(
            standard_trailer(
                &bytes[..offset + 20],
                base,
                2,
                base + offset + DISK_BYTES,
                24
            ),
            None
        );
        assert_eq!(standard_trailer(&bytes, base, usize::MAX, 0, 24), None);
        assert_eq!(
            standard_trailer(&bytes, base, 2, base + offset + DISK_BYTES, 1024),
            None
        );
    }

    fn record(pid: u64, threads: usize, read: u64, written: u64) -> Vec<u8> {
        let extension = HEADER_BYTES + threads * THREAD_BYTES;
        let mut bytes = vec![0; extension + DISK_BYTES];
        bytes[4..8].copy_from_slice(&(threads as u32).to_le_bytes());
        let at = offset_of!(SystemProcessInformation, unique_process_id);
        bytes[at..at + 8].copy_from_slice(&pid.to_le_bytes());
        let at = offset_of!(SystemProcessInformation, create_time);
        bytes[at..at + 8].copy_from_slice(&116_444_736_010_000_000_i64.to_le_bytes());
        // General I/O deliberately differs from disk I/O.
        let at = offset_of!(SystemProcessInformation, read_transfer_count);
        bytes[at..at + 8].copy_from_slice(&999_999_u64.to_le_bytes());
        // One request per 4 KiB, and a flush that is not read.
        for (index, value) in [read, written, read / 4096, written / 4096, 1]
            .into_iter()
            .enumerate()
        {
            let at = extension + index * 8;
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn reads_disk_extension_after_extended_threads_and_keeps_zero_counters() {
        assert_eq!(THREAD_BYTES, 136);
        assert_eq!(HEADER_BYTES, 256);
        let mut bytes = record(17, 3, 4096, 8192);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        bytes.extend(record(19, 0, 0, 0));
        let (counters, operations) = decode(&bytes).unwrap();
        assert_eq!(
            counters,
            [
                (17, ProcessBirthMs::from_raw(1000), 4096, 8192),
                (19, ProcessBirthMs::from_raw(1000), 0, 0)
            ]
        );
        assert_eq!(operations, [(1, 2), (0, 0)]);
        assert!(
            !serde_json::to_string(&DiskSnapshot {
                sampled_at_ms: 1,
                counters,
                operations,
            })
            .unwrap()
            .contains("999999")
        );
    }

    #[test]
    fn snapshots_without_requests_cross_both_ways() {
        // What a privileged service built before requests were reported sends.
        let old: DiskSnapshot =
            serde_json::from_str(r#"{"sampled_at_ms":1,"counters":[[17,10,4096,0]]}"#).unwrap();
        assert!(old.operations.is_empty());
        // What a host of that time reads from a newer service.
        #[derive(serde::Deserialize)]
        #[allow(dead_code)]
        struct Earlier {
            sampled_at_ms: u64,
            counters: Vec<DiskCounter>,
        }
        let newer = serde_json::to_string(&DiskSnapshot {
            operations: vec![(1, 0)],
            ..old
        })
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Earlier>(&newer).unwrap().counters,
            [(17, ProcessBirthMs::from_raw(10), 4096, 0)]
        );
    }

    #[test]
    fn full_records_can_follow_unpadded_utf16_tails() {
        for tail in [2, 4, 6] {
            let mut bytes = record(17, 1, 4096, 8192);
            bytes.extend(vec![0; tail]);
            let length = bytes.len() as u32;
            bytes[..4].copy_from_slice(&length.to_le_bytes());
            bytes.extend(record(19, 2, 1024, 2048));
            assert_eq!(
                decode(&bytes).unwrap(),
                (
                    vec![
                        (17, ProcessBirthMs::from_raw(1000), 4096, 8192),
                        (19, ProcessBirthMs::from_raw(1000), 1024, 2048)
                    ],
                    vec![(1, 2), (0, 0)]
                )
            );
        }
    }

    #[test]
    fn rejects_truncated_extensions_invalid_offsets_and_thread_counts() {
        use DiskFailure::*;
        let valid = record(17, 2, 4, 8);
        for length in [0, 4, HEADER_BYTES - 1, valid.len() - 1] {
            assert_eq!(decode(&valid[..length]), Err(Truncated), "{length} bytes");
        }
        for (next, failure) in [(8, Truncated), (255, Misaligned), (u32::MAX, Misaligned)] {
            let mut bytes = valid.clone();
            bytes[..4].copy_from_slice(&next.to_le_bytes());
            assert_eq!(decode(&bytes), Err(failure), "next entry at {next}");
        }
        let mut bytes = valid.clone();
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode(&bytes), Err(Truncated));
        let mut bytes = valid.clone();
        let at = offset_of!(SystemProcessInformation, unique_process_id);
        bytes[at..at + 8].copy_from_slice(&(1_u64 << 32).to_le_bytes());
        assert_eq!(decode(&bytes), Err(ProcessId));
        // One process too many.
        let one = record(17, 0, 4, 8);
        let mut bytes = Vec::new();
        for i in 0..=MAX_PROCESSES {
            let mut next = one.clone();
            if i < MAX_PROCESSES {
                next[..4].copy_from_slice(&(one.len() as u32).to_le_bytes());
            }
            bytes.extend(next);
        }
        assert_eq!(decode(&bytes), Err(TooMany));
        assert_eq!(
            decode(&bytes[one.len()..]).map(|(c, o)| (c.len(), o.len())),
            Ok((MAX_PROCESSES, MAX_PROCESSES))
        );
    }

    #[test]
    fn failures_read_as_fixed_words_and_codes() {
        assert_eq!(
            DiskFailure::Query(0xC000_0022_u32 as i32).to_string(),
            "query failed (NTSTATUS 0xC0000022)"
        );
        assert_eq!(DiskFailure::Misaligned.to_string(), "misaligned record");
    }

    #[test]
    fn standard_counters_end_the_last_record_where_the_returned_data_ends() {
        // Two records: header, one thread, the trailer, then an 8-byte name.
        let record = HEADER_BYTES + size_of::<SystemThreadInformation>() + DISK_BYTES + 8;
        let mut buf = AlignedBuf::with_capacity(2 * record + 64);
        let base = buf.as_ptr() as usize;
        let name = offset_of!(SystemProcessInformation, image_name);
        for (i, read) in [4096_u64, 8192].into_iter().enumerate() {
            let at = i * record;
            let trailer = at + HEADER_BYTES + size_of::<SystemThreadInformation>();
            let next = if i == 0 { record as u32 } else { 0 };
            let mut write = |offset: usize, value: &[u8]| unsafe {
                std::ptr::copy_nonoverlapping(
                    value.as_ptr(),
                    buf.as_mut_ptr().cast::<u8>().add(offset),
                    value.len(),
                );
            };
            write(at, &next.to_le_bytes());
            write(at + 4, &1_u32.to_le_bytes());
            write(trailer, &read.to_le_bytes());
            write(at + name + 2, &8_u16.to_le_bytes());
            write(
                at + name + 8,
                &((base + trailer + DISK_BYTES) as u64).to_le_bytes(),
            );
        }
        let info = |i: usize| unsafe {
            &*(buf.as_ptr().add(i * record) as *const SystemProcessInformation)
        };
        assert_eq!(
            standard_counters(&buf, 2 * record, info(0)),
            Some(DiskCounts::new(4096, 0, 0, 0))
        );
        assert_eq!(
            standard_counters(&buf, 2 * record, info(1)),
            Some(DiskCounts::new(8192, 0, 0, 0))
        );
        // The name would extend past the bytes the kernel returned.
        assert_eq!(standard_counters(&buf, 2 * record - 1, info(1)), None);
        assert_eq!(standard_counters(&buf, buf.len() + 8, info(0)), None);
    }

    #[test]
    fn interval_rates_need_two_readings_and_a_trustworthy_interval() {
        let bytes = |read, written| Some(DiskCounts::new(read, written, 0, 0));
        // First sample, or a process the trailer does not cover.
        assert_eq!(interval_rates(None, bytes(4096, 0), Some(1.0)), None);
        assert_eq!(interval_rates(bytes(0, 0), None, Some(1.0)), None);
        assert_eq!(interval_rates(bytes(0, 0), bytes(4096, 0), None), None);
        // A process started since the last sample counts from zero.
        assert_eq!(
            interval_rates(bytes(0, 0), bytes(4096, 8192), Some(2.0)),
            bytes(2048, 4096)
        );
        assert_eq!(
            interval_rates(bytes(4096, 8192), bytes(4096, 8192), Some(0.5)),
            bytes(0, 0)
        );
        // A counter reset, no time between readings, or too long a gap.
        assert_eq!(interval_rates(bytes(4096, 0), bytes(0, 0), Some(1.0)), None);
        assert_eq!(interval_rates(bytes(0, 0), bytes(1, 1), Some(0.0)), None);
        assert_eq!(interval_rates(bytes(0, 0), bytes(1, 1), Some(35.5)), None);
        // The 30 s background cadence, a little late.
        assert_eq!(
            interval_rates(bytes(0, 0), bytes(61, 61), Some(30.5)),
            bytes(2, 2)
        );
    }

    #[test]
    fn request_rates_round_and_stay_unknown_without_both_readings() {
        let counts = |reads, writes| DiskCounts::new(0, 0, reads, writes);
        // Bytes round down as before; requests to the nearest whole one.
        assert_eq!(
            interval_rates(
                Some(DiskCounts::new(0, 0, 10, 10)),
                Some(DiskCounts::new(4097, 0, 13, 10)),
                Some(2.0)
            ),
            Some(DiskCounts::new(2048, 0, 2, 0))
        );
        // A reset of the requests alone leaves the bytes' rates.
        assert_eq!(
            interval_rates(Some(counts(5, 5)), Some(counts(4, 6)), Some(1.0)),
            Some(DiskCounts {
                operations: None,
                ..DiskCounts::default()
            })
        );
        let unknown = DiskCounts {
            operations: None,
            ..DiskCounts::default()
        };
        assert_eq!(
            interval_rates(Some(unknown), Some(counts(4, 6)), Some(1.0)),
            Some(unknown)
        );
    }

    #[test]
    fn processes_get_totals_at_once_and_rates_after_an_interval() {
        let mut rates = DiskRates::default();
        let mut process = ProcessRow {
            pid: 17,
            create_time: ProcessBirthMs::from_raw(10),
            extra: Some(Box::default()),
            ..ProcessRow::default()
        };
        let extra = |process: &ProcessRow| process.extra.clone().unwrap();
        let frame = |ms, read, reads, operations: bool| DiskSnapshot {
            sampled_at_ms: ms,
            counters: vec![(17, ProcessBirthMs::from_raw(10), read, 0)],
            operations: if operations {
                vec![(reads, 0)]
            } else {
                Vec::new()
            },
        };
        rates.apply_with(
            &frame(1000, 4096, 1, true),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(extra(&process).disk_read_total, Some(4096));
        assert_eq!(extra(&process).disk_read_ops_total, Some(1));
        assert_eq!(extra(&process).disk_write_ops_total, Some(0));
        assert_eq!(
            (process.disk_read, extra(&process).disk_read_ops),
            (None, None)
        );
        rates.apply_with(
            &frame(2000, 12288, 3, true),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(process.disk_read, Some(8192));
        assert_eq!(extra(&process).disk_read_ops, Some(2));
        assert_eq!(extra(&process).disk_write_ops, Some(0));
        // An older service: bytes as before, requests unknown.
        rates.apply_with(
            &frame(3000, 16384, 0, false),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(process.disk_read, Some(4096));
        assert_eq!(extra(&process).disk_read_total, Some(16384));
        assert_eq!(extra(&process).disk_read_ops, None);
        assert_eq!(extra(&process).disk_read_ops_total, None);
    }

    #[test]
    fn rates_use_source_time_and_reprime_on_pid_reuse_reset_and_gaps() {
        let mut rates = DiskRates::default();
        let mut apply = |ms, created, read, written| {
            let created = ProcessBirthMs::from_raw(created);
            rates.apply_with(
                &DiskSnapshot {
                    sampled_at_ms: ms,
                    counters: vec![(17, created, read, written)],
                    operations: Vec::new(),
                },
                &mut [],
                0,
            );
            rates
                .values
                .get(&(17, created))
                .and_then(|(_, rates)| *rates)
                .map(|rates| (rates.read, rates.written))
        };
        assert_eq!(apply(1000, 10, 5000, 7000), None);
        assert_eq!(apply(3000, 10, 9000, 8000), Some((2000, 500)));
        assert_eq!(apply(3000, 10, 9000, 8000), Some((2000, 500)));
        assert_eq!(apply(4000, 11, 100, 200), None);
        assert_eq!(apply(5000, 11, 100, 200), Some((0, 0)));
        assert_eq!(apply(6000, 11, 0, 0), None);
        assert_eq!(apply(100_000, 11, 8000, 9000), None);
        assert_eq!(apply(99_000, 11, 8000, 9000), None);
    }

    #[test]
    fn processes_started_after_the_previous_snapshot_count_from_zero() {
        let mut rates = DiskRates::default();
        let frame = |ms, counters| DiskSnapshot {
            sampled_at_ms: ms,
            counters,
            operations: Vec::new(),
        };
        let rate = |rates: &DiskRates, key| {
            rates
                .values
                .get(&key)
                .and_then(|(_, rates)| *rates)
                .map(|rates| (rates.read, rates.written))
        };
        let b = ProcessBirthMs::from_raw;
        // Snapshot clock 1000 ms is wall time 5000 ms.
        rates.apply_with(&frame(1000, vec![(17, b(4000), 100, 100)]), &mut [], 4000);
        rates.apply_with(
            &frame(
                3000,
                vec![
                    (17, b(4000), 2100, 100),
                    (18, b(5500), 4096, 0),
                    (19, b(4500), 4096, 0),
                ],
            ),
            &mut [],
            4000,
        );
        assert_eq!(rate(&rates, (17, b(4000))), Some((1000, 0)));
        // Created after the previous snapshot: all of its bytes are new.
        assert_eq!(rate(&rates, (18, b(5500))), Some((2048, 0)));
        // Created before it yet missing from it: no baseline to trust.
        assert_eq!(rate(&rates, (19, b(4500))), None);
    }
}
