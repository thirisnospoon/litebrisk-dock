//! The list of files in front, in Explorer or on the desktop, and what is selected in it
//! (ADR 0030).

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    IFolderView, IShellBrowser, IShellItemArray, IShellView, IShellWindows, SID_STopLevelBrowser,
    SIGDN_FILESYSPATH, SVGIO_FLAG_VIEWORDER, SVGIO_SELECTION, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_FOCUS, EVENT_OBJECT_SELECTION, EVENT_OBJECT_SELECTIONWITHIN,
    EVENT_SYSTEM_FOREGROUND, GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowThreadProcessId, IsChild, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::Interface;

use crate::apps::WindowId;
use crate::error::Context;
use crate::signal::Signal;
use crate::{Error, Result};

/// Explorer's windows, and the two that may hold the desktop's icons.
const WINDOWS: [&str; 3] = ["CabinetWClass", "Progman", "WorkerW"];
/// The lists of files in them. A name being changed, the address and the search are other
/// controls.
const LISTS: [&str; 2] = ["DirectUIHWND", "SysListView32"];
/// The most open folders looked through.
const MOST_FOLDERS: i32 = 256;

/// The window in front when the keys go to its list of files. Asks no other program anything,
/// so it does not wait for one.
#[must_use]
pub fn list_in_front() -> Option<WindowId> {
    let (front, _) = focused_list()?;
    WindowId::of(front)
}

/// The window in front and the list in it that has the focus.
fn focused_list() -> Option<(HWND, HWND)> {
    // SAFETY: no arguments; null when no window is in front.
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() || !is_one_of(front, &WINDOWS) {
        return None;
    }
    // SAFETY: a plain query on a window handle.
    let thread = unsafe { GetWindowThreadProcessId(front, None) };
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a writable structure with its size set.
    unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
    let list = !info.hwndFocus.is_invalid()
        && info.hwndCaret.is_invalid()
        && is_one_of(info.hwndFocus, &LISTS);
    list.then_some((front, info.hwndFocus))
}

fn is_one_of(hwnd: HWND, classes: &[&str]) -> bool {
    let mut name = [0; 64];
    // SAFETY: the buffer is writable for its length.
    let length = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
    let name = String::from_utf16_lossy(&name[..length]);
    classes.contains(&name.as_str())
}

/// The path of the first selected item of the list in front; `None` without a selection or for
/// an item that is no file or folder. Asks Explorer, so it may take a while.
pub fn selected() -> Result<Option<String>> {
    const READ: &str = "read what is selected";
    let Some((front, list)) = focused_list() else {
        return Ok(None);
    };
    // SAFETY: plain activation; the caller entered an apartment.
    let windows: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER) }.context(READ)?;
    let Some(view) = view_with(&windows, front, list) else {
        return Ok(None);
    };
    let view: IFolderView = view.cast().context(READ)?;
    // SAFETY: a plain call on a live interface; an empty selection is an error.
    let Ok(items) =
        (unsafe { view.Items::<IShellItemArray>(SVGIO_SELECTION | SVGIO_FLAG_VIEWORDER) })
    else {
        return Ok(None);
    };
    // SAFETY: as above.
    let Ok(item) = (unsafe { items.GetItemAt(0) }) else {
        return Ok(None);
    };
    // SAFETY: as above; the string is freed below.
    let Ok(name) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else {
        return Ok(None);
    };
    // SAFETY: a null-terminated string the call allocated.
    let path = unsafe { name.to_string() };
    // SAFETY: allocated by the call above and freed once.
    unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
    Ok(path.ok())
}

/// The view that holds the window `list`. Each tab of an Explorer window is a folder of its own
/// with the same window.
fn view_with(windows: &IShellWindows, front: HWND, list: HWND) -> Option<IShellView> {
    if !is_one_of(front, &WINDOWS[..1]) {
        return view_of(&desktop(windows)?, list);
    }
    // SAFETY: a plain call on a live interface.
    let count = unsafe { windows.Count() }.ok()?.min(MOST_FOLDERS);
    (0..count).find_map(|index| {
        // SAFETY: as above; the index is a number, as the call expects.
        let folder = unsafe { windows.Item(&VARIANT::from(index)) }.ok()?;
        view_of(&folder, list)
    })
}

fn desktop(windows: &IShellWindows) -> Option<IDispatch> {
    let nowhere = VARIANT::default();
    let mut hwnd = 0;
    // SAFETY: two empty places, as the desktop is asked for, and a valid out pointer.
    unsafe {
        windows.FindWindowSW(
            &nowhere,
            &nowhere,
            SWC_DESKTOP,
            &mut hwnd,
            SWFO_NEEDDISPATCH,
        )
    }
    .ok()
}

fn view_of(folder: &IDispatch, list: HWND) -> Option<IShellView> {
    let services: IServiceProvider = folder.cast().ok()?;
    // SAFETY: plain calls on live interfaces, here and below.
    let browser: IShellBrowser = unsafe { services.QueryService(&SID_STopLevelBrowser) }.ok()?;
    // SAFETY: as above.
    let view = unsafe { browser.QueryActiveShellView() }.ok()?;
    // SAFETY: as above.
    let window = unsafe { view.GetWindow() }.ok()?;
    // SAFETY: a plain query on two window handles.
    (window == list || unsafe { IsChild(window, list) }.as_bool()).then_some(view)
}

thread_local! {
    /// The signal raised, by hook: a WinEvent callback has no user data. It runs on the thread
    /// that set the hook.
    static WATCHES: RefCell<Vec<(HWINEVENTHOOK, Signal)>> = const { RefCell::new(Vec::new()) };
}

/// Raises a signal when the selection of a window may have changed or another window came to
/// the front.
#[derive(Debug)]
pub struct SelectionWatch {
    hooks: Vec<HWINEVENTHOOK>,
    _not_send: PhantomData<*const ()>,
}

impl SelectionWatch {
    pub fn new(window: WindowId, signal: &Signal) -> Result<Self> {
        let mut process = 0;
        // SAFETY: a valid out pointer; a window that has gone leaves 0, which means all.
        let thread = unsafe { GetWindowThreadProcessId(window.hwnd(), Some(&mut process)) };
        let mut watch = Self {
            hooks: Vec::new(),
            _not_send: PhantomData,
        };
        for (first, last, process, thread) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0),
            (EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, process, thread),
            (
                EVENT_OBJECT_SELECTION,
                EVENT_OBJECT_SELECTIONWITHIN,
                process,
                thread,
            ),
        ] {
            // SAFETY: the callback is a plain function that stays valid for the process's life;
            // the hook is removed in `Drop`.
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(on_event),
                    process,
                    thread,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                return Err(Error::last("watch the selection"));
            }
            WATCHES.with_borrow_mut(|watches| watches.push((hook, signal.clone())));
            watch.hooks.push(hook);
        }
        Ok(watch)
    }
}

impl Drop for SelectionWatch {
    fn drop(&mut self) {
        WATCHES.with_borrow_mut(|watches| watches.retain(|(hook, _)| !self.hooks.contains(hook)));
        for &hook in &self.hooks {
            // SAFETY: the hook was set by this thread and is removed once.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

unsafe extern "system" fn on_event(
    hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    WATCHES.with_borrow(|watches| {
        if let Some((_, signal)) = watches.iter().find(|(h, _)| *h == hook) {
            signal.raise();
        }
    });
}
