//! The brightness of the PC's own screen, through the display driver's documented controls.
//! Screens on a cable are not reached: they have no `LCD` device.

use std::mem::offset_of;

use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS;
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE,
};
use windows::core::{GUID, w};

use crate::Result;
use crate::error::Context;
use crate::handle::OwnedHandle;
use crate::window::WindowRef;

// From ntddvdeo.h: CTL_CODE(FILE_DEVICE_VIDEO, function, METHOD_BUFFERED, FILE_ANY_ACCESS).
const QUERY_LEVELS: u32 = 0x0023_0494;
const QUERY: u32 = 0x0023_0498;
const SET: u32 = 0x0023_049C;

/// `DISPLAY_BRIGHTNESS`: which power source it is for, then the level for each.
const FOR_BOTH: u8 = 3;
const ON_BATTERY: u8 = 1;

/// Has a window hear of the brightness, now and whenever it changes, as
/// [`Event::Brightness`](crate::window::Event::Brightness). Stops when dropped.
#[derive(Debug)]
pub struct BrightnessWatch(HPOWERNOTIFY);

impl BrightnessWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        let recipient = HANDLE(window.hwnd().0);
        // SAFETY: a live window of this thread and a known setting; undone in `drop`.
        unsafe {
            RegisterPowerSettingNotification(
                recipient,
                &GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        }
        .context("watch the brightness")
        .map(Self)
    }
}

impl Drop for BrightnessWatch {
    fn drop(&mut self) {
        // SAFETY: registered in `new` and undone once.
        let _ = unsafe { UnregisterPowerSettingNotification(self.0) };
    }
}

/// The brightness in percent a `WM_POWERBROADCAST` tells, if it is about that.
///
/// # Safety
///
/// `lparam` is that of such a message: with `PBT_POWERSETTINGCHANGE` it is null or leads to a
/// whole `POWERBROADCAST_SETTING`.
pub(crate) unsafe fn told(wparam: WPARAM, lparam: LPARAM) -> Option<u8> {
    if wparam.0 as u32 != PBT_POWERSETTINGCHANGE || lparam.0 == 0 {
        return None;
    }
    let setting = lparam.0 as *const u8;
    let at = |offset: usize| setting.wrapping_add(offset);
    let guid = at(offset_of!(POWERBROADCAST_SETTING, PowerSetting)).cast::<GUID>();
    // SAFETY: the caller's promise: the structure begins with these two.
    let guid = unsafe { guid.read_unaligned() };
    let length = at(offset_of!(POWERBROADCAST_SETTING, DataLength)).cast::<u32>();
    // SAFETY: as above.
    let length = unsafe { length.read_unaligned() };
    if guid != GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS || (length as usize) < size_of::<u32>() {
        return None;
    }
    let level = at(offset_of!(POWERBROADCAST_SETTING, Data)).cast::<u32>();
    // SAFETY: by its own length the data is at least this long.
    let level = unsafe { level.read_unaligned() };
    u8::try_from(level).ok().filter(|&level| level <= 100)
}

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
    fn only_a_message_about_the_brightness_tells_it() {
        let told_by = |guid: GUID, length: u32, level: u32| {
            let mut message = [0u8; 24];
            message[..4].copy_from_slice(&guid.data1.to_le_bytes());
            message[4..6].copy_from_slice(&guid.data2.to_le_bytes());
            message[6..8].copy_from_slice(&guid.data3.to_le_bytes());
            message[8..16].copy_from_slice(&guid.data4);
            message[16..20].copy_from_slice(&length.to_le_bytes());
            message[20..].copy_from_slice(&level.to_le_bytes());
            let what = WPARAM(PBT_POWERSETTINGCHANGE as usize);
            // SAFETY: laid out as the structure, with four bytes of data.
            unsafe { told(what, LPARAM(message.as_ptr() as isize)) }
        };
        let brightness = GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS;
        assert_eq!(told_by(brightness, 4, 70), Some(70));
        assert_eq!(told_by(brightness, 4, 101), None);
        assert_eq!(told_by(brightness, 1, 70), None);
        assert_eq!(told_by(GUID::zeroed(), 4, 70), None);
        // SAFETY: null is allowed.
        let nothing = unsafe { told(WPARAM(PBT_POWERSETTINGCHANGE as usize), LPARAM(0)) };
        assert_eq!(nothing, None);
    }

    #[test]
    fn the_brightness_is_a_percentage_where_there_is_one() {
        assert!(read().is_none_or(|percent| percent <= 100));
    }
}
