//! The volume keys, registered for one window instead of Explorer (ADR 0023).

use windows::Win32::Foundation::WPARAM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_VOLUME_DOWN,
    VK_VOLUME_MUTE, VK_VOLUME_UP,
};

use crate::Result;
use crate::error::Context;
use crate::window::WindowRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeKey {
    Up,
    Down,
    Mute,
}

/// The number each is registered under.
const KEYS: [(i32, VolumeKey); 3] = [
    (1, VolumeKey::Up),
    (2, VolumeKey::Down),
    (3, VolumeKey::Mute),
];

/// While it exists the window gets [`Event::VolumeKey`](crate::window::Event::VolumeKey) for
/// each press, whatever is in front, and Windows neither changes the volume nor shows its panel.
#[derive(Debug)]
pub struct VolumeKeys(WindowRef);

impl VolumeKeys {
    /// Fails when another program has registered one of them.
    pub fn new(window: WindowRef) -> Result<Self> {
        let keys = Self(window);
        for (id, key) in KEYS {
            let (code, modifiers) = match key {
                VolumeKey::Up => (VK_VOLUME_UP, HOT_KEY_MODIFIERS(0)),
                VolumeKey::Down => (VK_VOLUME_DOWN, HOT_KEY_MODIFIERS(0)),
                // Held down, mute would flicker.
                VolumeKey::Mute => (VK_VOLUME_MUTE, MOD_NOREPEAT),
            };
            // SAFETY: a window of this thread. Dropped on an error, `keys` gives back those
            // registered before.
            unsafe { RegisterHotKey(Some(window.hwnd()), id, modifiers, u32::from(code.0)) }
                .context("take the volume keys")?;
        }
        Ok(keys)
    }
}

impl Drop for VolumeKeys {
    fn drop(&mut self) {
        for (id, _) in KEYS {
            // SAFETY: a plain call; a number that is not registered is an error and no harm.
            let _ = unsafe { UnregisterHotKey(Some(self.0.hwnd()), id) };
        }
    }
}

/// The key of a `WM_HOTKEY`.
pub(crate) fn pressed(wparam: WPARAM) -> Option<VolumeKey> {
    KEYS.into_iter()
        .find_map(|(id, key)| (wparam.0 == id as usize).then_some(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_is_one_key() {
        assert_eq!(pressed(WPARAM(1)), Some(VolumeKey::Up));
        assert_eq!(pressed(WPARAM(3)), Some(VolumeKey::Mute));
        assert_eq!(pressed(WPARAM(0)), None);
    }
}
