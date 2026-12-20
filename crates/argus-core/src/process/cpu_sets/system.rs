//! CPU Set records returned by GetSystemCpuSetInformation.

use crate::util::AlignedBuf;
use windows::Win32::System::SystemInformation::{
    CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION as Record,
};

/// (Id, group, logical processor) of every CPU Set of the system.
pub(crate) fn system_cpu_sets() -> Vec<(u32, u16, u8)> {
    let mut len = 0u32;
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &mut len, None, None) };
    if len == 0 {
        return Vec::new();
    }
    let Some(mut buf) = AlignedBuf::try_with_capacity(len as usize) else {
        return Vec::new();
    };
    let mut returned = 0;
    let ok = unsafe {
        GetSystemCpuSetInformation(
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut returned,
            None,
            None,
        )
    };
    if !ok.as_bool() || returned > len {
        return Vec::new();
    }
    parse(&buf, returned as usize).unwrap_or_default()
}

fn parse(buf: &AlignedBuf, len: usize) -> Option<Vec<(u32, u16, u8)>> {
    const HEADER: usize = std::mem::offset_of!(Record, Anonymous);
    if len > buf.len() {
        return None;
    }
    let mut sets = Vec::new();
    let mut offset = 0;
    while offset < len {
        let remaining = len - offset;
        let ptr = buf.as_ptr().wrapping_add(offset).cast::<Record>();
        if remaining < HEADER || !ptr.is_aligned() {
            return None;
        }
        // SAFETY: only the aligned header is known to fit at this point.
        let (size, kind) = unsafe {
            (
                std::ptr::addr_of!((*ptr).Size).read() as usize,
                std::ptr::addr_of!((*ptr).Type).read(),
            )
        };
        if !(HEADER..=remaining).contains(&size) {
            return None;
        }
        if kind == CpuSetInformation {
            if size < size_of::<Record>() {
                return None;
            }
            // SAFETY: a full record fits and Type selects the CpuSet arm.
            let set = unsafe { &(*ptr).Anonymous.CpuSet };
            sets.push((set.Id, set.Group, set.LogicalProcessorIndex));
        }
        offset += size;
    }
    Some(sets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_sets_reject_bad_records_instead_of_returning_a_partial_mapping() {
        let size = size_of::<Record>();
        let mut buf = AlignedBuf::with_capacity(2 * size);
        let first = buf.as_mut_ptr().cast::<Record>();
        // SAFETY: the buffer has room and alignment for both records.
        let second = unsafe { first.add(1) };
        unsafe {
            (*first).Size = size as u32;
            (*first).Type = CpuSetInformation;
            (*second).Type = CpuSetInformation;
        }
        for invalid in [0, 4, 8, size - 1, size + 1] {
            unsafe { (*second).Size = invalid as u32 };
            assert_eq!(parse(&buf, size * 2), None);
        }
        unsafe { (*second).Size = size as u32 };
        assert_eq!(parse(&buf, size + 1), None);
        assert_eq!(parse(&buf, size * 2 + 1), None);
        assert_eq!(parse(&buf, size * 2).unwrap().len(), 2);
        // Unknown records may be shorter, but the next header must be aligned.
        unsafe {
            (*first).Type.0 = 99;
            (*first).Size = (size - 1) as u32;
        }
        assert_eq!(parse(&buf, size * 2), None);
        unsafe { (*first).Size = size as u32 };
        assert_eq!(parse(&buf, size * 2).unwrap().len(), 1);
    }
}
