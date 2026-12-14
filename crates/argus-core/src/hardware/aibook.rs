//! Import the optional per-user aibook telemetry feed. No driver access,
//! commands, profile changes, or executable paths cross this boundary.
use serde::{Deserialize, Serialize};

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

    pub fn mode_name(&self) -> &'static str {
        match self.mode {
            0 => "Balance",
            1 => "Performance",
            2 => "Geek",
            3 => "Quiet",
            _ => "—",
        }
    }

    #[cfg(any(windows, test))]
    fn parse(bytes: &[u8], now: u64) -> Option<Self> {
        if bytes.len() > 1024 {
            return None;
        }
        let data: Self = serde_json::from_slice(bytes).ok()?;
        (data.schema == 1
            && now.checked_sub(data.timestamp_ms)? <= 7_000
            && data.level <= 9
            && data.mode <= 3
            && data.rpm.iter().chain(&data.target_rpm).all(|&r| r <= 9000)
            && data.celsius.iter().all(|&t| t <= 125)
            && data.policy.as_ref().is_none_or(|p| {
                (1..=48).contains(&p.len())
                    && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }))
        .then_some(data)
    }
}

#[cfg(windows)]
#[derive(Default)]
pub(super) struct Reader {
    next: Option<std::time::Instant>,
    latest: Option<Aibook>,
}

#[cfg(windows)]
impl Reader {
    pub(super) fn sample(&mut self) -> Option<Aibook> {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        if self.next.is_none_or(|next| now >= next) {
            self.latest = Self::read();
            self.next = Some(now + Duration::from_secs(if self.latest.is_some() { 1 } else { 5 }));
        }
        self.latest.clone()
    }

    fn read() -> Option<Aibook> {
        use std::io::Read;
        use std::time::SystemTime;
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
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?;
        Aibook::parse(&bytes, now.as_millis() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn broken_and_out_of_range_samples_are_missing() {
        assert!(Aibook::parse(&DATA[..30], 1200).is_none());
        assert!(Aibook::parse(&[b' '; 1025], 1200).is_none());
        let mut json: serde_json::Value = serde_json::from_slice(DATA).unwrap();
        for (key, value) in [
            ("rpm", serde_json::json!([65535, 100])),
            ("celsius", serde_json::json!([100, 255, 0, 0])),
            ("policy", serde_json::json!("invalid\ntext")),
            ("schema", serde_json::json!(2)),
        ] {
            let old = json[key].take();
            json[key] = value;
            assert!(Aibook::parse(&serde_json::to_vec(&json).unwrap(), 1200).is_none());
            json[key] = old;
        }
    }
}
