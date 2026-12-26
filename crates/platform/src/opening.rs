//! Windows of programs that start: hearing of them, and hiding one behind a picture (ADR 0026).

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, FILETIME, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EnumWindows, FindWindowExW,
    GWL_EXSTYLE, GWL_STYLE, GetPropW, GetWindowLongPtrW, LWA_ALPHA, OBJID_WINDOW, PostMessageW,
    RemovePropW, SetLayeredWindowAttributes, SetPropW, SetWindowLongPtrW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_EX_LAYERED,
};
use windows::core::{PCWSTR, w};

use crate::apps::{WindowId, collect, shows_on_taskbar};
use crate::window::{WM_WINDOW_SHOWN, WindowRef};
use crate::{Error, Result};

/// Marks a window hidden here, for whoever has to give it back.
const MARK: PCWSTR = w!("LitebriskDockConcealed");
/// The class of the windows of Windows' own apps, such as notifications.
pub(crate) const CORE_WINDOW: &str = "Windows.UI.Core.CoreWindow";
const CORE_WINDOW_W: PCWSTR = w!("Windows.UI.Core.CoreWindow");
/// More of them than there ever are.
const MOST_CORE_WINDOWS: usize = 1000;
/// The least opacity with which a window still takes the pointer.
const UNSEEN: u8 = 1;
/// More than show at once; the rest is not reported.
const MOST_WAITING: usize = 32;

/// A moment on the clock that processes are dated by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(u64);

impl Moment {
    #[must_use]
    pub fn now() -> Self {
        // SAFETY: no arguments.
        Self::from_file_time(unsafe { GetSystemTimeAsFileTime() })
    }

    pub(crate) fn from_file_time(time: FILETIME) -> Self {
        Self(u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime))
    }
}

thread_local! {
    /// The window told, by hook: a WinEvent callback has no user data. It runs on the thread
    /// that set the hook.
    static WATCHES: RefCell<Vec<(HWINEVENTHOOK, HWND)>> = const { RefCell::new(Vec::new()) };
    static WAITING: RefCell<Vec<WindowId>> = const { RefCell::new(Vec::new()) };
}

/// Reports [`Event::WindowShown`](crate::window::Event::WindowShown) when a window of another
/// program with a taskbar button shows. It hears of every window that does, so it is meant to
/// be short-lived.
#[derive(Debug)]
pub struct ShowWatch {
    hooks: Vec<HWINEVENTHOOK>,
    _not_send: PhantomData<*const ()>,
}

impl ShowWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        let mut watch = Self {
            hooks: Vec::new(),
            _not_send: PhantomData,
        };
        // Store apps show their window cloaked first.
        for event in [EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED] {
            // SAFETY: the callback is a plain function that stays valid for the process's life;
            // the hook is removed in `Drop`.
            let hook = unsafe {
                SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(on_show),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                return Err(Error::last("watch windows being shown"));
            }
            WATCHES.with_borrow_mut(|watches| watches.push((hook, window.hwnd())));
            watch.hooks.push(hook);
        }
        Ok(watch)
    }

    /// The windows shown since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<WindowId> {
        WAITING.take()
    }
}

impl Drop for ShowWatch {
    fn drop(&mut self) {
        WATCHES.with_borrow_mut(|watches| watches.retain(|(hook, _)| !self.hooks.contains(hook)));
        for &hook in &self.hooks {
            // SAFETY: the hook was set by this thread and is removed once.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        WAITING.take();
    }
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
            waiting.push(window);
        }
    });
    // SAFETY: `target` is a window of this thread that outlives its watch.
    let _ = unsafe { PostMessageW(Some(target), WM_WINDOW_SHOWN, WPARAM(0), LPARAM(0)) };
}

/// A window of another program made invisible to the eye. It is itself again when this is dropped.
#[derive(Debug)]
pub struct Concealed(WindowId);

impl Concealed {
    /// `None` for a window that is better left alone: one without a title bar, as games and
    /// splash screens have, one that is see-through by itself, and one that refuses, as that of
    /// a program with more rights.
    #[must_use]
    pub fn new(window: WindowId) -> Option<Self> {
        let hwnd = window.hwnd();
        (has_title_bar(hwnd) && conceal(hwnd)).then(|| Self(window))
    }

    #[must_use]
    pub fn window(&self) -> WindowId {
        self.0
    }

    /// Whether it is still a window to hide: it has neither closed nor gone full screen.
    #[must_use]
    pub fn is_fit(&self) -> bool {
        let hwnd = self.0.hwnd();
        shows_on_taskbar(hwnd) && has_title_bar(hwnd)
    }
}

impl Drop for Concealed {
    fn drop(&mut self) {
        reveal(self.0.hwnd());
    }
}

/// Marks a window and makes it transparent. False, and it is as it was, when it is see-through by
/// itself or refuses.
pub(crate) fn conceal(hwnd: HWND) -> bool {
    let style = ex_style(hwnd);
    let layered = WS_EX_LAYERED.0 as isize;
    // SAFETY: a constant name and a value that is only a mark; Windows drops it with the window.
    let marked = || unsafe { SetPropW(hwnd, MARK, Some(HANDLE(std::ptr::dangling_mut()))) };
    if style & layered != 0 || marked().is_err() {
        return false;
    }
    // SAFETY: sets a number; a window that has gone or refuses keeps its own.
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered) };
    let hidden = set_seen(hwnd, false);
    if !hidden {
        reveal(hwnd);
    }
    hidden
}

/// Shows a marked window or makes it transparent again. False when it refuses or has gone.
pub(crate) fn set_seen(hwnd: HWND, seen: bool) -> bool {
    let alpha = if seen { u8::MAX } else { UNSEEN };
    // SAFETY: plain values; fails for a window that has gone, refuses or is not layered.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) }.is_ok()
}

pub(crate) fn is_marked(hwnd: HWND) -> bool {
    // SAFETY: a constant name; a window that has gone has no mark.
    !unsafe { GetPropW(hwnd, MARK) }.is_invalid()
}

/// Gives back windows that a process hid and did not live to give back. Returns how many.
pub fn give_back() -> usize {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    // The enumeration leaves the windows of Windows' own apps out.
    let next = |after: &HWND| {
        // SAFETY: a constant name; a window that has gone since ends the search.
        unsafe { FindWindowExW(None, Some(*after), CORE_WINDOW_W, PCWSTR::null()) }.ok()
    };
    handles.extend(std::iter::successors(next(&HWND::default()), next).take(MOST_CORE_WINDOWS));
    handles
        .into_iter()
        .filter(|&hwnd| is_marked(hwnd))
        .map(reveal)
        .count()
}

pub(crate) fn reveal(hwnd: HWND) {
    set_seen(hwnd, true);
    let style = ex_style(hwnd) & !(WS_EX_LAYERED.0 as isize);
    // SAFETY: sets a number; a window that has gone keeps nothing.
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style) };
    // Windows drops what a window has drawn when it ceases to be layered.
    let all = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN;
    // SAFETY: no rectangle and no region stand for the whole window.
    let _ = unsafe { RedrawWindow(Some(hwnd), None, None, all) };
    // SAFETY: a constant name; the mark is no memory to free.
    let _ = unsafe { RemovePropW(hwnd, MARK) };
}

pub(crate) fn ex_style(hwnd: HWND) -> isize {
    // SAFETY: reads a number; a window that has gone gives zero.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) }
}

fn has_title_bar(hwnd: HWND) -> bool {
    // SAFETY: as in `ex_style`.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    style & WS_CAPTION.0 == WS_CAPTION.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_has_gone_is_left_alone() {
        let gone = WindowId::of(HWND(0x7fff_0001 as *mut _)).unwrap();
        assert!(Concealed::new(gone).is_none());
    }

    #[test]
    fn a_process_that_runs_started_before_now() {
        let process = crate::apps::Process::open(std::process::id()).unwrap();
        assert!(process.started().unwrap() <= Moment::now());
    }
}
