//! The small panel Windows shows for the brightness keys: hearing of it and hiding it (ADR 0023).
//!
//! Explorer keeps one such window for the brightness, the volume and airplane mode and says
//! nothing about which it shows. Whoever hides it knows the reason some other way.

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_SHOW, FindWindowExW, GWL_EXSTYLE, GetLayeredWindowAttributes,
    GetShellWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, OBJID_WINDOW, PostMessageW, SM_CXSCREEN,
    SetLayeredWindowAttributes, SetWindowLongPtrW, WINEVENT_OUTOFCONTEXT, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

use crate::apps::{WindowId, bounds, class_name};
use crate::window::{WM_FLYOUT_HIDDEN, WindowRef};
use crate::{Error, Result};

/// Task View and others have windows of this class too, as large as the screen.
const CLASS: &str = "XamlExplorerHostIslandWindow";
const CLASS_W: PCWSTR = w!("XamlExplorerHostIslandWindow");
/// The panel is narrower than the screen by more than this.
const NARROWER: i32 = 3;

struct Watched {
    hook: HWINEVENTHOOK,
    target: HWND,
    hidden: Option<WindowId>,
}

thread_local! {
    /// By hook: a WinEvent callback has no user data. It runs on the thread that set the hook.
    static WATCHES: RefCell<Vec<Watched>> = const { RefCell::new(Vec::new()) };
}

/// Hides Windows' panel when it shows, and reports it with
/// [`Event::FlyoutHidden`](crate::window::Event::FlyoutHidden). Dropping it gives the panel back.
/// It hears of every window Explorer shows, so it is meant to be short-lived.
#[derive(Debug)]
pub struct FlyoutWatch {
    hook: HWINEVENTHOOK,
    _not_send: PhantomData<*const ()>,
}

impl FlyoutWatch {
    /// Also hides the panel when it is there already.
    pub fn new(window: WindowRef) -> Result<Self> {
        // SAFETY: the callback is a plain function that stays valid for the process's life; the
        // hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(on_show),
                explorer(),
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch Windows' panel"));
        }
        WATCHES.with_borrow_mut(|watches| {
            watches.push(Watched {
                hook,
                target: window.hwnd(),
                hidden: None,
            });
        });
        for flyout in windows() {
            take(hook, flyout);
        }
        Ok(Self {
            hook,
            _not_send: PhantomData,
        })
    }

    /// Whether Windows shows its panel now and it is hidden here.
    #[must_use]
    pub fn hides(&self) -> bool {
        let hidden = WATCHES.with_borrow(|watches| {
            let watch = watches.iter().find(|watch| watch.hook == self.hook)?;
            watch.hidden
        });
        hidden.is_some_and(|flyout| is_visible(flyout.hwnd()))
    }
}

impl Drop for FlyoutWatch {
    fn drop(&mut self) {
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
        let hidden = WATCHES.with_borrow_mut(|watches| {
            let at = watches.iter().position(|watch| watch.hook == self.hook)?;
            watches.swap_remove(at).hidden
        });
        if let Some(flyout) = hidden {
            show(flyout.hwnd());
        }
    }
}

/// Gives back a panel that a process hid and did not live to give back. Returns whether there
/// was one.
pub fn give_back() -> bool {
    let left = windows().into_iter().filter(|&flyout| is_hidden(flyout));
    left.map(show).count() > 0
}

unsafe extern "system" fn on_show(
    hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && child == CHILDID_SELF as i32 && class_name(hwnd) == CLASS {
        take(hook, hwnd);
    }
}

/// Hides `hwnd` for the watch of `hook` if it is the panel, and tells its window.
fn take(hook: HWINEVENTHOOK, hwnd: HWND) {
    if !is_flyout(hwnd) || !hide(hwnd) {
        return;
    }
    let target = WATCHES.with_borrow_mut(|watches| {
        let watch = watches.iter_mut().find(|watch| watch.hook == hook)?;
        watch.hidden = WindowId::of(hwnd);
        Some(watch.target)
    });
    match target {
        Some(target) => {
            // SAFETY: `target` is a window of this thread that outlives its watch.
            let _ = unsafe { PostMessageW(Some(target), WM_FLYOUT_HIDDEN, WPARAM(0), LPARAM(0)) };
        }
        None => show(hwnd),
    }
}

/// Explorer's process, or zero, which stands for all, while there is none.
fn explorer() -> u32 {
    let mut process = 0;
    // SAFETY: no arguments.
    let shell = unsafe { GetShellWindow() };
    // SAFETY: `process` is writable; without a window the call leaves it.
    unsafe { GetWindowThreadProcessId(shell, Some(&mut process)) };
    process
}

/// The windows of the panel's class.
fn windows() -> Vec<HWND> {
    let next = |after: &HWND| {
        // SAFETY: a constant name; a window that has gone since ends the search.
        unsafe { FindWindowExW(None, Some(*after), CLASS_W, PCWSTR::null()) }.ok()
    };
    std::iter::successors(next(&HWND::default()), next).collect()
}

fn ex_style(hwnd: HWND) -> isize {
    // SAFETY: reads a number; a window that has gone gives zero.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) }
}

fn is_visible(hwnd: HWND) -> bool {
    // SAFETY: a plain query; a stale handle is not visible.
    unsafe { IsWindowVisible(hwnd) }.as_bool()
}

fn is_flyout(hwnd: HWND) -> bool {
    let floats = (WS_EX_NOACTIVATE | WS_EX_TOPMOST).0 as isize;
    // SAFETY: no pointers.
    let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    is_visible(hwnd)
        && ex_style(hwnd) & floats == floats
        && WindowId::of(hwnd)
            .and_then(bounds)
            .is_some_and(|bounds| bounds.width() * NARROWER < screen)
}

fn hide(hwnd: HWND) -> bool {
    let style = ex_style(hwnd);
    let layered = WS_EX_LAYERED.0 as isize;
    if style & layered == 0 {
        // SAFETY: sets a number; a window that has gone or refuses keeps its own.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered) };
    }
    // SAFETY: plain values; fails for a window that has gone, refuses or has no such style.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) }.is_ok()
}

fn is_hidden(hwnd: HWND) -> bool {
    let mut opacity = u8::MAX;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
    // SAFETY: both are writable; fails for a window without the style.
    let read =
        unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut opacity), Some(&mut flags)) };
    read.is_ok() && flags.contains(LWA_ALPHA) && opacity == 0
}

/// Undoes [`hide`]: Windows' panel has no such style of its own.
fn show(hwnd: HWND) {
    // SAFETY: as in `hide`.
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), u8::MAX, LWA_ALPHA) };
    let style = ex_style(hwnd) & !(WS_EX_LAYERED.0 as isize);
    // SAFETY: as in `hide`.
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_has_gone_is_no_panel() {
        let gone = HWND(0x7fff_0001 as *mut _);
        assert!(!is_flyout(gone) && !hide(gone) && !is_hidden(gone));
    }
}
