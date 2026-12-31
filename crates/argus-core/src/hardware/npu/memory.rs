//! Adapter-wide NPU memory. Process budgets do not measure system-wide residency.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Resident {
    pub shared: u64,
    pub total: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ReadError {
    SegmentCount,
    Unavailable,
    Overflow,
}

pub(super) fn capacity(
    shared: Option<u64>,
    local: Option<u64>,
    reserved: Option<u64>,
) -> Option<u64> {
    shared?.checked_add(local?)?.checked_add(reserved?)
}

// Partial sums would make a failed read look like memory had been released.
fn collect(
    segments: u32,
    mut read: impl FnMut(u32) -> Result<(bool, u64), ReadError>,
) -> Result<Resident, ReadError> {
    if !(1..=256).contains(&segments) {
        return Err(ReadError::SegmentCount);
    }
    let mut bytes = Resident::default();
    for index in 0..segments {
        let (aperture, resident) = read(index)?;
        bytes.total = bytes
            .total
            .checked_add(resident)
            .ok_or(ReadError::Overflow)?;
        if aperture {
            bytes.shared += resident;
        }
    }
    Ok(bytes)
}

#[cfg(windows)]
pub(super) fn resident(
    luid: windows::Win32::Foundation::LUID,
    segments: u32,
) -> Result<Resident, ReadError> {
    use crate::diagnostics::startup_native;
    use crate::hardware::gpu::{luid_key, statistics_query};
    use windows::Wdk::Graphics::Direct3D::{D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMTQueryStatistics};

    collect(segments, |index| {
        let mut q = statistics_query(D3DKMT_QUERYSTATISTICS_SEGMENT, luid);
        q.Anonymous.QuerySegment.SegmentId = index;
        let status = startup_native("npu.segment-statistics", luid_key(luid), index, || {
            unsafe { D3DKMTQueryStatistics(&raw mut q) }.0
        });
        if status < 0 {
            return Err(ReadError::Unavailable);
        }
        let info = unsafe { &q.QueryResult.SegmentInformation };
        Ok((info.Aperture != 0, info.BytesResident))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_only_and_mixed_capacities_require_all_three_sizes() {
        assert_eq!(capacity(Some(16), Some(0), Some(0)), Some(16));
        assert_eq!(capacity(Some(16), Some(4), Some(2)), Some(22));
        assert_eq!(capacity(Some(16), None, Some(0)), None);
        assert_eq!(capacity(None, Some(4), Some(2)), None);
        assert_eq!(capacity(Some(u64::MAX), Some(0), Some(1)), None);
    }

    #[test]
    fn each_segment_contributes_once_and_idle_is_a_valid_reading() {
        let segments = [(true, 8), (false, 12), (true, 2)];
        let mixed = collect(3, |i| Ok(segments[i as usize])).unwrap();
        assert_eq!(
            mixed,
            Resident {
                shared: 10,
                total: 22
            }
        );
        assert_eq!(collect(1, |_| Ok((true, 0))), Ok(Resident::default()));
        assert_eq!(
            collect(1, |_| Ok((true, 18))),
            Ok(Resident {
                shared: 18,
                total: 18
            })
        );
    }

    #[test]
    fn missing_segments_and_invalid_counts_do_not_report_partial_usage() {
        for count in [0, u32::MAX] {
            assert_eq!(
                collect(count, |_| unreachable!()),
                Err(ReadError::SegmentCount)
            );
        }
        assert_eq!(
            collect(2, |i| if i == 0 {
                Ok((true, 42))
            } else {
                Err(ReadError::Unavailable)
            }),
            Err(ReadError::Unavailable)
        );
        assert_eq!(
            collect(2, |_| Ok((true, u64::MAX))),
            Err(ReadError::Overflow)
        );
    }
}
