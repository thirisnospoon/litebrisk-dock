//! Windows' own animation back for windows that are maximized, restored or put beside another,
//! while it is off for minimizing (ADR 0032).
//!
//! Windows has one switch for all of them. It is on from the moment the mouse is pressed on the
//! title bar or its middle button until shortly after it is let go.

use std::cell::Cell;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOT, GetAncestor,
    GetCursorPos, GetMessageW, GetSystemMetrics, HTCAPTION, HTMAXBUTTON, HWND_MESSAGE, KillTimer,
    MSG, PostMessageW, PostQuitMessage, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_LEFT_BUTTON_UP,
    RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_UP, RegisterClassExW, SM_SWAPBUTTON,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_DESTROY, WM_INPUT, WM_NCHITTEST, WM_TIMER, WNDCLASSEXW, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

use crate::apps::is_own;
use crate::error::Context;
use crate::minimizing::set_animated;
use crate::{Error, Result};

const WATCH: &str = "watch the title bars";
/// The mouse, among the devices of the generic desktop.
const MOUSE: (u16, u16) = (0x01, 0x02);
/// How long a program may take to say what is under the pointer.
const ANSWER: Duration = Duration::from_millis(50);
/// From letting go to the end: the second press of a double click may come within half a second.
const AFTER: Duration = Duration::from_millis(700);
const OFF_TIMER: usize = 1;

thread_local! {
    /// Whether the animation is on. The window procedure's; the thread has one window.
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Turns the animation on for as long as a title bar is used. It is for the time that somebody
/// keeps it off; dropped, it leaves it off.
#[derive(Debug)]
pub struct CaptionWatch {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl CaptionWatch {
    /// Listens on a thread of its own: Windows tells of every move of the mouse as well.
    pub fn new() -> Result<Self> {
        let (ready, answer) = channel();
        let thread = thread::Builder::new()
            .name("captions".into())
            .spawn(move || run(&ready))
            .map_err(|_| Error::last(WATCH))?;
        // The thread answers before it does anything else.
        let window = answer
            .recv()
            .unwrap_or_else(|_| Err(Error::from_code(WATCH, windows::Win32::Foundation::E_FAIL)))?;
        Ok(Self {
            window,
            thread: Some(thread),
        })
    }
}

impl Drop for CaptionWatch {
    fn drop(&mut self) {
        // SAFETY: posting to a window of this process; one that has gone fails quietly.
        let posted = unsafe {
            PostMessageW(
                Some(HWND(self.window as *mut _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            )
        };
        // Whoever turns the animation on for good does it after this, so it has to be over. It
        // waits for a program's answer at most.
        if posted.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

fn run(ready: &Sender<Result<isize>>) {
    let window = match open() {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(window.0 as isize));
    let mut message = MSG::default();
    // SAFETY: a standard message loop on the thread that owns the window.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        // SAFETY: `message` was filled by GetMessageW.
        unsafe { DispatchMessageW(&message) };
    }
    switch(false);
}

fn open() -> Result<HWND> {
    // SAFETY: a null name returns this executable's module.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.context(WATCH)?;
    let class = w!("LitebriskDockCaptions");
    let info = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(on_message),
        hInstance: instance.into(),
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `info` is initialized. Registering twice in one process fails, which does no harm:
    // the class is the same.
    unsafe { RegisterClassExW(&info) };
    // SAFETY: the class is registered and takes no parameter.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
    }
    .context(WATCH)?;
    let device = RAWINPUTDEVICE {
        usUsagePage: MOUSE.0,
        usUsage: MOUSE.1,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    };
    if let Err(error) = register(device) {
        // SAFETY: made above by this thread.
        let _ = unsafe { DestroyWindow(window) };
        return Err(error).context(WATCH);
    }
    Ok(window)
}

fn register(device: RAWINPUTDEVICE) -> windows::core::Result<()> {
    // SAFETY: one initialized device description of the size given; a window it names is live.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_INPUT => match pressed(lparam) {
            // On the button that minimizes as well it has to be off.
            Some(true) => {
                // SAFETY: a timer of this window.
                let _ = unsafe { KillTimer(Some(hwnd), OFF_TIMER) };
                switch(is_title_under_pointer());
            }
            Some(false) if ON.get() => {
                // SAFETY: a timer on this thread's own window.
                let set =
                    unsafe { SetTimer(Some(hwnd), OFF_TIMER, AFTER.as_millis() as u32, None) };
                if set == 0 {
                    switch(false);
                }
            }
            _ => {}
        },
        WM_TIMER if wparam.0 == OFF_TIMER => {
            // SAFETY: as above.
            let _ = unsafe { KillTimer(Some(hwnd), OFF_TIMER) };
            switch(false);
        }
        WM_DESTROY => {
            let device = RAWINPUTDEVICE {
                usUsagePage: MOUSE.0,
                usUsage: MOUSE.1,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: HWND::default(),
            };
            // Fails only when it is not registered.
            let _ = register(device);
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
        }
        // WM_INPUT as well: Windows frees what came with it there.
        _ => {}
    }
    // SAFETY: forwarding the unchanged arguments.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Fails only for a system parameter Windows does not know.
fn switch(on: bool) {
    if ON.get() != on && set_animated(on).is_ok() {
        ON.set(on);
    }
}

/// Whether the main button went down or up; `None` when the mouse only moved.
fn pressed(lparam: LPARAM) -> Option<bool> {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the handle came with WM_INPUT and is live while that is handled; the buffer is of
    // the size given.
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some((&raw mut input).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || input.header.dwType != RIM_TYPEMOUSE.0 {
        return None;
    }
    // SAFETY: the header says that it is about a mouse.
    let mouse = unsafe { input.data.mouse };
    // SAFETY: both forms of the union are plain numbers.
    let flags = u32::from(unsafe { mouse.Anonymous.Anonymous.usButtonFlags });
    if flags == 0 {
        return None;
    }
    // SAFETY: a plain query.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = if swapped {
        (RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_UP)
    } else {
        (RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_LEFT_BUTTON_UP)
    };
    if flags & down != 0 {
        Some(true)
    } else {
        (flags & up != 0).then_some(false)
    }
}

/// Whether the program under the pointer says that a title bar or its middle button is there.
fn is_title_under_pointer() -> bool {
    let mut at = POINT::default();
    // SAFETY: a valid out pointer.
    if unsafe { GetCursorPos(&mut at) }.is_err() {
        return false;
    }
    // SAFETY: a plain value; null when nothing is there.
    let window = unsafe { WindowFromPoint(at) };
    if window.is_invalid() || is_own(window) {
        return false;
    }
    // SAFETY: a plain query. A part of a window may leave its title bar to the whole.
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    let place = LPARAM(((at.y & 0xFFFF) << 16 | (at.x & 0xFFFF)) as isize);
    [window, root].into_iter().any(|window| {
        let mut said = 0usize;
        // SAFETY: the message carries no pointer; the wait is bounded, and `said` outlives it.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                WM_NCHITTEST,
                WPARAM(0),
                place,
                SMTO_ABORTIFHUNG,
                ANSWER.as_millis() as u32,
                Some(&mut said),
            )
        };
        sent.0 != 0 && matches!(said as u32, HTCAPTION | HTMAXBUTTON)
    })
}
