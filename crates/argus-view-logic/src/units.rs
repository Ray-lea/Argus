//! Byte quantities formatted with regional separators, wrapping
//! [`argus_core::units::ByteUnit`].

pub use argus_core::units::{ByteUnit, GIGA, KILO, MEGA, PREFERENCE, TERA};

use crate::prefs::Prefs;
use crate::regional::numeric;

/// Regional formatting & preference loading extensions on [`ByteUnit`].
pub trait ByteUnitExt {
    fn load(prefs: &Prefs) -> Self;
    fn figure(self, bytes: f64, power: usize, digits: usize) -> String;
    fn gigabytes(self, bytes: f64) -> String;
    fn memory(self, bytes: f64) -> String;
    fn size(self, bytes: f64) -> String;
    fn rate(self, bytes: f64) -> String;
    fn rate_shown(self, bytes: f64) -> String;
    fn capacity(self, bytes: f64) -> String;
    fn cache(self, bytes: f64) -> String;
}

impl ByteUnitExt for ByteUnit {
    fn load(prefs: &Prefs) -> Self {
        Self::parse(&prefs.get::<String>(PREFERENCE, String::new()))
    }

    fn figure(self, bytes: f64, power: usize, digits: usize) -> String {
        self.figure_with(bytes, power, digits, numeric)
    }

    fn gigabytes(self, bytes: f64) -> String {
        self.gigabytes_with(bytes, numeric)
    }

    fn memory(self, bytes: f64) -> String {
        self.memory_with(bytes, numeric)
    }

    fn size(self, bytes: f64) -> String {
        self.size_with(bytes, numeric)
    }

    fn rate(self, bytes: f64) -> String {
        self.rate_with(bytes, numeric)
    }

    fn rate_shown(self, bytes: f64) -> String {
        self.rate_shown_with(bytes, numeric)
    }

    fn capacity(self, bytes: f64) -> String {
        self.capacity_with(bytes, numeric)
    }

    fn cache(self, bytes: f64) -> String {
        self.cache_with(bytes, numeric)
    }
}

/// A connection's link speed: "1.2 Tbps", "1.2 Gbps", "1 Gbps", "866 Mbps".
pub fn link_speed(bits_per_second: f64) -> String {
    if bits_per_second >= 999.95e9 {
        let tbps = format!("{:.1}", bits_per_second / 1e12);
        format!("{} Tbps", numeric(tbps.trim_end_matches(".0").to_owned()))
    } else if bits_per_second >= 999.5e6 {
        let gbps = format!("{:.1}", bits_per_second / 1e9);
        format!("{} Gbps", numeric(gbps.trim_end_matches(".0").to_owned()))
    } else {
        crate::regional::number!("{:.0} Mbps", (bits_per_second / 1e6).round())
    }
}

/// Whether a connection's link speed reads per direction rather than as one
/// figure: Wi-Fi negotiates each direction's rate separately, so its rows
/// stay split even while the two happen to match, and so does any other link
/// whose directions differ.
pub fn link_speed_per_direction(kind: &str, receive: u64, transmit: u64) -> bool {
    kind == "wifi" || receive != transmit
}

#[cfg(test)]
mod tests {
    use super::{ByteUnit, ByteUnitExt, link_speed, link_speed_per_direction};
    use crate::regional::numeric;

    #[test]
    fn wifi_and_asymmetric_links_read_per_direction() {
        const MBPS: u64 = 1_000_000;
        assert!(link_speed_per_direction("wifi", 1201 * MBPS, 648 * MBPS));
        // Split even while equal, so the rows do not come and go as rates move.
        assert!(link_speed_per_direction("wifi", 1201 * MBPS, 1201 * MBPS));
        assert!(link_speed_per_direction("other", 100 * MBPS, 40 * MBPS));
        assert!(!link_speed_per_direction(
            "ethernet",
            1000 * MBPS,
            1000 * MBPS
        ));
        assert!(!link_speed_per_direction("virtual", 0, 0));
    }

    #[test]
    fn link_speeds_drop_a_whole_gigabits_tenth() {
        assert_eq!(link_speed(1.2e12), numeric("1.2 Tbps".into()));
        assert_eq!(link_speed(1e12), "1 Tbps");
        assert_eq!(link_speed(999.96e9), "1 Tbps");
        assert_eq!(link_speed(1.201e9), numeric("1.2 Gbps".into()));
        assert_eq!(link_speed(1e9), "1 Gbps");
        assert_eq!(link_speed(999.6e6), "1 Gbps");
        assert_eq!(link_speed(866.7e6), "867 Mbps");
    }

    const GIB: f64 = 1_073_741_824.;
    const MIB: f64 = 1_048_576.;

    #[test]
    fn traditional_formats_keep_their_binary_values() {
        let unit = ByteUnit::Traditional;
        assert_eq!(unit.memory(16. * GIB), numeric("16.0 GB".into()));
        assert_eq!(unit.memory(3.45 * GIB), numeric("3.45 GB".into()));
        assert_eq!(unit.memory(512. * MIB), numeric("512.0 MB".into()));
        assert_eq!(unit.size(0.), "0");
        assert_eq!(unit.size(512.), "512 B");
        assert_eq!(unit.size(12. * 1024.), "12 KB");
        assert_eq!(unit.size(2. * GIB * 1024.), numeric("2.0 TB".into()));
        assert_eq!(unit.rate(0.5), "0");
        assert_eq!(unit.rate_shown(0.), "0 B/s");
        assert_eq!(unit.rate_shown(10.), "10 B/s");
        assert_eq!(unit.rate_shown(512.), "512 B/s");
        assert_eq!(unit.rate_shown(1_000_000.), "977 KB/s");
        assert_eq!(unit.rate_shown(3. * MIB), numeric("3.0 MB/s".into()));
        assert_eq!(unit.rate_shown(2. * GIB), numeric("2.00 GB/s".into()));
        assert_eq!(unit.capacity(2e12), numeric("1.8 TB".into()));
        assert_eq!(unit.capacity(512. * GIB), "512 GB");
        assert_eq!(unit.cache(12. * MIB), numeric("12.0 MB".into()));
        assert_eq!(unit.cache(640. * 1024.), "640 KB");
        assert_eq!(unit.block(4096), "4 KB");
        assert_eq!(unit.block(512), "512 B");
    }

    #[test]
    fn iec_formats_count_in_binary_under_iec_symbols() {
        let unit = ByteUnit::Iec;
        assert_eq!(unit.memory(16. * GIB), numeric("16.0 GiB".into()));
        assert_eq!(unit.size(12. * 1024.), "12 KiB");
        assert_eq!(unit.rate_shown(0.), "0 B/s");
        assert_eq!(unit.rate_shown(512.), "512 B/s");
        assert_eq!(unit.rate_shown(3. * MIB), numeric("3.0 MiB/s".into()));
        assert_eq!(unit.capacity(2e12), numeric("1.8 TiB".into()));
        assert_eq!(unit.block(4096), "4 KiB");
    }

    #[test]
    fn si_formats_count_in_thousands() {
        let unit = ByteUnit::Si;
        // Memory sold as 16 GiB is 17.2 decimal gigabytes.
        assert_eq!(unit.memory(16. * GIB), numeric("17.2 GB".into()));
        assert_eq!(unit.memory(999_000_000.), numeric("999.0 MB".into()));
        assert_eq!(unit.size(999.), "999 B");
        assert_eq!(unit.size(1000.), "1 KB");
        assert_eq!(unit.size(1_500_000.), numeric("1.5 MB".into()));
        assert_eq!(unit.rate_shown(1_000_000.), numeric("1.0 MB/s".into()));
        assert_eq!(unit.rate_shown(999_000.), "999 KB/s");
        // A byte rate is an eighth of the bit rate, exactly.
        assert_eq!(unit.rate_shown(12_500_000.), numeric("12.5 MB/s".into()));
        assert_eq!(unit.capacity(2e12), numeric("2.0 TB".into()));
        assert_eq!(unit.capacity(512e9), "512 GB");
        // Binary block sizes are shown exactly rather than as 4.1 KB.
        assert_eq!(unit.block(4096), "4096 B");
        assert_eq!(unit.block(512), "512 B");
    }

    #[test]
    fn values_that_round_up_to_the_next_multiple_take_it() {
        let n = |s: &str| numeric(s.into());
        let unit = ByteUnit::Traditional;
        let kib = 1024.;
        let tib = GIB * 1024.;
        // Never "1024.0 MB" or "10.00 GB": what rounds up to the next
        // multiple, or to the next band of decimals, is written there.
        assert_eq!(unit.memory(1023.97 * MIB), n("1.00 GB"));
        assert_eq!(unit.memory(1023.94 * MIB), n("1023.9 MB"));
        assert_eq!(unit.memory(9.996 * GIB), n("10.0 GB"));
        assert_eq!(unit.memory(9.994 * GIB), n("9.99 GB"));
        assert_eq!(unit.memory(1023.97 * GIB), n("1.00 TB"));
        assert_eq!(unit.memory(9.996 * tib), n("10.0 TB"));
        assert_eq!(unit.size(1023.6), "1 KB");
        assert_eq!(unit.size(1023.6 * kib), n("1.0 MB"));
        assert_eq!(unit.size(1023.4 * kib), "1023 KB");
        assert_eq!(unit.size(1023.97 * MIB), n("1.0 GB"));
        assert_eq!(unit.rate_shown(1023.6 * kib), n("1.0 MB/s"));
        assert_eq!(unit.rate_shown(1023.4 * kib), "1023 KB/s");
        assert_eq!(unit.rate_shown(1023.97 * MIB), n("1.00 GB/s"));
        assert_eq!(unit.rate_shown(1023.997 * GIB), n("1.00 TB/s"));
        assert_eq!(unit.capacity(1023.6 * GIB), n("1.0 TB"));
        assert_eq!(unit.cache(1023.6 * kib), n("1.0 MB"));
        assert_eq!(unit.cache(1023.97 * MIB), n("1.0 GB"));
        let si = ByteUnit::Si;
        assert_eq!(si.rate_shown(999_600.), n("1.0 MB/s"));
        assert_eq!(si.capacity(999.6e9), n("1.0 TB"));
        assert_eq!(si.memory(999.96e6), n("1.00 GB"));
    }
}
