//! Space and Esc, taken while a window that never has the focus is open (ADR 0030).

use windows::Win32::Foundation::WPARAM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE, VK_SPACE,
};

use crate::Result;
use crate::error::Context;
use crate::window::WindowRef;

/// The numbers they are registered under, apart from those of the volume keys.
const KEYS: [(i32, u16); 2] = [(11, VK_SPACE.0), (12, VK_ESCAPE.0)];

/// While it exists either key asks the window to close, as
/// [`Event::CloseRequested`](crate::window::Event::CloseRequested), and reaches no program.
#[derive(Debug)]
pub struct CloseKeys(WindowRef);

impl CloseKeys {
    /// Fails when another program has registered one of them.
    pub fn new(window: WindowRef) -> Result<Self> {
        let keys = Self(window);
        for (id, code) in KEYS {
            // SAFETY: a window of this thread. Dropped on an error, `keys` gives back the one
            // registered before.
            unsafe { RegisterHotKey(Some(window.hwnd()), id, MOD_NOREPEAT, u32::from(code)) }
                .context("take the keys that close the window")?;
        }
        Ok(keys)
    }
}

impl Drop for CloseKeys {
    fn drop(&mut self) {
        for (id, _) in KEYS {
            // SAFETY: a plain call; a number that is not registered is an error and no harm.
            let _ = unsafe { UnregisterHotKey(Some(self.0.hwnd()), id) };
        }
    }
}

/// Whether a `WM_HOTKEY` is one of them.
pub(crate) fn pressed(wparam: WPARAM) -> bool {
    KEYS.iter().any(|(id, _)| wparam.0 == *id as usize)
}
