//! Registering a window as an appbar, so that maximized windows stop short of it.

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, LPARAM, RECT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED,
    ABN_FULLSCREENAPP, ABN_POSCHANGED, ABN_STATECHANGE, ABN_WINDOWARRANGE, APPBARDATA,
    SHAllocShared, SHAppBarMessage, SHFreeShared, SHLockShared, SHUnlockShared,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA,
};

use crate::window::{WM_APPBAR, WindowRef};
use crate::{Error, RectPx, Result, taskbar, tray};

/// How long Explorer may take to place an appbar; it moves maximized windows meanwhile.
const EXPLORER_TIMEOUT: Duration = Duration::from_secs(2);
/// `COPYDATASTRUCT::dwData` of an appbar message.
const COPY_APPBAR: usize = 0;

/// What the shell tells appbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppBarNotice {
    /// Another appbar or the taskbar moved or resized: claim the space again.
    PositionChanged,
    /// The taskbar's auto-hide or always-on-top state changed.
    StateChanged,
    /// A full-screen window opened on the monitor (`true`) or the last one closed (`false`).
    FullScreen(bool),
    /// Windows are being cascaded or tiled.
    WindowArrange,
}

impl AppBarNotice {
    pub(crate) fn from_message(wparam: WPARAM, lparam: LPARAM) -> Option<Self> {
        match wparam.0 as u32 {
            ABN_POSCHANGED => Some(Self::PositionChanged),
            ABN_STATECHANGE => Some(Self::StateChanged),
            ABN_FULLSCREENAPP => Some(Self::FullScreen(lparam.0 != 0)),
            ABN_WINDOWARRANGE => Some(Self::WindowArrange),
            _ => None,
        }
    }
}

/// A window registered as an appbar on the bottom edge. Dropping it gives the space back.
#[derive(Debug)]
pub struct AppBar {
    window: WindowRef,
}

impl AppBar {
    pub fn register(window: WindowRef) -> Result<Self> {
        let mut data = data(window);
        data.uCallbackMessage = WM_APPBAR;
        // SAFETY: `data` is initialized for this window; the call only reads it.
        if unsafe { SHAppBarMessage(ABM_NEW, &mut data) } == 0 {
            return Err(Error::last("register the appbar"));
        }
        Ok(Self { window })
    }

    /// Claims a strip `height` pixels tall along the bottom of `monitor` and returns the strip
    /// the shell granted, which may be smaller when another appbar is there.
    pub fn reserve_bottom(&self, monitor: RectPx, height: i32) -> RectPx {
        let mut data = data(self.window);
        data.uEdge = ABE_BOTTOM;
        data.rc = RECT {
            left: monitor.left,
            top: monitor.bottom - height,
            right: monitor.right,
            bottom: monitor.bottom,
        };
        position(ABM_QUERYPOS, &mut data);
        // Keep the height we asked for from the edge the shell left us.
        data.rc.top = data.rc.bottom - height;
        // SETPOS may adjust `rc` again and records it.
        position(ABM_SETPOS, &mut data);
        data.rc.into()
    }

    /// Tells the shell the window moved, as the appbar protocol asks after every move.
    pub fn moved(&self) {
        let mut data = data(self.window);
        // SAFETY: `data` is initialized for this window.
        unsafe { SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut data) };
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        let mut data = data(self.window);
        // SAFETY: the window registered with ABM_NEW and is still alive: `AppBar` is dropped
        // by its owner before the window.
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
    }
}

fn data(window: WindowRef) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: window.hwnd(),
        ..Default::default()
    }
}

/// Sends `ABM_QUERYPOS` or `ABM_SETPOS`, which adjust `data.rc` in place.
///
/// `SHAppBarMessage` passes the rectangle in memory shared with the process that owns the
/// first `Shell_TrayWnd`. While this process has one (`tray::TrayHost`), that is this process,
/// the memory is its own, and Explorer, which gets the message forwarded, cannot read it: it
/// answers that all is well and changes nothing. The message then goes to Explorer directly,
/// with memory shared with Explorer.
fn position(message: u32, data: &mut APPBARDATA) {
    if tray::hosted() {
        send_to_explorer(message, data);
    } else {
        // SAFETY: `data` is initialized; the call adjusts `rc` in place.
        unsafe { SHAppBarMessage(message, data) };
    }
}

/// `APPBARDATA` as shell32 sends it, the same from 32-bit and 64-bit programs.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct WireData {
    size: u32,
    window: u32,
    callback: u32,
    edge: u32,
    rect: RECT,
    lparam: i64,
}

/// The message shell32 sends for `SHAppBarMessage`. `shared` is a handle to a `WireData` made
/// by `SHAllocShared` for `process`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct WireMessage {
    data: WireData,
    message: u32,
    _reserved: u32,
    shared: u64,
    process: u32,
    _padding: u32,
}

fn send_to_explorer(message: u32, data: &mut APPBARDATA) {
    let Some(explorer) = taskbar::primary() else {
        return;
    };
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a window that is gone leaves it 0.
    unsafe { GetWindowThreadProcessId(explorer, Some(&mut process)) };
    if process == 0 {
        return;
    }
    let wire = WireData {
        size: size_of::<WireData>() as u32,
        // Window handles have 32 significant bits.
        window: data.hWnd.0 as usize as u32,
        callback: data.uCallbackMessage,
        edge: data.uEdge,
        rect: data.rc,
        lparam: 0,
    };
    let Some(shared) = Shared::new(&wire, process) else {
        return;
    };
    let body = WireMessage {
        data: wire,
        message,
        _reserved: 0,
        shared: shared.handle.0 as usize as u64,
        process,
        _padding: 0,
    };
    let copy = COPYDATASTRUCT {
        dwData: COPY_APPBAR,
        cbData: size_of::<WireMessage>() as u32,
        lpData: std::ptr::from_ref(&body).cast_mut().cast(),
    };
    // SAFETY: the system copies `copy` and the bytes it points to, which outlive the call; the
    // wait is bounded and gives up on a hung Explorer.
    let sent = unsafe {
        SendMessageTimeoutW(
            explorer,
            WM_COPYDATA,
            WPARAM(data.hWnd.0 as usize),
            LPARAM(std::ptr::from_ref(&copy) as isize),
            SMTO_ABORTIFHUNG,
            EXPLORER_TIMEOUT.as_millis() as u32,
            None,
        )
    };
    if sent.0 != 0
        && let Some(answer) = shared.read()
    {
        data.rc = answer.rect;
    }
}

/// A `WireData` in memory shared with another process, freed on drop.
#[derive(Debug)]
struct Shared {
    handle: HANDLE,
    process: u32,
}

impl Shared {
    fn new(value: &WireData, process: u32) -> Option<Self> {
        // SAFETY: `value` is readable for its size, which is what is copied.
        let handle = unsafe {
            SHAllocShared(
                Some(std::ptr::from_ref(value).cast()),
                size_of::<WireData>() as u32,
                process,
            )
        };
        (!handle.is_invalid()).then_some(Self { handle, process })
    }

    fn read(&self) -> Option<WireData> {
        // SAFETY: the handle was made by `SHAllocShared` for this process id and is live.
        let view = unsafe { SHLockShared(self.handle, self.process) }.cast::<WireData>();
        if view.is_null() {
            return None;
        }
        // SAFETY: the block holds the `WireData` it was made from, which any bytes are valid
        // for; the view is mapped until it is unlocked below.
        let value = unsafe { view.read_unaligned() };
        // SAFETY: `view` came from `SHLockShared` and is not used after this.
        let _ = unsafe { SHUnlockShared(view.cast()) };
        Some(value)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: made by `SHAllocShared` for this process id and freed once.
        let _ = unsafe { SHFreeShared(self.handle, self.process) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_has_the_layout_explorer_reads() {
        assert_eq!(size_of::<WireData>(), 40);
        assert_eq!(size_of::<WireMessage>(), 64);
        assert_eq!(std::mem::offset_of!(WireData, rect), 16);
        assert_eq!(std::mem::offset_of!(WireMessage, message), 40);
        assert_eq!(std::mem::offset_of!(WireMessage, shared), 48);
        assert_eq!(std::mem::offset_of!(WireMessage, process), 56);
    }
}
