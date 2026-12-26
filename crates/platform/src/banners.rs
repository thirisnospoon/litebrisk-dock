//! The banner Windows shows for a new notification: hearing of it and hiding it (ADR 0031).
//!
//! It is one window of Windows' own, cloaked while there is nothing to show. Hidden, it is only
//! transparent: it takes the pointer as before, with its buttons.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, GetForegroundWindow, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_EX_TOPMOST,
};

use crate::apps::{self, Process, WindowId};
use crate::monitor::Monitor;
use crate::opening::{CORE_WINDOW, conceal, ex_style, is_marked, reveal, set_seen};
use crate::signal::Signal;
use crate::{Error, RectPx, Result};

const PROGRAM: &str = "ShellExperienceHost.exe";
/// The list of notifications and the clock's panel are windows of the same program. A banner is
/// no larger than this, in pixels at 100 % scale, and never has the focus.
const LARGEST: (f32, f32) = (480.0, 620.0);

struct Watched {
    hook: HWINEVENTHOOK,
    signal: Signal,
    banner: Option<WindowId>,
}

thread_local! {
    /// By hook: a WinEvent callback has no user data. It runs on the thread that set the hook.
    static WATCHES: RefCell<Vec<Watched>> = const { RefCell::new(Vec::new()) };
}

/// Hides each banner as it comes, and raises a signal when one comes or goes. Dropping it gives
/// them back.
#[derive(Debug)]
pub struct BannerWatch {
    hook: HWINEVENTHOOK,
    _not_send: PhantomData<*const ()>,
}

impl BannerWatch {
    pub fn new(signal: &Signal) -> Result<Self> {
        // SAFETY: the callback is a plain function that stays valid for the process's life; the
        // hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_CLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                None,
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch for notifications"));
        }
        WATCHES.with_borrow_mut(|watches| {
            watches.push(Watched {
                hook,
                signal: signal.clone(),
                banner: None,
            });
        });
        Ok(Self {
            hook,
            _not_send: PhantomData,
        })
    }

    fn banner(&self) -> Option<HWND> {
        WATCHES.with_borrow(|watches| {
            let watch = watches.iter().find(|watch| watch.hook == self.hook)?;
            watch.banner.map(WindowId::hwnd)
        })
    }

    /// Where the banner is now, on the screen; `None` while there is none.
    #[must_use]
    pub fn place(&self) -> Option<RectPx> {
        let banner = self.banner().filter(|&hwnd| !apps::cloaked(hwnd))?;
        apps::bounds(WindowId::of(banner)?)
    }

    /// Shows Windows' banner or hides it again.
    pub fn set_seen(&self, seen: bool) {
        if let Some(banner) = self.banner() {
            set_seen(banner, seen);
        }
    }
}

impl Drop for BannerWatch {
    fn drop(&mut self) {
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
        if let Some(banner) = self.banner() {
            reveal(banner);
        }
        WATCHES.with_borrow_mut(|watches| watches.retain(|watch| watch.hook != self.hook));
    }
}

unsafe extern "system" fn on_event(
    hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    let known = WATCHES.with_borrow(|watches| {
        let watch = watches.iter().find(|watch| watch.hook == hook)?;
        Some(watch.banner.map(WindowId::hwnd) == Some(hwnd))
    });
    let shows = event == EVENT_OBJECT_UNCLOAKED;
    match known {
        Some(true) if shows && !is_banner(hwnd) => {
            // Its window has become something else.
            reveal(hwnd);
            return;
        }
        Some(true) => {}
        Some(false) if shows && is_banner(hwnd) && (is_marked(hwnd) || conceal(hwnd)) => {}
        _ => return,
    }
    WATCHES.with_borrow_mut(|watches| {
        if let Some(watch) = watches.iter_mut().find(|watch| watch.hook == hook) {
            watch.banner = WindowId::of(hwnd);
            watch.signal.raise();
        }
    });
}

fn is_banner(hwnd: HWND) -> bool {
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    if front == hwnd
        || ex_style(hwnd) & WS_EX_TOPMOST.0 as isize == 0
        || apps::class_name(hwnd) != CORE_WINDOW
    {
        return false;
    }
    let Some(bounds) = WindowId::of(hwnd).and_then(apps::bounds) else {
        return false;
    };
    let scale = scale_at(bounds);
    let fits = |side: i32, most: f32| side as f32 <= most * scale;
    fits(bounds.width(), LARGEST.0)
        && fits(bounds.height(), LARGEST.1)
        && Process::of(hwnd)
            .and_then(|process| process.image_path())
            .is_some_and(|path| {
                Path::new(&path)
                    .file_name()
                    .is_some_and(|name| name == PROGRAM)
            })
}

fn scale_at(place: RectPx) -> f32 {
    let monitors = Monitor::all().unwrap_or_default();
    let on = monitors
        .iter()
        .find(|monitor| monitor.bounds.contains(place.center()));
    on.map_or(1.0, Monitor::scale)
}
