//! How a monitor writes its percents, degrees and rates from their figures,
//! as a `ValueFormat` says (the taskbar monitor's), and the average of a
//! reading's latest values for a format that asks for one. At the default
//! format the writing is the one every monitor uses:
//! `monitor_projection::gauges` takes it from here.

use std::collections::HashMap;

use argus_core::monitors::{Decimals, MAX_AVERAGE, ValueFormat};

use crate::regional::number;
use crate::units::{ByteUnit, ByteUnitExt, KILO, MEGA, TERA};

/// What a figure counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Celsius,
    /// Bytes a second, written in bits when `bits` (a network's, as the
    /// interface's preference says).
    Rate {
        bits: bool,
    },
}

/// A value a monitor writes, kept for writing it another way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub unit: Unit,
    pub value: f64,
}

/// The units of bit rates, a thousand apart.
const BIT_RATES: [&str; 5] = ["b/s", "Kbps", "Mbps", "Gbps", "Tbps"];

/// The formats the components page offers by name (`components.taskbar.
/// format.<name>`): the default, rates written briefly, and values
/// averaged over the latest samples, or rates as wide whatever they are. Any
/// other is one's own.
pub const PRESETS: [(&str, ValueFormat); 4] = [
    ("standard", preset(false, Decimals::Auto, 1)),
    ("compact", preset(true, Decimals::Auto, 1)),
    ("steady", preset(false, Decimals::Auto, MAX_AVERAGE)),
    ("even", preset(false, Decimals::Even, 1)),
];

const fn preset(brief: bool, decimals: Decimals, average: u8) -> ValueFormat {
    ValueFormat {
        brief,
        megabytes: false,
        decimals,
        bare: false,
        average,
    }
}

/// `value` to a tenth, halves away from zero: how a percent or a degree is
/// written with one decimal and how it is measured against a limit with a
/// tenth (`monitor_projection::measured`), so that a value shown as 80.3 %
/// is high at 80.3 %.
pub fn tenths(value: f64) -> f64 {
    (value * 10.).round() / 10.
}

/// `figure` as `format` writes it; its average aside (`Recent`).
pub fn write(figure: Figure, format: &ValueFormat, units: ByteUnit) -> String {
    let Figure { unit, value } = figure;
    match unit {
        Unit::Percent => {
            let number = match format.decimals {
                Decimals::One => number!("{:.1}", tenths(value)),
                // Halves up, as everywhere.
                _ => format!("{}", value.round()),
            };
            if format.bare {
                number
            } else {
                format!("{number}%")
            }
        }
        Unit::Celsius => match format.decimals {
            Decimals::One => number!("{:.1} °C", tenths(value)),
            _ => number!("{:.0} °C", value.round()),
        },
        Unit::Rate { bits } => rate(value.max(0.), bits, format, units),
    }
}

/// A width sample for both monitors. Combine the longest number before
/// promotion with the wider M suffix, even when G takes more decimals.
pub fn widest(unit: Unit, format: &ValueFormat, units: ByteUnit) -> String {
    match unit {
        Unit::Percent | Unit::Celsius => write(Figure { unit, value: 100. }, format, units),
        Unit::Rate { bits } => {
            let base = if bits || format.brief {
                1000.
            } else {
                units.multiple(KILO)
            };
            let number = match format.decimals {
                Decimals::None => format!("{:.0}", base - 1.),
                Decimals::Even => number!("{:.1}", 99.9),
                Decimals::Auto if format.brief => "999".to_owned(),
                Decimals::Auto if !bits => number!("{:.2}", base - 0.01),
                Decimals::One | Decimals::Auto => number!("{:.1}", base - 0.1),
            };
            let symbol = if bits {
                BIT_RATES[MEGA]
            } else {
                units.rate_symbol(MEGA)
            };
            spelled(number, symbol, format.brief)
        }
    }
}

/// `widest` for the rates there are: one in gigabytes takes two decimals,
/// but no more figures than "1023.9" or "999.9" under a hundred of them.
pub fn widest_seen(unit: Unit, format: &ValueFormat, units: ByteUnit) -> String {
    if format.brief || format.decimals != Decimals::Auto {
        return widest(unit, format, units);
    }
    let tenths = ValueFormat {
        decimals: Decimals::One,
        ..*format
    };
    widest(unit, &tenths, units)
}

/// A rate of `bytes` a second.
fn rate(bytes: f64, bits: bool, format: &ValueFormat, units: ByteUnit) -> String {
    if !format.brief && !format.megabytes && format.decimals == Decimals::Auto {
        // As every monitor writes it.
        return match (bits, bytes < 1.) {
            (true, true) => format!("0 {}", BIT_RATES[KILO]),
            (true, false) => {
                let top = BIT_RATES.len() - 1;
                let scaled = scaled(bytes * 8., 1000., 0, top, false);
                let (amount, power) = promoted(scaled, 1000., top, |_| 1);
                number!("{amount:.1} {}", BIT_RATES[power])
            }
            (false, true) => units.rate_shown(0.),
            (false, false) => units.rate(bytes),
        };
    }
    // Bytes never show below kilobytes; nor bits written briefly or evenly.
    let even = format.decimals == Decimals::Even;
    let floor = if format.megabytes {
        MEGA
    } else if format.brief || even || !bits {
        KILO
    } else {
        0
    };
    let (base, top) = if bits {
        (1000., BIT_RATES.len() - 1)
    } else {
        (units.multiple(KILO), TERA)
    };
    let amount = if bits { bytes * 8. } else { bytes };
    let mut scaled = scaled(amount, base, floor, top, format.brief || even);
    if !format.brief && !even {
        // Written briefly or evenly, it moves on at 999.5 already.
        scaled = promoted(scaled, base, top, |power| match format.decimals {
            Decimals::None | Decimals::Even => 0,
            Decimals::One => 1,
            Decimals::Auto if bits => 1,
            Decimals::Auto => match power {
                KILO => 0,
                MEGA => 1,
                _ => 2,
            },
        });
    }
    let (amount, power) = scaled;
    let number = match format.decimals {
        Decimals::None => number!("{amount:.0}"),
        Decimals::One => number!("{amount:.1}"),
        // Three figures: 1.25, 12.5, 125.
        Decimals::Even if amount < 9.995 => number!("{amount:.2}"),
        Decimals::Even if amount < 99.95 => number!("{amount:.1}"),
        Decimals::Even => number!("{amount:.0}"),
        // Written briefly, as short as it reads: nothing when idle, whole
        // kilobytes (one at least for any traffic), else a tenth below ten
        // and whole numbers from ten on.
        Decimals::Auto if format.brief => match power {
            _ if bytes < 1. => "0".to_owned(),
            KILO if !bits => format!("{}", amount.round().max(1.)),
            _ if amount < 9.95 => number!("{amount:.1}"),
            _ => format!("{}", amount.round()),
        },
        Decimals::Auto if bits => number!("{amount:.1}"),
        // Whole kilobytes, one at least for any traffic; tenths of a
        // megabyte, hundredths of a gigabyte: as everywhere.
        Decimals::Auto => match power {
            KILO if bytes < 1. => "0".to_owned(),
            KILO => format!("{}", amount.round().max(1.)),
            MEGA => number!("{amount:.1}"),
            _ => number!("{amount:.2}"),
        },
    };
    let symbol = if bits {
        BIT_RATES[power]
    } else {
        units.rate_symbol(power)
    };
    spelled(number, symbol, format.brief)
}

/// `amount` in its unit: the multiple of `base` it reaches below the next,
/// from `floor` up to `top`, and which multiple that is. Written `brief`, it
/// takes the next multiple from a thousand on (999.5 would round up to it),
/// so that it never takes a fourth digit: a thousand kilobytes are "1.0M".
fn scaled(mut amount: f64, base: f64, floor: usize, top: usize, brief: bool) -> (f64, usize) {
    let limit = if brief { 999.5 } else { base };
    let mut power = 0;
    while power < floor {
        amount /= base;
        power += 1;
    }
    while amount >= limit && power < top {
        amount /= base;
        power += 1;
    }
    (amount, power)
}

/// `scaled` in the next multiple when, written with the `digits` its
/// multiple takes, it would round up to `base` ("1000.0 Kbps" is "1.0 Mbps").
fn promoted(
    (amount, power): (f64, usize),
    base: f64,
    top: usize,
    digits: impl Fn(usize) -> i32,
) -> (f64, usize) {
    let scale = 10_f64.powi(digits(power));
    // Scaling the amount can round the float just below the cutoff up
    // to the midpoint before the formatter would round it.
    if power < top && amount >= base - 0.5 / scale {
        (amount / base, power + 1)
    } else {
        (amount, power)
    }
}

/// A value without its unit: its figure alone. One that has figures after
/// its first unit (an uptime), or says why there is none, stays whole.
pub fn figure_of(text: &str) -> &str {
    let (figure, unit) = parted(text);
    if figure.is_empty() || unit.chars().any(|c| c.is_ascii_digit()) {
        text
    } else {
        figure
    }
}

/// A value's figure and what comes after it.
fn parted(value: &str) -> (&str, &str) {
    let figure = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-' | '−' | '—');
    let at = value.find(|c| !figure(c)).unwrap_or(value.len());
    value.split_at(at)
}

/// A number with its unit, or with the unit's first letter alone ("1.2M")
/// when `brief`.
fn spelled(number: String, symbol: &str, brief: bool) -> String {
    if brief {
        let letter = symbol.chars().next().unwrap_or_default();
        format!("{number}{letter}")
    } else {
        format!("{number} {symbol}")
    }
}

/// The latest values of the figures a monitor shows, by reading and part,
/// for writing each as their average.
#[derive(Debug, Default)]
pub struct Recent {
    /// The sample last kept.
    seq: Option<u64>,
    /// The latest first, at most `MAX_AVERAGE`.
    values: HashMap<String, Vec<f64>>,
}

impl Recent {
    /// Keeps the figures of sample `seq` by their keys, unless that sample
    /// was kept already; a key without a figure in it starts again.
    pub fn keep(&mut self, seq: u64, figures: impl IntoIterator<Item = (String, f64)>) {
        if self.seq == Some(seq) {
            return;
        }
        self.seq = Some(seq);
        let mut kept = HashMap::with_capacity(self.values.len());
        for (key, value) in figures {
            let mut values = self.values.remove(&key).unwrap_or_default();
            values.insert(0, value);
            values.truncate(usize::from(MAX_AVERAGE));
            kept.insert(key, values);
        }
        self.values = kept;
    }

    /// The average of `key`'s latest `count` values; none before it has any.
    pub fn average(&self, key: &str, count: u8) -> Option<f64> {
        let values = self.values.get(key)?;
        let latest = &values[..values.len().min(usize::from(count.max(1)))];
        (!latest.is_empty()).then(|| latest.iter().sum::<f64>() / latest.len() as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::{Figure, Recent, Unit, widest, widest_seen, write};
    use crate::units::ByteUnit;
    use argus_core::monitors::{Decimals, ValueFormat};

    const MIB: f64 = 1_048_576.;

    fn written(unit: Unit, value: f64, format: &ValueFormat) -> String {
        write(Figure { unit, value }, format, ByteUnit::Traditional)
    }

    fn format(change: impl FnOnce(&mut ValueFormat)) -> ValueFormat {
        let mut format = ValueFormat::default();
        change(&mut format);
        format
    }

    #[test]
    fn the_default_writes_values_as_every_monitor_does() {
        let plain = ValueFormat::default();
        assert_eq!(super::PRESETS[0], ("standard", plain));
        let bytes = Unit::Rate { bits: false };
        let bits = Unit::Rate { bits: true };
        for (unit, value, text) in [
            (Unit::Percent, 74.5, "75%"),
            (Unit::Percent, 0.2, "0%"),
            (Unit::Celsius, 61.4, "61 °C"),
            (bytes, 0.4, "0 KB/s"),
            (bytes, 300., "1 KB/s"),
            (bytes, 88_000., "86 KB/s"),
            (bytes, 1.26 * MIB, "1.3 MB/s"),
            (bytes, 2.5 * 1024. * MIB, "2.50 GB/s"),
            (bits, 0.5, "0 Kbps"),
            (bits, 100., "800.0 b/s"),
            (bits, 1_321_000., "10.6 Mbps"),
        ] {
            assert_eq!(written(unit, value, &plain), text, "{unit:?} {value}");
        }
        let widest = |unit| widest(unit, &plain, ByteUnit::Traditional);
        assert_eq!(widest(Unit::Percent), "100%");
        assert_eq!(widest(Unit::Celsius), "100 °C");
        assert_eq!(widest(bytes), "1023.99 MB/s");
        assert_eq!(widest(bits), "999.9 Mbps");
        assert_eq!(super::widest(bytes, &plain, ByteUnit::Iec), "1023.99 MiB/s");
        assert_eq!(super::widest(bytes, &plain, ByteUnit::Si), "999.99 MB/s");
    }

    #[test]
    fn a_strip_holds_every_rate_there_is_in_less() {
        let bytes = Unit::Rate { bits: false };
        for units in ByteUnit::ALL {
            let plain = ValueFormat::default();
            let room = widest_seen(bytes, &plain, units).chars().count();
            assert!(room < widest(bytes, &plain, units).chars().count());
            let giga = units.multiple(crate::units::GIGA);
            for value in [0., 999_949., 0.9999 * giga, 9.996 * giga, 99.99 * giga] {
                let written = write(Figure { unit: bytes, value }, &plain, units);
                assert!(written.chars().count() <= room, "{written}");
            }
        }
        // The other formats keep what they have.
        for format in [super::PRESETS[1].1, super::PRESETS[3].1] {
            let units = ByteUnit::Traditional;
            assert_eq!(
                widest_seen(bytes, &format, units),
                widest(bytes, &format, units)
            );
        }
    }

    #[test]
    fn even_rates_take_three_figures_in_every_unit() {
        let even = super::PRESETS[3].1;
        let bytes = Unit::Rate { bits: false };
        let bits = Unit::Rate { bits: true };
        for (unit, value, text) in [
            (bytes, 0., "0.00 KB/s"),
            (bytes, 300., "0.29 KB/s"),
            (bytes, 88_000., "85.9 KB/s"),
            (bytes, 999.4 * 1024., "999 KB/s"),
            (bytes, 999.6 * 1024., "0.98 MB/s"),
            (bytes, 1.254 * MIB, "1.25 MB/s"),
            (bytes, 9.996 * MIB, "10.0 MB/s"),
            (bytes, 99.96 * MIB, "100 MB/s"),
            (bits, 100., "0.80 Kbps"),
            (bits, 1_321_000., "10.6 Mbps"),
            (Unit::Percent, 74.5, "75%"),
            (Unit::Celsius, 61.4, "61 °C"),
        ] {
            assert_eq!(written(unit, value, &even), text, "{unit:?} {value}");
        }
        let widest = super::widest(bytes, &even, ByteUnit::Traditional);
        assert_eq!(widest, "99.9 MB/s");
        let brief = ValueFormat {
            brief: true,
            ..even
        };
        assert_eq!(written(bytes, 1.254 * MIB, &brief), "1.25M");
    }

    #[test]
    fn a_value_without_its_unit_is_its_figure() {
        for (text, figure) in [
            ("74%", "74"),
            ("12.4 MB/s", "12.4"),
            ("−8.5 W", "−8.5"),
            ("—", "—"),
            ("Off", "Off"),
            ("5 d 14 h", "5 d 14 h"),
        ] {
            assert_eq!(super::figure_of(text), figure);
        }
    }

    #[test]
    fn brief_rates_keep_the_units_first_letter_from_kilo_up() {
        let brief = format(|f| f.brief = true);
        let bytes = Unit::Rate { bits: false };
        let bits = Unit::Rate { bits: true };
        assert_eq!(written(bytes, 0., &brief), "0K");
        assert_eq!(written(bytes, 88_000., &brief), "86K");
        assert_eq!(written(bytes, 1.26 * MIB, &brief), "1.3M");
        assert_eq!(written(bits, 0., &brief), "0K");
        assert_eq!(written(bits, 100., &brief), "0.8K");
        assert_eq!(written(bits, 1_321_000., &brief), "11M");
        assert_eq!(
            write(
                Figure {
                    unit: bytes,
                    value: 1.26 * MIB
                },
                &brief,
                ByteUnit::Iec
            ),
            "1.3M"
        );
        assert_eq!(widest(bytes, &brief, ByteUnit::Traditional), "999M");
        // Percents and degrees are written as ever.
        assert_eq!(written(Unit::Percent, 74.4, &brief), "74%");
    }

    #[test]
    fn brief_rates_drop_their_tenth_from_ten_and_never_take_a_fourth_digit() {
        let brief = format(|f| f.brief = true);
        let bytes = Unit::Rate { bits: false };
        assert_eq!(written(bytes, 9.9 * MIB, &brief), "9.9M");
        assert_eq!(written(bytes, 9.96 * MIB, &brief), "10M");
        assert_eq!(written(bytes, 12.4 * MIB, &brief), "12M");
        assert_eq!(written(bytes, 1.234 * 1024. * MIB, &brief), "1.2G");
        // From a thousand kilobytes on, megabytes rather than "1000K".
        assert_eq!(written(bytes, 999. * 1024., &brief), "999K");
        assert_eq!(written(bytes, 999.6 * 1024., &brief), "1.0M");
        assert_eq!(written(bytes, 1000. * MIB, &brief), "1.0G");
        // Decimals chosen hold.
        let one = format(|f| {
            f.brief = true;
            f.decimals = Decimals::One;
        });
        assert_eq!(written(bytes, 12.4 * MIB, &one), "12.4M");
        assert_eq!(written(bytes, 999.6 * 1024., &one), "1.0M");
        assert_eq!(widest(bytes, &one, ByteUnit::Traditional), "999.9M");
    }

    #[test]
    fn rates_in_megabytes_at_least_keep_their_unit() {
        let mega = format(|f| f.megabytes = true);
        let bytes = Unit::Rate { bits: false };
        assert_eq!(written(bytes, 0., &mega), "0.0 MB/s");
        assert_eq!(written(bytes, 88_000., &mega), "0.1 MB/s");
        assert_eq!(written(bytes, 1.26 * MIB, &mega), "1.3 MB/s");
        assert_eq!(written(bytes, 3. * 1024. * MIB, &mega), "3.00 GB/s");
        assert_eq!(
            written(Unit::Rate { bits: true }, 88_000., &mega),
            "0.7 Mbps"
        );
        let both = format(|f| {
            f.megabytes = true;
            f.brief = true;
        });
        assert_eq!(written(bytes, 88_000., &both), "0.1M");
    }

    #[test]
    fn decimals_apply_to_percents_degrees_and_rates() {
        let none = format(|f| f.decimals = Decimals::None);
        let one = format(|f| f.decimals = Decimals::One);
        let bytes = Unit::Rate { bits: false };
        assert_eq!(written(Unit::Percent, 74.44, &one), "74.4%");
        assert_eq!(written(Unit::Celsius, 61.44, &one), "61.4 °C");
        // A half goes up, as limits with a tenth measure it.
        assert_eq!(written(Unit::Percent, 80.25, &one), "80.3%");
        assert_eq!(written(Unit::Celsius, 70.25, &one), "70.3 °C");
        assert_eq!(written(bytes, 88_000., &one), "85.9 KB/s");
        assert_eq!(written(bytes, 1.26 * MIB, &none), "1 MB/s");
        assert_eq!(written(Unit::Rate { bits: true }, 100., &none), "800 b/s");
        assert_eq!(widest(Unit::Percent, &one, ByteUnit::Traditional), "100.0%");
        assert_eq!(
            widest(Unit::Celsius, &one, ByteUnit::Traditional),
            "100.0 °C"
        );
        assert_eq!(widest(bytes, &none, ByteUnit::Traditional), "1023 MB/s");
        assert_eq!(widest(bytes, &one, ByteUnit::Traditional), "1023.9 MB/s");
    }

    #[test]
    fn rates_that_round_up_to_the_next_multiple_take_it() {
        let plain = ValueFormat::default();
        let none = format(|f| f.decimals = Decimals::None);
        let one = format(|f| f.decimals = Decimals::One);
        let mega = format(|f| f.megabytes = true);
        let bytes = Unit::Rate { bits: false };
        let bits = Unit::Rate { bits: true };
        for (unit, value, format, text) in [
            // 999.96 Kbps, rather than "1000.0 Kbps".
            (bits, 124_995., &plain, "1.0 Mbps"),
            (bits, 124_950., &none, "1 Mbps"),
            (bits, 124_995., &one, "1.0 Mbps"),
            (bytes, 1023.6 * 1024., &none, "1 MB/s"),
            (bytes, 1023.96 * 1024., &one, "1.0 MB/s"),
            (bytes, 1023.97 * MIB, &mega, "1.00 GB/s"),
            // Just below, the unit holds.
            (bits, 124_990., &plain, "999.9 Kbps"),
            (bytes, 1023.4 * 1024., &none, "1023 KB/s"),
            (bytes, 1023.94 * 1024., &one, "1023.9 KB/s"),
            (bytes, 1023.95_f64.next_down() * 1024., &one, "1023.9 KB/s"),
            (bytes, 1023.95 * 1024., &one, "1.0 MB/s"),
        ] {
            assert_eq!(written(unit, value, format), text, "{unit:?} {value}");
        }
    }

    #[test]
    fn bare_percents_drop_their_sign_alone() {
        let bare = format(|f| f.bare = true);
        assert_eq!(written(Unit::Percent, 74.4, &bare), "74");
        assert_eq!(widest(Unit::Percent, &bare, ByteUnit::Traditional), "100");
        assert_eq!(written(Unit::Celsius, 61.4, &bare), "61 °C");
    }

    #[test]
    fn a_reading_averages_its_latest_samples_once_each() {
        let mut recent = Recent::default();
        assert_eq!(recent.average("cpu#0", 3), None);
        recent.keep(1, [("cpu#0".to_owned(), 30.), ("gpu#0".to_owned(), 5.)]);
        recent.keep(2, [("cpu#0".to_owned(), 60.), ("gpu#0".to_owned(), 7.)]);
        // The same sample again (a redraw) is not counted twice.
        recent.keep(2, [("cpu#0".to_owned(), 60.)]);
        assert_eq!(recent.average("cpu#0", 3), Some(45.));
        recent.keep(3, [("cpu#0".to_owned(), 90.)]);
        recent.keep(4, [("cpu#0".to_owned(), 120.)]);
        assert_eq!(recent.average("cpu#0", 3), Some(90.));
        assert_eq!(recent.average("cpu#0", 2), Some(105.));
        assert_eq!(recent.average("cpu#0", 1), Some(120.));
        // A reading missing from a sample starts again.
        assert_eq!(recent.average("gpu#0", 3), None);
    }
}
