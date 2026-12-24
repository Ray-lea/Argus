//! Byte quantities in the unit system chosen in the settings (`byteUnit`).
//!
//! The traditional system counts in 1024s under the SI symbols, as Windows
//! writes sizes; IEC counts in 1024s under KiB, MiB…; SI counts in 1000s.
//! Bit rates stay decimal whichever is chosen. The formats take the system
//! explicitly; `current` is the process-wide choice the interface shows.
//! Tests pass a system rather than applying one: they run in parallel.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, Ordering};

/// The preference that holds the choice.
pub const PREFERENCE: &str = "byteUnit";

/// Powers of the multiples, for `ByteUnit::multiple` and the symbols.
pub const KILO: usize = 1;
pub const MEGA: usize = 2;
pub const GIGA: usize = 3;
pub const TERA: usize = 4;

const SYMBOLS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
const IEC_SYMBOLS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
const RATES: [&str; 7] = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s", "PB/s", "EB/s"];
const IEC_RATES: [&str; 7] = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s", "PiB/s", "EiB/s"];

static CURRENT: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ByteUnit {
    /// 1 MB = 1024 KB.
    #[default]
    Traditional,
    /// 1 MiB = 1024 KiB.
    Iec,
    /// 1 MB = 1000 KB.
    Si,
}

impl ByteUnit {
    /// The choices in the order the setting lists them.
    pub const ALL: [Self; 3] = [Self::Iec, Self::Si, Self::Traditional];

    pub fn key(self) -> &'static str {
        match self {
            Self::Traditional => "traditional",
            Self::Iec => "iec",
            Self::Si => "si",
        }
    }

    /// A saved choice; anything else is the default.
    pub fn parse(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|unit| unit.key() == key)
            .unwrap_or_default()
    }

    /// The system the interface shows.
    pub fn current() -> Self {
        match CURRENT.load(Ordering::Relaxed) {
            1 => Self::Iec,
            2 => Self::Si,
            _ => Self::Traditional,
        }
    }

    /// Makes this the system the interface shows; the caller redraws.
    pub fn apply(self) {
        let index = match self {
            Self::Traditional => 0,
            Self::Iec => 1,
            Self::Si => 2,
        };
        CURRENT.store(index, Ordering::Relaxed);
    }

    /// The size of a multiple: `multiple(MEGA)` is a megabyte.
    pub fn multiple(self, power: usize) -> f64 {
        let base: f64 = if self == Self::Si { 1000. } else { 1024. };
        base.powi(power as i32)
    }

    pub fn symbol(self, power: usize) -> &'static str {
        if self == Self::Iec {
            IEC_SYMBOLS[power]
        } else {
            SYMBOLS[power]
        }
    }

    pub fn rate_symbol(self, power: usize) -> &'static str {
        if self == Self::Iec {
            IEC_RATES[power]
        } else {
            RATES[power]
        }
    }

    /// `bytes` in a multiple, to `digits` decimals: "4.0 MB", with decimal formatting injected.
    pub fn figure_with(
        self,
        bytes: f64,
        power: usize,
        digits: usize,
        format_number: impl FnOnce(String) -> String,
    ) -> String {
        format_number(format!(
            "{:.digits$} {}",
            bytes / self.multiple(power),
            self.symbol(power)
        ))
    }

    /// Gigabytes to a tenth, without the symbol: "12.3", with decimal formatting injected.
    pub fn gigabytes_with(
        self,
        bytes: f64,
        format_number: impl FnOnce(String) -> String,
    ) -> String {
        format_number(format!("{:.1}", bytes / self.multiple(GIGA)))
    }

    /// Memory: promotes to terabytes from 1 TB up, then tenths of a gigabyte
    /// from ten up, hundredths from one, else tenths of a megabyte:
    /// "1.50 TB", "12.3 GB", "3.45 GB", "512.0 MB".
    pub fn memory_with(self, bytes: f64, format_number: impl FnOnce(String) -> String) -> String {
        // Promoted by what is written, not the value alone: 1023.96 MB is
        // "1.00 GB" rather than "1024.0 MB", 9.996 GB "10.0 GB".
        let terabytes = bytes / self.multiple(TERA);
        if terabytes >= 1. || self.reaches_next(bytes, GIGA, 1) {
            let digits = if reads_at_least(terabytes, 2, 10.) {
                1
            } else {
                2
            };
            return self.figure_with(bytes, TERA, digits, format_number);
        }
        let gigabytes = bytes / self.multiple(GIGA);
        if gigabytes >= 1. || self.reaches_next(bytes, MEGA, 1) {
            let digits = if reads_at_least(gigabytes, 2, 10.) {
                1
            } else {
                2
            };
            self.figure_with(bytes, GIGA, digits, format_number)
        } else {
            self.figure_with(bytes, MEGA, 1, format_number)
        }
    }

    /// Whether `bytes` written in the multiple `power` to `digits` decimals
    /// would read a whole next multiple ("1024 KB", "1000.0 MB"), and so
    /// should be written in that one.
    fn reaches_next(self, bytes: f64, power: usize, digits: usize) -> bool {
        reads_at_least(bytes / self.multiple(power), digits, self.multiple(KILO))
    }

    /// A size, a bare "0" when empty: whole bytes and kilobytes, then tenths
    /// up to terabytes: "512 B", "12 KB", "3.4 MB".
    pub fn size_with(self, bytes: f64, format_number: impl FnOnce(String) -> String) -> String {
        if bytes == 0. {
            return "0".into();
        }
        let digits = |power| if power <= KILO { 0 } else { 1 };
        let mut power = 0;
        while power < TERA
            && (bytes >= self.multiple(power + 1) || self.reaches_next(bytes, power, digits(power)))
        {
            power += 1;
        }
        self.figure_with(bytes, power, digits(power), format_number)
    }

    /// A rate, a bare "0" when idle (`rate_shown_with` otherwise).
    pub fn rate_with(self, bytes: f64, format_number: impl FnOnce(String) -> String) -> String {
        if bytes < 1. {
            "0".into()
        } else {
            self.rate_shown_with(bytes, format_number)
        }
    }

    /// A rate with its unit even when idle: whole bytes below a kilobyte,
    /// whole kilobytes, then tenths of a megabyte and hundredths of a
    /// gigabyte or terabyte: "0 B/s", "512 B/s", "312 KB/s", "1.2 MB/s",
    /// "1.25 TB/s".
    pub fn rate_shown_with(
        self,
        bytes: f64,
        format_number: impl FnOnce(String) -> String,
    ) -> String {
        if bytes < 1. {
            format!("0 {}", self.rate_symbol(0))
        } else if bytes < self.multiple(KILO) && !self.reaches_next(bytes, 0, 0) {
            format!("{} {}", bytes.round(), self.rate_symbol(0))
        } else if bytes < self.multiple(MEGA) && !self.reaches_next(bytes, KILO, 0) {
            format!(
                "{} {}",
                (bytes / self.multiple(KILO)).round().max(1.),
                self.rate_symbol(KILO)
            )
        } else if bytes < self.multiple(GIGA) && !self.reaches_next(bytes, MEGA, 1) {
            format_number(format!(
                "{:.1} {}",
                bytes / self.multiple(MEGA),
                self.rate_symbol(MEGA)
            ))
        } else if bytes < self.multiple(TERA) && !self.reaches_next(bytes, GIGA, 2) {
            format_number(format!(
                "{:.2} {}",
                bytes / self.multiple(GIGA),
                self.rate_symbol(GIGA)
            ))
        } else {
            format_number(format!(
                "{:.2} {}",
                bytes / self.multiple(TERA),
                self.rate_symbol(TERA)
            ))
        }
    }

    /// A drive's capacity: tenths of a terabyte, else whole gigabytes.
    pub fn capacity_with(self, bytes: f64, format_number: impl FnOnce(String) -> String) -> String {
        if bytes >= self.multiple(TERA) || self.reaches_next(bytes, GIGA, 0) {
            self.figure_with(bytes, TERA, 1, format_number)
        } else {
            self.rounded(bytes, GIGA)
        }
    }

    /// A processor cache: tenths of a gigabyte from 1 GB up, tenths of a
    /// megabyte from 1 MB up, else whole kilobytes.
    pub fn cache_with(self, bytes: f64, format_number: impl FnOnce(String) -> String) -> String {
        if bytes >= self.multiple(GIGA) || self.reaches_next(bytes, MEGA, 1) {
            self.figure_with(bytes, GIGA, 1, format_number)
        } else if bytes >= self.multiple(MEGA) || self.reaches_next(bytes, KILO, 0) {
            self.figure_with(bytes, MEGA, 1, format_number)
        } else {
            self.rounded(bytes, KILO)
        }
    }

    /// Whole multiples, halves rounded up: "513 GB".
    fn rounded(self, bytes: f64, power: usize) -> String {
        format!(
            "{} {}",
            (bytes / self.multiple(power)).round(),
            self.symbol(power)
        )
    }

    /// A sector or cluster, exactly: "4 KB" where it is a whole number of
    /// kilobytes, "4096 B" otherwise, as in decimal units.
    pub fn block(self, bytes: u64) -> String {
        let kilo = self.multiple(KILO) as u64;
        if bytes >= kilo && bytes.is_multiple_of(kilo) {
            format!("{} {}", bytes / kilo, self.symbol(KILO))
        } else {
            format!("{bytes} B")
        }
    }

    /// A sample written in the traditional symbols, in this system's:
    /// "888.8 MB/s" becomes "888.8 MiB/s" in IEC units.
    pub fn relabel(self, sample: &'static str) -> Cow<'static, str> {
        if self != Self::Iec {
            return Cow::Borrowed(sample);
        }
        let mut out = sample.to_owned();
        for prefix in ["K", "M", "G", "T", "P", "E"] {
            out = out.replace(&format!(" {prefix}B"), &format!(" {prefix}iB"));
        }
        Cow::Owned(out)
    }
}

/// Whether `value` written to `digits` decimals (`{:.digits$}`) reads at
/// least `limit`: 1023.96 to a tenth reads 1024.0. Only a value within half a
/// unit below the limit is written out to compare.
fn reads_at_least(value: f64, digits: usize, limit: f64) -> bool {
    if value >= limit {
        return true;
    }
    // NaN fails this too.
    if value.partial_cmp(&(limit - 0.5)).is_none_or(|o| o.is_lt()) {
        return false;
    }
    format!("{value:.digits$}")
        .parse::<f64>()
        .is_ok_and(|shown| shown >= limit)
}

#[cfg(test)]
mod tests {
    use super::{ByteUnit, GIGA, KILO, MEGA, TERA};

    const GIB: f64 = 1_073_741_824.;
    const MIB: f64 = 1_048_576.;

    #[test]
    fn choices_round_trip_and_unknown_keys_keep_the_default() {
        for unit in ByteUnit::ALL {
            assert_eq!(ByteUnit::parse(unit.key()), unit);
        }
        assert_eq!(ByteUnit::parse(""), ByteUnit::Traditional);
        assert_eq!(ByteUnit::parse("binary"), ByteUnit::Traditional);
    }

    #[test]
    fn multiples_and_symbols_follow_the_system() {
        assert_eq!(ByteUnit::Traditional.multiple(MEGA), MIB);
        assert_eq!(ByteUnit::Iec.multiple(GIGA), GIB);
        assert_eq!(ByteUnit::Si.multiple(TERA), 1e12);
        assert_eq!(ByteUnit::Traditional.symbol(KILO), "KB");
        assert_eq!(ByteUnit::Iec.symbol(KILO), "KiB");
        assert_eq!(ByteUnit::Si.symbol(KILO), "KB");
        assert_eq!(ByteUnit::Iec.rate_symbol(GIGA), "GiB/s");
    }

    #[test]
    fn traditional_formats_keep_their_binary_values() {
        let unit = ByteUnit::Traditional;
        let id = |s: String| s;
        assert_eq!(unit.memory_with(16. * GIB, id), "16.0 GB");
        assert_eq!(unit.memory_with(3.45 * GIB, id), "3.45 GB");
        assert_eq!(unit.memory_with(512. * MIB, id), "512.0 MB");
        assert_eq!(unit.size_with(0., id), "0");
        assert_eq!(unit.size_with(512., id), "512 B");
        assert_eq!(unit.size_with(12. * 1024., id), "12 KB");
        assert_eq!(unit.size_with(2. * GIB * 1024., id), "2.0 TB");
        assert_eq!(unit.rate_with(0.5, id), "0");
        assert_eq!(unit.rate_shown_with(0., id), "0 B/s");
        assert_eq!(unit.rate_shown_with(10., id), "10 B/s");
        assert_eq!(unit.rate_shown_with(512., id), "512 B/s");
        assert_eq!(unit.rate_shown_with(300., id), "300 B/s");
        assert_eq!(unit.rate_shown_with(1_000_000., id), "977 KB/s");
        assert_eq!(unit.rate_shown_with(3. * MIB, id), "3.0 MB/s");
        assert_eq!(unit.rate_shown_with(2. * GIB, id), "2.00 GB/s");
        assert_eq!(unit.capacity_with(2e12, id), "1.8 TB");
        assert_eq!(unit.capacity_with(512. * GIB, id), "512 GB");
        assert_eq!(unit.cache_with(12. * MIB, id), "12.0 MB");
        assert_eq!(unit.cache_with(640. * 1024., id), "640 KB");
        assert_eq!(unit.block(4096), "4 KB");
        assert_eq!(unit.block(512), "512 B");
    }

    #[test]
    fn iec_formats_count_in_binary_under_iec_symbols() {
        let unit = ByteUnit::Iec;
        let id = |s: String| s;
        assert_eq!(unit.memory_with(16. * GIB, id), "16.0 GiB");
        assert_eq!(unit.size_with(12. * 1024., id), "12 KiB");
        assert_eq!(unit.rate_shown_with(0., id), "0 B/s");
        assert_eq!(unit.rate_shown_with(512., id), "512 B/s");
        assert_eq!(unit.rate_shown_with(3. * MIB, id), "3.0 MiB/s");
        assert_eq!(unit.capacity_with(2e12, id), "1.8 TiB");
        assert_eq!(unit.block(4096), "4 KiB");
    }

    #[test]
    fn si_formats_count_in_thousands() {
        let unit = ByteUnit::Si;
        let id = |s: String| s;
        assert_eq!(unit.memory_with(16. * GIB, id), "17.2 GB");
        assert_eq!(unit.memory_with(999_000_000., id), "999.0 MB");
        assert_eq!(unit.size_with(999., id), "999 B");
        assert_eq!(unit.size_with(1000., id), "1 KB");
        assert_eq!(unit.size_with(1_500_000., id), "1.5 MB");
        assert_eq!(unit.rate_shown_with(1_000_000., id), "1.0 MB/s");
        assert_eq!(unit.rate_shown_with(999_000., id), "999 KB/s");
        assert_eq!(unit.rate_shown_with(12_500_000., id), "12.5 MB/s");
        assert_eq!(unit.capacity_with(2e12, id), "2.0 TB");
        assert_eq!(unit.capacity_with(512e9, id), "512 GB");
        assert_eq!(unit.block(4096), "4096 B");
        assert_eq!(unit.block(512), "512 B");
    }

    #[test]
    fn samples_take_the_symbols_of_the_system() {
        assert_eq!(ByteUnit::Traditional.relabel("888.8 MB/s"), "888.8 MB/s");
        assert_eq!(ByteUnit::Si.relabel("8888 KB"), "8888 KB");
        assert_eq!(ByteUnit::Iec.relabel("888.8 MB/s"), "888.8 MiB/s");
        assert_eq!(ByteUnit::Iec.relabel("8888 KB"), "8888 KiB");
        assert_eq!(ByteUnit::Iec.relabel("888.8 Mbps"), "888.8 Mbps");
    }

    #[test]
    fn extreme_terabyte_memory_rates_and_gigabyte_caches_promote_units() {
        let id = |s: String| s;
        let tib = GIB * 1024.;
        // Whole bytes below a kilobyte, promoted where they would round up to it.
        assert_eq!(
            ByteUnit::Traditional.rate_shown_with(1023.4, id),
            "1023 B/s"
        );
        assert_eq!(ByteUnit::Traditional.rate_shown_with(1023.6, id), "1 KB/s");
        assert_eq!(ByteUnit::Si.rate_shown_with(999., id), "999 B/s");
        assert_eq!(ByteUnit::Si.rate_shown_with(999.6, id), "1 KB/s");
        assert_eq!(ByteUnit::Traditional.memory_with(1.5 * tib, id), "1.50 TB");
        assert_eq!(ByteUnit::Traditional.memory_with(12.3 * tib, id), "12.3 TB");
        assert_eq!(ByteUnit::Iec.memory_with(2. * tib, id), "2.00 TiB");
        assert_eq!(ByteUnit::Si.memory_with(2e12, id), "2.00 TB");
        assert_eq!(
            ByteUnit::Traditional.rate_shown_with(1.25 * tib, id),
            "1.25 TB/s"
        );
        assert_eq!(ByteUnit::Iec.rate_shown_with(2. * tib, id), "2.00 TiB/s");
        assert_eq!(ByteUnit::Traditional.cache_with(1.5 * GIB, id), "1.5 GB");
    }
}
