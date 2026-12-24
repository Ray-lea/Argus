//! Cached public IPv4 address, fetched over HTTPS on a short-lived worker thread.
//!
//! The desktop monitor's IP address reading matches Rainmeter's `illustro\Network`
//! widget, which queries `https://checkip.amazonaws.com/`. Sampling only reads the
//! cached string and never waits on the network; the address itself is kept in
//! memory only and is never written to logs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

/// How often a known public address is refreshed, and how soon a failed or
/// not-yet-answered lookup is retried.
const REFRESH_OK: Duration = Duration::from_secs(15 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Longest answer read from the endpoint (an IPv4 text is at most 15 bytes).
const MAX_BODY: usize = 64;

pub(crate) struct PublicIpTracker {
    value: Arc<Mutex<Option<String>>>,
    in_flight: Arc<AtomicBool>,
    last_attempt: Option<Instant>,
    fetch: fn() -> Option<String>,
}

impl Default for PublicIpTracker {
    fn default() -> Self {
        Self {
            value: Arc::new(Mutex::new(None)),
            in_flight: Arc::new(AtomicBool::new(false)),
            last_attempt: None,
            fetch: fetch_public_ipv4,
        }
    }
}

impl PublicIpTracker {
    /// The latest known public IPv4, starting a detached refresh when due.
    /// When `enabled` is false no lookup is started and nothing is returned;
    /// tests pass `enabled = true` only with a `fetch` override.
    pub fn poll(&mut self, enabled: bool) -> Option<String> {
        if !enabled {
            return None;
        }
        let has_value = lock(&self.value).is_some();
        let due = self
            .last_attempt
            .is_none_or(|at| at.elapsed() >= if has_value { REFRESH_OK } else { RETRY_AFTER });
        if due
            && self
                .in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            self.last_attempt = Some(Instant::now());
            let value = Arc::clone(&self.value);
            let in_flight = Arc::clone(&self.in_flight);
            let fetch = self.fetch;
            let spawned = std::thread::Builder::new()
                .name("argus-public-ip".into())
                .spawn(move || {
                    if let Some(ip) = fetch()
                        && let Ok(mut slot) = value.lock()
                    {
                        *slot = Some(ip);
                    }
                    in_flight.store(false, Ordering::Release);
                });
            if spawned.is_err() {
                self.in_flight.store(false, Ordering::Release);
            }
        }
        lock(&self.value).clone()
    }
}

fn lock(slot: &Arc<Mutex<Option<String>>>) -> MutexGuard<'_, Option<String>> {
    slot.lock().unwrap_or_else(|err| err.into_inner())
}

/// A strict IPv4 literal, ignoring surrounding whitespace (HTTP bodies end
/// in CRLF); HTML or error text never parses.
fn parse_public_ipv4(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    let ip: std::net::Ipv4Addr = text.parse().ok()?;
    (text.len() <= 15).then(|| ip.to_string())
}

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

unsafe fn open_session() -> Option<Handle> {
    unsafe {
        // Automatic proxy follows the user's Windows proxy settings; fall back
        // to default proxy where automatic discovery is unavailable.
        for access in [
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        ] {
            let raw = WinHttpOpen(w!("Argus"), access, PCWSTR::null(), PCWSTR::null(), 0);
            if !raw.is_null() {
                return Some(Handle(raw));
            }
        }
        None
    }
}

fn fetch_public_ipv4() -> Option<String> {
    unsafe {
        let session = open_session()?;
        let _ = WinHttpSetTimeouts(session.0, 4_000, 4_000, 4_000, 4_000);
        let connect = Handle(WinHttpConnect(
            session.0,
            w!("checkip.amazonaws.com"),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if connect.0.is_null() {
            return None;
        }
        let request = Handle(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            w!("/"),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return None;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .ok()?;
        if status != 200 {
            return None;
        }
        let mut buf = [0_u8; MAX_BODY];
        let mut read = 0_u32;
        WinHttpReadData(
            request.0,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            buf.len() as u32,
            &mut read,
        )
        .ok()?;
        parse_public_ipv4(&buf[..read.min(buf.len() as u32) as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clean_ipv4_literal_is_accepted() {
        assert_eq!(
            parse_public_ipv4(b"203.0.113.7\r\n").as_deref(),
            Some("203.0.113.7")
        );
        assert_eq!(
            parse_public_ipv4(b"  198.51.100.9  ").as_deref(),
            Some("198.51.100.9")
        );
        assert_eq!(parse_public_ipv4(b""), None);
        assert_eq!(parse_public_ipv4(b"<html>203.0.113.7</html>"), None);
        assert_eq!(parse_public_ipv4(b"2001:db8::1"), None);
        assert_eq!(parse_public_ipv4(b"203.0.113.7\nextra"), None);
    }

    #[test]
    fn tracker_polls_in_the_background_without_blocking_or_duplicating() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn fake_fetch() -> Option<String> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Some("203.0.113.42".into())
        }
        let mut tracker = PublicIpTracker {
            fetch: fake_fetch,
            ..Default::default()
        };
        assert_eq!(tracker.poll(false), None);
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);

        let first = tracker.poll(true);
        assert!(first.is_none() || first.as_deref() == Some("203.0.113.42"));
        for _ in 0..100 {
            if tracker.poll(true).as_deref() == Some("203.0.113.42") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(tracker.poll(true).as_deref(), Some("203.0.113.42"));
        assert_eq!(tracker.poll(false), None);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }
}
