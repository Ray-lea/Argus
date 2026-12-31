//! Windows regional number and date-time formatting provider, registered with
//! `argus_view_logic::regional`.
use argus_view_logic::regional::{NumberFormat, RegionalFormatProvider};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_NOUSEROVERRIDE,
    LOCALE_SDECIMAL, LOCALE_SGROUPING, LOCALE_STHOUSAND, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};
use windows::core::PCWSTR;

/// Windows NLS-backed regional formatting provider.
#[derive(Default)]
pub(crate) struct Win32RegionalProvider;

impl Win32RegionalProvider {
    fn load_number_format(locale: Option<&str>) -> NumberFormat {
        let name = locale.map(|name| name.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
        let locale = name
            .as_ref()
            .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
        let info = |kind, fallback: &str| {
            let mut buffer = [0u16; 80];
            let flags = if name.is_some() {
                LOCALE_NOUSEROVERRIDE
            } else {
                0
            };
            let size = unsafe { GetLocaleInfoEx(locale, kind | flags, Some(&mut buffer)) };
            if size > 0 {
                String::from_utf16_lossy(&buffer[..size as usize - 1])
            } else {
                fallback.to_owned()
            }
        };
        NumberFormat {
            decimal: info(LOCALE_SDECIMAL, "."),
            separator: info(LOCALE_STHOUSAND, ","),
            groups: info(LOCALE_SGROUPING, "3;0")
                .split(';')
                .filter_map(|v| v.parse().ok())
                .collect(),
        }
    }
}

impl RegionalFormatProvider for Win32RegionalProvider {
    fn number_format(&self) -> NumberFormat {
        Self::load_number_format(None)
    }

    fn format_date_time(&self, value: time::OffsetDateTime) -> Option<String> {
        let [clock, date] = written(value, TIME_FORMAT_FLAGS(0))?;
        Some(format!("{date} {clock}"))
    }

    fn format_clock(&self, value: time::OffsetDateTime) -> Option<[String; 2]> {
        written(value, TIME_NOSECONDS)
    }
}

/// The time of `value`, written as `how` says, and its date, both as the
/// user has them in Windows.
fn written(value: time::OffsetDateTime, how: TIME_FORMAT_FLAGS) -> Option<[String; 2]> {
    let local = SYSTEMTIME {
        wYear: value.year() as u16,
        wMonth: value.month() as u16,
        wDay: value.day() as u16,
        wHour: value.hour() as u16,
        wMinute: value.minute() as u16,
        wSecond: value.second() as u16,
        ..Default::default()
    };
    let (mut date, mut clock) = ([0u16; 128], [0u16; 128]);
    let (d, t) = unsafe {
        (
            GetDateFormatEx(
                PCWSTR::null(),
                DATE_SHORTDATE,
                Some(&local),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            ),
            GetTimeFormatEx(
                PCWSTR::null(),
                how,
                Some(&local),
                PCWSTR::null(),
                Some(&mut clock),
            ),
        )
    };
    (d > 0 && t > 0).then(|| {
        [
            String::from_utf16_lossy(&clock[..t as usize - 1]),
            String::from_utf16_lossy(&date[..d as usize - 1]),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_view_logic::regional::{group, ticks_with_offset};

    #[test]
    fn regional_numbers_match_windows_without_changing_user_settings() {
        use windows::Win32::Globalization::{GetNumberFormatEx, LOCALE_NOUSEROVERRIDE};
        use windows::core::w;
        let locales = argus_core::i18n::Locale::ALL
            .into_iter()
            .map(|locale| locale.tag())
            .chain(["de-CH", "de-AT", "fr-CA", "es-MX", "en-GB", "hi-IN"]);
        for locale in locales {
            let name: Vec<_> = locale.encode_utf16().chain(Some(0)).collect();
            let mut native = [0u16; 128];
            let length = unsafe {
                GetNumberFormatEx(
                    PCWSTR(name.as_ptr()),
                    LOCALE_NOUSEROVERRIDE,
                    w!("1234567.25"),
                    None,
                    Some(&mut native),
                )
            };
            assert!(length > 0, "{locale}");
            let style = Win32RegionalProvider::load_number_format(Some(locale));
            let ours = format!(
                "{}{}25",
                group("1234567", &style.separator, &style.groups),
                style.decimal
            );
            assert_eq!(
                ours,
                String::from_utf16_lossy(&native[..length as usize - 1]),
                "{}",
                locale
            );
        }
    }

    #[test]
    fn european_summer_time_ticks_match_windows_zone_rules() {
        use windows::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
            SystemTimeToTzSpecificLocalTimeEx,
        };
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let mut found = false;
        for index in 0..1024 {
            if unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } != 0 {
                break;
            }
            let name =
                String::from_utf16_lossy(zone.TimeZoneKeyName.split(|c| *c == 0).next().unwrap());
            if name == "W. Europe Standard Time" {
                found = true;
                break;
            }
        }
        assert!(found);
        let offset = |at: i64| {
            let utc = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)).unwrap();
            let input = SYSTEMTIME {
                wYear: utc.year() as u16,
                wMonth: utc.month() as u16,
                wDay: utc.day() as u16,
                wHour: utc.hour() as u16,
                wMinute: utc.minute() as u16,
                wSecond: utc.second() as u16,
                ..Default::default()
            };
            let mut output = SYSTEMTIME::default();
            unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &input, &mut output) }.unwrap();
            let wall = time::Date::from_calendar_date(
                output.wYear as i32,
                time::Month::try_from(output.wMonth as u8).unwrap(),
                output.wDay as u8,
            )
            .unwrap()
            .with_hms(
                output.wHour as u8,
                output.wMinute as u8,
                output.wSecond as u8,
            )
            .unwrap()
            .assume_utc();
            (wall.unix_timestamp() - utc.unix_timestamp()) * 1000
        };
        const HOUR: i64 = 3_600_000;
        for (month, day, hours) in [(time::Month::March, 29, 23), (time::Month::October, 25, 25)] {
            let from = time::Date::from_calendar_date(2026, month, day)
                .unwrap()
                .midnight()
                .assume_utc()
                .unix_timestamp()
                * 1000
                - 2 * HOUR;
            let ticks = ticks_with_offset(from, from + 3 * 24 * HOUR, 24 * HOUR, offset);
            assert!(
                ticks
                    .windows(2)
                    .any(|pair| pair[1] - pair[0] == hours * HOUR)
            );
            assert!(
                ticks
                    .iter()
                    .all(|at| (at + offset(*at)).rem_euclid(24 * HOUR) == 0)
            );
        }
    }
}
