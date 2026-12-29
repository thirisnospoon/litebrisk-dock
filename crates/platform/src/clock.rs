//! The local time, as the user's regional settings write it.

use std::time::Duration;

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    DATE_LONGDATE, GEO_LATITUDE, GEO_LONGITUDE, GetDateFormatEx, GetGeoInfoEx, GetLocaleInfoEx,
    GetTimeFormatEx, GetUserDefaultGeoName, LOCALE_IFIRSTDAYOFWEEK, LOCALE_SISO639LANGNAME,
    LOCALE_SSHORTESTDAYNAME1, TIME_NOSECONDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
    SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx,
};
use windows::core::{PCWSTR, w};

/// Seconds between 1601, where Windows counts from, and 1970.
const TO_1970: i64 = 11_644_473_600;
const TICKS: i64 = 10_000_000;

/// The time without seconds, and the day: the weekday, the day and the month, in the
/// user's language ("Mon 21 Dec"). The year is left out, as clocks that show the day do.
#[must_use]
pub fn now() -> (String, String) {
    // SAFETY: no arguments.
    let time = unsafe { GetLocalTime() };
    let mut buffer = [0u16; 128];
    // SAFETY: the user's locale and format; the buffer and its length match.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&raw const time),
            PCWSTR::null(),
            Some(&mut buffer),
        )
    };
    let clock = text(&buffer, len);
    // SAFETY: as above.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            Default::default(),
            Some(&raw const time),
            w!("ddd d MMM"),
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    (clock, text(&buffer, len))
}

/// The day in full, with the year, as the user's regional settings write it.
#[must_use]
pub fn long_date() -> String {
    // SAFETY: no arguments.
    let time = unsafe { GetLocalTime() };
    let mut buffer = [0u16; 128];
    // SAFETY: the user's locale and format; the buffer and its length match.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_LONGDATE,
            Some(&raw const time),
            PCWSTR::null(),
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    text(&buffer, len)
}

/// Today's year, month and day here.
#[must_use]
pub fn today() -> (i32, u32, u32) {
    // SAFETY: no arguments.
    let time = unsafe { GetLocalTime() };
    (
        i32::from(time.wYear),
        u32::from(time.wMonth),
        u32::from(time.wDay),
    )
}

/// The moment, in seconds since 1970, at which the clock here shows `local`, itself written
/// as seconds since 1970. Follows the summer time of that year. `None` past the years Windows
/// knows.
#[must_use]
pub fn moment_of(local: i64) -> Option<i64> {
    let time = system_time(local)?;
    let mut utc = SYSTEMTIME::default();
    // SAFETY: valid pointers; no zone means the one here.
    unsafe { TzSpecificLocalTimeToSystemTimeEx(None, &time, &mut utc) }.ok()?;
    seconds(&utc)
}

/// The reverse of [`moment_of`].
#[must_use]
pub fn local_of(moment: i64) -> Option<i64> {
    let time = system_time(moment)?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: valid pointers; no zone means the one here.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &time, &mut local) }.ok()?;
    seconds(&local)
}

fn system_time(seconds: i64) -> Option<SYSTEMTIME> {
    let ticks = seconds.checked_add(TO_1970)?.checked_mul(TICKS)?;
    let ticks = u64::try_from(ticks).ok()?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut time = SYSTEMTIME::default();
    // SAFETY: valid pointers.
    unsafe { FileTimeToSystemTime(&file, &mut time) }.ok()?;
    Some(time)
}

fn seconds(time: &SYSTEMTIME) -> Option<i64> {
    let mut file = FILETIME::default();
    // SAFETY: valid pointers.
    unsafe { SystemTimeToFileTime(time, &mut file) }.ok()?;
    let ticks = i64::from(file.dwHighDateTime) << 32 | i64::from(file.dwLowDateTime);
    Some(ticks / TICKS - TO_1970)
}

/// A time of day as the user's regional settings write it, without seconds.
#[must_use]
pub fn time_text(hour: u32, minute: u32) -> String {
    let time = SYSTEMTIME {
        wHour: hour.min(23) as u16,
        wMinute: minute.min(59) as u16,
        ..Default::default()
    };
    let mut buffer = [0u16; 128];
    // SAFETY: the user's locale and format; the buffer and its length match.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&raw const time),
            PCWSTR::null(),
            Some(&mut buffer),
        )
    };
    text(&buffer, len)
}

/// The weekday, the day and the month in the user's language.
#[must_use]
pub fn day_text(date: (i32, u32, u32)) -> String {
    date_text(date, w!("dddd, d MMMM"))
}

/// The month and the year in the user's language.
#[must_use]
pub fn month_text((year, month, _): (i32, u32, u32)) -> String {
    date_text((year, month, 1), w!("MMMM yyyy"))
}

fn date_text((year, month, day): (i32, u32, u32), format: PCWSTR) -> String {
    let time = SYSTEMTIME {
        wYear: u16::try_from(year).unwrap_or(0),
        wMonth: month as u16,
        wDay: day as u16,
        ..Default::default()
    };
    let mut buffer = [0u16; 128];
    // SAFETY: a constant format; the buffer and its length match.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            Default::default(),
            Some(&raw const time),
            format,
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    let written = text(&buffer, len);
    let mut chars = written.chars();
    // Many languages write these names small.
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// How the user's regional settings count and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// The day a week begins with: 0 for Monday.
    pub first_day: usize,
    /// The shortest names of the days, from Monday.
    pub days: [String; 7],
    /// Whether the country set in Windows gives the weather in Fahrenheit. The formats do not
    /// say: many people keep the American ones elsewhere.
    pub fahrenheit: bool,
    /// The language in two letters, as `en`.
    pub language: String,
}

#[must_use]
pub fn region() -> Region {
    let read = |what: u32| {
        let mut buffer = [0u16; 80];
        // SAFETY: the user's locale; the buffer comes with its length.
        let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut buffer)) };
        text(&buffer, len)
    };
    Region {
        first_day: read(LOCALE_IFIRSTDAYOFWEEK).parse().unwrap_or(0).min(6),
        days: std::array::from_fn(|day| read(LOCALE_SSHORTESTDAYNAME1 + day as u32)),
        fahrenheit: country().is_some_and(|name| uses_fahrenheit(&text(&name, name.len() as i32))),
        language: read(LOCALE_SISO639LANGNAME),
    }
}

/// The name of the country or region set in Windows, as `UA`, with its terminating NUL.
fn country() -> Option<Vec<u16>> {
    let mut name = [0u16; 16];
    // SAFETY: the buffer comes with its length.
    let len = unsafe { GetUserDefaultGeoName(&mut name) };
    let len = usize::try_from(len).ok().filter(|&len| len > 1)?;
    name.get(..len).map(<[u16]>::to_vec)
}

/// The United States, their territories and the few countries that do the same.
fn uses_fahrenheit(country: &str) -> bool {
    const COUNTRIES: [&str; 14] = [
        "US", "AS", "GU", "MP", "PR", "UM", "VI", "BS", "BZ", "FM", "KY", "LR", "MH", "PW",
    ];
    COUNTRIES.contains(&country)
}

/// The latitude and longitude of the middle of the region set in Windows, in degrees.
#[must_use]
pub fn region_middle() -> Option<(f64, f64)> {
    let name = country()?;
    let read = |what| {
        let mut buffer = [0u16; 32];
        // SAFETY: a name with its terminating NUL; the buffer comes with its length.
        let len = unsafe { GetGeoInfoEx(PCWSTR(name.as_ptr()), what, Some(&mut buffer)) };
        text(&buffer, len).trim().parse::<f64>().ok()
    };
    Some((read(GEO_LATITUDE)?, read(GEO_LONGITUDE)?))
}

/// How many minutes the time zone here is ahead of UTC, without summer time.
#[must_use]
pub fn zone_minutes() -> i32 {
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: a valid out pointer. When it fails the zone stays UTC.
    unsafe { GetDynamicTimeZoneInformation(&mut zone) };
    -zone.Bias
}

/// How long until the minute changes.
#[must_use]
pub fn until_next_minute() -> Duration {
    // SAFETY: no arguments.
    let time = unsafe { GetLocalTime() };
    left_in_minute(&time)
}

fn left_in_minute(time: &SYSTEMTIME) -> Duration {
    let into = u64::from(time.wSecond.min(59)) * 1000 + u64::from(time.wMilliseconds.min(999));
    Duration::from_millis(60_000 - into)
}

/// The written length includes the terminating NUL; 0 means the call failed.
fn text(buffer: &[u16], len: i32) -> String {
    let len = usize::try_from(len).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_and_date_are_written() {
        let (time, date) = now();
        assert!(time.chars().any(|c| c.is_ascii_digit()), "{time}");
        assert!(date.chars().any(|c| c.is_ascii_digit()), "{date}");
        assert!(long_date().chars().count() > date.chars().count());
    }

    #[test]
    fn the_country_decides_on_the_degrees() {
        assert!(uses_fahrenheit("US") && uses_fahrenheit("PR"));
        for country in ["UA", "GB", "CA", "DE", ""] {
            assert!(!uses_fahrenheit(country));
        }
        let name = country().unwrap();
        let name = text(&name, name.len() as i32);
        assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    #[test]
    fn the_zone_and_the_region_are_on_the_earth() {
        assert!((-12 * 60..=14 * 60).contains(&zone_minutes()));
        let Some((latitude, longitude)) = region_middle() else {
            return;
        };
        assert!(latitude.abs() <= 90.0 && longitude.abs() <= 180.0);
    }

    #[test]
    fn the_wait_ends_on_the_minute() {
        let at = |second, millis| SYSTEMTIME {
            wSecond: second,
            wMilliseconds: millis,
            ..Default::default()
        };
        assert_eq!(left_in_minute(&at(0, 0)), Duration::from_secs(60));
        assert_eq!(left_in_minute(&at(59, 999)), Duration::from_millis(1));
        assert_eq!(left_in_minute(&at(61, 0)), Duration::from_millis(1000));
    }

    #[test]
    fn a_failed_call_gives_empty_text() {
        assert_eq!(text(&[0; 4], 0), "");
        assert_eq!(text(&[0x31, 0x32, 0], 3), "12");
    }

    #[test]
    fn local_time_goes_there_and_back() {
        // Noon of a winter and of a summer day, neither near a change of the clock.
        for moment in [1_798_110_000, 1_782_900_000, 0] {
            let local = local_of(moment).unwrap();
            assert!((local - moment).abs() <= 14 * 3600);
            assert_eq!(moment_of(local), Some(moment));
        }
        assert_eq!(local_of(i64::MAX), None);
        assert_eq!(moment_of(i64::MIN), None);
    }

    #[test]
    fn dates_and_times_are_written() {
        assert!(day_text((2026, 12, 24)).contains("24"));
        assert!(month_text((2026, 12, 24)).contains("2026"));
        assert!(time_text(9, 5).contains("05"));
        let region = region();
        assert!(region.days.iter().all(|day| !day.is_empty()));
        assert_eq!(region.language.len(), 2);
    }
}
