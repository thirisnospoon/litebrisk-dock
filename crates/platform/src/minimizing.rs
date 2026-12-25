//! Windows being minimized, and Windows' own animation of it.

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    ANIMATIONINFO, CHILDID_SELF, EVENT_SYSTEM_MINIMIZESTART, GetWindowPlacement, OBJID_WINDOW,
    PostMessageW, SPI_GETANIMATION, SPI_GETCLIENTAREAANIMATION, SPI_SETANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, WINDOWPLACEMENT,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WPF_RESTORETOMAXIMIZED,
};
use windows::core::BOOL;

use crate::apps::{WindowId, shows_on_taskbar};
use crate::error::Context;
use crate::fullscreen;
use crate::window::{WM_MINIMIZED, WindowRef};
use crate::{Error, RectPx, Result};

/// A window that was minimized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Minimized {
    pub window: WindowId,
    /// Where it was seen, when a [`FrontWatch`](fullscreen::FrontWatch) followed it.
    pub from: Option<RectPx>,
}

/// More than the user minimizes at once; the rest is not reported.
const MOST_WAITING: usize = 32;

thread_local! {
    /// The window told, by hook: a WinEvent callback has no user data. It runs on the thread
    /// that set the hook.
    static WATCHES: RefCell<Vec<(HWINEVENTHOOK, HWND)>> = const { RefCell::new(Vec::new()) };
    static WAITING: RefCell<Vec<Minimized>> = const { RefCell::new(Vec::new()) };
}

/// Reports [`Event::Minimized`](crate::window::Event::Minimized) when a window of another
/// program with a taskbar button is minimized.
#[derive(Debug)]
pub struct MinimizeWatch {
    hook: HWINEVENTHOOK,
    _not_send: PhantomData<*const ()>,
}

impl MinimizeWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        // SAFETY: the callback is a plain function that stays valid for the process's life; the
        // hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MINIMIZESTART,
                EVENT_SYSTEM_MINIMIZESTART,
                None,
                Some(on_minimize),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch windows being minimized"));
        }
        WATCHES.with_borrow_mut(|watches| watches.push((hook, window.hwnd())));
        Ok(Self {
            hook,
            _not_send: PhantomData,
        })
    }

    /// The windows minimized since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<Minimized> {
        WAITING.take()
    }
}

impl Drop for MinimizeWatch {
    fn drop(&mut self) {
        WATCHES.with_borrow_mut(|watches| watches.retain(|(hook, _)| *hook != self.hook));
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

unsafe extern "system" fn on_minimize(
    hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || !shows_on_taskbar(hwnd) {
        return;
    }
    let target = WATCHES.with_borrow(|watches| {
        let watch = watches.iter().find(|(h, _)| *h == hook);
        watch.map(|(_, target)| *target)
    });
    let (Some(target), Some(window)) = (target, WindowId::of(hwnd)) else {
        return;
    };
    WAITING.with_borrow_mut(|waiting| {
        if waiting.len() < MOST_WAITING {
            waiting.push(Minimized {
                window,
                from: fullscreen::last_place(hwnd),
            });
        }
    });
    // SAFETY: `target` is a window of this thread that outlives its watch.
    let _ = unsafe { PostMessageW(Some(target), WM_MINIMIZED, WPARAM(0), LPARAM(0)) };
}

/// Where a minimized `window` comes back to, as far as Windows says: for one beside another
/// (snapped) it is where it was before that. `size` is that of the window as it is seen,
/// without the invisible borders it is resized by.
#[must_use]
pub fn place_to_restore(window: WindowId, size: (u32, u32)) -> Option<RectPx> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is initialized with its size; a window that has gone is an error.
    unsafe { GetWindowPlacement(window.hwnd(), &mut placement) }.ok()?;
    let normal = placement.rcNormalPosition;
    // SAFETY: a valid rectangle; the nearest monitor always exists.
    let monitor = unsafe { MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is initialized with its size.
    unsafe { GetMonitorInfoW(monitor, &mut info) }.ok().ok()?;
    let maximized = placement.flags.contains(WPF_RESTORETOMAXIMIZED);
    Some(seen(normal, maximized, info.rcMonitor, info.rcWork, size))
}

fn seen(
    normal: RECT,
    maximized: bool,
    monitor: RECT,
    work: RECT,
    (width, height): (u32, u32),
) -> RectPx {
    if maximized {
        return work.into();
    }
    // The place is given from the corner of the work area. The invisible borders are left,
    // right and below.
    let middle = i32::midpoint(normal.left, normal.right) + work.left - monitor.left;
    let left = middle - width as i32 / 2;
    let top = normal.top + work.top - monitor.top;
    RectPx {
        left,
        top,
        right: left + width as i32,
        bottom: top + height as i32,
    }
}

/// Whether Windows animates windows that are minimized, maximized and restored.
pub fn is_animated() -> Result<bool> {
    let mut info = animation(false);
    // SAFETY: the structure is writable and holds its size, as this parameter asks.
    unsafe {
        SystemParametersInfoW(
            SPI_GETANIMATION,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .context("read the minimize animation")?;
    Ok(info.iMinAnimate != 0)
}

/// Turns that animation on or off until the session ends: the user's profile keeps its value.
pub fn set_animated(on: bool) -> Result<()> {
    let mut info = animation(on);
    // SAFETY: as in `is_animated`; the call only reads the structure.
    unsafe {
        SystemParametersInfoW(
            SPI_SETANIMATION,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .context("change the minimize animation")
}

fn animation(on: bool) -> ANIMATIONINFO {
    ANIMATIONINFO {
        cbSize: size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: on.into(),
    }
}

/// Whether the user wants motion at all: "Animation effects" in Windows' accessibility
/// settings.
#[must_use]
pub fn is_motion_wanted() -> bool {
    let mut on = BOOL::from(true);
    // SAFETY: `on` is a writable BOOL, as this parameter asks.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_window_is_seen_without_its_invisible_borders() {
        let monitor = rect(0, 0, 1920, 1080);
        let normal = rect(300, 120, 1400, 880);
        let at = seen(normal, false, monitor, monitor, (1086, 753));
        assert_eq!(RECT::from(at), rect(307, 120, 1393, 873));
    }

    #[test]
    fn places_count_from_the_work_area() {
        let monitor = rect(1920, 0, 3840, 1080);
        let work = rect(1920, 40, 3840, 1080);
        let normal = rect(2000, 100, 2400, 500);
        let at = seen(normal, false, monitor, work, (400, 400));
        assert_eq!((at.left, at.top), (2000, 140));
        let at = seen(normal, true, monitor, work, (1920, 1040));
        assert_eq!(RECT::from(at), work);
    }

    #[test]
    fn the_animation_setting_can_be_read() {
        assert!(is_animated().is_ok());
    }

    #[test]
    fn a_closed_window_has_no_place() {
        let gone = WindowId::of(HWND(0x7fff_0001 as *mut _)).unwrap();
        assert_eq!(place_to_restore(gone, (10, 10)), None);
    }
}
