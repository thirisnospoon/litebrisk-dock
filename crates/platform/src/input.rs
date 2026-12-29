//! Keyboard layouts: the one the user types with, the ones installed, and switching between
//! them for the window in front. And the Windows key, told apart from every other key.
//!
//! Windows gives the layout per thread. The one that counts is the thread of the window in
//! front, where typing goes; with Windows' default setting of one input method for all apps
//! every thread follows it.

use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME, LOCALE_SLOCALIZEDDISPLAYNAME,
    LOCALE_SNATIVELANGUAGENAME,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, GetKeyboardLayoutList, GetLastInputInfo, HKL, INPUT,
    INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, LASTINPUTINFO,
    SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, RI_KEY_BREAK,
    WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::PCWSTR;

use crate::apps::WindowId;
use crate::error::Context;
use crate::window::WindowRef;
use crate::{Error, Result};

/// How long nobody has used the keyboard, the mouse or another input device.
#[must_use]
pub fn idle_time() -> Duration {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` has its size set and is a valid out pointer.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return Duration::ZERO;
    }
    // SAFETY: no arguments. Both count milliseconds and wrap around together.
    let now = unsafe { GetTickCount() };
    Duration::from_millis(u64::from(now.wrapping_sub(last.dwTime)))
}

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

    /// The language's own name for itself: "English", "русский".
    #[must_use]
    pub fn native_name(self) -> Option<String> {
        self.locale_info(LOCALE_SNATIVELANGUAGENAME)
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

/// The layout after `current` in `installed`, or before it, around the ends.
#[must_use]
pub fn next(
    installed: &[KeyboardLayout],
    current: KeyboardLayout,
    forward: bool,
) -> Option<KeyboardLayout> {
    let count = installed.len();
    let at = installed.iter().position(|&l| l == current).unwrap_or(0);
    let step = if forward { 1 } else { count.checked_sub(1)? };
    installed
        .get((at + step).checked_rem(count)?)
        .copied()
        .filter(|&layout| layout != current)
}

/// Asks `window` to type with `layout`, as Windows' own switcher does. Returns whether the
/// request was sent; the window may still refuse it.
pub fn switch(window: WindowId, layout: KeyboardLayout) -> bool {
    ask_for(window.hwnd(), layout)
}

/// As [`switch`], for the window in front, which may be one of this process.
pub fn switch_in_front(layout: KeyboardLayout) -> bool {
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    !front.is_invalid() && ask_for(front, layout)
}

fn ask_for(hwnd: HWND, layout: KeyboardLayout) -> bool {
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
/// so a key is the hint to read the layout again. Of the key itself only [`KeyUse`] is known.
///
/// While a window of this process is in front, Windows calls no keyboard hook of a process that
/// reads raw input. So this and [`TakenKeys`](crate::taken_keys::TakenKeys), which tells the same,
/// are not to be alive together.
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

/// What is told of a key used in some program: whether it is a Windows key, Space or one that
/// types, and not which of those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyUse {
    WindowsDown,
    WindowsUp,
    SpaceDown,
    TypingDown,
    OtherDown,
    OtherUp,
}

impl KeyUse {
    /// In the order of their values, as a message carries them.
    pub(crate) const ALL: [Self; 6] = [
        Self::WindowsDown,
        Self::WindowsUp,
        Self::SpaceDown,
        Self::TypingDown,
        Self::OtherDown,
        Self::OtherUp,
    ];
}

/// A key code Windows leaves unassigned and no keyboard sends.
pub(crate) const NO_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
/// Stands in raw input for a part of a longer key sequence, not for a key.
const SEQUENCE_PART: u16 = 0xFF;

/// Reads the message `WM_INPUT` leads to with its `lparam`. `None` for one that is no key.
pub(crate) fn key_use(lparam: LPARAM) -> Option<KeyUse> {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the buffer is writable for the size given; a handle that is not raw input makes
    // the call fail.
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some((&raw mut input).cast()),
            &raw mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == 0 || read == u32::MAX || input.header.dwType != RIM_TYPEKEYBOARD.0 {
        return None;
    }
    // SAFETY: the type says that the keyboard's member was written.
    let key = unsafe { &input.data.keyboard };
    classify(
        VIRTUAL_KEY(key.VKey),
        u32::from(key.Flags) & RI_KEY_BREAK != 0,
    )
}

pub(crate) fn classify(key: VIRTUAL_KEY, up: bool) -> Option<KeyUse> {
    match key {
        NO_KEY | VIRTUAL_KEY(SEQUENCE_PART) => None,
        VK_LWIN | VK_RWIN if up => Some(KeyUse::WindowsUp),
        VK_LWIN | VK_RWIN => Some(KeyUse::WindowsDown),
        _ if up => Some(KeyUse::OtherUp),
        VK_SPACE => Some(KeyUse::SpaceDown),
        // Digits and letters, the number pad, and the signs of all layouts.
        VIRTUAL_KEY(0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2) => Some(KeyUse::TypingDown),
        _ => Some(KeyUse::OtherDown),
    }
}

/// Whether Ctrl, Alt or Shift is held.
#[must_use]
pub fn modifier_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(|key| {
        // SAFETY: a plain value. The sign bit says that the key is down.
        unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
    })
}

/// Whether the right mouse button is held.
#[must_use]
pub fn right_button_held() -> bool {
    // SAFETY: a plain value. The sign bit says that the button is down.
    unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON.0)) < 0 }
}

/// Whether a key or a mouse button other than the Windows keys is held.
#[must_use]
pub fn other_held() -> bool {
    (1..u16::from(u8::MAX))
        .map(VIRTUAL_KEY)
        .filter(|key| ![VK_LWIN, VK_RWIN, NO_KEY].contains(key))
        // SAFETY: a plain value. The sign bit says that the key is down.
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 })
}

/// Sends a key that means nothing (ADR 0010). While a Windows key is held it makes a
/// combination of it, so letting go does not open the Start menu; and having sent input,
/// this process may take the focus. Returns whether it was sent.
pub fn send_no_key() -> bool {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: NO_KEY,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let press = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    // SAFETY: initialized keyboard inputs of the size given.
    let sent = unsafe { SendInput(&press, size_of::<INPUT>() as i32) };
    sent as usize == press.len()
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
    fn only_the_windows_key_is_told_apart() {
        assert_eq!(classify(VK_LWIN, false), Some(KeyUse::WindowsDown));
        assert_eq!(classify(VK_RWIN, true), Some(KeyUse::WindowsUp));
        assert_eq!(classify(VK_SHIFT, false), Some(KeyUse::OtherDown));
        assert_eq!(classify(VIRTUAL_KEY(0x41), true), Some(KeyUse::OtherUp));
        assert_eq!(classify(VIRTUAL_KEY(0x41), false), Some(KeyUse::TypingDown));
        assert_eq!(classify(VK_SPACE, false), Some(KeyUse::SpaceDown));
        assert_eq!(classify(VK_SPACE, true), Some(KeyUse::OtherUp));
        assert_eq!(classify(NO_KEY, false), None);
        assert_eq!(classify(VIRTUAL_KEY(SEQUENCE_PART), false), None);
    }

    #[test]
    fn a_message_carries_a_use_by_its_value() {
        for key in KeyUse::ALL {
            assert_eq!(KeyUse::ALL.get(key as usize), Some(&key));
        }
    }

    #[test]
    fn a_message_that_leads_nowhere_is_no_key() {
        assert_eq!(key_use(LPARAM(0)), None);
    }

    #[test]
    fn next_wraps_around_and_skips_itself() {
        let (a, b, c) = (KeyboardLayout(1), KeyboardLayout(2), KeyboardLayout(3));
        assert_eq!(next(&[a, b, c], a, true), Some(b));
        assert_eq!(next(&[a, b, c], c, true), Some(a));
        assert_eq!(next(&[a, b, c], a, false), Some(c));
        assert_eq!(next(&[a, b, c], c, false), Some(b));
        assert_eq!(next(&[a], a, true), None);
        assert_eq!(next(&[], a, false), None);
        // A layout not in the list, as from a window with its own, goes to the first.
        assert_eq!(next(&[a, b], KeyboardLayout(9), true), Some(b));
    }
}
