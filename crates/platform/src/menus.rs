//! Menus Windows draws for other programs: hearing of them, and hiding one behind a picture.

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPSTART, GWL_EXSTYLE, GetWindowLongPtrW,
    GetWindowRect, IsWindowVisible, LWA_ALPHA, PostMessageW, SetLayeredWindowAttributes,
    SetWindowLongPtrW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_EX_LAYERED,
};

use crate::apps::{WindowId, class_name};
use crate::window::{WM_MENU_OPENED, WindowRef};
use crate::{Error, RectPx, Result};

/// The class of every menu Windows draws.
const MENU_CLASS: &str = "#32768";
/// The least opacity with which a window still takes the pointer.
const UNSEEN: u8 = 1;
/// More than are ever open at once; the rest is left alone.
const MOST_WAITING: usize = 16;

thread_local! {
    /// The window told, by hook: a WinEvent callback has no user data. It runs on the thread
    /// that set the hook.
    static WATCHES: RefCell<Vec<(HWINEVENTHOOK, HWND)>> = const { RefCell::new(Vec::new()) };
    static WAITING: RefCell<Vec<WindowId>> = const { RefCell::new(Vec::new()) };
}

/// Hides each menu another program opens, and reports it with
/// [`Event::MenuOpened`](crate::window::Event::MenuOpened). Whoever takes a menu shows a picture
/// of it or calls [`show`].
#[derive(Debug)]
pub struct MenuWatch {
    hook: HWINEVENTHOOK,
    _not_send: PhantomData<*const ()>,
}

impl MenuWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        // SAFETY: the callback is a plain function that stays valid for the process's life; the
        // hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MENUPOPUPSTART,
                EVENT_SYSTEM_MENUPOPUPEND,
                None,
                Some(on_menu),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch menus"));
        }
        WATCHES.with_borrow_mut(|watches| watches.push((hook, window.hwnd())));
        Ok(Self {
            hook,
            _not_send: PhantomData,
        })
    }

    /// The menus opened and hidden since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<WindowId> {
        WAITING.take()
    }
}

impl Drop for MenuWatch {
    fn drop(&mut self) {
        WATCHES.with_borrow_mut(|watches| watches.retain(|(hook, _)| *hook != self.hook));
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
        WAITING.take().into_iter().for_each(show);
    }
}

unsafe extern "system" fn on_menu(
    hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let target = WATCHES.with_borrow(|watches| {
        let watch = watches.iter().find(|(h, _)| *h == hook);
        watch.map(|(_, target)| *target)
    });
    let (Some(target), Some(menu)) = (target, WindowId::of(hwnd)) else {
        return;
    };
    if event == EVENT_SYSTEM_MENUPOPUPSTART {
        let has_room = WAITING.with_borrow(|waiting| waiting.len() < MOST_WAITING);
        if !has_room || class_name(hwnd) != MENU_CLASS || !hide(menu) {
            return;
        }
        WAITING.with_borrow_mut(|waiting| waiting.push(menu));
    }
    // A menu that closed is noticed by looking: the message only wakes the loop.
    // SAFETY: `target` is a window of this thread that outlives its watch.
    let _ = unsafe { PostMessageW(Some(target), WM_MENU_OPENED, WPARAM(0), LPARAM(0)) };
}

/// Makes `menu` invisible to the eye while it still takes the pointer. False when Windows refuses,
/// as for a program with more rights.
pub fn hide(menu: WindowId) -> bool {
    set_opacity(menu, UNSEEN)
}

/// Makes a hidden `menu` visible again.
pub fn show(menu: WindowId) {
    set_opacity(menu, u8::MAX);
}

fn set_opacity(menu: WindowId, opacity: u8) -> bool {
    let hwnd = menu.hwnd();
    // SAFETY: reads a number; a window that has gone gives zero.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let layered = WS_EX_LAYERED.0 as isize;
    if style & layered == 0 {
        // SAFETY: sets a number; a window that has gone or refuses keeps its own.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered) };
    }
    // SAFETY: plain values; fails for a window that has gone, refuses or has no such style.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), opacity, LWA_ALPHA) }.is_ok()
}

/// Where `menu` is on the screen; `None` once it has closed.
#[must_use]
pub fn place(menu: WindowId) -> Option<RectPx> {
    // SAFETY: a stale handle is not visible.
    if !unsafe { IsWindowVisible(menu.hwnd()) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable; a window that has gone makes the call fail.
    unsafe { GetWindowRect(menu.hwnd(), &mut rect) }.ok()?;
    Some(rect.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_that_has_gone_is_left_alone() {
        let gone = WindowId::of(HWND(0x7fff_0001 as *mut _)).unwrap();
        assert!(!hide(gone));
        assert_eq!(place(gone), None);
    }
}
