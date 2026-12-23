//! The local time, as the user's regional settings write it.

use std::time::Duration;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    DATE_LONGDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{PCWSTR, w};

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
}
