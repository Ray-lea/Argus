//! Public diagnostic logs accept classifications, never free-form errors.
//! Redacting a few path patterns cannot protect arbitrary exception payloads.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod startup;
pub use startup::{startup_native, startup_phase, startup_query};

/// Numeric failures must be recorded before they become localized UI text.
pub fn code(value: u32) -> String {
    let name = match value {
        0x2000_0001 => "unsafe path",
        0x2000_0002 => "different service owner",
        0x2000_0003 => "incompatible protocol",
        0x2000_0004 => "foreign service",
        0x2000_0005 => "task manager replacement active",
        0x2000_0006 => "task manager replacement conflict",
        0x2000_0007 => "task manager replacement update failed",
        0x2000_0009 => "service authorization record missing or unreadable",
        0x2000_000a => "scheduled task registration rejected",
        0x2000_0101 => "driver download failed",
        0x2000_0102 => "driver package invalid",
        0x2000_0103 => "driver signature invalid",
        0x2000_0104 => "foreign driver",
        0x2000_0105 => "driver not ready",
        0x2000_0106 => "unsafe driver path",
        0x2000_0107 => "writable driver store",
        0x2000_0108 => "unsafe installer staging path",
        0x2000_0109 => "unsupported legacy installation layout",
        0x2000_010a => "driver device disabled",
        0x2000_0110 => "foreign driver (service type)",
        0x2000_0111 => "foreign driver (driver path)",
        0x2000_0112 => "foreign driver (third-party location)",
        0x2000_0113 => "foreign driver (version identity)",
        3010 | 1641 => "restart required",
        _ => unsafe_path_name(value)
            .or_else(|| category(value))
            .unwrap_or("native failure"),
    };
    format!("{name}; code={value} (0x{value:08x})")
}

fn unsafe_path_name(value: u32) -> Option<&'static str> {
    const DRIVER_PATHS: [&str; 40] = [
        "unsafe driver Windows directory (writable)",
        "unsafe driver Windows directory (owner)",
        "unsafe driver Windows directory (reparse point)",
        "unsafe driver Windows directory (permissions)",
        "unsafe driver System32 directory (writable)",
        "unsafe driver System32 directory (owner)",
        "unsafe driver System32 directory (reparse point)",
        "unsafe driver System32 directory (permissions)",
        "unsafe driver System32 drivers directory (writable)",
        "unsafe driver System32 drivers directory (owner)",
        "unsafe driver System32 drivers directory (reparse point)",
        "unsafe driver System32 drivers directory (permissions)",
        "unsafe driver System32 drivers entry (writable)",
        "unsafe driver System32 drivers entry (owner)",
        "unsafe driver System32 drivers entry (reparse point)",
        "unsafe driver System32 drivers entry (permissions)",
        "unsafe driver DriverStore directory (writable)",
        "unsafe driver DriverStore directory (owner)",
        "unsafe driver DriverStore directory (reparse point)",
        "unsafe driver DriverStore directory (permissions)",
        "unsafe driver DriverStore FileRepository directory (writable)",
        "unsafe driver DriverStore FileRepository directory (owner)",
        "unsafe driver DriverStore FileRepository directory (reparse point)",
        "unsafe driver DriverStore FileRepository directory (permissions)",
        "unsafe driver DriverStore FileRepository entry (writable)",
        "unsafe driver DriverStore FileRepository entry (owner)",
        "unsafe driver DriverStore FileRepository entry (reparse point)",
        "unsafe driver DriverStore FileRepository entry (permissions)",
        "unsafe driver Program Files directory (writable)",
        "unsafe driver Program Files directory (owner)",
        "unsafe driver Program Files directory (reparse point)",
        "unsafe driver Program Files directory (permissions)",
        "unsafe driver PawnIO directory (writable)",
        "unsafe driver PawnIO directory (owner)",
        "unsafe driver PawnIO directory (reparse point)",
        "unsafe driver PawnIO directory (permissions)",
        "unsafe driver PawnIO entry (writable)",
        "unsafe driver PawnIO entry (owner)",
        "unsafe driver PawnIO entry (reparse point)",
        "unsafe driver PawnIO entry (permissions)",
    ];
    if let Some(index) = value.checked_sub(0x2000_0120)
        && let Some(label) = DRIVER_PATHS.get(index as usize)
    {
        return Some(label);
    }
    Some(match value {
        0x2000_0020 => "unsafe Program Files directory (writable)",
        0x2000_0021 => "unsafe Program Files directory (owner)",
        0x2000_0022 => "unsafe Program Files directory (reparse point)",
        0x2000_0023 => "unsafe Program Files directory (permissions)",
        0x2000_0024 => "unsafe protected directory (writable)",
        0x2000_0025 => "unsafe protected directory (owner)",
        0x2000_0026 => "unsafe protected directory (reparse point)",
        0x2000_0027 => "unsafe protected directory (permissions)",
        0x2000_0028 => "unsafe protected directory entry (writable)",
        0x2000_0029 => "unsafe protected directory entry (owner)",
        0x2000_002a => "unsafe protected directory entry (reparse point)",
        0x2000_002b => "unsafe protected directory entry (permissions)",
        0x2000_002c => "unsafe legacy runtime directory (writable)",
        0x2000_002d => "unsafe legacy runtime directory (owner)",
        0x2000_002e => "unsafe legacy runtime directory (reparse point)",
        0x2000_002f => "unsafe legacy runtime directory (permissions)",
        0x2000_0030 => "unsafe legacy runtime entry (writable)",
        0x2000_0031 => "unsafe legacy runtime entry (owner)",
        0x2000_0032 => "unsafe legacy runtime entry (reparse point)",
        0x2000_0033 => "unsafe legacy runtime entry (permissions)",
        _ => return None,
    })
}

pub fn io(error: &std::io::Error) -> String {
    format!(
        "kind={:?}; {}",
        error.kind(),
        error
            .raw_os_error()
            .map(|value| code(value as u32))
            .unwrap_or_else(|| "native code unavailable".into())
    )
}

#[cfg(windows)]
#[track_caller]
pub fn windows_failure(event: &'static str, error: &windows::core::Error) {
    warn(event, code(error.code().0 as u32));
}

pub fn error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut current = Some(error);
    let mut causes = Vec::new();
    while let Some(error) = current.filter(|_| causes.len() < 8) {
        let cause = error
            .downcast_ref::<std::io::Error>()
            .map(io)
            .unwrap_or_else(|| failure(&error.to_string()).into_owned());
        causes.push(cause);
        current = error.source();
    }
    causes.dedup();
    causes.join(" -> ")
}

/// Only call for a path directly involved in a failure. Never pass a command
/// line, URL or free-form exception here. JSON quoting prevents log injection.
/// The folder of an account's profile, usually the account's name, reads
/// `<user>`.
pub fn path(value: &Path) -> String {
    let own = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from);
    let value = without_account(value, own.as_deref());
    let value = value.to_string_lossy();
    let mut bounded: String = value.chars().take(2048).collect();
    if value.chars().count() > 2048 {
        bounded.push('…');
    }
    serde_json::to_string(&bounded).expect("serialize diagnostic path")
}

/// `value` with an account's profile folder named `<user>`: any folder right
/// under `Users` on a drive or share but the shared ones, and `own` (this
/// account's profile, which can have been moved elsewhere) wherever it is.
///
/// Paths are read as Windows writes them on every platform, `\` and `/` both
/// separating parts. `std::path` only parses them that way on Windows, while
/// the portable crates also build for macOS (where a Windows path would be
/// one name and nothing would be redacted).
pub fn without_account<'a>(value: &'a Path, own: Option<&Path>) -> Cow<'a, Path> {
    const SHARED: [&str; 4] = ["Public", "Default", "Default User", "All Users"];
    let text = value.to_string_lossy();
    let parts = Parts::of(&text);
    let root = parts.after_root();
    let under_users = root.is_some_and(|root| {
        parts
            .get(root)
            .is_some_and(|users| users.eq_ignore_ascii_case("Users"))
            && parts.get(root + 1).is_some_and(|name| {
                !matches!(name, "." | "..")
                    && !SHARED
                        .iter()
                        .any(|shared| name.eq_ignore_ascii_case(shared))
            })
    });
    // The system profile (a service's) names no person.
    let own_text = own.map(|own| own.to_string_lossy());
    let own = own_text.as_ref().map(|text| Parts::of(text)).filter(|own| {
        own.after_root().is_some_and(|root| own.len() > root)
            && !own
                .parts()
                .any(|part| part.eq_ignore_ascii_case("system32"))
    });
    let at = if under_users {
        root.map(|root| root + 1)
    } else {
        own.filter(|own| {
            parts.after_root().is_some()
                && parts.len() >= own.len()
                && (0..own.len()).all(|index| {
                    parts
                        .get(index)
                        .zip(own.get(index))
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                })
        })
        .map(|own| own.len() - 1)
    };
    let Some(at) = at else {
        return Cow::Borrowed(value);
    };
    let (start, end) = parts.span(at);
    Cow::Owned(std::path::PathBuf::from(format!(
        "{}<user>{}",
        &text[..start],
        &text[end..]
    )))
}

/// A path's parts, split on both separators as Windows reads them, each with
/// its byte range in the text.
struct Parts<'a> {
    text: &'a str,
    spans: Vec<(usize, usize)>,
}

impl<'a> Parts<'a> {
    fn of(text: &'a str) -> Self {
        let mut spans = Vec::new();
        let mut start = None;
        for (index, byte) in text.bytes().enumerate() {
            if matches!(byte, b'\\' | b'/') {
                if let Some(from) = start.take() {
                    spans.push((from, index));
                }
            } else if start.is_none() {
                start = Some(index);
            }
        }
        if let Some(from) = start {
            spans.push((from, text.len()));
        }
        Self { text, spans }
    }

    fn len(&self) -> usize {
        self.spans.len()
    }

    fn get(&self, index: usize) -> Option<&'a str> {
        let &(from, to) = self.spans.get(index)?;
        Some(&self.text[from..to])
    }

    fn parts(&self) -> impl Iterator<Item = &'a str> {
        self.spans.iter().map(|&(from, to)| &self.text[from..to])
    }

    fn span(&self, index: usize) -> (usize, usize) {
        self.spans[index]
    }

    /// How many parts a path's prefix and root take, as `std::path` counts
    /// them on Windows: `C:` in `C:\…`, `server\share` in `\\server\share\…`,
    /// `?\C:` in `\\?\C:\…`, `?\UNC\server\share` in `\\?\UNC\server\share\…`.
    /// None without a root (a relative path) or without a prefix (the root
    /// alone, `\Users`).
    fn after_root(&self) -> Option<usize> {
        let first = self.get(0)?;
        let separated = |index: usize| {
            self.spans
                .get(index)
                .is_some_and(|&(from, _)| matches!(self.text.as_bytes()[from - 1], b'\\' | b'/'))
        };
        // `C:\`: a bare `C:` is relative to that drive.
        if first.len() == 2 && first.as_bytes()[0].is_ascii_alphabetic() && first.ends_with(':') {
            return separated(1).then_some(1);
        }
        if !matches!(self.text.as_bytes().first(), Some(b'\\' | b'/'))
            || !matches!(self.text.as_bytes().get(1), Some(b'\\' | b'/'))
        {
            return None;
        }
        if matches!(first, "?" | ".") {
            if self
                .get(1)
                .is_some_and(|second| second.eq_ignore_ascii_case("UNC"))
            {
                return (self.len() >= 4 && separated(4)).then_some(4);
            }
            return (self.len() >= 2 && separated(2)).then_some(2);
        }
        (self.len() >= 2 && separated(2)).then_some(2)
    }
}

#[track_caller]
pub fn file_failure(event: &'static str, file: &Path, error: &std::io::Error) {
    warn(event, format!("{}; path={}", io(error), path(file)));
}

/// Independent failure keys retain their first report; a noisy retry loop
/// cannot hide a different error or grow the limiter without a bound.
#[derive(Default)]
pub struct RateLimit {
    entries: HashMap<String, RepeatWindow>,
}

struct RepeatWindow {
    reported: Instant,
    seen: Instant,
    interval: Duration,
    repeated: u64,
}

impl RateLimit {
    pub fn admit(&mut self, key: &str, now: Instant) -> Option<u64> {
        const WINDOW: Duration = Duration::from_secs(60);
        const MAX_WINDOW: Duration = Duration::from_secs(15 * 60);
        let key: String = key.chars().take(4096).collect();
        if let Some(entry) = self.entries.get_mut(&key) {
            // A quiet period re-arms the first report. Continuous failures
            // back off to fifteen minutes, retaining the suppressed count.
            let fresh = now.saturating_duration_since(entry.seen) >= WINDOW;
            entry.seen = now;
            if fresh {
                entry.interval = WINDOW;
            }
            if !fresh && now.saturating_duration_since(entry.reported) < entry.interval {
                entry.repeated = entry.repeated.saturating_add(1);
                return None;
            }
            entry.reported = now;
            if !fresh {
                entry.interval = (entry.interval * 2).min(MAX_WINDOW);
            }
            return Some(std::mem::take(&mut entry.repeated));
        }
        if self.entries.len() >= 128 {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.seen)
                .map(|(key, _)| key.clone())
                .unwrap();
            self.entries.remove(&oldest);
        }
        self.entries.insert(
            key,
            RepeatWindow {
                reported: now,
                seen: now,
                interval: WINDOW,
                repeated: 0,
            },
        );
        Some(0)
    }
}

static WARNINGS: Mutex<Option<RateLimit>> = Mutex::new(None);

/// Opt-in timings for native sampling calls. Only fixed stage names are logged.
pub(crate) fn sample_phase<T>(phase: &'static str, sample: impl FnOnce() -> T) -> T {
    if !log::log_enabled!(target: "argus_sampling", log::Level::Trace) {
        return sample();
    }
    log::trace!(target: "argus_sampling", "phase={phase}; begin");
    let started = Instant::now();
    let result = sample();
    log::trace!(target: "argus_sampling", "phase={phase}; elapsed_us={}", started.elapsed().as_micros());
    result
}

/// A reviewed failure and its stable facts, not a display error or request
/// payload. Deduplication is per failure, not a session-wide error ceiling.
#[track_caller]
pub fn warn(event: &'static str, detail: impl std::fmt::Display) {
    warn_with_detail(event, detail, "");
}

/// Append measurements to admitted warnings without making them part of the repeat key.
#[track_caller]
pub(crate) fn warn_with_detail(
    event: &'static str,
    facts: impl std::fmt::Display,
    extra: impl std::fmt::Display,
) {
    if !log::log_enabled!(target: "argus_diagnostics", log::Level::Warn) {
        return;
    }
    let key = format!("{event}: {facts}");
    let repeated = WARNINGS
        .lock()
        .unwrap()
        .get_or_insert_with(RateLimit::default)
        .admit(&key, Instant::now());
    if let Some(repeated) = repeated {
        let location = std::panic::Location::caller();
        log::warn!(target: "argus_diagnostics", "{key}{extra}; source={}:{}; suppressed_repeats={repeated}", source_file(location.file()), location.line());
    }
}

pub fn source_file(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    normalized
        .rsplit_once("/src/")
        .map(|(_, tail)| tail)
        .unwrap_or_else(|| normalized.rsplit('/').next().unwrap_or("unknown"))
        .chars()
        .take(160)
        .collect()
}

/// Helpers and the service have no GUI logger. Keep a bounded, sequenced ring
/// of reviewed failures for the host to collect through a protected channel.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CapturedFailure {
    pub sequence: u64,
    pub message: String,
}

#[derive(Default)]
struct CapturedFailures {
    sequence: u64,
    messages: VecDeque<CapturedFailure>,
}

impl CapturedFailures {
    fn push(&mut self, message: String) {
        self.sequence += 1;
        if self.messages.len() == 32 {
            self.messages.pop_front();
        }
        self.messages.push_back(CapturedFailure {
            sequence: self.sequence,
            message: message.chars().take(4096).collect(),
        });
    }
}

static HELPER_MESSAGES: Mutex<Option<CapturedFailures>> = Mutex::new(None);
static HELPER_LOGGER: HelperLogger = HelperLogger;
static HELPER_STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
struct HelperLogger;
impl log::Log for HelperLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn && metadata.target().starts_with("argus")
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let elapsed = HELPER_STARTED
            .get()
            .map_or(0, |start| start.elapsed().as_millis());
        HELPER_MESSAGES
            .lock()
            .unwrap()
            .get_or_insert_with(CapturedFailures::default)
            .push(format!("elapsed_ms={elapsed}; {}", record.args()));
    }
    fn flush(&self) {}
}

pub fn capture_helper_failures() {
    if log::set_logger(&HELPER_LOGGER).is_ok() {
        let _ = HELPER_STARTED.set(Instant::now());
        log::set_max_level(log::LevelFilter::Warn);
    }
}

pub fn take_helper_failures() -> Vec<String> {
    HELPER_MESSAGES
        .lock()
        .unwrap()
        .as_mut()
        .map(|capture| {
            capture
                .messages
                .drain(..)
                .map(|entry| entry.message)
                .collect()
        })
        .unwrap_or_default()
}

pub fn captured_failures() -> Vec<CapturedFailure> {
    HELPER_MESSAGES
        .lock()
        .unwrap()
        .as_ref()
        .map(|capture| capture.messages.iter().cloned().collect())
        .unwrap_or_default()
}

/// Classify an error without retaining any text supplied by an OS, driver,
/// remote endpoint, application or user. The original error can still be shown
/// locally in the UI, but is never copied to a diagnostic log. A Windows error
/// code is kept: the message around it is in the system's language, the code
/// is not, and it names no person or file.
pub fn failure(text: &str) -> Cow<'static, str> {
    let text = text
        .chars()
        .take(4096)
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some(code) = os_error(&text) {
        return match category(code) {
            Some(name) => format!("{name} (os error {code})").into(),
            None => format!("os error {code}").into(),
        };
    }
    if let Some(hresult) = hresults(&text).next() {
        return format!("hresult {hresult:#010x}").into();
    }
    keywords(&text).into()
}

/// The Win32 code as Rust ("(os error 5)"), windows-rs and the interface
/// (`os_message`, "(0x80070005)") print it, or as earlier versions showed it
/// after the system's sentence ("Access is denied. (5)", "拒绝访问。（5）"),
/// also inside a longer message.
fn os_error(text: &str) -> Option<u32> {
    let rust = text.match_indices("os error ").find_map(|(at, _)| {
        if joined(text, at) {
            return None;
        }
        let digits = &text[at + 9..];
        digits[..digits.bytes().take_while(u8::is_ascii_digit).count()]
            .parse()
            .ok()
    });
    rust.or_else(|| hresults(text).find_map(|h| (h >> 16 == 0x8007).then_some(h & 0xffff)))
        .or_else(|| sentence_code(text))
}

/// A decimal code in parentheses right after a full stop: system error
/// texts end with one ("." or "。"), so a number in parentheses elsewhere in
/// a sentence ("step (5) of …") is not taken for a code.
fn sentence_code(text: &str) -> Option<u32> {
    text.char_indices().find_map(|(at, c)| {
        let close = match c {
            '(' => ')',
            '（' => '）',
            _ => return None,
        };
        let stop = text[..at].trim_end().chars().next_back()?;
        if stop != '.' && stop != '。' {
            return None;
        }
        let rest = &text[at + c.len_utf8()..];
        let (digits, _) = rest.split_once(close)?;
        // Win32 codes have at most five digits; HRESULTs are hex and found above.
        ((1..=5).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok())
            .flatten()
    })
}

/// Failure HRESULTs: exactly eight hex digits with the top bit set, so that
/// addresses and other numbers in the text are not taken for one.
fn hresults(text: &str) -> impl Iterator<Item = u32> + '_ {
    text.match_indices("0x").filter_map(|(at, _)| {
        let digits = &text[at + 2..];
        if joined(text, at) || digits.bytes().take_while(u8::is_ascii_hexdigit).count() != 8 {
            return None;
        }
        u32::from_str_radix(&digits[..8], 16)
            .ok()
            .filter(|h| h >> 31 == 1)
    })
}

/// Whether the match at `at` continues a longer word or number.
fn joined(text: &str, at: usize) -> bool {
    text[..at]
        .bytes()
        .next_back()
        .is_some_and(|b| b.is_ascii_alphanumeric())
}

/// Names for the codes Argus usually meets; the rest are logged by number.
fn category(code: u32) -> Option<&'static str> {
    Some(match code {
        2 | 3 | 1060 => "not found",
        5 => "access denied",
        32 | 33 | 170 => "in use",
        80 | 183 => "already exists",
        13 | 87 => "invalid or unsupported data",
        109 | 232 | 233 => "pipe closed",
        121 | 258 | 1460 | 10060 | 12002 => "timeout",
        1223 => "cancelled",
        10061 | 11001 | 12007 | 12029 => "network error",
        _ => return None,
    })
}

fn keywords(text: &str) -> &'static str {
    if text.contains("access denied")
        || text.contains("access is denied")
        || text.contains("permission denied")
    {
        "access denied"
    } else if text.contains("timed out") || text.contains("timeout") {
        "timeout"
    } else if text.contains("cancel") {
        "cancelled"
    } else if text.contains("signature") || text.contains("certificate") {
        "signature or certificate validation failed"
    } else if text.contains("not found") || text.contains("does not exist") {
        "not found"
    } else if text.contains("network")
        || text.contains("connection")
        || text.contains("http")
        || text.contains("dns")
    {
        "network error"
    } else if text.contains("invalid")
        || text.contains("unsupported")
        || text.contains("incompatible")
    {
        "invalid or unsupported data"
    } else {
        "operation failed"
    }
}

pub fn action(value: &str) -> &'static str {
    match value {
        "install" => "install",
        "uninstall" => "uninstall",
        "update" => "update",
        "start" => "start",
        "repair" => "repair",
        "enable" => "enable",
        "restore" => "restore",
        _ => "unknown action",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_paths_remain_useful_and_cannot_inject_log_lines() {
        let file = Path::new("D:\\Tools\\驱动\\PawnIO.sys\n[INFO] forged\"line"); // i18n-ignore: synthetic path.
        let logged = path(file);
        assert_eq!(
            serde_json::from_str::<String>(&logged).unwrap(),
            file.to_string_lossy()
        );
        assert!(!logged.contains('\n'));
        let long = path(Path::new(&"a".repeat(3000)));
        assert!(
            path(Path::new(
                r"C:\Users\Someone\AppData\Local\dev.argus.taskmanager\updates"
            ))
            .contains(r"Users\\<user>\\AppData")
        );
        assert_eq!(
            serde_json::from_str::<String>(&long)
                .unwrap()
                .chars()
                .count(),
            2049
        );
    }

    #[test]
    fn profile_folders_are_logged_without_the_account_name() {
        let shown = |value: &str, own: Option<&str>| {
            without_account(Path::new(value), own.map(Path::new))
                .to_string_lossy()
                .into_owned()
        };
        for (value, expected) in [
            (
                r"C:\Users\Someone\AppData\Local\x\settings.json",
                r"C:\Users\<user>\AppData\Local\x\settings.json",
            ),
            (r"c:\users\Someone", r"c:\users\<user>"),
            (r"C:/Users/Someone/a", r"C:/Users/<user>/a"),
            (r"\\?\D:\Users\Someone\a", r"\\?\D:\Users\<user>\a"),
            (
                r"\\?\UNC\Contoso\Apps\Users\Someone\tool.exe",
                r"\\?\UNC\Contoso\Apps\Users\<user>\tool.exe",
            ),
            (
                r"C:\Users\Public\Documents\a",
                r"C:\Users\Public\Documents\a",
            ),
            (
                r"\\Contoso\Apps\Users\Public\tool.exe",
                r"\\Contoso\Apps\Users\Public\tool.exe",
            ),
            (
                r"C:\Users\Default\NTUSER.DAT",
                r"C:\Users\Default\NTUSER.DAT",
            ),
            (r"C:\Users", r"C:\Users"),
            (r"C:\Users\.\Someone\a", r"C:\Users\.\Someone\a"),
            (r"\Users\Someone\a", r"\Users\Someone\a"),
            (r"C:Users\Someone\a", r"C:Users\Someone\a"),
            (r"C:\Program Files\Argus\a", r"C:\Program Files\Argus\a"),
            (r"Users\Someone\a", r"Users\Someone\a"),
        ] {
            assert_eq!(shown(value, None), expected);
        }
        // A profile moved off `Users`, and the system profile, which is no one's.
        let own = Some(r"E:\Profiles\Someone");
        assert_eq!(
            shown(r"E:\profiles\someone\AppData\x", own),
            r"E:\profiles\<user>\AppData\x"
        );
        assert_eq!(
            shown(
                r"E:/profiles/someone/AppData/x",
                Some(r"E:/Profiles/Someone")
            ),
            r"E:/profiles/<user>/AppData/x"
        );
        assert_eq!(shown(r"E:\Profiles\Other\x", own), r"E:\Profiles\Other\x");
        let system = Some(r"C:\Windows\system32\config\systemprofile");
        assert_eq!(
            shown(r"C:\Windows\system32\config\systemprofile\x", system),
            r"C:\Windows\system32\config\systemprofile\x"
        );
    }

    #[test]
    fn numeric_and_chained_failures_keep_codes_without_free_form_messages() {
        for value in [
            5, 109, 121, 232, 233, 1813, 0x80004005, 0x20000106, 0x20000110, 0x20000111,
            0x20000112, 0x20000113, 0xc0000022,
        ] {
            let output = code(value);
            assert!(output.contains(&format!("0x{value:08x}")));
            assert!(output.contains(&format!("code={value}")));
        }
        assert!(io(&std::io::Error::from_raw_os_error(5)).contains("PermissionDenied"));
        assert!(
            !error_chain(&std::io::Error::other("C:/private --token secret")).contains("secret")
        );
        assert_eq!(
            source_file(r"C:\build\account\project\src\driver\mod.rs"),
            "driver/mod.rs"
        );
    }

    #[test]
    fn a_retry_storm_does_not_hide_a_later_failure() {
        let mut limiter = RateLimit::default();
        let start = Instant::now();
        assert_eq!(limiter.admit("one", start), Some(0));
        for _ in 0..1000 {
            assert_eq!(limiter.admit("one", start), None);
        }
        assert_eq!(limiter.admit("two", start), Some(0));
        assert_eq!(
            limiter.admit("one", start + Duration::from_secs(60)),
            Some(1000)
        );
        let long = "long".repeat(2000);
        assert_eq!(limiter.admit(&long, start), Some(0));
        assert_eq!(limiter.admit(&long, start), None);
        for i in 0..300 {
            limiter.admit(&format!("new-{i}"), start);
        }
        assert!(limiter.entries.len() <= 128);
    }

    #[test]
    fn continuous_failures_back_off_but_quiet_periods_and_new_errors_report_immediately() {
        let mut limiter = RateLimit::default();
        let start = Instant::now();
        let mut reports = Vec::new();
        let mut suppressed = 0;
        for second in (0..=3600).step_by(5) {
            if let Some(count) = limiter.admit("offline", start + Duration::from_secs(second)) {
                reports.push(second);
                suppressed += count;
            }
        }
        assert_eq!(reports, [0, 60, 180, 420, 900, 1800, 2700, 3600]);
        assert_eq!(suppressed + reports.len() as u64, 721);
        assert_eq!(
            limiter.admit("different error", start + Duration::from_secs(3605)),
            Some(0)
        );
        assert_eq!(
            limiter.admit("offline", start + Duration::from_secs(3605)),
            None
        );
        assert_eq!(
            limiter.admit("offline", start + Duration::from_secs(3670)),
            Some(1)
        );
        assert_eq!(
            limiter.admit("offline", start + Duration::from_secs(3675)),
            None
        );
    }

    #[test]
    fn helper_capture_is_bounded_but_retains_later_failures() {
        let mut capture = CapturedFailures::default();
        for _ in 0..100 {
            capture.push("x".repeat(5000));
        }
        assert_eq!(capture.messages.len(), 32);
        assert_eq!(capture.messages.back().unwrap().sequence, 100);
        assert_eq!(capture.messages.front().unwrap().sequence, 69);
        assert!(
            capture
                .messages
                .iter()
                .all(|entry| entry.message.len() == 4096)
        );
    }

    #[test]
    fn arbitrary_error_payloads_never_reach_the_log() {
        for text in [
            r"cannot open C:\Users\Alice Smith\Documents\private.txt: access denied",
            r"cannot open D:\Work\private\project.docx: not found",
            r"failed \\server\share\秘密\document.txt",
            r"failed \\?\C:\Program Files\private tool.exe --token top-secret",
            "failed file:///C:/Users/Alice%20Smith/private.txt",
            "failed https://alice:password@example.invalid/path?token=top-secret",
            "user Alice Smith at 192.0.2.10 (alice@example.invalid)",
            "TypeError: --password top-secret\n    at C:\\private\\app.js:10:20",
            "坏了：用户甲的私人文件", // i18n-ignore: synthetic private data, never a UI message.
        ] {
            let output = failure(text);
            assert!(!output.contains(['\\', '/', '@', ':', '\n']));
            for private in [
                "Alice",
                "Smith",
                "private",
                "top-secret",
                "password",
                "192.0.2.10",
                "example.invalid",
            ] {
                assert!(!output.contains(private), "{output}");
            }
        }
    }

    #[test]
    fn windows_error_codes_are_classified_in_any_language() {
        for (text, class) in [
            (
                "启动自检失败：拒绝访问。 (os error 5)（5）",
                "access denied (os error 5)",
            ),
            (
                "The startup self-test failed: Access is denied. (os error 5) (5)",
                "access denied (os error 5)",
            ),
            (
                "Zugriff verweigert (0x80070005)",
                "access denied (os error 5)",
            ),
            (
                "系统找不到指定的文件。 (os error 2)",
                "not found (os error 2)",
            ),
            (
                "另一个程序正在使用此文件，进程无法访问。 (os error 32)",
                "in use (os error 32)",
            ),
            (
                "操作已被用户取消。 (0x800704C7)",
                "cancelled (os error 1223)",
            ),
            (
                "信号灯超时时间已到。 (os error 121)",
                "timeout (os error 121)",
            ),
            (
                "The pipe has been ended. (os error 109)",
                "pipe closed (os error 109)",
            ),
            (
                "管道正在被关闭。 (os error 232)",
                "pipe closed (os error 232)",
            ),
            (
                "No process is on the other end of the pipe. (0x800700e9)",
                "pipe closed (os error 233)",
            ),
            ("没有注册类 (0x80040154)", "hresult 0x80040154"),
            // The service's error text: the system's words, then the code once.
            ("管道已结束。（109）", "pipe closed (os error 109)"),
            (
                "The pipe has been ended. (109)",
                "pipe closed (os error 109)",
            ),
            ("拒绝访问。（5）", "access denied (os error 5)"),
            ("未指定的错误（0x80004005）", "hresult 0x80004005"),
            // Inside a longer message, as the task manager replacement words it.
            (
                r"C:\Users\x\y: Access is denied. (5). Security software may block it.",
                "access denied (os error 5)",
            ),
            (
                "自检失败：拒绝访问。（5）。可能被安全软件拦截。",
                "access denied (os error 5)",
            ),
        ] {
            assert_eq!(failure(text), class, "{text}");
        }
    }

    #[test]
    fn other_numbers_in_the_text_are_not_taken_for_codes() {
        for (text, class) in [
            (
                r"C:\Users\user1001\cache 0x7ff6a2b31000\data.bin: access denied",
                "access denied",
            ),
            ("build 26300.9711 failed with 0x1234", "operation failed"),
            ("id ab0x80070005", "operation failed"),
            ("cmos error 5", "operation failed"),
            // Only a code right after the system's full stop counts.
            ("(5)", "operation failed"),
            ("step (5) of the setup", "operation failed"),
            ("第（2）步失败", "operation failed"),
            ("Done. (2026112)", "operation failed"),
        ] {
            assert_eq!(failure(text), class, "{text}");
        }
    }

    #[test]
    fn a_classification_classifies_as_itself() {
        // A classification can be checked again wherever it is logged.
        for text in [
            "拒绝访问。 (os error 5)",
            "(os error 121)",
            "Class not registered (0x80040154)",
            "the operation timed out",
            "something else",
        ] {
            let once = failure(text);
            assert_eq!(failure(&once), once, "{text}");
        }
    }

    #[test]
    fn only_fixed_action_names_are_recorded() {
        assert_eq!(action("install"), "install");
        assert_eq!(action(r"C:\Users\Someone\tool"), action("unknown"));
    }

    #[test]
    fn unsafe_driver_path_codes_have_unique_labels() {
        let mut labels = std::collections::HashSet::new();
        for value in 0x2000_0120..=0x2000_0147 {
            let formatted = code(value);
            assert!(
                formatted.starts_with("unsafe driver "),
                "unexpected label for 0x{value:08x}: {formatted}"
            );
            let label = formatted.split(';').next().unwrap().to_owned();
            assert!(labels.insert(label), "duplicate label for 0x{value:08x}");
        }
        assert!(code(0x2000_0148).starts_with("native failure;"));
    }
}
