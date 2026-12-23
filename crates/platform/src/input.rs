//! Keyboard layouts: the one the user types with, the ones installed, and switching between
//! them for the window in front.
//!
//! Windows gives the layout per thread. The one that counts is the thread of the window in
//! front, where typing goes; with Windows' default setting of one input method for all apps
//! every thread follows it.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::PCWSTR;

use crate::apps::WindowId;
use crate::error::Context;
use crate::window::WindowRef;
use crate::{Error, Result};

/// Far more layouts than anyone installs.
const MAX_LAYOUTS: usize = 64;
/// `LOCALE_NAME_MAX_LENGTH`; display names are shorter than this too.
const NAME_LENGTH: usize = 85;

/// A keyboard layout (an input locale identifier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyboardLayout(isize);

impl KeyboardLayout {
    fn hkl(self) -> HKL {
        HKL(self.0 as *mut _)
    }

    /// The language's two-letter code in capitals, as an indicator shows it: "EN", "RU".
    #[must_use]
    pub fn short_name(self) -> Option<String> {
        self.locale_info(LOCALE_SISO639LANGNAME)
            .map(|name| name.to_uppercase())
    }

    /// The language and region in the user's language: "English (United States)".
    #[must_use]
    pub fn display_name(self) -> Option<String> {
        self.locale_info(LOCALE_SLOCALIZEDDISPLAYNAME)
    }

    fn locale_info(self, kind: u32) -> Option<String> {
        // The low word is the language id, which is also its LCID with the default sort.
        let language = (self.0 as usize & 0xFFFF) as u32;
        let mut locale = [0u16; NAME_LENGTH];
        // SAFETY: the buffer is writable for its length.
        let length = unsafe { LCIDToLocaleName(language, Some(&mut locale), 0) };
        if length <= 0 {
            return None;
        }
        let mut value = [0u16; NAME_LENGTH];
        // SAFETY: `locale` is null-terminated by the call above; `value` is writable.
        let length = unsafe { GetLocaleInfoEx(PCWSTR(locale.as_ptr()), kind, Some(&mut value)) };
        // The length counts the terminating null.
        let length = usize::try_from(length).ok()?.checked_sub(1)?;
        let text = String::from_utf16(value.get(..length)?).ok()?;
        (!text.is_empty()).then_some(text)
    }
}

/// The layout of the window in front, or of this thread when nothing is in front.
#[must_use]
pub fn current() -> KeyboardLayout {
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: any window handle is accepted; a null one gives thread 0, this thread.
    let thread = unsafe { GetWindowThreadProcessId(front, None) };
    // SAFETY: any thread id is accepted; an unknown one gives a null layout.
    let layout = unsafe { GetKeyboardLayout(thread) };
    if layout.is_invalid() {
        // SAFETY: as above, for this thread.
        KeyboardLayout(unsafe { GetKeyboardLayout(0) }.0 as isize)
    } else {
        KeyboardLayout(layout.0 as isize)
    }
}

/// The installed layouts, in the order the user switches through them.
pub fn installed() -> Result<Vec<KeyboardLayout>> {
    let mut list = [HKL::default(); MAX_LAYOUTS];
    // SAFETY: the buffer is writable for its length.
    let count = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    let count = usize::try_from(count)
        .ok()
        .filter(|&count| count > 0)
        .ok_or_else(|| Error::last("list the keyboard layouts"))?;
    Ok(list
        .iter()
        .take(count)
        .map(|hkl| KeyboardLayout(hkl.0 as isize))
        .collect())
}

/// The layout after `current` in `installed`, wrapping around.
#[must_use]
pub fn next(installed: &[KeyboardLayout], current: KeyboardLayout) -> Option<KeyboardLayout> {
    let at = installed.iter().position(|&l| l == current).unwrap_or(0);
    installed
        .get(at + 1)
        .or_else(|| installed.first())
        .copied()
        .filter(|&layout| layout != current)
}

/// Asks `window` to type with `layout`, as Windows' own switcher does. Returns whether the
/// request was sent; the window may still refuse it.
pub fn switch(window: WindowId, layout: KeyboardLayout) -> bool {
    let hwnd: HWND = window.hwnd();
    // SAFETY: plain values; a window that is gone makes the call fail.
    unsafe {
        PostMessageW(
            Some(hwnd),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.hkl().0 as isize),
        )
    }
    .is_ok()
}

/// Tells a window that a key was used, in whatever program, as
/// [`Event::KeyboardUsed`](crate::window::Event::KeyboardUsed). Stops when dropped. One at a
/// time: Windows keeps one such registration per process.
///
/// Windows sends other programs nothing when the layout changes: not through the shell hook,
/// a WinEvent or the text services. Every way to change it from the keyboard ends with a key,
/// so a key is the hint to read the layout again. The key itself is never asked for.
#[derive(Debug)]
pub struct KeyWatch(());

impl KeyWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        register(RAWINPUTDEVICE {
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window.hwnd(),
            ..KEYBOARD
        })
        .context("watch the keyboard")?;
        Ok(Self(()))
    }
}

impl Drop for KeyWatch {
    fn drop(&mut self) {
        let _ = register(RAWINPUTDEVICE {
            dwFlags: RIDEV_REMOVE,
            ..KEYBOARD
        });
    }
}

/// Keyboards: usage 6 of the generic desktop page.
const KEYBOARD: RAWINPUTDEVICE = RAWINPUTDEVICE {
    usUsagePage: 1,
    usUsage: 6,
    dwFlags: RIDEV_REMOVE,
    hwndTarget: HWND(std::ptr::null_mut()),
};

fn register(device: RAWINPUTDEVICE) -> windows::core::Result<()> {
    // SAFETY: one initialized device description of the size given; a window it names is live.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_layout_is_installed_and_named() {
        let installed = installed().unwrap();
        assert!(!installed.is_empty());
        let name = current().short_name().unwrap();
        assert_eq!(name.chars().count(), 2, "{name}");
        assert!(installed[0].display_name().is_some());
    }

    #[test]
    fn next_wraps_around_and_skips_itself() {
        let (a, b, c) = (KeyboardLayout(1), KeyboardLayout(2), KeyboardLayout(3));
        assert_eq!(next(&[a, b, c], a), Some(b));
        assert_eq!(next(&[a, b, c], c), Some(a));
        assert_eq!(next(&[a], a), None);
        // A layout not in the list, as from a window with its own, goes to the first.
        assert_eq!(next(&[a, b], KeyboardLayout(9)), Some(b));
    }
}
