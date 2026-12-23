//! The Windows taskbar: its auto-hide state and its windows (ADR 0002).
//!
//! Everything here is a request to Explorer's windows found by class at the moment of the
//! call; no handle is kept, because Explorer recreates them whenever it restarts.

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_SHOW, FindWindowExW, GetClassNameW, GetShellWindow,
    GetWindowThreadProcessId, IsWindowVisible, OBJID_WINDOW, PostMessageW, SW_HIDE, SW_SHOWNA,
    ShowWindow, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::{HSTRING, PCWSTR};

use crate::window::{WM_TASKBAR_SHOWN, WindowRef};
use crate::{Error, Result};

const PRIMARY: &str = "Shell_TrayWnd";
const SECONDARY: &str = "Shell_SecondaryTrayWnd";

// The state bits of ABM_GETSTATE and ABM_SETSTATE.
const ABS_AUTOHIDE: usize = 0x1;

/// Explorer's primary taskbar window. The dock's own notification area has the same class
/// (ADR 0006), and so may another program's, so only windows of the shell process count.
pub(crate) fn primary() -> Option<HWND> {
    of_class(PRIMARY).into_iter().next()
}

/// Explorer's primary taskbar window as an opaque value, `None` while Explorer has none. It
/// changes when Explorer restarts, which tells a real restart from a `TaskbarCreated`
/// message some program sent.
pub fn instance() -> Option<isize> {
    primary().map(|hwnd| hwnd.0 as isize)
}

/// Every taskbar window: the primary one and one per other monitor.
fn all() -> Vec<HWND> {
    let mut found = of_class(PRIMARY);
    found.truncate(1);
    found.extend(of_class(SECONDARY));
    found
}

/// Top-level windows of `class` that belong to other processes, front to back.
fn of_class(class: &str) -> Vec<HWND> {
    // SAFETY: a plain query.
    let shell = unsafe { GetShellWindow() };
    if shell.is_invalid() {
        return Vec::new();
    }
    let mut explorer = 0;
    // SAFETY: `explorer` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(shell, Some(&mut explorer)) };
    if explorer == 0 {
        return Vec::new();
    }
    let class = HSTRING::from(class);
    let mut found = Vec::new();
    let mut after = None;
    // Bounded: a few monitors at most, but never trust another process's window list.
    for _ in 0..64 {
        // SAFETY: searches top-level windows after `after`; the class string outlives the call.
        match unsafe { FindWindowExW(None, after, &class, PCWSTR::null()) } {
            Ok(hwnd) => {
                let mut process = 0;
                // SAFETY: `process` is a valid out pointer.
                unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
                if process == explorer {
                    found.push(hwnd);
                }
                after = Some(hwnd);
            }
            Err(_) => break,
        }
    }
    found
}

fn is_taskbar_class(hwnd: HWND) -> bool {
    let mut buffer = [0u16; 32];
    // SAFETY: the buffer is valid for its length; the call writes at most that many units.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    let Ok(length) = usize::try_from(length) else {
        return false;
    };
    let class = &buffer[..length.min(buffer.len())];
    [PRIMARY, SECONDARY]
        .iter()
        .any(|name| name.encode_utf16().eq(class.iter().copied()))
}

/// Whether Explorer's taskbar exists. False early in sign-in and under another shell.
#[must_use]
pub fn is_present() -> bool {
    primary().is_some()
}

/// Whether "Automatically hide the taskbar" is on.
pub fn auto_hide() -> Result<bool> {
    let tray = primary().ok_or_else(missing)?;
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    };
    // SAFETY: `data` is initialized; GETSTATE only reads it.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    Ok(state & ABS_AUTOHIDE != 0)
}

/// Turns "Automatically hide the taskbar" on or off, as Settings does.
pub fn set_auto_hide(on: bool) -> Result<()> {
    let tray = primary().ok_or_else(missing)?;
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    };
    // SAFETY: as in `auto_hide`.
    let current = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    let wanted = if on {
        current | ABS_AUTOHIDE
    } else {
        current & !ABS_AUTOHIDE
    };
    data.lParam = LPARAM(wanted as isize);
    // SAFETY: `data` is initialized; SETSTATE reads `hWnd` and `lParam`. It returns nothing
    // useful, so the result is read back below.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
    if auto_hide()? == on {
        Ok(())
    } else {
        Err(Error::from_code(
            "change the taskbar's auto-hide",
            windows::Win32::Foundation::E_FAIL,
        ))
    }
}

/// Shows or hides every taskbar window. Returns how many there were.
pub fn set_visible(visible: bool) -> usize {
    let windows = all();
    for &hwnd in &windows {
        let command = if visible { SW_SHOWNA } else { SW_HIDE };
        // SAFETY: `hwnd` was just found; if it is gone the call fails harmlessly. The result is
        // the previous visibility, not an error.
        let _ = unsafe { ShowWindow(hwnd, command) };
    }
    windows.len()
}

/// Whether the primary taskbar window is visible. False when there is none.
#[must_use]
pub fn is_visible() -> bool {
    // SAFETY: a plain query on a window just found.
    primary().is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

fn missing() -> Error {
    Error::from_code("find the taskbar", windows::Win32::Foundation::E_HANDLE)
}

thread_local! {
    /// The window each watch on this thread reports to. A WinEvent callback receives the hook
    /// but no user data, so this is the one place to find its window; it is per thread because
    /// out-of-context callbacks run on the thread that set the hook.
    static WATCHES: RefCell<Vec<(HWINEVENTHOOK, HWND)>> = const { RefCell::new(Vec::new()) };
}

/// Reports [`crate::window::Event::TaskbarShown`] to a window whenever Explorer shows one of its
/// taskbar windows. The hook runs out of context: no code is loaded into Explorer.
#[derive(Debug)]
pub struct ShowWatch {
    hook: HWINEVENTHOOK,
    _not_send: PhantomData<*const ()>,
}

impl ShowWatch {
    /// Watches the Explorer process that owns the taskbar now. `None` if there is no taskbar;
    /// after `TaskbarCreated` the caller makes a new watch for the new process.
    pub fn new(window: WindowRef) -> Result<Option<Self>> {
        let Some(tray) = primary() else {
            return Ok(None);
        };
        let mut process = 0;
        // SAFETY: `process` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(tray, Some(&mut process)) };
        if process == 0 {
            return Ok(None);
        }
        // SAFETY: the callback is a plain function that stays valid for the process's life;
        // the hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(on_show),
                process,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch the taskbar"));
        }
        WATCHES.with_borrow_mut(|watches| watches.push((hook, window.hwnd())));
        Ok(Some(Self {
            hook,
            _not_send: PhantomData,
        }))
    }
}

impl Drop for ShowWatch {
    fn drop(&mut self) {
        WATCHES.with_borrow_mut(|watches| watches.retain(|(hook, _)| *hook != self.hook));
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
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
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || !is_taskbar_class(hwnd) {
        return;
    }
    let target = WATCHES.with_borrow(|watches| {
        watches
            .iter()
            .find(|(h, _)| *h == hook)
            .map(|(_, target)| *target)
    });
    if let Some(target) = target {
        // SAFETY: `target` is a window of this thread that outlives its watch. A full queue
        // drops one hint; the next show sends another.
        let _ = unsafe { PostMessageW(Some(target), WM_TASKBAR_SHOWN, WPARAM(0), LPARAM(0)) };
    }
}
