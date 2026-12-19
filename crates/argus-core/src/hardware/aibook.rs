//! Import the optional per-user aibook telemetry feed. No driver access,
//! commands, profile changes, or executable paths cross this boundary.
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Aibook {
    schema: u8,
    timestamp_ms: u64,
    pub rpm: [u16; 2],
    pub target_rpm: [u16; 2],
    /// EC channels in firmware order, not CPU package or GPU temperatures.
    pub celsius: [u8; 4],
    pub level: u8,
    pub mode: u8,
    pub policy: Option<String>,
}

impl Aibook {
    pub const TEMPERATURES: [&'static str; 4] = ["CPUT", "CPUS", "WLAS", "CHIS"];

    #[cfg(any(windows, test))]
    fn fresh(&self, now: u64) -> bool {
        now.checked_sub(self.timestamp_ms)
            .is_some_and(|age| age <= 7_000)
    }

    #[cfg(any(windows, test))]
    fn parse(bytes: &[u8], now: u64) -> Option<Self> {
        if bytes.len() > 1024 {
            return None;
        }
        let data: Self = serde_json::from_slice(bytes).ok()?;
        (data.schema == 1
            && data.fresh(now)
            && data.level <= 9
            && data.mode <= 3
            && data.rpm.iter().chain(&data.target_rpm).all(|&r| r <= 9000)
            && data.celsius.iter().all(|&t| t <= 125)
            && data.policy.as_ref().is_none_or(|p| {
                (1..=48).contains(&p.len())
                    && p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            }))
        .then_some(data)
    }
}

#[cfg(windows)]
pub(super) struct Reader {
    requests: SyncSender<()>,
    replies: Receiver<(Instant, Option<Aibook>)>,
    // No deadline while a single read is outstanding.
    next: Option<Instant>,
    latest: Option<Aibook>,
}

#[cfg(windows)]
impl Default for Reader {
    fn default() -> Self {
        Self::spawn(Self::read)
    }
}

#[cfg(windows)]
impl Reader {
    // Even metadata can block indefinitely on a redirected user profile.
    // Dropping the request sender stops the worker without joining it.
    fn spawn(mut read: impl FnMut() -> Option<Aibook> + Send + 'static) -> Self {
        let (requests, rx) = mpsc::sync_channel(1);
        let (tx, replies) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("argus-aibook".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let sample = read();
                    if tx.send((Instant::now(), sample)).is_err() {
                        break;
                    }
                }
            });
        Self {
            requests,
            replies,
            next: Some(Instant::now()),
            latest: None,
        }
    }

    fn now_ms() -> Option<u64> {
        Some(
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_millis() as u64,
        )
    }

    pub(super) fn sample(&mut self) -> Option<Aibook> {
        self.poll(Instant::now(), Self::now_ms()?)
    }

    fn poll(&mut self, now: Instant, now_ms: u64) -> Option<Aibook> {
        if self.next.is_none()
            && let Ok((finished, value)) = self.replies.try_recv()
        {
            self.latest = value;
            let interval = if self.latest.is_some() { 1 } else { 5 };
            self.next = Some(finished + Duration::from_secs(interval));
        }
        if self.next.is_some_and(|next| now >= next) {
            self.next = None;
            let _ = self.requests.try_send(());
        }
        if self.latest.as_ref().is_some_and(|s| !s.fresh(now_ms)) {
            self.latest = None;
        }
        self.latest.clone()
    }

    fn read() -> Option<Aibook> {
        use std::io::Read;
        let path = std::path::PathBuf::from(std::env::var_os("USERPROFILE")?)
            .join(".argus-aibook")
            .join("telemetry.json");
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::with_capacity(256);
        std::fs::File::open(path)
            .ok()?
            .take(1025)
            .read_to_end(&mut bytes)
            .ok()?;
        Aibook::parse(&bytes, Self::now_ms()?)
    }
}

#[cfg(test)]
mod tests {
    use super::Aibook;

    const DATA: &[u8] = br#"{"schema":1,"timestampMs":1000,"rpm":[0,4813],"targetRpm":[1800,4800],"celsius":[100,62,39,43],"level":8,"mode":2,"policy":null}"#;

    #[test]
    fn stopped_fan_is_a_reading_and_target_is_separate() {
        let s = Aibook::parse(DATA, 1200).unwrap();
        assert_eq!(s.rpm, [0, 4813]);
        assert_eq!(s.target_rpm, [1800, 4800]);
        assert!(Aibook::parse(DATA, 8001).is_none());
        assert!(Aibook::parse(DATA, 999).is_none());
    }

    #[test]
    fn battery_policy_and_length_limit_match_the_collector() {
        let mut data: serde_json::Value = serde_json::from_slice(DATA).unwrap();
        for policy in ["DC_H-EARtH", "AC_MaxPerf", &"x".repeat(48)] {
            data["policy"] = serde_json::json!(policy);
            let sample = Aibook::parse(&serde_json::to_vec(&data).unwrap(), 1000).unwrap();
            assert_eq!(sample.policy.as_deref(), Some(policy));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_stalled_read_does_not_block_sampling_or_extend_a_cached_reading() {
        use super::{Duration, Instant, Reader, mpsc};
        let (started, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let mut reader = Reader::spawn(move || {
            started.send(()).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(5));
            None
        });
        reader.latest = Aibook::parse(DATA, 1000);
        let now = Instant::now();
        assert!(reader.poll(now, 8000).is_some());
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(reader.poll(now, 8001).is_none());
        assert!(reader.poll(now + Duration::from_secs(6), 14001).is_none());
        drop(reader);
        release.send(()).unwrap();
    }

    #[test]
    fn broken_and_out_of_range_samples_are_missing() {
        assert!(Aibook::parse(&DATA[..30], 1200).is_none());
        assert!(Aibook::parse(&[b' '; 1025], 1200).is_none());
        let mut json: serde_json::Value = serde_json::from_slice(DATA).unwrap();
        for (key, value) in [
            ("rpm", serde_json::json!([65535, 100])),
            ("celsius", serde_json::json!([100, 255, 0, 0])),
            ("policy", serde_json::json!("invalid\ntext")),
            ("policy", serde_json::json!("AC_MaxPerf\n")),
            ("policy", serde_json::json!(123)),
            ("policy", serde_json::json!("x".repeat(49))),
            ("schema", serde_json::json!(2)),
        ] {
            let old = json[key].take();
            json[key] = value;
            assert!(Aibook::parse(&serde_json::to_vec(&json).unwrap(), 1200).is_none());
            json[key] = old;
        }
    }
}
