//! Progress and badges programs put on their taskbar buttons (ADR 0006).
//!
//! `ITaskbarList3` sends them to a window that the first `Shell_TrayWnd` names in a property.
//! The tray host's window names this one, which notes both and passes everything on to
//! Explorer. While the dock runs Explorer's window names it as well: that one is first now and
//! then, and a badge taken off at such a moment would stay on the dock.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::UI::Shell::{SHAllocShared, SHFreeShared, SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetPropW,
    GetWindowLongPtrW, GetWindowThreadProcessId, HWND_MESSAGE, IsWindow, RegisterClassExW,
    RemovePropW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, SetWindowLongPtrW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCCREATE, WM_NCDESTROY, WM_USER, WNDCLASSEXW,
};
use windows::core::{PCWSTR, w};

use crate::apps::{WindowId, is_own};
use crate::error::Context;
use crate::tray::{FORWARD_TIMEOUT, IconImage, is_shared_block};
use crate::window::Waker;
use crate::{Result, taskbar};

/// The property of a `Shell_TrayWnd` with the window for these messages.
const PROPERTY: PCWSTR = w!("TaskbandHWND");
/// The property of Explorer's with the window it named itself, for as long as it names ours.
const BEFORE: PCWSTR = w!("LitebriskDockTaskband");
/// Far past any real number of windows with a badge or progress.
const MAX_WINDOWS: usize = 256;

// Undocumented, seen with a window that sets each to a known value. `wparam` is the window of
// the button in all of them.
const SET_PROGRESS_VALUE: u32 = WM_USER + 64;
const SET_PROGRESS_STATE: u32 = WM_USER + 65;
const SET_BADGE: u32 = WM_USER + 79;
/// Follows each of those, with a block or, without a text, 0.
const SET_BADGE_TEXT: u32 = WM_USER + 85;
/// Those whose `lparam` may be a block of memory made for the process of the receiver, which
/// frees it: the buttons and pictures under a thumbnail, its label and part, the badge's text.
const WITH_BLOCK: [u32; 6] = [
    WM_USER + 76,
    WM_USER + 77,
    WM_USER + 78,
    WM_USER + 80,
    WM_USER + 81,
    SET_BADGE_TEXT,
];
/// More digits are no number of messages.
const MOST_DIGITS: usize = 6;
/// The largest block passed on. The real ones hold a few buttons or a line of text.
const MAX_BLOCK: usize = 64 * 1024;
/// What the whole of a progress is sent as.
const WHOLE: usize = 0xFFFE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressState {
    Running,
    /// Under way, without a known end.
    Busy,
    Paused,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub state: ProgressState,
    pub percent: u8,
}

/// What a program put on the button of one of its windows.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    pub progress: Option<Progress>,
    pub badge: Option<Arc<IconImage>>,
    /// The number the badge stands for, when its text begins with one, as "3 unread messages".
    pub count: Option<u32>,
}

impl PartialEq for Marks {
    fn eq(&self, other: &Self) -> bool {
        let same_badge = match (&self.badge, &other.badge) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_badge && self.progress == other.progress && self.count == other.count
    }
}

impl Marks {
    fn is_empty(&self) -> bool {
        self.progress.is_none() && self.badge.is_none()
    }

    fn set_value(&mut self, value: usize) {
        let percent = (value.min(WHOLE) * 100 / WHOLE) as u8;
        // A value alone means that it runs; it does not end a pause or a failure.
        let state = match self.progress.map(|progress| progress.state) {
            None | Some(ProgressState::Busy) => ProgressState::Running,
            Some(state) => state,
        };
        self.progress = Some(Progress { state, percent });
    }

    /// The flags are those of `TBPFLAG`.
    fn set_state(&mut self, flags: usize) {
        let state = match flags {
            1 => ProgressState::Busy,
            2 => ProgressState::Running,
            4 => ProgressState::Failed,
            8 => ProgressState::Paused,
            _ => {
                self.progress = None;
                return;
            }
        };
        let percent = self.progress.map_or(0, |progress| progress.percent);
        self.progress = Some(Progress { state, percent });
    }
}

/// What the tray thread shares with its owner.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    marks: Mutex<HashMap<WindowId, Marks>>,
    changed: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, HashMap<WindowId, Marks>> {
        self.marks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The marks of every window that has any; `None` when nothing changed since the last call.
    pub(crate) fn take(&self) -> Option<HashMap<WindowId, Marks>> {
        self.changed
            .swap(false, Ordering::AcqRel)
            .then(|| self.lock().clone())
    }

    /// Notes one message. Returns whether it changed what a button shows.
    fn note(&self, message: u32, window: WindowId, lparam: LPARAM, block: Option<&[u8]>) -> bool {
        let mut all = self.lock();
        if !all.contains_key(&window) && all.len() >= MAX_WINDOWS {
            all.retain(|window, _| is_window(window.hwnd()));
            if all.len() >= MAX_WINDOWS {
                return false;
            }
        }
        let before = all.get(&window).cloned().unwrap_or_default();
        let mut marks = before.clone();
        match message {
            SET_PROGRESS_VALUE => marks.set_value(lparam.0 as usize),
            SET_PROGRESS_STATE => marks.set_state(lparam.0 as usize),
            // Icon handles have 32 significant bits.
            SET_BADGE => {
                marks.badge = IconImage::copy(lparam.0 as u32).map(Arc::new);
                if marks.badge.is_none() {
                    marks.count = None;
                }
            }
            SET_BADGE_TEXT => {
                marks.count = block.filter(|_| marks.badge.is_some()).and_then(count_in);
            }
            _ => return false,
        }
        let changed = marks != before;
        if marks.is_empty() {
            all.remove(&window);
        } else {
            all.insert(window, marks);
        }
        changed
    }
}

/// The window programs are led to. It lives on the thread of the tray host's.
#[derive(Debug)]
pub(crate) struct Taskband(HWND);

/// The window's state, reached through its user data and freed with it.
struct State {
    shared: Arc<Shared>,
    waker: Waker,
}

impl Taskband {
    /// Makes the window and has `tray`, a window of this thread, name it.
    pub(crate) fn new(tray: HWND, shared: Arc<Shared>, waker: Waker) -> Result<Self> {
        const ACTION: &str = "create the window for badges";
        // SAFETY: a null name returns this executable's module.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.context(ACTION)?;
        let class = w!("LitebriskTaskband");
        let info = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(band_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        // SAFETY: `info` is initialized. Registering twice in one process fails, which does no
        // harm: the class is the same.
        unsafe { RegisterClassExW(&info) };
        let state = Box::into_raw(Box::new(State { shared, waker }));
        // SAFETY: the class is registered. The window takes the state over in WM_NCCREATE and
        // frees it in WM_NCDESTROY.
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
                Some(state.cast()),
            )
        }
        .context(ACTION)?;
        let band = Self(window);
        // SAFETY: a live window of this thread and a constant name. The property goes with it.
        unsafe { SetPropW(tray, PROPERTY, Some(HANDLE(window.0))) }.context(ACTION)?;
        Ok(band)
    }
}

impl Drop for Taskband {
    fn drop(&mut self) {
        give_back();
        // SAFETY: made by this thread, which is the only one that can own a `Taskband`.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Has Explorer's taskbar name the window that `tray` names. Costs a few lookups when it does.
pub(crate) fn lead(tray: HWND) {
    let (Some(band), Some(explorer)) = (named(tray, PROPERTY), taskbar::primary()) else {
        return;
    };
    let now = named(explorer, PROPERTY);
    if now == Some(band) {
        return;
    }
    // A dock that crashed left its own there, and what was named before that.
    let Some(before) = named(explorer, BEFORE).or(now) else {
        return;
    };
    // Kept first, so that it can be put back whatever happens next.
    if name(explorer, BEFORE, before) {
        name(explorer, PROPERTY, band);
    }
}

/// Has Explorer's taskbar name its own window again, also for a process that did not live to do
/// it.
pub fn give_back() {
    let Some(explorer) = taskbar::primary() else {
        return;
    };
    if let Some(before) = named(explorer, BEFORE)
        && name(explorer, PROPERTY, before)
    {
        // SAFETY: a constant name; the value is a handle and no memory to free.
        let _ = unsafe { RemovePropW(explorer, BEFORE) };
    }
}

/// The live window a property of `window` names.
fn named(window: HWND, property: PCWSTR) -> Option<HWND> {
    // SAFETY: a window handle and a constant name; null when there is no such property.
    let named = HWND(unsafe { GetPropW(window, property) }.0);
    is_window(named).then_some(named)
}

fn name(window: HWND, property: PCWSTR, named: HWND) -> bool {
    // SAFETY: as above; the property goes with the window.
    unsafe { SetPropW(window, property, Some(HANDLE(named.0))) }.is_ok()
}

unsafe extern "system" fn band_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: for WM_NCCREATE `lparam` points to the CREATESTRUCTW whose create params are
        // the state pointer passed to CreateWindowExW.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        // SAFETY: stores the pointer in this window's own user data.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    // SAFETY: a plain read of this window's user data.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    if message == WM_NCDESTROY && !pointer.is_null() {
        // SAFETY: clears this window's user data, so the state is freed once.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        // SAFETY: made by `Box::into_raw` in `Taskband::new`.
        drop(unsafe { Box::from_raw(pointer) });
    } else if (WM_USER..WM_USER + 0x400).contains(&message)
        // SAFETY: null or the state above, which lives as long as the window.
        && let Some(state) = unsafe { pointer.as_ref() }
    {
        let block = WITH_BLOCK
            .contains(&message)
            .then(|| take_block(lparam))
            .flatten();
        if let Some(window) = WindowId::of(HWND(wparam.0 as *mut _))
            && is_window(window.hwnd())
            && state.shared.note(message, window, lparam, block.as_deref())
        {
            state.shared.changed.store(true, Ordering::Release);
            state.waker.wake();
        }
        return forward(message, wparam, lparam, block);
    }
    // SAFETY: forwarding the unchanged arguments.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn is_window(window: HWND) -> bool {
    // SAFETY: a plain query; any value is accepted.
    unsafe { IsWindow(Some(window)) }.as_bool()
}

/// The number at the beginning of a badge's text, which ends with a zero.
fn count_in(block: &[u8]) -> Option<u32> {
    let units = block.as_chunks::<2>().0.iter();
    let units = units.map(|&unit| u16::from_le_bytes(unit));
    let text: String = char::decode_utf16(units.take_while(|&unit| unit != 0))
        .take(MOST_DIGITS + 1)
        .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    let word = text.split(char::is_whitespace).next()?;
    if word.len() > MOST_DIGITS || !word.bytes().all(|letter| letter.is_ascii_digit()) {
        return None;
    }
    word.parse().ok().filter(|&count| count > 0)
}

/// Sends a message on to the window of Explorer's taskbar and returns its answer. `block` is what
/// came with it in a block.
fn forward(message: u32, wparam: WPARAM, lparam: LPARAM, block: Option<Vec<u8>>) -> LRESULT {
    let explorer = taskbar::primary()
        .and_then(|tray| named(tray, BEFORE).or_else(|| named(tray, PROPERTY)))
        // Never back here.
        .filter(|&window| !is_own(window));
    let Some(explorer) = explorer else {
        return LRESULT(0);
    };
    let lparam = match block {
        Some(bytes) => match give_block(&bytes, explorer) {
            Some(block) => LPARAM(block.0 as isize),
            None => return LRESULT(0),
        },
        None => lparam,
    };
    let mut result = 0usize;
    // SAFETY: the numbers are as the program sent them, and a block is one made for Explorer,
    // which frees it; the wait is bounded and gives up on a hung Explorer.
    let sent = unsafe {
        SendMessageTimeoutW(
            explorer,
            message,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            FORWARD_TIMEOUT.as_millis() as u32,
            Some(&mut result),
        )
    };
    LRESULT(if sent.0 == 0 { 0 } else { result as isize })
}

/// Copies a block another program made for this process, and frees it. `None` when `lparam` is
/// not one.
fn take_block(lparam: LPARAM) -> Option<Vec<u8>> {
    if !is_shared_block(lparam) {
        return None;
    }
    let (block, process) = (HANDLE(lparam.0 as *mut _), std::process::id());
    // SAFETY: the call looks the block up by its number and returns null for anything but a
    // block made for this process.
    let view = unsafe { SHLockShared(block, process) };
    if view.is_null() {
        return None;
    }
    let bytes = copy_view(view.cast());
    // SAFETY: `view` came from `SHLockShared` and is not used after this.
    let _ = unsafe { SHUnlockShared(view) };
    // SAFETY: the block was made for this process, which is the one to free it.
    let _ = unsafe { SHFreeShared(block, process) };
    Some(bytes)
}

/// Everything from `view` to the end of its mapping: the block does not say how long it is.
fn copy_view(view: *const u8) -> Vec<u8> {
    let mut region = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: `region` is a valid out pointer of the size given.
    let known = unsafe {
        VirtualQuery(
            Some(view.cast()),
            &mut region,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if known == 0 {
        return Vec::new();
    }
    let end = region.BaseAddress as usize + region.RegionSize;
    let length = end.saturating_sub(view as usize).min(MAX_BLOCK);
    let mut bytes = vec![0; length];
    // SAFETY: the region is mapped and readable up to `end` until the view is unlocked. The
    // program that sent it may still write to it, so it is copied without making a slice.
    unsafe { std::ptr::copy_nonoverlapping(view, bytes.as_mut_ptr(), length) };
    bytes
}

/// Makes a block for the process of `window`, which frees it.
fn give_block(bytes: &[u8], window: HWND) -> Option<HANDLE> {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a window that is gone leaves it 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process == 0 {
        return None;
    }
    // SAFETY: `bytes` is readable for its length, which is what is copied.
    let block = unsafe { SHAllocShared(Some(bytes.as_ptr().cast()), bytes.len() as u32, process) };
    (!block.is_invalid()).then_some(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_runs_until_a_state_says_otherwise() {
        let mut marks = Marks::default();
        marks.set_value(27_524);
        let shown = |state, percent| Some(Progress { state, percent });
        assert_eq!(marks.progress, shown(ProgressState::Running, 41));
        marks.set_state(8);
        marks.set_value(WHOLE / 2);
        assert_eq!(marks.progress, shown(ProgressState::Paused, 50));
        marks.set_value(usize::MAX);
        assert_eq!(marks.progress, shown(ProgressState::Paused, 100));
        marks.set_state(1);
        marks.set_value(0);
        assert_eq!(marks.progress, shown(ProgressState::Running, 0));
        marks.set_state(0);
        assert!(marks.is_empty());
    }

    /// A block made for this very process has no number to send, so the two halves are tested
    /// apart.
    #[test]
    fn a_block_is_copied_whole() {
        let (text, process) = ([7u8; 200], std::process::id());
        // SAFETY: `text` is readable for its length.
        let block = unsafe { SHAllocShared(Some(text.as_ptr().cast()), 200, process) };
        // SAFETY: made just now for this process.
        let view = unsafe { SHLockShared(block, process) };
        let copy = copy_view(view.cast());
        assert!(copy.len() <= MAX_BLOCK && copy.starts_with(&text));
        // SAFETY: `view` came from `SHLockShared` and is not used after this.
        let _ = unsafe { SHUnlockShared(view) };
        // SAFETY: made above and freed once.
        unsafe { SHFreeShared(block, process) }.unwrap();
        assert!(take_block(LPARAM(0)).is_none() && take_block(LPARAM(27_524)).is_none());
    }

    #[test]
    fn a_badge_says_its_number_first() {
        let block = |text: &str| {
            let units = text.encode_utf16().chain([0, 0x37]);
            units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
        };
        assert_eq!(count_in(&block("1 unread notification")), Some(1));
        assert_eq!(count_in(&block("12")), Some(12));
        assert_eq!(
            count_in(&block("7 \u{43D}\u{43E}\u{432}\u{44B}\u{445}")),
            Some(7)
        );
        for text in ["", "0", "50% done", "Away", "1234567 new", "-1"] {
            assert_eq!(count_in(&block(text)), None, "{text}");
        }
        assert_eq!(count_in(&[]), None);
        assert_eq!(count_in(&[0xFF; 40]), None);
    }

    #[test]
    fn a_badge_taken_off_takes_its_number_along() {
        let shared = Shared::default();
        let window = WindowId::of(HWND(9999 as *mut _)).unwrap();
        shared.lock().insert(
            window,
            Marks {
                count: Some(1),
                ..Default::default()
            },
        );
        assert!(shared.note(SET_BADGE, window, LPARAM(0), None));
        assert!(shared.lock().is_empty());
    }

    #[test]
    fn only_so_many_windows_are_kept() {
        let shared = Shared::default();
        let window = |number: usize| WindowId::of(HWND(number as *mut _)).unwrap();
        let mut all = shared.lock();
        // Handles are even numbers, so none of these is a window.
        for number in 0..MAX_WINDOWS {
            all.insert(window(number * 2 + 1), Marks::default());
        }
        drop(all);
        assert!(shared.note(SET_PROGRESS_STATE, window(9999), LPARAM(1), None));
        assert_eq!(shared.lock().len(), 1);
        assert!(shared.note(SET_PROGRESS_STATE, window(9999), LPARAM(0), None));
        assert!(shared.lock().is_empty());
    }
}
