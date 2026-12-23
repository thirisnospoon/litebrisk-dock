//! The brightness of the PC's own screen, through the display driver's documented controls.
//! Screens on a cable are not reached: they have no `LCD` device.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::w;

use crate::Result;
use crate::error::Context;
use crate::handle::OwnedHandle;

// From ntddvdeo.h: CTL_CODE(FILE_DEVICE_VIDEO, function, METHOD_BUFFERED, FILE_ANY_ACCESS).
const QUERY_LEVELS: u32 = 0x0023_0494;
const QUERY: u32 = 0x0023_0498;
const SET: u32 = 0x0023_049C;

/// `DISPLAY_BRIGHTNESS`: which power source it is for, then the level for each.
const FOR_BOTH: u8 = 3;
const ON_BATTERY: u8 = 1;

/// The brightness in percent; `None` for a PC without a screen of its own.
#[must_use]
pub fn read() -> Option<u8> {
    let screen = open().ok()?;
    let mut answer = [0u8; 3];
    let size = control(&screen, QUERY, &[], &mut answer).ok()?;
    let [source, plugged_in, on_battery] = answer;
    let level = if source == ON_BATTERY {
        on_battery
    } else {
        plugged_in
    };
    (size == answer.len() && level <= 100).then_some(level)
}

/// Sets the brightness to the nearest level the screen has.
pub fn set(percent: u8) -> Result<()> {
    const ACTION: &str = "set the brightness";
    let screen = open().context(ACTION)?;
    let mut levels = [0u8; 256];
    let count = control(&screen, QUERY_LEVELS, &[], &mut levels).context(ACTION)?;
    let level = nearest(&levels[..count.min(levels.len())], percent);
    control(&screen, SET, &[FOR_BOTH, level, level], &mut []).context(ACTION)?;
    Ok(())
}

fn nearest(levels: &[u8], percent: u8) -> u8 {
    let levels = levels.iter().copied();
    levels
        .min_by_key(|level| level.abs_diff(percent))
        .unwrap_or(percent)
}

fn open() -> windows::core::Result<OwnedHandle> {
    // SAFETY: a constant name; no access is asked for, which these controls do not need.
    let screen = unsafe {
        CreateFileW(
            w!(r"\\.\LCD"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }?;
    // SAFETY: opened just now and closed by nobody else.
    Ok(unsafe { OwnedHandle::new(screen) })
}

/// Sends one control and returns how much of `answer` was written.
fn control(
    screen: &OwnedHandle,
    code: u32,
    input: &[u8],
    answer: &mut [u8],
) -> windows::core::Result<usize> {
    let device: HANDLE = screen.raw();
    let mut written = 0;
    // SAFETY: a live handle, and both buffers with their own sizes.
    unsafe {
        DeviceIoControl(
            device,
            code,
            (!input.is_empty()).then_some(input.as_ptr().cast()),
            input.len() as u32,
            (!answer.is_empty()).then_some(answer.as_mut_ptr().cast()),
            answer.len() as u32,
            Some(&mut written),
            None,
        )
    }?;
    Ok(written as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_gets_a_level_it_has() {
        assert_eq!(nearest(&[0, 25, 50, 75, 100], 60), 50);
        assert_eq!(nearest(&[0, 25, 50, 75, 100], 99), 100);
        assert_eq!(nearest(&[], 40), 40);
    }

    #[test]
    fn the_brightness_is_a_percentage_where_there_is_one() {
        assert!(read().is_none_or(|percent| percent <= 100));
    }
}
