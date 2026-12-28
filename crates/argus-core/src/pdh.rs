//! A thin wrapper over the Performance Data Helper (PDH) API for the counters
//! Windows publishes to every user: one query per consumer, collected once per
//! sample, with wildcard counters read back as (instance, value) pairs.

use windows::Win32::System::Performance::{
    PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PDH_RAW_COUNTER_ITEM_W, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetRawCounterArrayW, PdhOpenQueryW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::util::AlignedBuf;

// pdh.h; this scaling flag is omitted from the generated Windows bindings.
const PDH_FMT_NOCAP100: PDH_FMT = PDH_FMT(0x0000_8000);
const MIN_BUFFER_BYTES: usize = 256 * 1024;
const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
/// Spans multiple complete sample ticks across shared counters (`GPU Engine` + up
/// to three `GPU Process Memory` counters, or `SensorTracker`'s six counters) so
/// a small counter never shrinks the buffer below its sibling counter's size.
const SHRINK_WINDOW_READS: u8 = 16;

fn try_prepare_buffer(buf: &mut AlignedBuf, needed: usize) -> Option<bool> {
    if needed > MAX_BUFFER_BYTES {
        return None;
    }
    buf.try_fit_windowed(needed, MIN_BUFFER_BYTES, SHRINK_WINDOW_READS)
}

#[cfg(test)]
fn prepare_buffer(buf: &mut AlignedBuf, needed: usize) -> bool {
    try_prepare_buffer(buf, needed).unwrap_or(false)
}

pub(crate) struct Query(PDH_HQUERY);

// PDH handles are process-wide; each query is used from one thread at a time.
unsafe impl Send for Query {}

impl Query {
    pub fn open() -> Option<Self> {
        Self::try_open().ok()
    }

    pub fn try_open() -> Result<Self, u32> {
        let mut query = PDH_HQUERY::default();
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status == 0 {
            Ok(Self(query))
        } else {
            Err(status)
        }
    }

    /// Adds a counter by its English path; None if this machine lacks it.
    pub fn add(&self, path: PCWSTR) -> Option<PDH_HCOUNTER> {
        self.try_add(path).ok()
    }

    pub fn try_add(&self, path: PCWSTR) -> Result<PDH_HCOUNTER, u32> {
        let mut counter = PDH_HCOUNTER::default();
        let status = unsafe { PdhAddEnglishCounterW(self.0, path, 0, &mut counter) };
        if status == 0 {
            Ok(counter)
        } else {
            Err(status)
        }
    }

    /// Takes a new reading of every counter; false if PDH failed.
    pub fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.0) };
    }
}

/// Every instance of a wildcard counter, as (instance name, value).
#[cfg(test)]
pub(crate) fn array(counter: PDH_HCOUNTER, buf: &mut AlignedBuf) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    each(counter, buf, |name, v| out.push((name.to_string(), v)));
    out
}

/// CPU boost performance may legitimately exceed 100 percent.
#[cfg(test)]
pub(crate) fn array_uncapped(counter: PDH_HCOUNTER, buf: &mut AlignedBuf) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    each_uncapped(counter, buf, |name, v| out.push((name.to_owned(), v)));
    out
}

/// CPU boost performance may legitimately exceed 100 percent.
pub(crate) fn each_uncapped(
    counter: PDH_HCOUNTER,
    buf: &mut AlignedBuf,
    mut f: impl FnMut(&str, f64),
) {
    formatted_array(
        counter,
        buf,
        PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100.0),
        |v| v.is_some(),
        |name, value| {
            if let Some(value) = value {
                f(name, value);
            }
        },
    );
}

/// Calls `f` with every instance of a wildcard counter, without allocating per
/// instance (the name is only valid during the call).
pub(crate) fn each(counter: PDH_HCOUNTER, buf: &mut AlignedBuf, mut f: impl FnMut(&str, f64)) {
    formatted_array(
        counter,
        buf,
        PDH_FMT_DOUBLE,
        |v| v.is_some(),
        |name, value| {
            if let Some(value) = value {
                f(name, value);
            }
        },
    );
}

/// Calls `f` only for instances whose value passes `keep`, skipping UTF-16
/// instance-name scanning and decoding for filtered-out entries.
pub(crate) fn each_where(
    counter: PDH_HCOUNTER,
    buf: &mut AlignedBuf,
    mut keep: impl FnMut(f64) -> bool,
    mut f: impl FnMut(&str, f64),
) {
    formatted_array(
        counter,
        buf,
        PDH_FMT_DOUBLE,
        |value| value.is_some_and(&mut keep),
        |name, value| {
            if let Some(value) = value {
                f(name, value);
            }
        },
    );
}

/// Includes unavailable instances so consumers can distinguish missing values from zero.
pub(crate) fn each_value(
    counter: PDH_HCOUNTER,
    buf: &mut AlignedBuf,
    f: impl FnMut(&str, Option<f64>),
) -> bool {
    formatted_array(counter, buf, PDH_FMT_DOUBLE, |_| true, f)
}

/// Calls `f` with every instance's raw `FirstValue` (`None` when the counter
/// status is not valid/new), returning false if PDH did not return the array.
pub(crate) fn each_raw(
    counter: PDH_HCOUNTER,
    buf: &mut AlignedBuf,
    mut f: impl FnMut(&str, Option<i64>),
) -> bool {
    let (mut size, mut count) = (0u32, 0u32);
    let status = unsafe { PdhGetRawCounterArrayW(counter, &mut size, &mut count, None) };
    if status == 0 && size == 0 && count == 0 {
        return true;
    }
    if status != PDH_MORE_DATA || size == 0 {
        return false;
    }
    if try_prepare_buffer(buf, size as usize).is_none() {
        return false;
    }
    let items = buf.as_mut_ptr().cast::<PDH_RAW_COUNTER_ITEM_W>();
    if unsafe { PdhGetRawCounterArrayW(counter, &mut size, &mut count, Some(items)) } != 0 {
        return false;
    }
    let mut name = String::with_capacity(64);
    for i in 0..count as usize {
        let item = unsafe { &*items.add(i) };
        let value = (item.RawValue.CStatus <= 1).then_some(item.RawValue.FirstValue);
        decode_instance_name(item.szName, &mut name);
        f(&name, value);
    }
    true
}

fn decode_instance_name(wide_ptr: PWSTR, out: &mut String) {
    out.clear();
    let wide = unsafe { wide_ptr.as_wide() };
    if wide.iter().all(|&c| c < 0x80) {
        out.extend(wide.iter().map(|&c| c as u8 as char));
    } else {
        out.extend(char::decode_utf16(wide.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')));
    }
}

fn formatted_array(
    counter: PDH_HCOUNTER,
    buf: &mut AlignedBuf,
    format: PDH_FMT,
    mut keep: impl FnMut(Option<f64>) -> bool,
    mut f: impl FnMut(&str, Option<f64>),
) -> bool {
    let (mut size, mut count) = (0u32, 0u32);
    let status =
        unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None) };
    if status == 0 && size == 0 && count == 0 {
        return true;
    }
    if status != PDH_MORE_DATA || size == 0 {
        return false;
    }
    // The items are followed by the instance name strings they point into.
    if try_prepare_buffer(buf, size as usize).is_none() {
        return false;
    }
    let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    if unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items)) }
        != 0
    {
        return false;
    }
    let mut name = String::with_capacity(64);
    for i in 0..count as usize {
        let item = unsafe { &*items.add(i) };
        // 0 and 1 are valid/new data; other states retain the instance as unavailable.
        let value = if item.FmtValue.CStatus <= 1 {
            Some(unsafe { item.FmtValue.Anonymous.doubleValue })
        } else {
            None
        };
        if !keep(value) {
            continue;
        }
        decode_instance_name(item.szName, &mut name);
        f(&name, value);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{MIN_BUFFER_BYTES, SHRINK_WINDOW_READS, prepare_buffer};
    use crate::util::AlignedBuf;

    #[test]
    fn shared_buffer_never_thrashes_on_alternating_large_and_small_queries_and_reclaims_sustained_shrink()
     {
        let mut buf = AlignedBuf::with_capacity(MIN_BUFFER_BYTES);
        // Initial 512 KiB `GPU Engine` read grows the 256 KiB buffer once.
        assert!(prepare_buffer(&mut buf, 512 * 1024));
        assert_eq!(buf.len(), 512 * 1024);
        let steady_ptr = buf.as_ptr();

        // Alternating 512 KiB + 8 KiB reads (1:1 and 1:3 `GPU Engine` + 3 `GPU Process Memory`
        // counters) must perform zero reallocations across hundreds of ticks.
        let mut reallocations = 0usize;
        for _ in 0..256 {
            if prepare_buffer(&mut buf, 512 * 1024) {
                reallocations += 1;
            }
            if prepare_buffer(&mut buf, 8 * 1024) {
                reallocations += 1;
            }
        }
        for _ in 0..256 {
            for needed in [512 * 1024, 8 * 1024, 8 * 1024, 8 * 1024] {
                if prepare_buffer(&mut buf, needed) {
                    reallocations += 1;
                }
            }
        }
        assert_eq!(reallocations, 0);
        assert_eq!(buf.len(), 512 * 1024);
        assert_eq!(buf.as_ptr(), steady_ptr);

        // Genuine sustained drop to 8 KiB reclaims excess capacity back to the 256 KiB floor
        // within at most two windows (finishing any in-flight window plus one clean window).
        let mut shrunk = false;
        for _ in 0..(usize::from(SHRINK_WINDOW_READS) * 2) {
            if prepare_buffer(&mut buf, 8 * 1024) {
                assert!(!shrunk, "sustained shrink must resize only once");
                shrunk = true;
            }
        }
        assert!(
            shrunk,
            "sustained small reads must reclaim oversized buffer"
        );
        assert_eq!(buf.len(), MIN_BUFFER_BYTES);

        // Once settled at the floor, continued 8 KiB reads do zero further reallocations.
        for _ in 0..128 {
            assert!(!prepare_buffer(&mut buf, 8 * 1024));
        }
        assert_eq!(buf.len(), MIN_BUFFER_BYTES);
    }
}
