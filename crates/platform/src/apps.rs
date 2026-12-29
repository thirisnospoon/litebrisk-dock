//! Apps with windows on the desktop, as the taskbar sees them (ADR 0005).

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    DeregisterShellHookWindow, EnumWindows, FindWindowW, GW_OWNER, GWL_EXSTYLE, GetClassNameW,
    GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, RegisterShellHookWindow,
    SC_CLOSE, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow, ShowWindowAsync, WM_SYSCOMMAND,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

use crate::error::Context;
use crate::geometry::RectPx;
use crate::handle::OwnedHandle;
use crate::opening::Moment;
use crate::shell::take_co_string;
use crate::window::WindowRef;
use crate::{Error, Result};

/// The most windows listed; far past any real desktop.
const MAX_WINDOWS: usize = 1024;
/// Explorer's desktop windows, visible and unowned but never on the taskbar.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];
/// The AppUserModelID Explorer gives its folder windows. It sets it for its whole process,
/// which other programs cannot read, so it is supplied here for windows of Explorer that do
/// not carry an id of their own.
const EXPLORER_APP_ID: &str = "Microsoft.Windows.Explorer";

/// A top-level window, by handle. Only compared and passed back to this module; a window that
/// has closed since makes the calls that take it do nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(isize);

impl WindowId {
    pub(crate) fn of(hwnd: HWND) -> Option<Self> {
        (!hwnd.is_invalid()).then_some(Self(hwnd.0 as isize))
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

/// A window the taskbar would show, and what names its app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppWindow {
    pub id: WindowId,
    /// The window's AppUserModelID, when its app sets one.
    pub app_id: Option<String>,
    /// The full path of the window's executable; `None` when its process cannot be opened.
    pub exe: Option<String>,
    /// On a virtual desktop other than the one shown.
    pub elsewhere: bool,
}

/// The windows the taskbar would show, front to back, without this process's own, and those
/// it would show on the other virtual desktops. Needs COM on this thread for the latter.
#[must_use]
pub fn app_windows() -> Vec<AppWindow> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    let explorer = system_explorer();
    let desktops = Desktops::new();
    handles
        .into_iter()
        .filter_map(|hwnd| {
            let elsewhere = cloaked(hwnd);
            if !has_button(hwnd) || (elsewhere && !desktops.is_elsewhere(hwnd)) {
                return None;
            }
            describe(hwnd, explorer.as_deref(), elsewhere)
        })
        .collect()
}

/// Whose window it is; `None` for this process's own and when nothing names its app.
fn describe(hwnd: HWND, explorer: Option<&str>, elsewhere: bool) -> Option<AppWindow> {
    if is_own(hwnd) {
        return None;
    }
    let process = Process::of(hwnd);
    let exe = process.as_ref().and_then(Process::image_path);
    let is_explorer = exe
        .as_deref()
        .zip(explorer)
        .is_some_and(|(exe, explorer)| exe.eq_ignore_ascii_case(explorer));
    let app_id = window_app_id(hwnd)
        .or_else(|| process.as_ref().and_then(Process::app_id))
        .or_else(|| is_explorer.then(|| EXPLORER_APP_ID.to_owned()));
    (app_id.is_some() || exe.is_some()).then_some(AppWindow {
        id: WindowId(hwnd.0 as isize),
        app_id,
        exe,
        elsewhere,
    })
}

/// Whose window `window` is, and when the program was started, as far as Windows says.
#[must_use]
pub fn owner(window: WindowId) -> Option<(AppWindow, Option<Moment>)> {
    let hwnd = window.hwnd();
    let started = Process::of(hwnd).and_then(|process| process.started());
    Some((
        describe(hwnd, system_explorer().as_deref(), cloaked(hwnd))?,
        started,
    ))
}

/// The window in front, if it is another program's.
#[must_use]
pub fn foreground() -> Option<WindowId> {
    // SAFETY: no arguments.
    WindowId::of(unsafe { GetForegroundWindow() })
}

/// Whether `window` is a program's window or the desktop: something the user turned to, not
/// one of Windows' own panels.
#[must_use]
pub fn is_user_window(window: WindowId) -> bool {
    let hwnd = window.hwnd();
    shows_on_taskbar(hwnd) || is_desktop(hwnd)
}

/// Brings the shown top-level window of `class` to the front. True once it is in front;
/// false while no such window shows or the foreground cannot be set. Works only while this
/// process may set the foreground window, as it may while one of its windows is active.
pub fn bring_forward_shown(class: &str) -> bool {
    // SAFETY: the class string outlives the call; no window name is matched.
    let Ok(hwnd) = (unsafe { FindWindowW(&HSTRING::from(class), PCWSTR::null()) }) else {
        return false;
    };
    // SAFETY: a plain query on a window just found; a window that has gone reads as hidden.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || cloaked(hwnd) {
        return false;
    }
    // SAFETY: plain calls on a window handle; on a window that has gone they fail harmlessly.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    front == hwnd
}

/// Whether `window` is on the virtual desktop shown now.
#[must_use]
pub fn is_here(window: WindowId) -> bool {
    !cloaked(window.hwnd())
}

#[must_use]
pub fn is_minimized(window: WindowId) -> bool {
    // SAFETY: a plain query on a window handle.
    unsafe { IsIconic(window.hwnd()) }.as_bool()
}

/// Where `window` is seen, in screen pixels: without the invisible borders it is resized by.
#[must_use]
pub fn bounds(window: WindowId) -> Option<RectPx> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable and of the size this attribute returns; a window that has gone
    // makes the call fail.
    unsafe {
        DwmGetWindowAttribute(
            window.hwnd(),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    Some(rect.into())
}

/// A window in front of another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Above {
    pub window: WindowId,
    pub bounds: RectPx,
    /// It stays in front of windows that are not topmost themselves.
    pub topmost: bool,
}

/// The windows of other programs seen in front of `window` that reach into `place`, the front
/// one first. Those that let clicks through are left out: they are layers over the whole screen.
#[must_use]
pub fn above(window: WindowId, place: RectPx) -> Vec<Above> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    handles
        .into_iter()
        .take_while(|&hwnd| hwnd != window.hwnd())
        .filter_map(|hwnd| {
            // SAFETY: plain queries on a window handle, here and below; a window that has gone
            // is not visible.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() || is_own(hwnd) || cloaked(hwnd) {
                return None;
            }
            // SAFETY: as above.
            let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            let id = WindowId::of(hwnd)?;
            if ex_style & WS_EX_TRANSPARENT.0 != 0 || is_minimized(id) || is_desktop(hwnd) {
                return None;
            }
            let bounds = bounds(id)?;
            let reaches = bounds.left < place.right
                && bounds.right > place.left
                && bounds.top < place.bottom
                && bounds.bottom > place.top;
            reaches.then_some(Above {
                window: id,
                bounds,
                topmost: ex_style & WS_EX_TOPMOST.0 != 0,
            })
        })
        .collect()
}

/// Gives the focus to the desktop, as when its last window closes. Left to itself Windows
/// passes the focus of a window that goes away to the next one in the stack, even on another
/// virtual desktop, and switches there.
pub fn focus_desktop() {
    // SAFETY: no arguments.
    let desktop = unsafe { GetShellWindow() };
    // SAFETY: a plain call; without a shell the handle is null and nothing happens.
    let _ = unsafe { SetForegroundWindow(desktop) };
}

/// Brings `window` to the front, restoring it if it is minimized. Works only while this
/// process may set the foreground window, as it may right after the user clicked it.
pub fn activate(window: WindowId) {
    let hwnd = window.hwnd();
    // SAFETY: plain calls on a window handle; on a window that has gone they fail harmlessly.
    // The asynchronous show does not wait for the window's thread, which may be hung.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        // SAFETY: as above.
        let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
    }
    // SAFETY: as above.
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

/// The title of `window`, as Windows keeps it: its program is not asked, so a hung one does
/// not hold the caller up.
#[must_use]
pub fn title(window: WindowId) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the slice is the buffer the call fills; a window that has gone has no title.
    let len = unsafe { GetWindowTextW(window.hwnd(), &mut buffer) };
    let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// Asks `window` to close, as its own close button does: its program may ask the user first, or
/// stay open. Fails for a window of an elevated program while this one is not.
pub fn request_close(window: WindowId) -> Result<()> {
    // SAFETY: posts to a window handle; on a window that has gone it fails.
    unsafe {
        PostMessageW(
            Some(window.hwnd()),
            WM_SYSCOMMAND,
            WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        )
    }
    .context("close a window")
}

/// Minimizes `window` without waiting for its thread.
pub fn minimize(window: WindowId) {
    // SAFETY: a plain call on a window handle; on a window that has gone it fails harmlessly.
    let _ = unsafe { ShowWindowAsync(window.hwnd(), SW_MINIMIZE) };
}

/// The windows a process shows now, of every kind.
pub(crate) fn shown_by(process: u32) -> Vec<WindowId> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    handles
        .into_iter()
        .filter(|&hwnd| {
            let mut owner = 0;
            // SAFETY: `owner` is a valid out pointer; a window that has gone leaves it.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
            // SAFETY: a plain query on a window handle.
            owner == process && unsafe { IsWindowVisible(hwnd) }.as_bool() && !cloaked(hwnd)
        })
        .filter_map(WindowId::of)
        .collect()
}

/// Adds each window `EnumWindows` finds to the `Vec<HWND>` its parameter points to.
pub(crate) unsafe extern "system" fn collect(hwnd: HWND, handles: LPARAM) -> BOOL {
    // SAFETY: `handles` is the pointer the caller passed, valid for the whole enumeration,
    // and nothing else touches the vector meanwhile.
    let handles = unsafe { &mut *(handles.0 as *mut Vec<HWND>) };
    handles.push(hwnd);
    BOOL::from(handles.len() < MAX_WINDOWS)
}

/// The taskbar's rules for which windows get a button (ADR 0005, "Which windows count").
pub(crate) fn shows_on_taskbar(hwnd: HWND) -> bool {
    has_button(hwnd) && !cloaked(hwnd)
}

/// The same rules without asking whether the window is on the virtual desktop shown.
fn has_button(hwnd: HWND) -> bool {
    // SAFETY: plain queries on a window handle; they read the window's own data without
    // sending it messages, and return defaults for a window that has gone.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    if !visible || is_desktop(hwnd) {
        return false;
    }
    // SAFETY: as above.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_APPWINDOW.0 != 0 {
        return true;
    }
    // SAFETY: as above.
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
    owner.is_err() && ex_style & WS_EX_TOOLWINDOW.0 == 0 && ex_style & WS_EX_NOACTIVATE.0 == 0
}

/// Which virtual desktop a window is on. Without the shell's object no window is elsewhere.
struct Desktops(Option<IVirtualDesktopManager>);

impl Desktops {
    fn new() -> Self {
        // SAFETY: a documented in-process class with this interface; fails without COM.
        Self(unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER) }.ok())
    }

    /// Store apps keep windows hidden like those of other desktops while suspended; they are
    /// on this one.
    fn is_elsewhere(&self, hwnd: HWND) -> bool {
        self.0.as_ref().is_some_and(|manager| {
            // SAFETY: a live interface and a plain handle; a window that has gone fails.
            unsafe { manager.IsWindowOnCurrentVirtualDesktop(hwnd) }.is_ok_and(|on| !on.as_bool())
        })
    }
}

pub(crate) fn cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a writable u32, the size DWMWA_CLOAKED returns.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

/// Whether `hwnd` belongs to this process.
pub(crate) fn is_own(hwnd: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: a valid out pointer; a window that has gone leaves it 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == std::process::id()
}

pub(crate) fn is_desktop(hwnd: HWND) -> bool {
    DESKTOP_CLASSES.contains(&class_name(hwnd).as_str())
}

/// The beginning of the name of a window's class, 31 units at most; empty for a window that has
/// gone.
pub(crate) fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 32];
    // SAFETY: the buffer and its length match; the class name is the window's own data.
    let len = unsafe { GetClassNameW(hwnd, &mut class) };
    String::from_utf16_lossy(&class[..usize::try_from(len).unwrap_or(0)])
}

/// The AppUserModelID set on the window itself, as browsers do for their web apps.
fn window_app_id(hwnd: HWND) -> Option<String> {
    // SAFETY: reads the window's property store, which the window's process wrote as window
    // properties; no message is sent to the window.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    // SAFETY: a known key; the value is owned by the returned PROPVARIANT.
    let value = unsafe { store.GetValue(&PKEY_AppUserModel_ID) }.ok()?;
    // SAFETY: `value` is a valid PROPVARIANT; an empty or non-string value is an error.
    let text = unsafe { PropVariantToStringAlloc(&value) }.ok()?;
    let id = take_co_string(text);
    (!id.is_empty()).then_some(id)
}

/// The path of Windows' own `explorer.exe`.
fn system_explorer() -> Option<String> {
    let mut buffer = [0u16; 260];
    // SAFETY: the slice is the buffer the call fills; the length written is returned.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    let folder = buffer.get(..len).filter(|f| !f.is_empty())?;
    Some(format!(
        r"{}\explorer.exe",
        String::from_utf16_lossy(folder)
    ))
}

/// Tells a window when top-level windows are created, destroyed or activated, as
/// [`Event::WindowsChanged`](crate::window::Event::WindowsChanged). Stops when dropped.
#[derive(Debug)]
pub struct WindowWatch(HWND);

impl WindowWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        let hwnd = window.hwnd();
        // SAFETY: a live window of this thread; undone in `drop`.
        if unsafe { RegisterShellHookWindow(hwnd) }.as_bool() {
            Ok(Self(hwnd))
        } else {
            Err(Error::last("watch for windows"))
        }
    }
}

impl Drop for WindowWatch {
    fn drop(&mut self) {
        // SAFETY: the window registered in `new`; a window that is already gone fails quietly.
        let _ = unsafe { DeregisterShellHookWindow(self.0) };
    }
}

/// Another process, opened only to read what names it.
pub(crate) struct Process(OwnedHandle);

impl Process {
    pub(crate) fn open(pid: u32) -> Option<Self> {
        // SAFETY: opens a query handle, owned below and closed on drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        // SAFETY: a new handle that nothing else closes.
        Some(Self(unsafe { OwnedHandle::new(handle) }))
    }

    /// The process of a window; `None` when it cannot be asked.
    pub(crate) fn of(hwnd: HWND) -> Option<Self> {
        let mut pid = 0;
        // SAFETY: a valid out pointer; a window that has gone leaves 0.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (pid != 0).then(|| Self::open(pid)).flatten()
    }

    pub(crate) fn started(&self) -> Option<Moment> {
        let mut times = [FILETIME::default(); 4];
        let [started, ended, kernel, user] = &mut times;
        // SAFETY: a live handle and four valid out pointers.
        unsafe { GetProcessTimes(self.0.raw(), started, ended, kernel, user) }.ok()?;
        Some(Moment::from_file_time(*started))
    }

    pub(crate) fn image_path(&self) -> Option<String> {
        let mut buffer = vec![0u16; 32 * 1024];
        let mut len = buffer.len() as u32;
        // SAFETY: the buffer and its length match; `len` receives the characters written.
        unsafe {
            QueryFullProcessImageNameW(
                self.0.raw(),
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        }
        .ok()?;
        buffer.truncate(len as usize);
        Some(String::from_utf16_lossy(&buffer))
    }

    /// The AppUserModelID of a packaged (Store or MSIX) process; `None` for others.
    fn app_id(&self) -> Option<String> {
        // APPLICATION_USER_MODEL_ID_MAX_LENGTH, including the terminating NUL.
        let mut buffer = [0u16; 130];
        let mut len = buffer.len() as u32;
        // SAFETY: the buffer and its length match; `len` receives the length with the NUL.
        let status = unsafe {
            GetApplicationUserModelId(self.0.raw(), &mut len, Some(PWSTR(buffer.as_mut_ptr())))
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let text = buffer.get(..(len as usize).saturating_sub(1))?;
        (!text.is_empty()).then(|| String::from_utf16_lossy(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_windows_leaves_out_this_process() {
        let own = std::process::id();
        for window in app_windows() {
            let mut pid = 0;
            // SAFETY: a valid out pointer.
            unsafe { GetWindowThreadProcessId(window.id.hwnd(), Some(&mut pid)) };
            assert_ne!(pid, own);
        }
    }

    #[test]
    fn a_closed_window_is_handled_quietly() {
        let gone = WindowId(0x7fff_fff0);
        activate(gone);
        minimize(gone);
        assert_eq!(title(gone), "");
        assert!(request_close(gone).is_err());
        assert!(!shows_on_taskbar(gone.hwnd()));
    }

    #[test]
    fn explorer_is_found_in_the_windows_folder() {
        let explorer = system_explorer().unwrap();
        assert!(std::path::Path::new(&explorer).is_file(), "{explorer}");
    }

    #[test]
    fn an_unknown_process_cannot_be_opened() {
        assert!(Process::open(u32::MAX - 3).is_none());
    }

    #[test]
    fn this_process_has_a_path_and_no_package() {
        let process = Process::open(std::process::id()).unwrap();
        let path = process.image_path().unwrap();
        assert!(path.to_ascii_lowercase().ends_with(".exe"), "{path}");
        assert_eq!(process.app_id(), None);
    }
}
