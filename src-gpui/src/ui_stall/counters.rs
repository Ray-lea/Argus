//! Sample on the observer, only after a dispatch has already run for
//! half a second. Do not query the UI thread from its message pump.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::{
    Foundation::{FILETIME, HANDLE, STATUS_INFO_LENGTH_MISMATCH},
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{
            GetCurrentProcess, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
        },
        WindowsProgramming::{
            QueryThreadCycleTime, SYSTEM_PROCESS_INFORMATION, SYSTEM_THREAD_INFORMATION,
        },
    },
};

pub(super) struct Thread {
    id: u32,
    handle: Option<OwnedHandle>,
}

struct ProcessSample {
    hard: u32,
    thread: Option<(u32, u32)>,
}

pub(super) struct Counters {
    at: u64,
    cycles: Option<u64>,
    cpu: Option<u64>,
    faults: Option<u32>,
    hard: Option<u32>,
    pub(super) thread: Option<(u32, u32)>,
}

impl Thread {
    pub(super) fn open(id: u32) -> Self {
        let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }.ok();
        Self {
            id,
            handle: handle.map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) }),
        }
    }

    pub(super) fn sample(&self, baseline: bool, inspect_wait: bool) -> Counters {
        // Keep soft faults from allocating the NT query buffer outside
        // the interval measured by GetProcessMemoryInfo.
        let query = || process_sample(inspect_wait.then_some(self.id));
        let initial = baseline.then(query);
        let ui = self.handle.as_ref().map(|h| HANDLE(h.as_raw_handle()));
        let at = super::now();
        let cycles = ui.and_then(|ui| {
            let mut cycles = 0;
            unsafe { QueryThreadCycleTime(ui, &mut cycles) }.ok()?;
            Some(cycles)
        });
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let faults = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut memory,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        }
        .ok()
        .map(|_| memory.PageFaultCount);
        let process = initial.unwrap_or_else(query);
        Counters {
            at,
            cycles,
            cpu: ui.and_then(cpu_time),
            faults,
            hard: process.as_ref().map(|p| p.hard),
            thread: process.and_then(|p| p.thread),
        }
    }
}

fn cpu_time(ui: HANDLE) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetThreadTimes(ui, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some(ticks(kernel) + ticks(user))
}

// GetProcessMemoryInfo includes soft faults. Read the actual HardFaultCount
// from the same NT record as argus-core/src/nt.rs, only for our own PID.
// Bound the temporary buffer and give up if the list outgrows it.
fn process_sample(ui: Option<u32>) -> Option<ProcessSample> {
    let mut bytes = 0;
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessInformation,
            std::ptr::null_mut(),
            0,
            &mut bytes,
        )
    };
    if status != STATUS_INFO_LENGTH_MISMATCH || bytes > 16 * 1024 * 1024 {
        return None;
    }
    let size = bytes + bytes / 8 + 16384;
    let words = (size as usize).div_ceil(8);
    let mut buf = Vec::<u64>::new();
    buf.try_reserve_exact(words).ok()?;
    buf.resize(words, 0);
    let base = buf.as_mut_ptr().cast::<u8>();
    unsafe { NtQuerySystemInformation(SystemProcessInformation, base.cast(), size, &mut bytes) }
        .ok()
        .ok()?;
    // SAFETY: the initialized allocation covers size bytes. Use only the
    // bytes returned by the system, including for the last process entry.
    let data = unsafe { std::slice::from_raw_parts(base, bytes.min(size) as usize) };
    read_process(data, ui)
}

fn read_process(mut data: &[u8], ui: Option<u32>) -> Option<ProcessSample> {
    let header = size_of::<SYSTEM_PROCESS_INFORMATION>();
    let pid = std::process::id() as usize;
    while data.len() >= header {
        // SAFETY: the returned byte count bounds this complete header. The
        // embedded image pointer is never followed.
        let info = unsafe {
            data.as_ptr()
                .cast::<SYSTEM_PROCESS_INFORMATION>()
                .read_unaligned()
        };
        let next = info.NextEntryOffset as usize;
        if info.UniqueProcessId.0 as usize == pid {
            let hard = u32::from_ne_bytes(info.Reserved1[8..12].try_into().ok()?);
            let thread = ui.and_then(|id| {
                let end = if next == 0 { data.len() } else { next };
                let (threads, _) = data
                    .get(header..end)?
                    .as_chunks::<{ size_of::<SYSTEM_THREAD_INFORMATION>() }>();
                threads
                    .iter()
                    .take(info.NumberOfThreads as usize)
                    .find_map(|record| {
                        // SAFETY: as_chunks bounds this record by both
                        // the returned buffer and this process's entry.
                        let thread = unsafe {
                            record
                                .as_ptr()
                                .cast::<SYSTEM_THREAD_INFORMATION>()
                                .read_unaligned()
                        };
                        (thread.ClientId.UniqueThread.0 as usize == id as usize)
                            .then_some((thread.ThreadState, thread.WaitReason))
                    })
            });
            return Some(ProcessSample { hard, thread });
        }
        if next < header {
            break;
        }
        data = data.get(next..)?;
    }
    None
}

fn available_mb() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullAvailPhys / (1024 * 1024))
}

impl Counters {
    pub(super) fn delta(&self, previous: Option<&Self>) -> String {
        let ms = previous
            .and_then(|p| self.at.checked_sub(p.at))
            .filter(|&ms| ms > 0);
        // Cycles per observed millisecond are a rate. Windows does not
        // define a conversion from thread cycles to CPU time.
        let cycles = ms.and_then(|ms| Some(self.cycles?.checked_sub(previous?.cycles?)? / ms));
        let cpu = previous.and_then(|p| Some(self.cpu?.checked_sub(p.cpu?)? / 10_000));
        let hard = previous.and_then(|p| Some(u64::from(self.hard?.wrapping_sub(p.hard?))));
        let faults = previous.and_then(|p| Some(u64::from(self.faults?.wrapping_sub(p.faults?))));
        let show = |n: Option<u64>| n.map_or_else(|| "-".into(), |n| n.to_string());
        format!(
            "cycles_ms={}; hard_faults={}; available_mb={}; cpu_ms={}; page_faults={}; sample_ms={}",
            show(cycles),
            show(hard),
            show(available_mb()),
            show(cpu),
            show(faults),
            show(ms)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Thread;
    #[test]
    fn read_observer_counters_for_the_current_thread() {
        let ui = Thread::open(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
        let sample = ui.sample(true, true);
        assert!(sample.cycles.is_some() && sample.cpu.is_some());
        assert!(sample.faults.is_some() && sample.hard.is_some());
        assert!(sample.thread.is_some());
        let end = ui.sample(false, false);
        assert!(end.thread.is_none());
        let delta = end.delta(Some(&sample));
        assert!(delta.contains("hard_faults="));
        assert!(!delta.contains("page_faults=-"));
    }

    #[test]
    fn thread_records_cannot_cross_the_process_or_buffer_boundary() {
        use super::{
            SYSTEM_PROCESS_INFORMATION as Process, SYSTEM_THREAD_INFORMATION as ThreadInfo,
        };
        let header = size_of::<Process>();
        let mut bytes = vec![0u8; header + size_of::<ThreadInfo>()];
        let put = |data: &mut [u8], offset: usize, value: u32| {
            data[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
        };
        put(
            &mut bytes,
            std::mem::offset_of!(Process, UniqueProcessId),
            std::process::id(),
        );
        put(
            &mut bytes,
            std::mem::offset_of!(Process, NumberOfThreads),
            u32::MAX,
        );
        put(
            &mut bytes,
            header + std::mem::offset_of!(ThreadInfo, ClientId.UniqueThread),
            42,
        );
        let read = |data: &[u8]| super::read_process(data, Some(42)).unwrap().thread;
        assert_eq!(read(&bytes), Some((0, 0)));
        assert_eq!(read(&bytes[..bytes.len() - 1]), None);
        for next in [1, header as u32, u32::MAX] {
            put(
                &mut bytes,
                std::mem::offset_of!(Process, NextEntryOffset),
                next,
            );
            assert_eq!(read(&bytes), None);
        }
    }
}
