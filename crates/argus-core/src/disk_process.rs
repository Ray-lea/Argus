//! Per-process storage counters, separate from general file/network/device I/O.
//! Newer Windows exposes a numeric trailer in the ordinary process query;
//! older systems use SystemFullProcessInformation through the broker.

use std::mem::{offset_of, size_of};

use serde::{Deserialize, Serialize};
use windows::Wdk::System::SystemInformation::SYSTEM_INFORMATION_CLASS;
use windows::Win32::System::SystemInformation::GetTickCount64;

use crate::identity::{NtBirthTicks, ProcessBirthMs};
use crate::nt::{SystemProcessInformation, SystemThreadInformation, query_system_information};
use crate::util::AlignedBuf;

pub const MAX_PROCESSES: usize = 8192;
// SYSTEM_EXTENDED_THREAD_INFORMATION adds seven pointer-sized fields.
const THREAD_BYTES: usize = size_of::<SystemThreadInformation>() + 7 * size_of::<usize>();
const HEADER_BYTES: usize = size_of::<SystemProcessInformation>();
const DISK_BYTES: usize = 5 * size_of::<u64>();
/// Longer gaps re-establish the baseline instead of averaging over them. Past
/// the slowest background cadence (30 s), whose samples come a few to a few
/// hundred milliseconds late or early: exactly 30 s dropped about every other.
pub(crate) const MAX_INTERVAL_MS: u64 = 35_000;

/// One process instance's disk counters: bytes read and written, and the
/// read and write requests. Cumulative, or per second between two cumulative
/// readings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskCounts {
    pub read: u64,
    pub written: u64,
    /// None between two readings across a reset of the request counters.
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
    pub(crate) fn per_second_since(self, previous: Self, ms: f64) -> Option<Self> {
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

/// Whether the system is set not to count disk I/O per process: every counter
/// then stays at zero. Read once and never changed here. Only a hint, as the
/// running system may not follow a changed setting yet: counters that do move
/// are believed (`CounterGate`).
pub fn accounting_disabled() -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    static DISABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DISABLED.get_or_init(|| {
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
    })
}

/// Tells counters that are not kept from idle processes. With the accounting
/// off, zeros say nothing until any process has shown a count.
pub(crate) struct CounterGate {
    counting: bool,
}

impl CounterGate {
    pub(crate) fn new(disabled: bool) -> Self {
        Self {
            counting: !disabled,
        }
    }

    pub(crate) fn pass(&mut self, counts: Option<DiskCounts>) -> Option<DiskCounts> {
        let counts = counts?;
        let none = counts.read == 0
            && counts.written == 0
            && counts.operations.is_none_or(|(r, w)| r == 0 && w == 0);
        self.counting |= !none;
        self.counting.then_some(counts)
    }
}

pub(crate) fn standard_supported() -> bool {
    crate::nt::windows_build().is_some_and(|build| build >= 26100)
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
    /// the same order.
    pub operations: Vec<(u64, u64)>,
}

impl DiskSnapshot {
    /// The local query and the service client supply one request pair per process.
    pub(crate) fn counts(&self) -> impl Iterator<Item = ((u32, ProcessBirthMs), DiskCounts)> + '_ {
        debug_assert_eq!(self.counters.len(), self.operations.len());
        self.counters.iter().zip(&self.operations).map(
            |(&(pid, created, read, written), &(reads, writes))| {
                let counts = DiskCounts::new(read, written, reads, writes);
                ((pid, created), counts)
            },
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeros_are_unknown_while_the_accounting_is_off_until_a_counter_moves() {
        let idle = Some(DiskCounts::new(0, 0, 0, 0));
        let busy = Some(DiskCounts::new(0, 0, 0, 1));
        let mut kept = CounterGate::new(false);
        assert_eq!(kept.pass(idle), idle);
        assert_eq!(kept.pass(None), None);
        let mut off = CounterGate::new(true);
        assert_eq!(off.pass(idle), None);
        assert_eq!(off.pass(None), None);
        // The setting was changed without a restart: the counters still run.
        assert_eq!(off.pass(busy), busy);
        assert_eq!(off.pass(idle), idle);
    }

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
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use argus_fuzz::Fuzz;

    #[test]
    fn fuzz_process_disk_records() {
        let mut query = DiskQuery::default();
        let len = query_system_information(SYSTEM_INFORMATION_CLASS(148), &mut query.buf)
            .unwrap_or_default()
            .min(24 << 10);
        let mut seeds = vec![vec![0u8; 512]];
        seeds.push(unsafe { std::slice::from_raw_parts(query.buf.as_ptr(), len) }.to_vec());
        Fuzz::new("core-disk-records", seeds).run(|bytes| {
            let _ = decode(bytes);
            let word = |at: usize| {
                bytes
                    .get(at..at + 8)
                    .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
                    as usize
            };
            let _ = standard_trailer(bytes, word(0), word(8), word(16), word(24));
        });
    }
}
