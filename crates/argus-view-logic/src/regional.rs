//! Presentation formats follow regional settings independently of UI
//! language. Stored values, protocol fields, versions and identifiers stay invariant.
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberFormat {
    pub decimal: String,
    pub separator: String,
    pub groups: Vec<usize>,
}

impl Default for NumberFormat {
    fn default() -> Self {
        Self {
            decimal: ".".into(),
            separator: ",".into(),
            groups: vec![3, 0],
        }
    }
}

/// Platform provider supplying OS regional number and date-time formatting.
pub trait RegionalFormatProvider: Send + Sync + 'static {
    fn number_format(&self) -> NumberFormat;
    fn format_date_time(&self, value: time::OffsetDateTime) -> Option<String>;

    /// The time and the date as the taskbar's clock writes them.
    fn format_clock(&self, _value: time::OffsetDateTime) -> Option<[String; 2]> {
        None
    }
}

struct FallbackRegionalProvider;

impl RegionalFormatProvider for FallbackRegionalProvider {
    fn number_format(&self) -> NumberFormat {
        NumberFormat::default()
    }

    fn format_date_time(&self, _value: time::OffsetDateTime) -> Option<String> {
        None
    }
}

static PROVIDER: OnceLock<Box<dyn RegionalFormatProvider>> = OnceLock::new();
static NUMBERS: OnceLock<NumberFormat> = OnceLock::new();

/// Registers the platform regional format provider once at startup (before
/// formatting numbers).
pub fn set_provider(provider: impl RegionalFormatProvider) {
    let _ = PROVIDER.set(Box::new(provider));
}

fn provider() -> &'static dyn RegionalFormatProvider {
    PROVIDER
        .get()
        .map(|b| b.as_ref())
        .unwrap_or(&FallbackRegionalProvider)
}

fn numbers() -> &'static NumberFormat {
    NUMBERS.get_or_init(|| provider().number_format())
}

/// For fixed-point UI figures only; never pass versions, paths or raw input.
pub fn numeric(raw: String) -> String {
    numeric_with(raw, numbers())
}

pub fn numeric_with(raw: String, style: &NumberFormat) -> String {
    if style.decimal == "." {
        raw
    } else {
        raw.replace('.', &style.decimal)
    }
}

pub fn seconds(milliseconds: u64) -> String {
    numeric((milliseconds as f64 / 1000.).to_string())
}

/// `format!` for a fixed-point figure, with the regional decimal separator
/// (`numeric`). Exported at the crate root; reached as `regional::number!`.
#[macro_export]
macro_rules! number {
    ($($arg:tt)*) => { $crate::regional::numeric(format!($($arg)*)) };
}
pub use crate::number;

pub fn count(value: f64) -> String {
    digits(&format!("{value:.0}"))
}

pub fn digits(raw: &str) -> String {
    digits_with(raw, numbers())
}

pub fn digits_with(raw: &str, style: &NumberFormat) -> String {
    group(raw, &style.separator, &style.groups)
}

pub fn decimal(value: f64, digits: usize) -> String {
    decimal_with(value, digits, numbers())
}

pub fn decimal_with(value: f64, digits: usize, style: &NumberFormat) -> String {
    let fixed = format!("{:.*}", digits, value.abs());
    let (whole, fraction) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let fraction = fraction.trim_end_matches('0');
    let mut out = group(whole, &style.separator, &style.groups);
    if value < 0. && fixed.bytes().any(|c| c.is_ascii_digit() && c != b'0') {
        out.insert(0, '-');
    }
    if !fraction.is_empty() {
        out.push_str(&style.decimal);
        out.push_str(fraction);
    }
    out
}

pub fn group(raw: &str, separator: &str, sizes: &[usize]) -> String {
    let (sign, digits) = raw
        .strip_prefix('-')
        .map_or(("", raw), |digits| ("-", digits));
    if !digits.bytes().all(|c| c.is_ascii_digit()) || sizes.first().copied().unwrap_or(0) == 0 {
        return raw.to_owned();
    }
    let (mut at, mut index, mut size) = (digits.len(), 0, sizes[0]);
    let mut parts = Vec::new();
    while at > size {
        parts.push(&digits[at - size..at]);
        at -= size;
        if index + 1 == sizes.len() {
            break;
        }
        if sizes[index + 1] != 0 {
            index += 1;
            size = sizes[index];
        }
    }
    parts.push(&digits[..at]);
    parts.reverse();
    format!("{sign}{}", parts.join(separator))
}

/// Decimal input accepts the regional separator and an invariant point;
/// grouping is deliberately rejected because 1,000 could mean two values.
/// Full-width digits and punctuation are common in Japanese IME input.
pub fn parse_decimal(text: &str) -> Option<f64> {
    let raw: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap(),
            '．' => '.',
            '，' => ',',
            '－' | '−' => '-',
            '＋' => '+',
            _ => c,
        })
        .collect();
    parse_with_separator(&raw, &numbers().decimal)
}

fn parse_with_separator(text: &str, separator: &str) -> Option<f64> {
    let raw = if separator != "." && text.contains(separator) {
        if text.contains('.') {
            return None;
        }
        text.replace(separator, ".")
    } else {
        text.to_owned()
    };
    raw.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// `value` as the system's clock shows it at that moment, daylight saving
/// time included; in UTC where the time zone cannot be told. None at the ends
/// of what a date holds, such as 9999-12-31T23:59:59Z east of Greenwich:
/// `to_offset` panics there, and files name any time.
pub fn local_time(value: time::OffsetDateTime) -> Option<time::OffsetDateTime> {
    local_time_with(value, |utc| time::UtcOffset::local_offset_at(utc).ok())
}

fn local_time_with(
    value: time::OffsetDateTime,
    offset_at: impl Fn(time::OffsetDateTime) -> Option<time::UtcOffset>,
) -> Option<time::OffsetDateTime> {
    // `local_offset_at` converts to UTC itself and panics where that fails.
    let utc = value.checked_to_offset(time::UtcOffset::UTC)?;
    utc.checked_to_offset(offset_at(utc).unwrap_or(time::UtcOffset::UTC))
}

/// The time and the date of `value`, a local time, as the taskbar's clock
/// writes them.
pub fn clock(value: time::OffsetDateTime) -> [String; 2] {
    provider().format_clock(value).unwrap_or_else(|| {
        [
            format!("{:02}:{:02}", value.hour(), value.minute()),
            format!(
                "{}/{}/{}",
                value.year(),
                u8::from(value.month()),
                value.day()
            ),
        ]
    })
}

/// Input is already converted with the offset valid at this instant, including DST.
pub fn date_time(value: time::OffsetDateTime) -> String {
    date_time_with(value, provider())
}

pub fn date_time_with(value: time::OffsetDateTime, fmt: &dyn RegionalFormatProvider) -> String {
    if let Some(formatted) = fmt.format_date_time(value) {
        return formatted;
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        value.year(),
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second()
    )
}

pub fn offset_label(offset: time::UtcOffset) -> String {
    let seconds = offset.whole_seconds();
    let sign = if seconds < 0 { '-' } else { '+' };
    let seconds = seconds.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", seconds / 3600, seconds % 3600 / 60)
}

/// Clock boundaries are local; spacing on the UTC axis changes at DST transitions.
pub fn clock_ticks(from: i64, to: i64, step: i64) -> Vec<i64> {
    ticks_with_offset(from, to, step, |at| {
        time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000))
            .ok()
            .and_then(|value| time::UtcOffset::local_offset_at(value).ok())
            .map_or(0, |offset| i64::from(offset.whole_seconds()) * 1000)
    })
}

pub fn ticks_with_offset(
    from: i64,
    to: i64,
    step: i64,
    mut offset: impl FnMut(i64) -> i64,
) -> Vec<i64> {
    if step <= 0 || from > to {
        return vec![];
    }
    let mut ticks = Vec::new();
    let mut at = from;
    while at <= to && ticks.len() < 1024 {
        let before = offset(at);
        let Some(wall) = at.checked_add(before) else {
            break;
        };
        let Some(mut next) = wall
            .div_euclid(step)
            .checked_mul(step)
            .and_then(|wall| wall.checked_sub(before))
        else {
            break;
        };
        if next < at {
            let Some(later) = next.checked_add(step) else {
                break;
            };
            next = later;
        }
        let end = next.min(to);
        if offset(end) != before {
            // Find the transition, then align in its new offset. This retains
            // repeated autumn hours and skips nonexistent spring hours.
            let (mut low, mut high) = (at, end);
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                if offset(middle) == before {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            at = high;
            continue;
        }
        if next > to {
            break;
        }
        ticks.push(next);
        let Some(later) = next.checked_add(1) else {
            break;
        };
        at = later;
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::{
        FallbackRegionalProvider, NumberFormat, date_time_with, decimal_with, group, local_time,
        local_time_with, offset_label, parse_decimal, parse_with_separator, ticks_with_offset,
    };

    #[test]
    fn grouping_respects_signs_spaces_and_indian_regions() {
        assert_eq!(group("-1234567", ".", &[3, 0]), "-1.234.567");
        assert_eq!(
            group("1234567", "\u{202f}", &[3, 0]),
            "1\u{202f}234\u{202f}567"
        );
        assert_eq!(group("12345678", ",", &[3, 2, 0]), "1,23,45,678");
        assert_eq!(group("12345678", ",", &[3]), "12345,678");
        assert_eq!(group("12345678", "", &[0]), "12345678");
    }

    #[test]
    fn decimal_input_never_drops_a_separator() {
        assert_eq!(parse_with_separator("12,5", ","), Some(12.5));
        assert_eq!(parse_with_separator("12.5", ","), Some(12.5));
        for invalid in ["1.234,5", "1,234.5", "12 5", "1,2,3", "NaN", "inf"] {
            assert_eq!(parse_with_separator(invalid, ","), None);
        }
        assert_eq!(parse_decimal("１２．５"), Some(12.5));
    }

    #[test]
    fn regional_style_applies_custom_decimal_and_separator() {
        let style = NumberFormat {
            decimal: ",".into(),
            separator: ".".into(),
            groups: vec![3, 0],
        };
        assert_eq!(decimal_with(-1234.5, 2, &style), "-1.234,5");
        let dt = time::Date::from_calendar_date(2026, time::Month::March, 29)
            .unwrap()
            .with_hms(10, 20, 30)
            .unwrap()
            .assume_utc();
        assert_eq!(
            date_time_with(dt, &FallbackRegionalProvider),
            "2026-03-29 10:20:30"
        );
    }

    #[test]
    fn times_at_the_ends_of_the_calendar_have_no_local_time() {
        let hours = |h| time::UtcOffset::from_hms(h, 0, 0).unwrap();
        let last = time::Date::MAX.with_hms(23, 59, 59).unwrap().assume_utc();
        let first = time::Date::MIN.midnight().assume_utc();
        assert_eq!(local_time_with(last, |_| Some(hours(1))), None);
        assert_eq!(local_time_with(last, |_| Some(hours(8))), None);
        assert_eq!(local_time_with(first, |_| Some(hours(-8))), None);
        let shown = local_time_with(last, |_| Some(hours(-8))).unwrap();
        assert_eq!((shown.year(), shown.hour()), (9999, 15));
        assert_eq!(local_time_with(last, |_| None), Some(last));
        // Past the end in UTC already, whatever the system's time zone.
        let beyond = time::Date::MAX
            .with_hms(1, 0, 0)
            .unwrap()
            .assume_offset(time::UtcOffset::from_hms(-23, -59, 0).unwrap());
        assert_eq!(local_time(beyond), None);
        assert_eq!(local_time_with(beyond, |_| unreachable!()), None);
        let now = time::OffsetDateTime::from_unix_timestamp(1_796_365_925).unwrap();
        assert_eq!(local_time(now), Some(now));
    }

    #[test]
    fn history_ticks_follow_spring_autumn_and_half_hour_transitions() {
        const HOUR: i64 = 3_600_000;
        const DAY: i64 = 24 * HOUR;
        let spring = |at| if at < 2 * HOUR { 0 } else { HOUR };
        assert_eq!(
            ticks_with_offset(0, 3 * DAY, DAY, spring),
            [0, DAY - HOUR, 2 * DAY - HOUR, 3 * DAY - HOUR]
        );
        assert_eq!(
            ticks_with_offset(0, 6 * HOUR, 3 * HOUR, spring),
            [0, 2 * HOUR, 5 * HOUR]
        );
        let autumn = |at| if at < 2 * HOUR { HOUR } else { 0 };
        let ticks = ticks_with_offset(-HOUR, 5 * HOUR, HOUR, autumn);
        assert_eq!(
            ticks,
            [-HOUR, 0, HOUR, 2 * HOUR, 3 * HOUR, 4 * HOUR, 5 * HOUR]
        );
        assert_eq!(ticks[2] + autumn(ticks[2]), ticks[3] + autumn(ticks[3]));
        assert_eq!(ticks_with_offset(-HOUR, DAY, DAY, autumn), [-HOUR, DAY]);
        assert_eq!(
            ticks_with_offset(0, 5 * HOUR, HOUR, |at| if at < 2 * HOUR {
                0
            } else {
                HOUR / 2
            }),
            [0, HOUR, 5 * HOUR / 2, 7 * HOUR / 2, 9 * HOUR / 2]
        );
        assert_eq!(
            ticks_with_offset(0, 2 * HOUR, HOUR, |_| 23 * HOUR / 4),
            [HOUR / 4, 5 * HOUR / 4]
        );
    }

    #[test]
    fn offsets_keep_quarter_hours_and_negative_zero_hours() {
        assert_eq!(
            offset_label(time::UtcOffset::from_hms(5, 45, 0).unwrap()),
            "UTC+05:45"
        );
        assert_eq!(
            offset_label(time::UtcOffset::from_hms(0, -30, 0).unwrap()),
            "UTC-00:30"
        );
    }
}
