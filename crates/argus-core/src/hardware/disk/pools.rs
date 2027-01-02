//! Read-only lookup of Storage Spaces pool membership through the kernel
//! `Spaceport` driver (`\\.\Spaceport`).
//!
//! A Storage Spaces virtual disk reports its pool GUID in its device
//! descriptor, but a member disk does not. Spaceport answers membership from
//! its in-memory topology: every query below is `METHOD_BUFFERED` with
//! `FILE_ANY_ACCESS`, opens the control device with no file access rights,
//! never opens a physical disk handle and never wakes a sleeping drive, so it
//! works for standard users. Only non-primordial pools group disks.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::core::PCWSTR;

use crate::util::{AlignedBuf, OwnedHandle, wide};

// `CTL_CODE` with DeviceType `0xe7` (Spaceport), Method `METHOD_BUFFERED` (0)
// and Access `FILE_ANY_ACCESS` (0). Write/configuration codes (which use file
// read/write access) are deliberately never sent.
/// Function 0x000: `u32 count` then `count` 16-byte pool GUIDs.
const IOCTL_SPACEPORT_ENUM_POOLS: u32 = 0x00e7_0004;
/// Function 0x002: pool details, including the `IsPrimordial` flag.
const IOCTL_SPACEPORT_GET_POOL: u32 = 0x00e7_0008;
/// Function 0x101: `u32 count` then `count` 16-byte drive GUIDs of one pool.
const IOCTL_SPACEPORT_ENUM_DRIVES: u32 = 0x00e7_0404;
/// Function 0x102: compact drive information (pool GUID and device number).
const IOCTL_SPACEPORT_GET_DRIVE: u32 = 0x00e7_0408;

const ERROR_MORE_DATA: u32 = 234;
const ERROR_INVALID_DATA: u32 = 13;
const GUID_BYTES: usize = 16;
const GUID_LIST_INITIAL: usize = 0x1014;
const POOL_INFO_INITIAL: usize = 0x2000;
const POOL_INFO_MIN: usize = 0xa19;
const PRIMORDIAL_OFFSET: usize = 0xa18;
const DRIVE_INFO_INITIAL: usize = 4096;
const DRIVE_INFO_MIN: usize = 44;
const SIZE_HINT_OFFSET: usize = 4;
/// Upper bound on a single Spaceport reply so a corrupt size hint cannot
/// request an unbounded allocation.
const MAX_REPLY: usize = 0x20_0000;
const MAX_GUIDS: usize = (MAX_REPLY - 4) / GUID_BYTES;
const MAX_ATTEMPTS: usize = 3;

/// Upper bound on one synchronous Spaceport query before it is abandoned.
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);
/// `ERROR_SEM_TIMEOUT`, reported when a query timed out.
const ERROR_QUERY_TIMEOUT: u32 = 121;
/// Internal sentinel: another query is already in flight; keep the cache as is.
const QUERY_BUSY: u32 = 0xffff_fffe;
static QUERY_IN_FLIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long a successful map is reused before the next periodic refresh.
const POOL_MAP_TTL: Duration = Duration::from_secs(15);
/// How long a failed lookup waits before retrying (PnP changes bypass it).
const POOL_RETRY_DELAY: Duration = Duration::from_secs(30);

struct PoolCache {
    map: Arc<HashMap<u32, String>>,
    next_attempt: Instant,
}

impl PoolCache {
    fn due(&self, force: bool, now: Instant) -> bool {
        force || now >= self.next_attempt
    }

    /// Applies a finished query result: success refreshes the TTL, failure
    /// clears stale membership and backs off for `POOL_RETRY_DELAY`.
    fn apply(
        &mut self,
        now: Instant,
        result: Result<HashMap<u32, String>, u32>,
    ) -> Result<Arc<HashMap<u32, String>>, u32> {
        match result {
            Ok(map) => {
                self.map = Arc::new(map);
                self.next_attempt = now + POOL_MAP_TTL;
                Ok(self.map.clone())
            }
            Err(code) => {
                self.map = Arc::new(HashMap::new());
                self.next_attempt = now + POOL_RETRY_DELAY;
                Err(code)
            }
        }
    }

    /// Synchronous cache driver for tests; production runs the query outside
    /// the lock via `pool_map` and calls `due` / `apply` directly.
    #[cfg(test)]
    fn refresh(
        &mut self,
        force: bool,
        now: Instant,
        query: impl FnOnce() -> Result<HashMap<u32, String>, u32>,
    ) -> Result<Arc<HashMap<u32, String>>, u32> {
        if !self.due(force, now) {
            return Ok(self.map.clone());
        }
        self.apply(now, query())
    }
}

/// Clears the single-flight flag when a query thread exits, including on panic
/// or while a timed-out synchronous IOCTL is still blocked in the kernel.
struct InFlightGuard;
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        QUERY_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Runs `query_members` on a dedicated thread with a timeout and at most one
/// query in flight: a stalled Spaceport driver cannot block the disk sampler
/// or accumulate reader threads on repeated PnP events.
fn query_members_bounded() -> Result<HashMap<u32, String>, u32> {
    use std::sync::atomic::Ordering;
    if QUERY_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(QUERY_BUSY);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new()
        .name("argus-spaceport".into())
        .spawn(move || {
            let result = {
                let _guard = InFlightGuard;
                query_members()
            };
            let _ = tx.send(result);
        })
        .is_err()
    {
        QUERY_IN_FLIGHT.store(false, Ordering::Release);
        return Err(ERROR_INVALID_DATA);
    }
    match rx.recv_timeout(QUERY_TIMEOUT) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(ERROR_QUERY_TIMEOUT),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(ERROR_INVALID_DATA),
    }
}

fn cache() -> &'static Mutex<PoolCache> {
    static CACHE: OnceLock<Mutex<PoolCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(PoolCache {
            map: Arc::new(HashMap::new()),
            // Due immediately on the first query.
            next_attempt: Instant::now() - POOL_RETRY_DELAY,
        })
    })
}

/// Physical disk number (`DiskInfo.index`) to pool GUID for every member of
/// a non-primordial Storage Spaces pool. Refreshes after `POOL_MAP_TTL`, or
/// immediately when `force` (a PnP/topology change). Called on the coordinator
/// thread, never on the UI thread; queries run on a dedicated single-flight
/// worker without holding the cache lock, so a stalled device cannot hold the
/// lock or accumulate query threads, and an unanswered query is abandoned
/// after `QUERY_TIMEOUT` (at most one second per forced refresh).
pub(super) fn pool_map(force: bool) -> Arc<HashMap<u32, String>> {
    let cache = cache();
    {
        let state = cache.lock().unwrap_or_else(|error| error.into_inner());
        if !state.due(force, Instant::now()) {
            return state.map.clone();
        }
    }
    let now = Instant::now();
    let result = query_members_bounded();
    let mut state = cache.lock().unwrap_or_else(|error| error.into_inner());
    if result.as_ref().err() == Some(&QUERY_BUSY) {
        return state.map.clone();
    }
    match state.apply(now, result) {
        Ok(map) => map,
        Err(code) => {
            crate::diagnostics::warn("disk.pools", format!("code={code}"));
            state.map.clone()
        }
    }
}

fn log_spaceport_missing(code: u32) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::AcqRel) {
        log::info!(
            target: "argus::disk",
            "disk.pools: Spaceport device unavailable (code={code}); storage pool grouping disabled"
        );
    }
}

/// Runs `\\.\Spaceport` queries for all non-primordial pools and returns
/// physical device number to pool GUID.
fn query_members() -> Result<HashMap<u32, String>, u32> {
    let handle = match unsafe {
        CreateFileW(
            PCWSTR(wide(r"\\.\Spaceport").as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    } {
        Ok(handle) => OwnedHandle(handle),
        Err(error) => {
            let code = super::native_code(error);
            // A system without the Spaceport device has no Storage Spaces
            // pools to group: treat it as an empty map, not a retrying error.
            if matches!(code, 2 | 3) {
                log_spaceport_missing(code);
                return Ok(HashMap::new());
            }
            return Err(code);
        }
    };
    let raw = handle.0;
    let pools = call_guid_list(raw, IOCTL_SPACEPORT_ENUM_POOLS, &[])?;
    collect_members(
        pools,
        |pool| {
            call_info(
                raw,
                IOCTL_SPACEPORT_GET_POOL,
                &pool_info_input(pool),
                POOL_INFO_INITIAL,
                POOL_INFO_MIN,
            )
        },
        |pool| call_guid_list(raw, IOCTL_SPACEPORT_ENUM_DRIVES, &drive_list_input(pool)),
        |pool, drive| {
            call_info(
                raw,
                IOCTL_SPACEPORT_GET_DRIVE,
                &drive_info_input(pool, drive),
                DRIVE_INFO_INITIAL,
                DRIVE_INFO_MIN,
            )
        },
    )
}

/// Aggregates pool membership from the query callbacks. A pool or drive that
/// disappears mid-enumeration is skipped instead of discarding every other
/// pool; a total failure still returns an error so `PoolCache` clears its map
/// and backs off.
fn collect_members(
    pools: Vec<[u8; 16]>,
    mut pool_info: impl FnMut(&[u8; 16]) -> Result<Vec<u8>, u32>,
    mut drive_list: impl FnMut(&[u8; 16]) -> Result<Vec<[u8; 16]>, u32>,
    mut drive_info_query: impl FnMut(&[u8; 16], &[u8; 16]) -> Result<Vec<u8>, u32>,
) -> Result<HashMap<u32, String>, u32> {
    let mut out = HashMap::new();
    let mut last_error = None;
    let mut skipped = 0usize;
    let mut non_primordial = 0usize;
    for pool in pools {
        let pool_id = guid_string(&pool);
        let info = match pool_info(&pool) {
            Ok(info) => info,
            Err(code) => {
                last_error = Some(code);
                skipped += 1;
                continue;
            }
        };
        if is_primordial(&info) {
            continue;
        }
        non_primordial += 1;
        let drives = match drive_list(&pool) {
            Ok(drives) => drives,
            Err(code) => {
                last_error = Some(code);
                skipped += 1;
                continue;
            }
        };
        for drive in drives {
            let info = match drive_info_query(&pool, &drive) {
                Ok(info) => info,
                Err(code) => {
                    last_error = Some(code);
                    skipped += 1;
                    continue;
                }
            };
            if let Some((member_pool, device_number)) = drive_info(&info)
                && !member_pool.is_empty()
                && member_pool == pool_id
            {
                // A physical disk belongs to one real pool; keep the first
                // sighting if a malformed topology reports it twice.
                out.entry(device_number)
                    .or_insert_with(|| member_pool.clone());
            }
        }
    }
    if out.is_empty() {
        if let Some(code) = last_error {
            return Err(code);
        }
        if non_primordial > 0 {
            // No GUIDs in diagnostics: only aggregate counts. Repeated
            // warnings are rate-limited per facts by `diagnostics::warn`, so a
            // recovered-then-empty topology is reported again.
            crate::diagnostics::warn("disk.pools", format!("pools={non_primordial}; members=0"));
        }
    } else if let Some(code) = last_error {
        crate::diagnostics::warn(
            "disk.pools",
            format!("code={code}; skipped={skipped}; partial=true"),
        );
    }
    Ok(out)
}

/// Sends a query whose reply starts with `u32 count` followed by `count`
/// 16-byte GUIDs, retrying with the reported size on `ERROR_MORE_DATA`.
fn call_guid_list(handle: HANDLE, code: u32, input: &[u8]) -> Result<Vec<[u8; 16]>, u32> {
    let mut size = GUID_LIST_INITIAL;
    for attempt in 0..MAX_ATTEMPTS {
        let mut buf = AlignedBuf::with_capacity(size);
        match super::ioctl(handle, code, (!input.is_empty()).then_some(input), &mut buf) {
            Ok(returned) if (returned as usize) <= buf.len() => {
                let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr(), returned as usize) };
                return guid_list(raw).ok_or(ERROR_INVALID_DATA);
            }
            Ok(_) => return Err(ERROR_INVALID_DATA),
            Err(ERROR_MORE_DATA) if attempt + 1 < MAX_ATTEMPTS => {
                let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr(), 8.min(buf.len())) };
                let needed = list_size_hint(raw).ok_or(ERROR_INVALID_DATA)?;
                size = next_buffer_size(needed, buf.len()).ok_or(ERROR_INVALID_DATA)?;
            }
            Err(code) => return Err(code),
        }
    }
    Err(ERROR_INVALID_DATA)
}

/// Sends a query for a fixed header structure (`size hint` lives at bytes
/// 4..8 on `ERROR_MORE_DATA`), returning at least `min_size` bytes.
fn call_info(
    handle: HANDLE,
    code: u32,
    input: &[u8],
    initial: usize,
    min_size: usize,
) -> Result<Vec<u8>, u32> {
    let mut size = initial;
    for attempt in 0..MAX_ATTEMPTS {
        let mut buf = AlignedBuf::with_capacity(size);
        match super::ioctl(handle, code, Some(input), &mut buf) {
            Ok(returned) if (returned as usize) <= buf.len() && (returned as usize) >= min_size => {
                let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr(), returned as usize) };
                return Ok(raw.to_vec());
            }
            Ok(_) => return Err(ERROR_INVALID_DATA),
            Err(ERROR_MORE_DATA) if attempt + 1 < MAX_ATTEMPTS => {
                let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr(), 8.min(buf.len())) };
                let needed = u32_at(raw, SIZE_HINT_OFFSET)
                    .map(|v| v as usize)
                    .ok_or(ERROR_INVALID_DATA)?;
                size = next_buffer_size(needed, buf.len()).ok_or(ERROR_INVALID_DATA)?;
            }
            Err(code) => return Err(code),
        }
    }
    Err(ERROR_INVALID_DATA)
}

fn u32_at(raw: &[u8], offset: usize) -> Option<u32> {
    let bytes = raw.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Next IOCTL output buffer size on `ERROR_MORE_DATA`. `AlignedBuf` rounds
/// capacity up to 64 bytes, so a reported size at or below the actual capacity
/// still needs a larger buffer to make progress on the next attempt.
fn next_buffer_size(needed: usize, capacity: usize) -> Option<usize> {
    if needed > MAX_REPLY {
        return None;
    }
    let grown = needed.max(capacity.saturating_add(64));
    (grown <= MAX_REPLY && grown > capacity).then_some(grown)
}

/// Total byte length of a `u32 count` + `count` GUID list from its header.
fn list_size_hint(raw: &[u8]) -> Option<usize> {
    let count = u32_at(raw, 0)? as usize;
    (count <= MAX_GUIDS).then(|| 4 + count * GUID_BYTES)
}

/// Parses a `u32 count` + `count` 16-byte GUID list.
fn guid_list(raw: &[u8]) -> Option<Vec<[u8; 16]>> {
    let count = u32_at(raw, 0)? as usize;
    if count > MAX_GUIDS || raw.len() < 4 + count * GUID_BYTES {
        return None;
    }
    (0..count)
        .map(|i| {
            let start = 4 + i * GUID_BYTES;
            raw.get(start..start + GUID_BYTES)?.try_into().ok()
        })
        .collect()
}

fn put_u32(input: &mut [u8], offset: usize, value: u32) {
    input[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// 40-byte Spaceport pool query input: `u32 size (0x28)` and pool GUID.
fn pool_info_input(pool: &[u8; 16]) -> [u8; 40] {
    let mut input = [0u8; 40];
    put_u32(&mut input, 0, 40);
    input[4..20].copy_from_slice(pool);
    input
}

/// 64-byte Spaceport pool-drives query input: `u32 size (0x40)`, pool GUID
/// and the drive-list selector (`u16 0x101` at `0x14`, byte `1` at `0x16`).
fn drive_list_input(pool: &[u8; 16]) -> [u8; 64] {
    let mut input = [0u8; 64];
    put_u32(&mut input, 0, 64);
    input[4..20].copy_from_slice(pool);
    input[0x14..0x16].copy_from_slice(&0x101u16.to_le_bytes());
    input[0x16] = 1;
    input
}

/// 40-byte Spaceport drive-info input: `u32 size (0x28)`, pool GUID, drive
/// GUID and zero flags at `0x24..0x27` (non-zero flags request large telemetry
/// blocks that are unnecessary here).
fn drive_info_input(pool: &[u8; 16], drive: &[u8; 16]) -> [u8; 40] {
    let mut input = pool_info_input(pool);
    input[20..36].copy_from_slice(drive);
    input
}

fn is_primordial(raw: &[u8]) -> bool {
    raw.get(PRIMORDIAL_OFFSET).copied().unwrap_or(1) != 0
}

/// `(pool GUID, physical device number)` from a compact drive reply.
fn drive_info(raw: &[u8]) -> Option<(String, u32)> {
    let pool = raw.get(8..24)?;
    let device_number = u32_at(raw, 40)?;
    Some((guid_string(pool), device_number))
}

/// A GUID in the on-disk (mixed-endian) byte order, as a canonical string.
pub(super) fn guid_string(bytes: &[u8]) -> String {
    if bytes.len() < GUID_BYTES {
        return String::new();
    }
    let d1 = u32::from_le_bytes(bytes[0..4].try_into().unwrap_or_default());
    let d2 = u16::from_le_bytes(bytes[4..6].try_into().unwrap_or_default());
    let d3 = u16::from_le_bytes(bytes[6..8].try_into().unwrap_or_default());
    format!(
        "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_guid(seed: u8) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = seed.wrapping_add(i as u8);
        }
        bytes
    }

    #[test]
    fn guid_strings_use_mixed_endian_layout() {
        let bytes = [
            0x78, 0x56, 0x34, 0x12, 0xbc, 0x9a, 0x00, 0xef, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60,
            0x70, 0x80,
        ];
        assert_eq!(guid_string(&bytes), "12345678-9abc-ef00-1020-304050607080");
        assert_eq!(guid_string(&bytes[..15]), "");
        assert_eq!(guid_string(&[]), "");
    }

    #[test]
    fn guid_lists_validate_count_and_length() {
        let a = fake_guid(0x10);
        let b = fake_guid(0x80);
        let mut raw = (2u32).to_le_bytes().to_vec();
        assert!(guid_list(&raw).is_none(), "header shorter than four bytes");
        assert!(guid_list(&[]).is_none());
        raw.extend_from_slice(&a);
        raw.extend_from_slice(&b);
        assert_eq!(guid_list(&raw), Some(vec![a, b]));
        assert_eq!(
            list_size_hint(&raw[..4]),
            Some(4 + 2 * GUID_BYTES),
            "size hint only needs count"
        );
        // Extra trailing bytes are ignored; a short body is rejected.
        let mut padded = raw.clone();
        padded.extend_from_slice(&[0u8; 9]);
        assert_eq!(guid_list(&padded), Some(vec![a, b]));
        assert!(guid_list(&raw[..raw.len() - 1]).is_none());
        // A zero count list is valid with four bytes and nothing after.
        let empty = 0u32.to_le_bytes().to_vec();
        assert_eq!(guid_list(&empty), Some(Vec::new()));
        assert_eq!(list_size_hint(&empty), Some(4));
        // Absurd counts never overflow into an accepted length.
        let absurd = (u32::MAX).to_le_bytes().to_vec();
        assert!(list_size_hint(&absurd).is_none());
        assert!(guid_list(&absurd).is_none());
    }

    #[test]
    fn spaceport_inputs_and_headers_use_expected_offsets() {
        let pool = fake_guid(1);
        let drive = fake_guid(50);
        let pool_in = pool_info_input(&pool);
        assert_eq!(pool_in.len(), 40);
        assert_eq!(u32_at(&pool_in, 0), Some(40));
        assert_eq!(&pool_in[4..20], &pool);
        assert!(pool_in[20..].iter().all(|b| *b == 0));

        let list_in = drive_list_input(&pool);
        assert_eq!(list_in.len(), 64);
        assert_eq!(u32_at(&list_in, 0), Some(64));
        assert_eq!(&list_in[4..20], &pool);
        assert_eq!(&list_in[20..24], &[1, 1, 1, 0]);
        assert!(list_in[24..].iter().all(|b| *b == 0));

        let drive_in = drive_info_input(&pool, &drive);
        assert_eq!(drive_in.len(), 40);
        assert_eq!(u32_at(&drive_in, 0), Some(40));
        assert_eq!(&drive_in[4..20], &pool);
        assert_eq!(&drive_in[20..36], &drive);
        assert!(drive_in[36..].iter().all(|b| *b == 0));

        let mut pool_reply = vec![0u8; POOL_INFO_MIN];
        pool_reply[8..24].copy_from_slice(&pool);
        pool_reply[PRIMORDIAL_OFFSET] = 0;
        assert!(!is_primordial(&pool_reply));
        pool_reply[PRIMORDIAL_OFFSET] = 1;
        assert!(is_primordial(&pool_reply));
        // A truncated reply cannot be read as a real pool.
        assert!(is_primordial(&pool_reply[..POOL_INFO_MIN - 1]));

        let mut drive_reply = vec![0u8; DRIVE_INFO_MIN];
        drive_reply[8..24].copy_from_slice(&pool);
        put_u32(&mut drive_reply, 40, 0x1234);
        assert_eq!(drive_info(&drive_reply), Some((guid_string(&pool), 0x1234)));
        assert_eq!(drive_info(&drive_reply[..43]), None);
    }

    #[test]
    fn pool_cache_expires_forces_and_backs_off_failures() {
        let start = Instant::now();
        let mut cache = PoolCache {
            map: Arc::new(HashMap::new()),
            next_attempt: start - POOL_RETRY_DELAY,
        };
        let map_a = HashMap::from([(3u32, "pool-a".to_owned())]);
        let map_b = HashMap::from([(3u32, "pool-b".to_owned()), (4, "pool-b".to_owned())]);
        let mut queries = 0;
        let mut query_a = || {
            queries += 1;
            Ok(map_a.clone())
        };
        // First lookup runs; inside the TTL it is not repeated.
        assert_eq!(
            cache.refresh(false, start, &mut query_a).unwrap().as_ref(),
            &map_a
        );
        assert_eq!(
            cache
                .refresh(false, start + POOL_MAP_TTL / 2, &mut query_a)
                .unwrap()
                .as_ref(),
            &map_a
        );
        assert_eq!(queries, 1);
        // A topology change (`force`) refreshes immediately, even before TTL.
        assert_eq!(
            cache
                .refresh(true, start + Duration::from_secs(2), || Ok(map_b.clone()))
                .unwrap()
                .as_ref(),
            &map_b
        );
        // After the TTL a normal query refreshes too.
        let later = start + Duration::from_secs(2) + POOL_MAP_TTL;
        assert_eq!(
            cache
                .refresh(false, later, || Ok(map_b.clone()))
                .unwrap()
                .as_ref(),
            &map_b
        );
        // A failed lookup drops stale membership rather than keeping it,
        // backs off ordinary retries, then recovers once the delay passes.
        let failed_at = later + POOL_MAP_TTL;
        assert!(cache.refresh(false, failed_at, || Err(5u32)).is_err());
        assert!(cache.map.is_empty());
        let mut retry_queries = 0;
        let mut failing = || {
            retry_queries += 1;
            Err(5u32)
        };
        assert_eq!(
            cache
                .refresh(false, failed_at + Duration::from_secs(2), &mut failing)
                .unwrap()
                .as_ref(),
            &HashMap::new(),
            "failure backoff returns the empty map without re-querying"
        );
        assert_eq!(
            retry_queries, 0,
            "failure backoff suppresses repeat queries"
        );
        // A PnP event still bypasses the failure backoff immediately.
        assert_eq!(
            cache
                .refresh(true, failed_at + Duration::from_secs(3), || Ok(
                    map_b.clone()
                ))
                .unwrap()
                .as_ref(),
            &map_b
        );
    }

    #[test]
    fn pool_cache_force_failure_clears_map_and_retries_after_backoff() {
        let start = Instant::now();
        let mut cache = PoolCache {
            map: Arc::new(HashMap::from([(7u32, "pool-a".to_owned())])),
            next_attempt: start + POOL_MAP_TTL,
        };
        let mut queries = 0;
        assert_eq!(
            cache.refresh(true, start, || {
                queries += 1;
                Err(5u32)
            }),
            Err(5)
        );
        assert_eq!(queries, 1);
        assert!(cache.map.is_empty());
        assert_eq!(
            cache
                .refresh(false, start + Duration::from_secs(5), || {
                    queries += 1;
                    Ok(HashMap::new())
                })
                .unwrap()
                .as_ref(),
            &HashMap::new(),
            "ordinary reads stay empty during failure backoff"
        );
        assert_eq!(queries, 1);
        let recovered = HashMap::from([(7u32, "pool-b".to_owned())]);
        assert_eq!(
            cache
                .refresh(false, start + POOL_RETRY_DELAY, || {
                    queries += 1;
                    Ok(recovered.clone())
                })
                .unwrap()
                .as_ref(),
            &recovered
        );
        assert_eq!(queries, 2);
    }

    #[test]
    fn more_data_buffer_grows_beyond_aligned_capacity() {
        assert_eq!(next_buffer_size(9000, 8192), Some(9000));
        assert_eq!(
            next_buffer_size(8000, 8192),
            Some(8256),
            "a hint within aligned capacity still grows the buffer"
        );
        assert_eq!(next_buffer_size(MAX_REPLY + 1, 4096), None);
        assert_eq!(next_buffer_size(MAX_REPLY, MAX_REPLY), None);
    }

    fn pool_reply(pool: &[u8; 16], primordial: bool) -> Vec<u8> {
        let mut reply = vec![0u8; POOL_INFO_MIN];
        reply[8..24].copy_from_slice(pool);
        reply[PRIMORDIAL_OFFSET] = u8::from(primordial);
        reply
    }

    fn drive_reply(pool: &[u8; 16], device_number: u32) -> Vec<u8> {
        let mut reply = vec![0u8; DRIVE_INFO_MIN];
        reply[8..24].copy_from_slice(pool);
        put_u32(&mut reply, 40, device_number);
        reply
    }

    #[test]
    fn collect_members_tolerates_partial_failures_and_reports_total_failure() {
        let pool_a = fake_guid(1);
        let pool_b = fake_guid(2);
        let other_pool = fake_guid(3);
        let drive_a1 = fake_guid(10);
        let drive_a2 = fake_guid(11);
        let id_a = guid_string(&pool_a);

        let map = collect_members(
            vec![pool_a, pool_b],
            |pool| {
                if pool == &pool_b {
                    Err(2)
                } else {
                    Ok(pool_reply(pool, false))
                }
            },
            |_| Ok(vec![drive_a1, drive_a2]),
            |pool, drive| {
                if pool == &pool_a && drive == &drive_a1 {
                    Err(5)
                } else if pool == &pool_a {
                    Ok(drive_reply(pool, 7))
                } else {
                    Ok(drive_reply(pool, 9))
                }
            },
        )
        .expect("one healthy pool survives partial failures");
        assert_eq!(map.get(&7).map(String::as_str), Some(id_a.as_str()));
        assert_eq!(map.len(), 1);

        let primordial = collect_members(
            vec![pool_a],
            |_| Ok(pool_reply(&pool_a, true)),
            |_| panic!("no drive list for a primordial pool"),
            |_, _| panic!("no drive query for a primordial pool"),
        )
        .unwrap();
        assert!(primordial.is_empty());

        let mismatched = collect_members(
            vec![pool_a],
            |_| Ok(pool_reply(&pool_a, false)),
            |_| Ok(vec![drive_a1]),
            |_, _| Ok(drive_reply(&other_pool, 7)),
        )
        .unwrap();
        assert!(mismatched.is_empty());

        assert_eq!(
            collect_members(
                vec![pool_a],
                |_| Ok(pool_reply(&pool_a, false)),
                |_| Err(31),
                |_, _| panic!("no drive query when the list fails"),
            ),
            Err(31),
            "a total failure clears the cache and backs off"
        );
    }
}
