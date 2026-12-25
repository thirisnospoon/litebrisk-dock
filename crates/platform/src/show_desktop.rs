//! Shows the desktop and brings the windows back. Explorer's own command for it does nothing
//! while its taskbar is hidden, and does not say so.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, IsIconic, SW_MINIMIZE, SW_RESTORE, ShowWindowAsync,
};

use crate::apps::{WindowId, collect, focus_desktop, is_own, shows_on_taskbar};

/// The windows put away by [`toggle`](Self::toggle), to bring back.
#[derive(Debug, Default)]
pub struct ShownDesktop {
    /// Front to back.
    away: Vec<isize>,
    /// Those that would not go, as a program run as administrator does not.
    stayed: Vec<isize>,
    /// Those of `away` not yet reported as minimized.
    leaving: Vec<isize>,
}

impl ShownDesktop {
    /// Minimizes every window on this virtual desktop; the next time brings the same windows
    /// back, unless the user has turned to one since. Waits for no program.
    pub fn toggle(&mut self) {
        let showing = showing();
        if self.is_shown(&showing) {
            self.leaving.clear();
            // The one in front last, so it ends in front.
            for window in std::mem::take(&mut self.away).into_iter().rev() {
                let hwnd = HWND(window as *mut _);
                // SAFETY: a plain query; for a window that has gone it is false.
                if unsafe { IsIconic(hwnd) }.as_bool() {
                    // SAFETY: a plain call on a window handle, which does not wait.
                    let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
                }
            }
            return;
        }
        // The one in front last too: Windows turns to the next when it goes.
        let (mut away, stayed): (Vec<_>, Vec<_>) = showing.into_iter().rev().partition(|&window| {
            // SAFETY: as above.
            unsafe { ShowWindowAsync(HWND(window as *mut _), SW_MINIMIZE) }.as_bool()
        });
        away.reverse();
        *self = Self {
            leaving: away.clone(),
            away,
            stayed,
        };
        focus_desktop();
    }

    /// Whether `window`, just reported as minimized, was put away by [`toggle`](Self::toggle).
    /// True once for each time it was.
    pub fn take_leaving(&mut self, window: WindowId) -> bool {
        let handle = window.hwnd().0 as isize;
        let at = self.leaving.iter().position(|&one| one == handle);
        at.map(|at| self.leaving.swap_remove(at)).is_some()
    }

    /// Whether nothing has come up since the windows were put away.
    fn is_shown(&self, showing: &[isize]) -> bool {
        !self.away.is_empty() && showing.iter().all(|window| self.stayed.contains(window))
    }
}

/// The programs' windows on this virtual desktop that are not minimized, front to back.
fn showing() -> Vec<isize> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    handles
        .into_iter()
        .filter(|&hwnd| {
            // SAFETY: a plain query on a window handle.
            let minimized = unsafe { IsIconic(hwnd) }.as_bool();
            !minimized && shows_on_taskbar(hwnd) && !is_own(hwnd)
        })
        .map(|hwnd| hwnd.0 as isize)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_came_up_since_ends_it() {
        let desktop = ShownDesktop {
            away: vec![1, 2],
            stayed: vec![3],
            leaving: Vec::new(),
        };
        assert!(desktop.is_shown(&[]) && desktop.is_shown(&[3]));
        assert!(!desktop.is_shown(&[4, 3]) && !desktop.is_shown(&[1]));
        assert!(!ShownDesktop::default().is_shown(&[]));
    }

    #[test]
    fn a_window_leaves_once() {
        let window = WindowId::of(HWND(0x10 as *mut _)).unwrap();
        let mut desktop = ShownDesktop {
            away: vec![2, 0x10],
            leaving: vec![2, 0x10],
            ..Default::default()
        };
        assert!(desktop.take_leaving(window));
        assert!(!desktop.take_leaving(window));
        assert_eq!(desktop.leaving, [2]);
    }
}
