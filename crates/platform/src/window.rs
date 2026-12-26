//! A top-level window whose messages arrive at a handler as plain events.
//!
//! The window owns its handler. Windows calls the window procedure re-entrantly: a call the
//! handler makes (moving the window, showing a menu) can send messages to the same window
//! before it returns. Those events are queued and delivered when the outer call is done, so a
//! handler is never borrowed twice and never misses an event.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HGDIOBJ, HRGN, RGN_ERROR, RGN_OR, ScreenToClient,
    SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    ENDSESSION_CLOSEAPP, FindWindowExW, FindWindowW, GWL_EXSTYLE, GWLP_USERDATA, GetCursorPos,
    GetWindowLongPtrW, GetWindowRect, HSHELL_WINDOWACTIVATED, HSHELL_WINDOWCREATED,
    HSHELL_WINDOWDESTROYED, HSHELL_WINDOWREPLACED, HWND_TOPMOST, IDC_ARROW, IsWindowVisible,
    KillTimer, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassExW, RegisterWindowMessageW,
    SMTO_ABORTIFHUNG, SPI_SETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SendMessageTimeoutW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WA_CLICKACTIVE, WA_INACTIVE, WINDOW_EX_STYLE,
    WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DEVICECHANGE, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ENDSESSION, WM_HOTKEY, WM_INPUT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE,
    WM_NCDESTROY, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::appbar::AppBarNotice;
use crate::apps::WindowId;
use crate::bluetooth::{self, BluetoothNotice};
use crate::error::Context;
use crate::input::{self, KeyUse};
use crate::volume_keys::VolumeKey;
use crate::{Error, PointPx, RectPx, Result, brightness, close_keys, volume_keys};

/// Sent after TrackMouseEvent when the pointer leaves. Defined here because the `windows`
/// crate files it under common controls, a feature this crate does not otherwise need.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Posted by [`Waker::wake`].
const WM_WAKE: u32 = WM_APP;
/// HSHELL_REDRAW with HSHELL_HIGHBIT, which the `windows` crate does not name.
const HSHELL_FLASH: u32 = 0x8006;
/// The callback message appbar notifications arrive with (see `appbar`).
pub(crate) const WM_APPBAR: u32 = WM_APP + 1;
/// Posted by the taskbar watch when Explorer shows a taskbar window (see `taskbar`).
pub(crate) const WM_TASKBAR_SHOWN: u32 = WM_APP + 2;
/// Sent by the shell when the recycle bin changed (see `recycle_bin`).
pub(crate) const WM_RECYCLE_BIN: u32 = WM_APP + 3;
/// Sent by [`ask`]. Versions of a program ask each other, so the number stays.
const WM_ASKED: u32 = WM_APP + 4;
pub(crate) const WM_DRAGGED: u32 = WM_APP + 5;
/// Posted by a [`crate::fullscreen::FrontWatch`].
pub(crate) const WM_FRONT_RESIZED: u32 = WM_APP + 6;

/// Posted by a [`crate::minimizing::MinimizeWatch`].
pub(crate) const WM_MINIMIZED: u32 = WM_APP + 7;

/// Posted by [`Waker::key_used`].
const WM_KEY_USED: u32 = WM_APP + 8;

/// Posted by a [`crate::menus::MenuWatch`].
pub(crate) const WM_MENU_OPENED: u32 = WM_APP + 9;
/// Posted by a [`FlyoutWatch`](crate::flyout::FlyoutWatch).
pub(crate) const WM_FLYOUT_HIDDEN: u32 = WM_APP + 10;
/// Posted by a [`ShowWatch`](crate::opening::ShowWatch).
pub(crate) const WM_WINDOW_SHOWN: u32 = WM_APP + 11;

/// How long [`ask`] waits for an answer.
const ASK_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

/// What happened to a window, in the window's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The pointer moved over the window, in client pixels.
    PointerMove(PointPx),
    /// The pointer left the window.
    PointerLeave,
    ButtonDown(Button, PointPx),
    ButtonUp(Button, PointPx),
    /// The middle button was let go.
    MiddleClick(PointPx),
    /// The window's monitor changed its scale, or the window moved to another monitor.
    DpiChanged,
    /// Monitors were added, removed or changed resolution.
    DisplayChanged,
    /// The area left to windows by the taskbar and appbars changed.
    WorkAreaChanged,
    /// Explorer started or restarted: its taskbar windows are new.
    TaskbarCreated,
    /// Explorer showed one of its taskbar windows.
    TaskbarShown,
    /// The window a [`FrontWatch`](crate::fullscreen::FrontWatch) follows began or ceased to
    /// reach all edges of the monitor.
    FrontResized,
    /// A window was minimized; the [`MinimizeWatch`](crate::minimizing::MinimizeWatch) knows
    /// which.
    Minimized,
    /// A program showed a window; the [`ShowWatch`](crate::opening::ShowWatch) knows which.
    WindowShown,
    /// A program opened or closed a menu; the [`MenuWatch`](crate::menus::MenuWatch) knows which
    /// opened.
    MenuOpened,
    /// Windows showed its panel for the brightness keys, and a
    /// [`FlyoutWatch`](crate::flyout::FlyoutWatch) hid it.
    FlyoutHidden,
    /// The brightness of the PC's own screen in percent, while a
    /// [`BrightnessWatch`](crate::brightness::BrightnessWatch) is alive.
    Brightness(u8),
    /// A Bluetooth device connected or left, or an adapter did, while a
    /// [`ConnectionWatch`](crate::bluetooth::ConnectionWatch) is alive.
    Bluetooth(BluetoothNotice),
    /// A top-level window was created, destroyed, replaced or activated somewhere on the
    /// desktop, while an [`apps::WindowWatch`](crate::apps::WindowWatch) is alive.
    WindowsChanged,
    /// A window asks for attention: its taskbar button would flash. Comes with every blink,
    /// under the same condition.
    WindowFlashed(WindowId),
    /// A key went down or up in any program, while an
    /// [`input::KeyWatch`](crate::input::KeyWatch) or
    /// [`TakenKeys`](crate::taken_keys::TakenKeys) is alive.
    KeyboardUsed(KeyUse),
    AppBar(AppBarNotice),
    /// Another thread called [`Waker::wake`].
    Wake,
    /// The session is about to end; it can still be cancelled by another program.
    SessionEnding,
    /// The session end was decided: `ending` is false when it was cancelled.
    SessionEnd {
        ending: bool,
    },
    /// The user or the system asked the window to close (Alt+F4, Task Manager, an installer
    /// that replaces files in use).
    CloseRequested,
    /// A timer set with [`WindowRef::set_timer`] is due.
    Timer(usize),
    /// The system time, the time zone or the regional formats changed.
    ClockChanged,
    /// The battery's charge, the power source or battery saver changed, or the PC woke.
    PowerChanged,
    /// Something was put into the recycle bin or taken out.
    RecycleBinChanged,
    /// The window became the active window. `clicked` when a click on it did that;
    /// `previous` is the window that was in front, if known. After a click it is the one in
    /// front when the click began, and `None` when no window was: as while one of Windows'
    /// panels closes itself because of that click.
    Activated {
        clicked: bool,
        previous: Option<WindowId>,
    },
    /// The window stopped being the active window.
    Deactivated,
    /// A key was pressed while the window was active: the virtual-key code.
    Key(u16),
    /// A volume key was pressed while [`VolumeKeys`](crate::volume_keys::VolumeKeys) has them.
    VolumeKey(VolumeKey),
    /// The user typed a character while the window was active. Never a control character.
    Text(char),
    /// The wheel turned over the active window: 120 is one notch, more is down or right.
    /// Touchpads send many small turns.
    Wheel(i32),
    /// A process asked for something with [`ask`]: what, in the program's own numbers. Any
    /// program can send it.
    Asked(usize),
    /// Another program drags files over the window, while a
    /// [`drop_files::FileDrops`](crate::drop_files::FileDrops) is alive, which knows more.
    FilesDragged,
    /// The window lost the mouse capture it took with [`WindowRef::capture`], to another
    /// window or by [`WindowRef::release_capture`].
    CaptureLost,
}

/// Receives a window's events on the thread that created it.
pub trait Handler: 'static {
    fn event(&mut self, window: WindowRef, event: Event);
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The window class; one per kind of window in the process.
    pub class: &'static str,
    pub title: &'static str,
    /// Always above ordinary windows.
    pub topmost: bool,
    /// No taskbar button and not in Alt+Tab.
    pub tool: bool,
    /// Clicks do not activate the window or take focus from the window that has it.
    pub no_activate: bool,
    /// Content comes only from composition visuals; the window has no redirection surface.
    pub composited: bool,
    /// The pointer reaches the windows below. Only for a composited window.
    pub click_through: bool,
}

/// The part of a window that receives the pointer. Outside it the pointer reaches the windows
/// below, and composition content is clipped hard, pixel by pixel: a region that follows a
/// curved, antialiased shape cuts its soft edge into steps, so the region is kept a rectangle
/// that contains what is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitRegion<'a> {
    /// The whole window.
    Full,
    /// These rectangles, in client pixels; none at all lets every click through.
    Rects(&'a [RectPx]),
}

/// A window and the handler that owns its behaviour. Dropping it destroys the window.
#[derive(Debug)]
pub struct Window<H: Handler> {
    hwnd: HWND,
    state: Box<State<H>>,
}

struct State<H> {
    handler: RefCell<Option<H>>,
    pending: RefCell<VecDeque<Event>>,
    tracking_leave: Cell<bool>,
    /// The first half of a character that comes in two messages.
    high_surrogate: Cell<u16>,
    /// The window in front when the last click on this one began, before the click could
    /// make this one active.
    before_click: Cell<Option<WindowId>>,
    taskbar_created: u32,
    shell_hook: u32,
}

impl<H> std::fmt::Debug for State<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

impl<H: Handler> Window<H> {
    /// Creates the window hidden, then the handler with a reference to it.
    pub fn create(options: Options, handler: impl FnOnce(WindowRef) -> Result<H>) -> Result<Self> {
        // SAFETY: a null module name returns this executable's module; nothing is freed.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.context("find the module")?;
        let class = HSTRING::from(options.class);
        // SAFETY: loading a system cursor by its predefined id has no preconditions.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.context("load the arrow cursor")?;
        let class_info = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc::<H>),
            hInstance: instance.into(),
            hCursor: cursor,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        // SAFETY: `class_info` is fully initialized and `class` outlives the call; the class name
        // is copied by Windows.
        if unsafe { RegisterClassExW(&class_info) } == 0 {
            let error = windows::core::Error::from_thread();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(Error::new("register the window class", &error));
            }
        }

        // SAFETY: the string is a valid null-terminated constant.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        // SAFETY: as above. The name is the one RegisterShellHookWindow posts with.
        let shell_hook = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
        let state = Box::new(State {
            handler: RefCell::new(None),
            pending: RefCell::new(VecDeque::new()),
            tracking_leave: Cell::new(false),
            high_surrogate: Cell::new(0),
            before_click: Cell::new(None),
            taskbar_created,
            shell_hook,
        });

        let mut ex_style = WINDOW_EX_STYLE::default();
        for (on, style) in [
            (options.topmost, WS_EX_TOPMOST),
            (options.tool, WS_EX_TOOLWINDOW),
            (options.no_activate, WS_EX_NOACTIVATE),
            (options.composited, WS_EX_NOREDIRECTIONBITMAP),
            // Only a layered window lets clicks through to other programs.
            (options.click_through, WS_EX_TRANSPARENT | WS_EX_LAYERED),
        ] {
            if on {
                ex_style |= style;
            }
        }
        let title = HSTRING::from(options.title);
        // SAFETY: the class is registered above; the state pointer stays valid for the window's
        // whole life because the box is owned by the returned `Window`, which destroys the window
        // before dropping the box. `window_proc` reads it from WM_NCCREATE on.
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                &class,
                &title,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                Some(std::ptr::from_ref::<State<H>>(&state).cast()),
            )
        }
        .context("create the window")?;

        let window = Self { hwnd, state };
        let handler = handler(window.as_ref())?;
        *window.state.handler.borrow_mut() = Some(handler);
        Ok(window)
    }

    #[must_use]
    pub fn as_ref(&self) -> WindowRef {
        WindowRef {
            hwnd: self.hwnd,
            _not_send: PhantomData,
        }
    }

    /// Runs `f` with the handler, then delivers the events it caused. `None` if the handler is
    /// in use, which only happens when called from inside one of its own events.
    pub fn with<R>(&self, f: impl FnOnce(&mut H, WindowRef) -> R) -> Option<R> {
        let mut guard = self.state.handler.try_borrow_mut().ok()?;
        let handler = guard.as_mut()?;
        let result = f(handler, self.as_ref());
        drain(&self.state, handler, self.as_ref());
        Some(result)
    }
}

impl<H: Handler> Drop for Window<H> {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once. Messages sent
        // while it is destroyed still find `state`, which is dropped only after this returns.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Delivers queued events to `handler` until the queue is empty.
fn drain<H: Handler>(state: &State<H>, handler: &mut H, window: WindowRef) {
    loop {
        let next = state.pending.borrow_mut().pop_front();
        match next {
            Some(event) => handler.event(window, event),
            None => break,
        }
    }
}

fn deliver<H: Handler>(state: &State<H>, window: WindowRef, event: Event) {
    state.pending.borrow_mut().push_back(event);
    // Busy means this is a nested call: the outer delivery drains the queue when it returns.
    let Ok(mut guard) = state.handler.try_borrow_mut() else {
        return;
    };
    match guard.as_mut() {
        Some(handler) => drain(state, handler, window),
        // Before the handler exists (during creation) there is nobody to tell.
        None => state.pending.borrow_mut().clear(),
    }
}

/// A window this thread created, for the calls a handler makes on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRef {
    hwnd: HWND,
    /// Window calls belong to the thread that created the window; [`Waker`] is the part that
    /// may cross threads.
    _not_send: PhantomData<*const ()>,
}

impl WindowRef {
    pub(crate) fn hwnd(self) -> HWND {
        self.hwnd
    }

    /// The window's id, for the calls that take any program's window.
    #[must_use]
    pub fn id(self) -> Option<WindowId> {
        WindowId::of(self.hwnd)
    }

    /// Shows the window without activating it, or hides it.
    pub fn set_visible(self, visible: bool) {
        let command = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
        // SAFETY: `hwnd` is a live window of this thread. The return value is the previous
        // visibility, not an error.
        let _ = unsafe { ShowWindow(self.hwnd, command) };
    }

    /// Moves and sizes the window, in screen pixels, keeping it topmost.
    pub fn set_bounds(self, bounds: RectPx) -> Result<()> {
        // SAFETY: `hwnd` is a live window of this thread; the flags do not activate it.
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
        .context("move the window")
    }

    /// Puts the window right behind `other`, without moving or activating it.
    pub fn place_behind(self, other: WindowRef) -> Result<()> {
        // SAFETY: both are live windows of this thread; the flags keep place, size and focus.
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(other.hwnd),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
        .context("order the windows")
    }

    /// Limits the part of the window that receives the pointer and shows content.
    pub fn set_hit_region(self, region: HitRegion<'_>) -> Result<()> {
        let rgn = match region {
            HitRegion::Full => None,
            HitRegion::Rects(rects) => Some(region_of(rects)?),
        };
        // SAFETY: on success Windows owns `rgn` and frees it; on failure it stays ours and is
        // deleted below.
        if unsafe { SetWindowRgn(self.hwnd, rgn, true) } == 0 {
            let error = Error::last("set the window region");
            if let Some(rgn) = rgn {
                // SAFETY: the region was created above and not taken by Windows.
                let _ = unsafe { DeleteObject(HGDIOBJ(rgn.0)) };
            }
            return Err(error);
        }
        Ok(())
    }

    /// Delivers [`Event::Timer`] with `id` after `after`, and again every `after` until it is
    /// set anew or killed. Setting an id that is set replaces it.
    pub fn set_timer(self, id: usize, after: Duration) {
        let millis = u32::try_from(after.as_millis()).unwrap_or(u32::MAX).max(1);
        // SAFETY: `hwnd` is a live window of this thread; no callback, so WM_TIMER is posted.
        unsafe { SetTimer(Some(self.hwnd), id, millis, None) };
    }

    pub fn kill_timer(self, id: usize) {
        // SAFETY: as above; an id that is not set fails harmlessly.
        let _ = unsafe { KillTimer(Some(self.hwnd), id) };
    }

    /// Whether a click makes the window the active one. A window made with
    /// `no_activate` starts without; a part of it that opens like a menu turns it on while
    /// the pointer is over that part, so the click that opens it also activates it.
    pub fn set_activatable(self, activatable: bool) {
        // SAFETY: a plain read of a live window's style.
        let style = unsafe { GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) };
        let no_activate = WS_EX_NOACTIVATE.0 as isize;
        let changed = if activatable {
            style & !no_activate
        } else {
            style | no_activate
        };
        if changed != style {
            // SAFETY: as above; only the no-activate bit changes.
            unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, changed) };
        }
    }

    /// Lets the pointer through to the windows below, or takes it. As [`Options::click_through`],
    /// only for a composited window.
    pub fn set_click_through(self, through: bool) {
        // SAFETY: a plain read of a live window's style.
        let style = unsafe { GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) };
        let bits = (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
        let changed = if through { style | bits } else { style & !bits };
        if changed != style {
            // SAFETY: as above; only these two bits change.
            unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, changed) };
        }
    }

    /// Makes the window the active one, so it gets keys and hears [`Event::Deactivated`] when
    /// the user turns to another window. Windows allows it only in answer to the user's input
    /// to this process; false when it was refused.
    pub fn activate(self) -> bool {
        // SAFETY: a plain call on a live window of this thread.
        unsafe { SetForegroundWindow(self.hwnd) }.as_bool()
    }

    /// Sends the pointer's moves and button releases to this window wherever the pointer
    /// is, until [`WindowRef::release_capture`] or another window takes it.
    pub fn capture(self) {
        // SAFETY: a plain call on a live window of this thread.
        unsafe { SetCapture(self.hwnd) };
    }

    pub fn release_capture(self) {
        // SAFETY: a plain call; releasing without a capture does nothing.
        let _ = unsafe { ReleaseCapture() };
    }

    /// The window's DPI: 96 at 100% scale.
    #[must_use]
    pub fn dpi(self) -> u32 {
        // SAFETY: `hwnd` is a live window; 0 is returned for an invalid one.
        match unsafe { GetDpiForWindow(self.hwnd) } {
            0 => 96,
            dpi => dpi,
        }
    }

    /// The pointer's position in client pixels, if Windows can say.
    #[must_use]
    pub fn cursor(self) -> Option<PointPx> {
        let mut point = POINT::default();
        // SAFETY: `point` is a valid out pointer for both calls.
        unsafe { GetCursorPos(&mut point) }.ok()?;
        // SAFETY: as above.
        unsafe { ScreenToClient(self.hwnd, &mut point) }
            .as_bool()
            .then(|| point.into())
    }

    /// A handle other threads can use to wake this window with [`Event::Wake`].
    #[must_use]
    pub fn waker(self) -> Waker {
        Waker(self.hwnd.0 as isize)
    }
}

/// Wakes a window from any thread.
#[derive(Debug, Clone)]
pub struct Waker(isize);

impl Waker {
    /// Wakes nothing.
    #[cfg(test)]
    pub(crate) fn idle() -> Self {
        Self(0)
    }

    /// Posts [`Event::Wake`] to the window. False if the window is gone.
    pub fn wake(&self) -> bool {
        // SAFETY: PostMessageW accepts any window handle from any thread and fails cleanly for
        // one that no longer exists.
        unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0)) }.is_ok()
    }

    /// Posts [`Event::KeyboardUsed`] to the window.
    pub(crate) fn key_used(&self, key: KeyUse) {
        let window = HWND(self.0 as *mut _);
        // SAFETY: as in `wake`.
        let _ = unsafe { PostMessageW(Some(window), WM_KEY_USED, WPARAM(key as usize), LPARAM(0)) };
    }
}

fn point_from(lparam: LPARAM) -> PointPx {
    // The low and high words are signed client coordinates (negative on multi-monitor setups).
    PointPx {
        x: i32::from(lparam.0 as u16 as i16),
        y: i32::from((lparam.0 >> 16) as u16 as i16),
    }
}

unsafe extern "system" fn window_proc<H: Handler>(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: for WM_NCCREATE `lparam` points to the CREATESTRUCTW of this window, whose
        // `lpCreateParams` is the state pointer passed to CreateWindowExW.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        // SAFETY: `hwnd` is the window being created; the pointer is stored for later messages.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    // SAFETY: a plain read of this window's user data.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State<H>;
    // SAFETY: the user data is null or the state pointer set above, which outlives the window
    // (see `Window::create`) and is cleared on WM_NCDESTROY.
    let state = unsafe { pointer.as_ref() };
    let Some(state) = state else {
        // SAFETY: forwarding the unchanged arguments of this message.
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    let window = WindowRef {
        hwnd,
        _not_send: PhantomData,
    };

    let event = match message {
        WM_MOUSEMOVE => {
            if !state.tracking_leave.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` is initialized for this window. If it fails the window misses
                // one leave, and the next move asks again.
                if unsafe { TrackMouseEvent(&mut track) }.is_err() {
                    state.tracking_leave.set(false);
                }
            }
            Some(Event::PointerMove(point_from(lparam)))
        }
        WM_MOUSELEAVE => {
            state.tracking_leave.set(false);
            Some(Event::PointerLeave)
        }
        WM_LBUTTONDOWN => Some(Event::ButtonDown(Button::Left, point_from(lparam))),
        WM_LBUTTONUP => Some(Event::ButtonUp(Button::Left, point_from(lparam))),
        WM_RBUTTONDOWN => Some(Event::ButtonDown(Button::Right, point_from(lparam))),
        WM_RBUTTONUP => Some(Event::ButtonUp(Button::Right, point_from(lparam))),
        WM_MBUTTONUP => Some(Event::MiddleClick(point_from(lparam))),
        WM_MOUSEACTIVATE => {
            state.before_click.set(crate::apps::foreground());
            // The style is read each time: `WindowRef::set_activatable` changes it.
            if !activatable(hwnd) {
                return LRESULT(MA_NOACTIVATE as isize);
            }
            None
        }
        WM_DPICHANGED => {
            // The handler places the window itself, so the suggested rectangle is not applied.
            deliver(state, window, Event::DpiChanged);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => Some(Event::DisplayChanged),
        WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => Some(Event::WorkAreaChanged),
        // SAFETY: for WM_SETTINGCHANGE `lparam` is null or a NUL-terminated section name.
        WM_SETTINGCHANGE if unsafe { names_section(lparam, "intl") } => Some(Event::ClockChanged),
        WM_TIMECHANGE => Some(Event::ClockChanged),
        // SAFETY: the message is from Windows, which passes such a structure with a setting.
        WM_POWERBROADCAST => match unsafe { brightness::told(wparam, lparam) } {
            Some(percent) => Some(Event::Brightness(percent)),
            None => Some(Event::PowerChanged),
        },
        WM_TIMER => Some(Event::Timer(wparam.0)),
        WM_ACTIVATE => {
            // Windows leaves the other window out when it belongs to another process, as
            // Windows' own panels do.
            let named = WindowId::of(HWND(lparam.0 as *mut _));
            let state_code = wparam.0 & 0xffff;
            let before_click = state.before_click.take();
            if state_code == WA_INACTIVE as usize {
                Some(Event::Deactivated)
            } else if state_code == WA_CLICKACTIVE as usize {
                Some(Event::Activated {
                    clicked: true,
                    previous: named.or(before_click),
                })
            } else {
                Some(Event::Activated {
                    clicked: false,
                    previous: named,
                })
            }
        }
        WM_HOTKEY if close_keys::pressed(wparam) => Some(Event::CloseRequested),
        WM_HOTKEY => volume_keys::pressed(wparam).map(Event::VolumeKey),
        WM_KEYDOWN => Some(Event::Key(wparam.0 as u16)),
        // DefWindowProc below frees what `lparam` leads to.
        WM_INPUT => input::key_use(lparam).map(Event::KeyboardUsed),
        WM_CHAR => typed(&state.high_surrogate, wparam.0 as u16).map(Event::Text),
        // The turn is the high word, signed; up is positive for one wheel, right for the other.
        WM_MOUSEWHEEL => Some(Event::Wheel(-i32::from((wparam.0 >> 16) as u16 as i16))),
        WM_MOUSEHWHEEL => Some(Event::Wheel(i32::from((wparam.0 >> 16) as u16 as i16))),
        WM_CAPTURECHANGED => Some(Event::CaptureLost),
        WM_APPBAR => AppBarNotice::from_message(wparam, lparam).map(Event::AppBar),
        WM_TASKBAR_SHOWN => Some(Event::TaskbarShown),
        WM_FRONT_RESIZED => Some(Event::FrontResized),
        WM_MINIMIZED => Some(Event::Minimized),
        // SAFETY: the message is from Windows, which passes null or such a structure.
        WM_DEVICECHANGE => unsafe { bluetooth::notice(wparam, lparam) }.map(Event::Bluetooth),
        WM_MENU_OPENED => Some(Event::MenuOpened),
        WM_WINDOW_SHOWN => Some(Event::WindowShown),
        WM_FLYOUT_HIDDEN => Some(Event::FlyoutHidden),
        WM_RECYCLE_BIN => Some(Event::RecycleBinChanged),
        WM_WAKE => Some(Event::Wake),
        WM_KEY_USED => KeyUse::ALL.get(wparam.0).copied().map(Event::KeyboardUsed),
        WM_DRAGGED => Some(Event::FilesDragged),
        WM_ASKED => {
            deliver(state, window, Event::Asked(wparam.0));
            return LRESULT(1);
        }
        WM_QUERYENDSESSION => {
            deliver(state, window, Event::SessionEnding);
            return LRESULT(1);
        }
        // An installer asks for the files in use; the session goes on.
        WM_ENDSESSION if wparam.0 != 0 && lparam.0 as u32 & ENDSESSION_CLOSEAPP != 0 => {
            Some(Event::CloseRequested)
        }
        WM_ENDSESSION => Some(Event::SessionEnd {
            ending: wparam.0 != 0,
        }),
        WM_CLOSE => {
            deliver(state, window, Event::CloseRequested);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            // SAFETY: the window is going away; later messages must not find the state.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            None
        }
        _ if message == state.taskbar_created && message != 0 => Some(Event::TaskbarCreated),
        _ if message == state.shell_hook && message != 0 => {
            let code = wparam.0 as u32;
            if code == HSHELL_FLASH {
                WindowId::of(HWND(lparam.0 as *mut _)).map(Event::WindowFlashed)
            } else {
                changes_windows(code).then_some(Event::WindowsChanged)
            }
        }
        _ => None,
    };
    if let Some(event) = event {
        deliver(state, window, event);
    }
    // SAFETY: forwarding the unchanged arguments of this message.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The character `unit` completes; `high` holds the first half of one between messages.
fn typed(high: &Cell<u16>, unit: u16) -> Option<char> {
    let first = high.take();
    if (0xD800..0xDC00).contains(&unit) {
        high.set(unit);
        return None;
    }
    let units = [first, unit];
    let units = if (0xDC00..0xE000).contains(&unit) {
        &units[..]
    } else {
        &units[1..]
    };
    char::decode_utf16(units.iter().copied())
        .next()?
        .ok()
        .filter(|c| !c.is_control())
}

/// The screen rectangle of a visible top-level window of `class`, if one exists. For tools
/// that watch a window from outside.
#[must_use]
pub fn find_visible(class: &str) -> Option<RectPx> {
    // SAFETY: the class string outlives the call; no window name is matched.
    let hwnd = unsafe { FindWindowW(&HSTRING::from(class), PCWSTR::null()) }.ok()?;
    // SAFETY: a plain query on a window just found.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(rect.into())
}

/// Asks the top-level window of `class` to close, as the user closing it would. `false` if no
/// such window exists.
pub fn request_close(class: &str) -> bool {
    // SAFETY: the class string outlives the call; no window name is matched.
    let Ok(hwnd) = (unsafe { FindWindowW(&HSTRING::from(class), PCWSTR::null()) }) else {
        return false;
    };
    // SAFETY: posting a message without pointers to a window just found; one that has gone
    // since makes the call fail.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Has the top-level window of `class` handle [`Event::Asked`] with `what`, and waits until it
/// has. `asking`, a window of the same class perhaps, is not asked. `false` if there is no such
/// window or it does not answer.
pub fn ask(class: &str, what: usize, asking: Option<WindowRef>) -> bool {
    let class = HSTRING::from(class);
    // SAFETY: the class string outlives the call; no window name is matched.
    let find = |after| unsafe { FindWindowExW(None, after, &class, PCWSTR::null()) }.ok();
    let Some(found) = find(None).and_then(|first| {
        if asking.is_some_and(|asking| asking.hwnd == first) {
            find(Some(first))
        } else {
            Some(first)
        }
    }) else {
        return false;
    };
    let mut answer = 0;
    // SAFETY: a message without pointers to a window just found; the wait is bounded and
    // `answer` is a valid out pointer.
    let sent = unsafe {
        SendMessageTimeoutW(
            found,
            WM_ASKED,
            WPARAM(what),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            ASK_TIMEOUT.as_millis() as u32,
            Some(&mut answer),
        )
    };
    sent.0 != 0 && answer == 1
}

/// The pointer's position on the screen.
#[must_use]
pub fn pointer() -> Option<PointPx> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(point.into())
}

/// Whether a shell hook code can change which windows the taskbar shows. Title and icon
/// redraws, which come many times a second from some apps, cannot.
fn changes_windows(code: u32) -> bool {
    // HSHELL_WINDOWACTIVATED with HSHELL_HIGHBIT: a full-screen app was activated.
    const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;
    matches!(
        code,
        HSHELL_WINDOWCREATED
            | HSHELL_WINDOWDESTROYED
            | HSHELL_WINDOWREPLACED
            | HSHELL_WINDOWACTIVATED
            | HSHELL_RUDEAPPACTIVATED
    )
}

/// A region of the union of `rects`, owned by the caller until handed to Windows.
fn region_of(rects: &[RectPx]) -> Result<HRGN> {
    let rect_region = |r: &RectPx| {
        // SAFETY: plain values; a null result is checked by the callers.
        let rgn = unsafe { CreateRectRgn(r.left, r.top, r.right, r.bottom) };
        if rgn.is_invalid() {
            Err(Error::last("create the window region"))
        } else {
            Ok(rgn)
        }
    };
    let empty = RectPx {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let total = rect_region(rects.first().unwrap_or(&empty))?;
    for rect in rects.iter().skip(1) {
        let part = match rect_region(rect) {
            Ok(part) => part,
            Err(error) => {
                // SAFETY: created above and not handed to Windows.
                let _ = unsafe { DeleteObject(HGDIOBJ(total.0)) };
                return Err(error);
            }
        };
        // SAFETY: both regions are live; the union is written into `total`.
        let combined = unsafe { CombineRgn(Some(total), Some(total), Some(part), RGN_OR) };
        // SAFETY: `part` was created above and is no longer needed.
        let _ = unsafe { DeleteObject(HGDIOBJ(part.0)) };
        if combined == RGN_ERROR {
            // SAFETY: as above.
            let _ = unsafe { DeleteObject(HGDIOBJ(total.0)) };
            return Err(Error::last("create the window region"));
        }
    }
    Ok(total)
}

/// Whether a WM_SETTINGCHANGE `lparam` names `section`.
///
/// # Safety
///
/// `lparam` must be null or point to a NUL-terminated UTF-16 string.
unsafe fn names_section(lparam: LPARAM, section: &str) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: the caller guarantees a terminated string.
    let name = unsafe { PCWSTR(lparam.0 as *const u16).to_string() };
    name.is_ok_and(|name| name.eq_ignore_ascii_case(section))
}

fn activatable(hwnd: HWND) -> bool {
    // SAFETY: a plain read of the style of the window whose procedure is running.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    style & WS_EX_NOACTIVATE.0 as isize == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_come_whole_and_without_controls() {
        let high = Cell::new(0);
        assert_eq!(typed(&high, u16::from(b'a')), Some('a'));
        assert_eq!(typed(&high, 0x0416), Some('Ж'));
        assert_eq!(typed(&high, 0x08), None);
        // One character in two messages.
        assert_eq!(typed(&high, 0xD83D), None);
        assert_eq!(typed(&high, 0xDE00), Some('\u{1F600}'));
        // A half without the other is dropped, and does not spoil the next character.
        assert_eq!(typed(&high, 0xDE00), None);
        assert_eq!(typed(&high, 0xD83D), None);
        assert_eq!(typed(&high, u16::from(b'b')), Some('b'));
    }
}
