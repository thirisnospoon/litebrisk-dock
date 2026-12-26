//! Where other programs' windows are, and putting them back there (ADR 0028).

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowPlacement, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsZoomed, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_MAXIMIZE, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPlacement, SetWindowPos, ShowWindowAsync,
    WINDOWPLACEMENT, WPF_ASYNCWINDOWPLACEMENT,
};

use crate::RectPx;
use crate::apps::WindowId;

/// The outline of all monitors together. It is cheap to read and changes with them, though two
/// different sets may have the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outline([i32; 5]);

impl Outline {
    #[must_use]
    pub fn now() -> Self {
        Self(
            [
                SM_CMONITORS,
                SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN,
                SM_CXVIRTUALSCREEN,
                SM_CYVIRTUALSCREEN,
            ]
            // SAFETY: a plain query.
            .map(|metric| unsafe { GetSystemMetrics(metric) }),
        )
    }
}

/// Where a window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// A handle may be given to a window of another program later.
    process: u32,
    state: State,
    rect: RectPx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// At its place, which includes halves and corners of the screen.
    Open,
    Maximized,
    Minimized,
}

/// `None` for a window that has gone.
#[must_use]
pub fn of(window: WindowId) -> Option<Place> {
    let hwnd = window.hwnd();
    let process = process_of(hwnd)?;
    // SAFETY: plain queries on a window handle, here and below.
    let state = if unsafe { IsIconic(hwnd) }.as_bool() {
        State::Minimized
    // SAFETY: as above.
    } else if unsafe { IsZoomed(hwnd) }.as_bool() {
        State::Maximized
    } else {
        State::Open
    };
    let rect = if state == State::Minimized {
        placement(hwnd)?.rcNormalPosition
    } else {
        let mut rect = RECT::default();
        // SAFETY: a writable rectangle; a window that has gone fails.
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        rect
    };
    Some(Place {
        process,
        state,
        rect: rect.into(),
    })
}

/// Sends `window` back to `place` without waiting for its program. False when it is there
/// already, has gone, or was minimized or brought back meanwhile, which is left as it is.
pub fn put(window: WindowId, place: &Place) -> bool {
    let hwnd = window.hwnd();
    let Some(now) = of(window) else {
        return false;
    };
    if now.process != place.process || now == *place {
        return false;
    }
    match (now.state, place.state) {
        (State::Minimized, State::Minimized) => {
            let Some(mut placement) = placement(hwnd) else {
                return false;
            };
            placement.rcNormalPosition = place.rect.into();
            placement.flags |= WPF_ASYNCWINDOWPLACEMENT;
            // SAFETY: what the window itself gave, with another place.
            unsafe { SetWindowPlacement(hwnd, &placement) }.is_ok()
        }
        (State::Minimized, _) | (_, State::Minimized) => false,
        (_, State::Open) => {
            if now.state == State::Maximized {
                let Some(mut placement) = placement(hwnd) else {
                    return false;
                };
                placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
                placement.flags |= WPF_ASYNCWINDOWPLACEMENT;
                // SAFETY: as above.
                let _ = unsafe { SetWindowPlacement(hwnd, &placement) };
            }
            move_to(hwnd, place.rect)
        }
        // A window is maximized on the monitor it is on.
        (_, State::Maximized) => {
            if now.state == State::Maximized {
                return move_to(hwnd, place.rect);
            }
            move_to(hwnd, place.rect);
            // SAFETY: a plain call on a window handle.
            unsafe { ShowWindowAsync(hwnd, SW_MAXIMIZE) }.as_bool()
        }
    }
}

fn move_to(hwnd: HWND, rect: RectPx) -> bool {
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;
    // SAFETY: plain values; a window that has gone or refuses fails.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            flags,
        )
    }
    .is_ok()
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: a writable structure with its size set; a window that has gone fails.
    unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
    Some(placement)
}

fn process_of(hwnd: HWND) -> Option<u32> {
    let mut process = 0;
    // SAFETY: a valid out pointer; a window that has gone leaves it 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    (process != 0).then_some(process)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_has_gone_has_no_place_and_is_not_moved() {
        let gone = WindowId::of(HWND(0x7fff_0001 as *mut _)).unwrap();
        assert_eq!(of(gone), None);
        let place = Place {
            process: 1,
            state: State::Open,
            rect: RectPx::default(),
        };
        assert!(!put(gone, &place));
    }

    #[test]
    fn the_outline_of_the_monitors_does_not_change_by_itself() {
        assert_eq!(Outline::now(), Outline::now());
    }
}
