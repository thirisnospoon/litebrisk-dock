//! A notification area of the process's own (ADR 0006): a window of the class programs send
//! their tray icons to, on a thread of its own, that passes every message on to Explorer and
//! keeps a copy of the icons.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetObjectW, HBITMAP, HDC, HGDIOBJ,
    SelectObject,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::{SHFreeShared, SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CREATESTRUCTW, CopyIcon, CreateWindowExW, DI_NORMAL, DefWindowProcW,
    DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx, EVENT_OBJECT_REORDER, FindWindowExW,
    FindWindowW, GWLP_USERDATA, GetForegroundWindow, GetIconInfo, GetMessageW, GetWindowLongPtrW,
    GetWindowThreadProcessId, HICON, HWND_BROADCAST, HWND_TOPMOST, ICONINFO, IsWindow, KillTimer,
    MSG, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW,
    SendNotifyMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NCCREATE, WM_NCDESTROY, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::apps::{self, WindowId};
use crate::error::Context;
use crate::shell::Pixels;
use crate::taskband::{self, Marks, Taskband};
use crate::window::Waker;
use crate::{Error, PointPx, RectPx, Result, taskbar};

/// The size icons are drawn at to compare them.
const FINGERPRINT_SIZE: u32 = 16;
/// Asks the tray thread to put its window first; see [`TrayHost::claim`]. A `wparam` of 1
/// also allows a new round of announcements, after Explorer restarted.
const WM_CLAIM: u32 = WM_APP + 1;
/// The class `Shell_NotifyIcon` and `SHAppBarMessage` send to.
const CLASS: &str = "Shell_TrayWnd";
/// `TaskbarCreated` makes every program with a tray icon add it again, and some programs
/// rebuild more than the icon when they hear it. After the first one the window asks again
/// only when Explorer's taskbar got ahead of it, since a program may have added an icon to
/// Explorer alone meanwhile; at most `MAX_ANNOUNCEMENTS` times and never sooner than
/// `ANNOUNCE_GAP` after the last one. Explorer moves its taskbar ahead again while programs
/// answer, so without these limits the window and Explorer would take turns for as long as
/// the dock runs. Programs answer within a second, so the gap lets one burst end before the
/// next starts, and the rounds are over a few seconds after start.
const MAX_ANNOUNCEMENTS: u32 = 3;
const ANNOUNCE_GAP: Duration = Duration::from_secs(1);
/// While some of Windows' panels are open (quick settings without the focus), Explorer's
/// taskbar sits where the window cannot get ahead of it, and every program that adds an
/// icon meanwhile adds it to Explorer alone. Once the window was held back that long, getting
/// ahead again asks programs once more, outside `MAX_ANNOUNCEMENTS`. Shorter turns, as
/// while a panel opens, cost no announcement.
const HELD_BACK: Duration = Duration::from_secs(1);
const ANNOUNCE_TIMER: usize = 1;
/// `COPYDATASTRUCT::dwData` of an appbar message and of a tray icon message.
const COPY_NOTIFY_ICON: usize = 1;
/// Undocumented: Windows posts it to the first `Shell_TrayWnd` whenever a window becomes full
/// screen or stops being so. `lparam` is a block from `SHAllocShared`, made for the process
/// that owns the window and left to it to free.
const WM_FULL_SCREEN_BLOCK: u32 = WM_USER + 0xEE;
/// The tag shell32 puts in front of every tray icon message.
const SIGNATURE: u32 = 0x3475_3423;
/// How long a message may wait for Explorer before it is dropped, as `Shell_NotifyIcon`
/// itself would after its own timeout.
pub(crate) const FORWARD_TIMEOUT: Duration = Duration::from_secs(4);
/// Far past any real notification area; a program adding more is ignored.
const MAX_ICONS: usize = 256;
/// The largest message accepted. The real one is under 1 KB.
const MAX_MESSAGE: usize = 16 * 1024;
const MAX_ICON_SIZE: u32 = 256;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETFOCUS: u32 = 3;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x01;
/// The version from which clicks are also reported as a selection or a context menu.
const VERSION_3: u32 = 3;
/// The version whose callback carries the icon id and the event together in `lParam`.
const VERSION_4: u32 = 4;
const NIN_SELECT: u32 = WM_USER;

/// Which icon a message is about: its GUID when it has one, else its window and id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Guid(u128),
    Window { owner: u32, id: u32 },
}

/// A program's icon in the notification area.
#[derive(Debug, Clone)]
pub struct TrayIcon {
    pub key: IconKey,
    /// The window that receives the icon's messages, as the 32-bit value programs send.
    owner: u32,
    id: u32,
    callback: u32,
    version: u32,
    state: u32,
    pub tip: String,
    /// A copy of the program's icon; a new copy whenever the program changes it.
    pub image: Option<Arc<IconImage>>,
    /// The path of the program that added the icon, when it could be read.
    program: Option<Arc<str>>,
}

impl TrayIcon {
    fn new(key: IconKey, data: &NotifyData) -> Self {
        Self {
            key,
            owner: data.owner,
            id: data.id,
            callback: 0,
            version: 0,
            state: 0,
            tip: String::new(),
            image: None,
            program: program_of(data.owner),
        }
    }

    /// A name for the icon that stays the same when its program runs again: the GUID the
    /// program gave it, else the program's path and the icon's number. `None` when neither
    /// is known.
    pub fn lasting_name(&self) -> Option<String> {
        match self.key {
            IconKey::Guid(guid) => Some(format!("{{{guid:032x}}}")),
            IconKey::Window { .. } => self
                .program
                .as_ref()
                .map(|program| format!("{}#{}", program.to_lowercase(), self.id)),
        }
    }

    fn hidden(&self) -> bool {
        self.state & NIS_HIDDEN != 0
    }

    fn owner(&self) -> HWND {
        HWND(self.owner as usize as *mut _)
    }

    /// Whether the program that added the icon still has its window.
    fn alive(&self) -> bool {
        // SAFETY: a plain query; any value is accepted.
        unsafe { IsWindow(Some(self.owner())) }.as_bool()
    }

    /// Takes what the message sets; true when that changes what the icon looks like. The
    /// tip is kept but not shown yet, so it changes nothing visible.
    fn update(&mut self, data: &NotifyData) -> bool {
        let mut changed = false;
        self.owner = data.owner;
        if data.flags & NIF_MESSAGE != 0 {
            self.callback = data.callback;
        }
        if data.flags & NIF_ICON != 0 {
            let image = IconImage::copy(data.icon);
            let same = match (&image, &self.image) {
                (Some(new), Some(old)) => new.looks_like(old),
                (None, None) => true,
                _ => false,
            };
            if !same {
                self.image = image.map(Arc::new);
                changed = true;
            }
        }
        if data.flags & NIF_TIP != 0 {
            self.tip.clone_from(&data.tip);
        }
        if data.flags & NIF_STATE != 0 {
            let hidden = self.hidden();
            self.state = (self.state & !data.state_mask) | (data.state & data.state_mask);
            changed |= hidden != self.hidden();
        }
        changed
    }
}

/// A copy of a program's icon, owned by this process.
#[derive(Debug)]
pub struct IconImage {
    handle: HICON,
    /// A hash of the icon drawn small, to tell a new image from the same one sent again;
    /// `None` when it could not be drawn.
    fingerprint: Option<u64>,
}

// SAFETY: an icon handle is valid in every thread of the session; drawing it and destroying it
// are allowed from any thread, and the copy is destroyed once, by its owner.
unsafe impl Send for IconImage {}
// SAFETY: as above; the only use through a shared reference is drawing, which does not change
// the icon.
unsafe impl Sync for IconImage {}

impl IconImage {
    /// Copies the icon a program sent, as a 32-bit handle value. `None` when it is gone.
    pub(crate) fn copy(handle: u32) -> Option<Self> {
        if handle == 0 {
            return None;
        }
        // SAFETY: CopyIcon checks the handle and fails for one that is not an icon.
        let handle = unsafe { CopyIcon(HICON(handle as usize as *mut _)) }.ok()?;
        let mut image = Self {
            handle,
            fingerprint: None,
        };
        image.fingerprint = image.pixels(FINGERPRINT_SIZE).ok().map(|pixels| {
            let mut hasher = DefaultHasher::new();
            pixels.data.hash(&mut hasher);
            hasher.finish()
        });
        Some(image)
    }

    /// Whether both are known to show the same pixels.
    fn looks_like(&self, other: &Self) -> bool {
        self.fingerprint.is_some() && self.fingerprint == other.fingerprint
    }

    /// The icon at the size its program drew it, to be scaled with a better filter than GDI's.
    pub fn own_pixels(&self) -> Result<Pixels> {
        self.pixels(self.own_size()?.clamp(1, MAX_ICON_SIZE))
    }

    fn own_size(&self) -> Result<u32> {
        const ACTION: &str = "read the size of an icon";
        let mut info = ICONINFO::default();
        // SAFETY: the owned icon and a valid out pointer.
        unsafe { GetIconInfo(self.handle, &mut info) }.context(ACTION)?;
        // The call makes both bitmaps for the caller. An icon in black and white has only a mask.
        let _mask = OwnedBitmap(info.hbmMask);
        let _color = OwnedBitmap(info.hbmColor);
        let bitmap = if info.hbmColor.is_invalid() {
            info.hbmMask
        } else {
            info.hbmColor
        };
        let mut shape = BITMAP::default();
        // SAFETY: a live bitmap, and a buffer of the size given.
        let read = unsafe {
            GetObjectW(
                bitmap.into(),
                size_of::<BITMAP>() as i32,
                Some((&raw mut shape).cast()),
            )
        };
        if read == 0 {
            return Err(Error::last(ACTION));
        }
        Ok(shape.bmWidth.unsigned_abs())
    }

    /// The icon `size` pixels square, premultiplied BGRA. Drawn twice, on black and on white,
    /// so icons with an alpha channel and old ones with a mask come out the same way.
    pub fn pixels(&self, size: u32) -> Result<Pixels> {
        if size == 0 || size > MAX_ICON_SIZE {
            return Err(Error::from_code(
                "draw a tray icon",
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let black = self.draw_on(size, 0x00)?;
        let white = self.draw_on(size, 0xff)?;
        let mut data = black;
        for (pixel, on_white) in data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(white.as_chunks::<4>().0)
        {
            let spread = (0..3)
                .map(|c| on_white[c].saturating_sub(pixel[c]))
                .max()
                .unwrap_or(0);
            // GDI's blend rounds, so an opaque pixel can differ by one between the two
            // backgrounds.
            let alpha = if spread <= 1 { 255 } else { 255 - spread };
            for channel in &mut pixel[..3] {
                *channel = (*channel).min(alpha);
            }
            pixel[3] = alpha;
        }
        Ok(Pixels {
            width: size,
            height: size,
            data,
        })
    }

    fn draw_on(&self, size: u32, background: u8) -> Result<Vec<u8>> {
        let dc = MemoryDc::new()?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                // Negative: rows top to bottom.
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: `info` describes a 32-bit top-down bitmap; `bits` receives its memory, which
        // lives as long as the bitmap.
        let bitmap =
            unsafe { CreateDIBSection(Some(dc.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                .context("create a bitmap for a tray icon")?;
        let bitmap = OwnedBitmap(bitmap);
        let len = size as usize * size as usize * 4;
        // SAFETY: the bitmap's memory is `len` bytes, as `info` describes, and nothing else
        // uses it until it is deleted below.
        let memory = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), len) };
        memory.fill(background);
        // SAFETY: the DC and the bitmap are live and owned here; the old object is put back.
        let old = unsafe { SelectObject(dc.0, HGDIOBJ(bitmap.0.0)) };
        // SAFETY: draws the owned icon copy into the selected bitmap.
        let drawn = unsafe {
            DrawIconEx(
                dc.0,
                0,
                0,
                self.handle,
                size as i32,
                size as i32,
                0,
                None,
                DI_NORMAL,
            )
        };
        // SAFETY: GDI may batch the drawing; the bits are read only after it is flushed.
        let _ = unsafe { GdiFlush() };
        // SAFETY: restores the DC's original bitmap so the owned one can be deleted.
        unsafe { SelectObject(dc.0, old) };
        drawn.context("draw a tray icon")?;
        Ok(memory.to_vec())
    }
}

impl Drop for IconImage {
    fn drop(&mut self) {
        // SAFETY: the copy was made by CopyIcon and is destroyed once.
        let _ = unsafe { DestroyIcon(self.handle) };
    }
}

struct MemoryDc(HDC);

impl MemoryDc {
    fn new() -> Result<Self> {
        // SAFETY: a memory DC compatible with the screen, deleted on drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(Error::last("create a drawing context"));
        }
        Ok(Self(dc))
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: created in `new`, deleted once.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        // SAFETY: created by CreateDIBSection and no longer selected into a DC.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

/// A press on an icon, as the notification area reports it to the icon's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    LeftDown,
    LeftDouble,
    LeftUp,
    RightDown,
    RightUp,
}

/// The longest gap between the two clicks of a double click.
#[must_use]
pub fn double_click_time() -> Duration {
    // SAFETY: no arguments.
    Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
}

/// The program of an icon that is about to be pressed for its menu.
#[derive(Debug, Default)]
pub struct MenuOwner {
    process: u32,
    /// Its windows that showed before the press.
    before: Vec<WindowId>,
}

/// What is in front once a program was told of a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InFront {
    /// The program, with a menu open.
    Menu,
    /// A window of the program the user can turn to.
    Window,
    /// The program, showing nothing new, or no window at all.
    Nothing,
    /// Another program, or this one.
    Another,
}

impl MenuOwner {
    #[must_use]
    pub fn of(icon: &TrayIcon) -> Self {
        let process = process_of(icon.owner());
        Self {
            process,
            before: apps::shown_by(process),
        }
    }

    #[must_use]
    pub fn in_front(&self) -> InFront {
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() };
        if front.is_invalid() {
            return InFront::Nothing;
        }
        if process_of(front) != self.process {
            return InFront::Another;
        }
        if WindowId::of(front).is_some_and(apps::is_user_window) {
            return InFront::Window;
        }
        // Programs draw their menus in windows of their own as often as Windows does it for
        // them, and those are not always the active window.
        let shows_more = apps::shown_by(self.process)
            .into_iter()
            .any(|window| !self.before.contains(&window));
        if shows_more {
            InFront::Menu
        } else {
            InFront::Nothing
        }
    }

    /// Lets the program bring a window to the front, until the user's next input. Works while
    /// this process may do so itself.
    pub fn allow_forward(&self) {
        allow_forward(self.process);
    }
}

fn allow_forward(process: u32) {
    // SAFETY: a plain call; it fails when this process may not set the foreground itself.
    let _ = unsafe { AllowSetForegroundWindow(process) };
}

/// 0 for a window that has gone.
fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a window that has gone leaves it.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

/// Tells the icon's program about a press, as Explorer would, at `at` in screen pixels. The
/// program may bring a window or a menu forward: this process lets it, since the press was
/// its user's.
pub fn press(icon: &TrayIcon, press: Press, at: PointPx) {
    if icon.callback == 0 {
        return;
    }
    let owner = icon.owner();
    let process = process_of(owner);
    if process == 0 {
        return;
    }
    allow_forward(process);
    let follow_up = icon.version >= VERSION_3;
    let messages: &[u32] = match press {
        Press::LeftDown => &[WM_LBUTTONDOWN],
        Press::LeftDouble => &[WM_LBUTTONDBLCLK],
        Press::LeftUp if follow_up => &[WM_LBUTTONUP, NIN_SELECT],
        Press::LeftUp => &[WM_LBUTTONUP],
        Press::RightDown => &[WM_RBUTTONDOWN],
        Press::RightUp if follow_up => &[WM_RBUTTONUP, WM_CONTEXTMENU],
        Press::RightUp => &[WM_RBUTTONUP],
    };
    for &message in messages {
        let (wparam, lparam) = if icon.version >= VERSION_4 {
            (
                pack(at.x as u16, at.y as u16),
                pack(message as u16, icon.id as u16),
            )
        } else {
            (icon.id as usize, message as usize)
        };
        // SAFETY: posts to the program's window without waiting for it, so a hung program
        // cannot stall the caller.
        let _ = unsafe {
            SendNotifyMessageW(
                owner,
                icon.callback,
                WPARAM(wparam),
                LPARAM(lparam as isize),
            )
        };
    }
}

fn pack(low: u16, high: u16) -> usize {
    usize::from(low) | (usize::from(high) << 16)
}

/// A tray icon message, read from the bytes shell32 sends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct NotifyData {
    owner: u32,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: String,
    state: u32,
    state_mask: u32,
    version: u32,
    guid: u128,
}

/// Reads a tray icon message: a signature, the command, then `NOTIFYICONDATA` with handles
/// as 32-bit values, the layout shell32 uses for 32- and 64-bit programs alike. Fields past
/// the end of a shorter message stay zero.
fn parse(bytes: &[u8]) -> Option<(u32, NotifyData)> {
    let u32_at = |offset: usize| {
        bytes
            .get(offset..offset + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let text_at = |offset: usize, chars: usize| {
        let units: Vec<u16> = bytes
            .get(offset..(offset + chars * 2).min(bytes.len()))
            .unwrap_or_default()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|&unit| unit != 0)
            .collect();
        String::from_utf16_lossy(&units)
    };
    if u32_at(0)? != SIGNATURE {
        return None;
    }
    let message = u32_at(4)?;
    const NID: usize = 8;
    let data = NotifyData {
        owner: u32_at(NID + 4)?,
        id: u32_at(NID + 8)?,
        flags: u32_at(NID + 12)?,
        callback: u32_at(NID + 16)?,
        icon: u32_at(NID + 20)?,
        tip: text_at(NID + 24, 128),
        state: u32_at(NID + 280).unwrap_or(0),
        state_mask: u32_at(NID + 284).unwrap_or(0),
        version: u32_at(NID + 800).unwrap_or(0),
        guid: bytes
            .get(NID + 936..NID + 952)
            .and_then(|b| b.try_into().ok())
            .map_or(0, u128::from_le_bytes),
    };
    Some((message, data))
}

/// Applies one message to the icons. Returns whether it was accepted, which is what the
/// program's `Shell_NotifyIcon` returns.
///
/// `places` remembers the order icons were first added in, removed ones included, so an icon
/// a program removes and adds again (as most do after `TaskbarCreated`) keeps its place.
fn apply(
    icons: &mut Vec<TrayIcon>,
    places: &mut Vec<IconKey>,
    message: u32,
    data: &NotifyData,
) -> Applied {
    let key = if data.flags & NIF_GUID != 0 {
        IconKey::Guid(data.guid)
    } else {
        IconKey::Window {
            owner: data.owner,
            id: data.id,
        }
    };
    let found = icons.iter().position(|icon| icon.key == key);
    match (message, found) {
        // A program adds its icons again after `TaskbarCreated`; one already known is updated.
        (NIM_ADD, Some(index)) | (NIM_MODIFY, Some(index)) => {
            if icons[index].update(data) {
                Applied::Changed
            } else {
                Applied::Unchanged
            }
        }
        (NIM_ADD, None) if icons.len() < MAX_ICONS => {
            let mut icon = TrayIcon::new(key, data);
            icon.update(data);
            let place = place_of(places, icons, key);
            let index = icons
                .iter()
                .position(|other| places.iter().position(|k| *k == other.key) > Some(place))
                .unwrap_or(icons.len());
            icons.insert(index, icon);
            Applied::Changed
        }
        (NIM_DELETE, Some(index)) => {
            icons.remove(index);
            Applied::Changed
        }
        (NIM_SETVERSION, Some(index)) => {
            icons[index].version = data.version;
            Applied::Unchanged
        }
        (NIM_SETFOCUS, Some(_)) => Applied::Unchanged,
        _ => Applied::Refused,
    }
}

/// What a tray icon message did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Applied {
    /// It names no icon this host has, or there is no room for a new one.
    Refused,
    Unchanged,
    /// The icons show differently: one came, went, or looks different.
    Changed,
}

/// The path of the program that owns `owner`, the 32-bit window value a program sent.
fn program_of(owner: u32) -> Option<Arc<str>> {
    let mut pid = 0;
    // SAFETY: a plain query; any window value is accepted, and `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(HWND(owner as usize as *mut _), Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    crate::apps::Process::open(pid)?.image_path().map(Arc::from)
}

/// The index of `key` in `places`, appended if new. Keys of icons gone are forgotten,
/// oldest first, once there are many.
fn place_of(places: &mut Vec<IconKey>, icons: &[TrayIcon], key: IconKey) -> usize {
    if let Some(place) = places.iter().position(|k| *k == key) {
        return place;
    }
    if places.len() >= 2 * MAX_ICONS
        && let Some(gone) = places
            .iter()
            .position(|k| icons.iter().all(|icon| icon.key != *k))
    {
        places.remove(gone);
    }
    places.push(key);
    places.len() - 1
}

/// What the tray thread shares with its owner.
#[derive(Debug, Default)]
struct Shared {
    icons: Mutex<Vec<TrayIcon>>,
    changed: AtomicBool,
    marks: Arc<taskband::Shared>,
}

/// The notification area. Dropping it closes the window; programs' messages then reach
/// Explorer directly, which has had every one of them all along.
#[derive(Debug)]
pub struct TrayHost {
    window: isize,
    shared: Arc<Shared>,
}

impl TrayHost {
    /// Starts the thread and its window, and puts the window in front of Explorer's, so
    /// programs find it first. `waker` is woken whenever the icons change.
    pub fn start(waker: Waker) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        let (ready, started) = mpsc::sync_channel::<Result<isize>>(1);
        let thread_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(thread_shared, waker, &ready))
            .map_err(|_| {
                Error::from_code("start the tray thread", windows::Win32::Foundation::E_FAIL)
            })?;
        let window = started.recv().map_err(|_| {
            Error::from_code("start the tray thread", windows::Win32::Foundation::E_FAIL)
        })??;
        let host = Self { window, shared };
        host.claim();
        Ok(host)
    }

    /// Makes sure programs find this window before Explorer's.
    ///
    /// A program's `Shell_NotifyIcon` sends its message to the first `Shell_TrayWnd` window
    /// in z-order, and Explorer moves its taskbar to the top whenever it shows or rearranges
    /// it, hidden or not. While Explorer's window is first, programs' messages reach only
    /// Explorer. So the tray thread raises this window when it is not first. The first claim
    /// asks every program to add its icons again, as Explorer does after it restarts, for the
    /// icons added before the window existed; later ones ask again only within the limits
    /// described at `MAX_ANNOUNCEMENTS`. Call it on any hint that Explorer's taskbar moved;
    /// when the window is already first it costs one lookup.
    pub fn claim(&self) {
        self.post_claim(0);
    }

    /// Claims the window after Explorer restarted: its new taskbar may hold icons this host
    /// has not seen, so a new round of announcements is allowed.
    pub fn claim_anew(&self) {
        self.post_claim(1);
    }

    fn post_claim(&self, anew: usize) {
        // SAFETY: posting to the window this host owns; a failure means the thread is gone.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLAIM, WPARAM(anew), LPARAM(0)) };
    }

    /// Gives the window the place of the taskbar, for programs that look at the tray
    /// window's rectangle to place their popups.
    pub fn set_bounds(&self, bounds: RectPx) {
        // SAFETY: the window is owned by the tray thread; the asynchronous form does not wait
        // for that thread, which may be forwarding a message to Explorer.
        let _ = unsafe {
            SetWindowPos(
                self.hwnd(),
                Some(HWND_TOPMOST),
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            )
        };
    }

    /// The icons to show, in the order they were added: hidden ones and those of programs
    /// that have closed without removing them are left out. `None` when nothing changed since
    /// the last call.
    pub fn take_icons(&self) -> Option<Vec<TrayIcon>> {
        if !self.shared.changed.swap(false, Ordering::AcqRel) {
            return None;
        }
        let icons = self
            .shared
            .icons
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Some(
            icons
                .iter()
                .filter(|icon| !icon.hidden() && icon.alive())
                .cloned()
                .collect(),
        )
    }

    /// What programs put on their taskbar buttons, by window. `None` when nothing changed since
    /// the last call.
    pub fn take_marks(&self) -> Option<HashMap<WindowId, Marks>> {
        self.shared.marks.take()
    }

    /// Has the programs of `windows` put their badges and progress on again, for those put on
    /// before this host was there. It is what Explorer tells a window when it has made its
    /// button.
    pub fn announce_buttons(&self, windows: &[WindowId]) {
        // SAFETY: the name is a valid constant string.
        let message = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        if message == 0 {
            return;
        }
        for window in windows {
            // SAFETY: does not wait for the window's thread; a window that is gone fails.
            let _ = unsafe { SendNotifyMessageW(window.hwnd(), message, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Marks the icons as changed, so the next `take_icons` lists them again; for when a
    /// program may have closed without removing its icon.
    pub fn recheck(&self) {
        self.shared.changed.store(true, Ordering::Release);
    }

    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        // The thread is not joined: it may be waiting on Explorer for a few seconds, and the
        // window is closed by its own thread as soon as it is free.
        // SAFETY: posting to a window of this process; a window that is gone fails quietly.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// The tray window's state, reached through its user data.
struct State {
    shared: Arc<Shared>,
    waker: Waker,
    /// How many times programs have been asked to add their icons again, and when last.
    announcements: Cell<u32>,
    last_announced: Cell<Option<Instant>>,
    /// An announcement waits for its timer.
    announce_pending: Cell<bool>,
    /// Since when Explorer's taskbar stays ahead however the window is raised.
    held_since: Cell<Option<Instant>>,
    /// See [`apply`].
    places: RefCell<Vec<IconKey>>,
    /// The hook that hears windows change order.
    reorder: Cell<Option<HWINEVENTHOOK>>,
}

thread_local! {
    /// The tray window of this thread and whether a claim is already posted to it. A WinEvent
    /// callback gets no user data, so the hook finds its window here; only the tray thread
    /// sets hooks with this callback.
    static CLAIM: Cell<(HWND, bool)> = const { Cell::new((HWND(std::ptr::null_mut()), false)) };
}

fn run(shared: Arc<Shared>, waker: Waker, ready: &mpsc::SyncSender<Result<isize>>) {
    let state = Box::new(State {
        shared,
        waker,
        announcements: Cell::new(0),
        last_announced: Cell::new(None),
        announce_pending: Cell::new(false),
        held_since: Cell::new(None),
        reorder: Cell::new(None),
        places: RefCell::new(Vec::new()),
    });
    let created = create_window(&state);
    let window = created.as_ref().map(|&hwnd| hwnd).map_err(|_| ());
    let _ = ready.send(created.map(|hwnd| hwnd.0 as isize));
    let Ok(window) = window else {
        return;
    };
    // Without it the dock shows no badges, and programs reach Explorer as before.
    let _taskband = Taskband::new(window, Arc::clone(&state.shared.marks), state.waker.clone());
    let mut message = MSG::default();
    // SAFETY: a standard message loop on the thread that owns the window; `state` outlives it
    // because the loop ends only after WM_DESTROY.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        // SAFETY: `message` was filled by GetMessageW.
        let _ = unsafe { TranslateMessage(&message) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&message) };
    }
    drop(state);
}

fn create_window(state: &State) -> Result<HWND> {
    // SAFETY: a null name returns this executable's module.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.context("find the module")?;
    let class = HSTRING::from(CLASS);
    let info = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(tray_proc),
        hInstance: instance.into(),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `info` is initialized and `class` outlives the call. Registering twice in one
    // process fails, which the window creation below then reports.
    unsafe { RegisterClassExW(&info) };
    // SAFETY: the class is registered; the state pointer stays valid until the window is
    // destroyed, because `run` keeps the box until its loop ends.
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            &class,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            Some(std::ptr::from_ref(state).cast()),
        )
    }
    .context("create the tray window")
}

unsafe extern "system" fn tray_proc(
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
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    // SAFETY: null or the state set above, which outlives the window (see `create_window`).
    let Some(state) = (unsafe { pointer.as_ref() }) else {
        // SAFETY: forwarding the unchanged arguments.
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    match message {
        WM_COPYDATA => copy_data(state, wparam, lparam),
        WM_COMMAND => {
            pass_command(wparam, lparam);
            LRESULT(0)
        }
        WM_FULL_SCREEN_BLOCK => {
            let _ = free_block(lparam);
            LRESULT(0)
        }
        WM_CLAIM => {
            if wparam.0 == 1 {
                state.announcements.set(0);
            }
            claim(hwnd, state);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANNOUNCE_TIMER => {
            // SAFETY: the timer belongs to this window.
            let _ = unsafe { KillTimer(Some(hwnd), ANNOUNCE_TIMER) };
            state.announce_pending.set(false);
            raise(hwnd);
            announce(state);
            LRESULT(0)
        }
        WM_DESTROY if state.reorder.get().is_some() => {
            if let Some(hook) = state.reorder.take() {
                // SAFETY: the hook was set by this thread and is removed once.
                let _ = unsafe { UnhookWinEvent(hook) };
            }
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: the window belongs to this thread.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            // SAFETY: clears this window's user data; the state is dropped by `run`.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            // SAFETY: forwarding the unchanged arguments.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // SAFETY: forwarding the unchanged arguments.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// See [`TrayHost::claim`].
fn claim(hwnd: HWND, state: &State) {
    CLAIM.set((hwnd, false));
    watch_reorder(state);
    taskband::lead(hwnd);
    let behind = raise(hwnd);
    let ahead = !behind || first() == Some(hwnd);
    let held_back = if ahead {
        state.held_since.take().map(|since| since.elapsed())
    } else {
        if state.held_since.get().is_none() {
            state.held_since.set(Some(Instant::now()));
        }
        // Programs would answer Explorer; the first announcement goes out all the same,
        // since nothing may move the window ahead before it.
        if state.announcements.get() > 0 {
            return;
        }
        None
    };
    if state.announce_pending.get() {
        return;
    }
    let since = state.last_announced.get().map(|at| at.elapsed());
    match announce_delay(state.announcements.get(), since, behind, held_back) {
        Some(Duration::ZERO) => announce(state),
        Some(delay) => {
            // SAFETY: a timer on this thread's own window.
            let set =
                unsafe { SetTimer(Some(hwnd), ANNOUNCE_TIMER, delay.as_millis() as u32, None) };
            state.announce_pending.set(set != 0);
        }
        None => {}
    }
}

/// Puts the window first among `Shell_TrayWnd` windows. Returns whether it was behind.
fn raise(hwnd: HWND) -> bool {
    let behind = first() != Some(hwnd);
    if behind {
        // SAFETY: the window belongs to this thread, so the call does not wait on another.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
    behind
}

/// The `Shell_TrayWnd` window programs find: the first.
fn first() -> Option<HWND> {
    // SAFETY: the class name is a valid constant string.
    unsafe { FindWindowW(&HSTRING::from(CLASS), PCWSTR::null()) }.ok()
}

/// Whether this process has a `Shell_TrayWnd` of its own, first or not.
pub(crate) fn hosted() -> bool {
    let class = HSTRING::from(CLASS);
    let mut after = None;
    // SAFETY: the class name is valid; `after` is null or the window found last. One that went
    // away meanwhile ends the search.
    while let Ok(window) = unsafe { FindWindowExW(None, after, &class, PCWSTR::null()) } {
        let mut process = 0;
        // SAFETY: `process` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if process == std::process::id() {
            return true;
        }
        after = Some(window);
    }
    false
}

/// When to ask programs for their icons again: now, after a delay, or not at all. `behind`
/// when Explorer's taskbar was ahead; `held_back`, how long it stayed ahead before the window
/// got ahead again. See `MAX_ANNOUNCEMENTS` and `HELD_BACK`.
fn announce_delay(
    announcements: u32,
    since_last: Option<Duration>,
    behind: bool,
    held_back: Option<Duration>,
) -> Option<Duration> {
    if held_back.is_some_and(|held| held >= HELD_BACK) {
        return Some(Duration::ZERO);
    }
    let Some(since_last) = since_last.filter(|_| announcements > 0) else {
        return Some(Duration::ZERO);
    };
    (behind && announcements < MAX_ANNOUNCEMENTS).then(|| ANNOUNCE_GAP.saturating_sub(since_last))
}

fn announce(state: &State) {
    state
        .announcements
        .set(state.announcements.get().saturating_add(1));
    state.last_announced.set(Some(Instant::now()));
    // SAFETY: the name is a valid constant string.
    let message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if message != 0 {
        // SAFETY: a broadcast that does not wait for other threads.
        let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, message, WPARAM(0), LPARAM(0)) };
    }
}

/// Hooks z-order changes, once. Explorer's taskbar moves ahead in reorders that other
/// processes cause too (the dock hiding it is one), so the hook listens to every process,
/// this one included. The events come only while windows change, and each burst costs one
/// lookup in [`claim`]; the raise there causes one more event, which finds the window first
/// and stops.
/// Without a hook the window is still claimed on the dock's other hints.
fn watch_reorder(state: &State) {
    if state.reorder.get().is_some() {
        return;
    }
    // SAFETY: the callback is a plain function valid for the process's life; the hook is
    // removed when the window is destroyed.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_REORDER,
            EVENT_OBJECT_REORDER,
            None,
            Some(on_reorder),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if !hook.is_invalid() {
        state.reorder.set(Some(hook));
    }
}

/// Windows changed order: claim the tray again, once for a burst.
unsafe extern "system" fn on_reorder(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let (window, pending) = CLAIM.get();
    if pending || window.is_invalid() {
        return;
    }
    CLAIM.set((window, true));
    // SAFETY: the window belongs to this thread and outlives the hook. If the post fails the
    // flag is cleared, so the next event tries again.
    if unsafe { PostMessageW(Some(window), WM_CLAIM, WPARAM(0), LPARAM(0)) }.is_err() {
        CLAIM.set((window, false));
    }
}

/// Passes the message to Explorer, then keeps what a tray icon message says.
///
/// A tray icon message is answered from this host's icons, not with Explorer's answer.
/// Programs that hear `TaskbarCreated` try `NIM_MODIFY` first and send `NIM_ADD` only when
/// that fails; Explorer, which has every icon, would let the modify succeed, and the icon
/// would never be added here. Any other message gets Explorer's answer.
fn copy_data(state: &State, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let forwarded = forward(wparam, lparam);
    // SAFETY: for WM_COPYDATA `lparam` points to a COPYDATASTRUCT that the system copied into
    // this process for the duration of the message; null is rejected.
    let Some(copy) = (unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() }) else {
        return forwarded;
    };
    if copy.dwData != COPY_NOTIFY_ICON
        || copy.lpData.is_null()
        || copy.cbData as usize > MAX_MESSAGE
    {
        return forwarded;
    }
    // SAFETY: the system copied `cbData` bytes to `lpData` for this message.
    let bytes =
        unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize) };
    let Some((message, data)) = parse(bytes) else {
        return forwarded;
    };
    let applied = {
        let mut icons = state
            .shared
            .icons
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = icons.len();
        icons.retain(TrayIcon::alive);
        let applied = apply(&mut icons, &mut state.places.borrow_mut(), message, &data);
        if icons.len() < before && applied == Applied::Unchanged {
            Applied::Changed
        } else {
            applied
        }
    };
    if applied == Applied::Changed {
        state.shared.changed.store(true, Ordering::Release);
        state.waker.wake();
    }
    LRESULT(isize::from(applied != Applied::Refused))
}

/// Frees a block of shared memory another process made for this one. Kept, each would cost a
/// handle here and an entry in the session's table of atoms, which outlives the process.
/// Returns whether it was one.
fn free_block(lparam: LPARAM) -> bool {
    if !is_shared_block(lparam) {
        return false;
    }
    let (block, process) = (HANDLE(lparam.0 as *mut _), std::process::id());
    // Any program can send any number, and freeing deletes the atom whatever it names. Only a
    // block made for this process can be mapped.
    // SAFETY: the call looks the atom up and returns null for one that names no block.
    let view = unsafe { SHLockShared(block, process) };
    if view.is_null() {
        return false;
    }
    // SAFETY: `view` came from `SHLockShared` and is not used after this.
    let _ = unsafe { SHUnlockShared(view) };
    // SAFETY: the block was made for this process, which is the one to free it.
    unsafe { SHFreeShared(block, process) }.is_ok()
}

/// Whether `lparam` can be a block from another process. Those are named by a global atom;
/// anything else would be taken for a pointer or a handle of this process.
pub(crate) fn is_shared_block(lparam: LPARAM) -> bool {
    (0xC000..=0xFFFF).contains(&lparam.0)
}

/// Passes a command for the taskbar on to Explorer's. `Shell.Application` sends "Run",
/// "minimize all" and others to the first `Shell_TrayWnd`, which is the host's.
fn pass_command(wparam: WPARAM, lparam: LPARAM) {
    let Some(explorer) = taskbar::primary() else {
        return;
    };
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a window that has gone gives 0.
    unsafe { GetWindowThreadProcessId(explorer, Some(&mut process)) };
    // Else a dialog Explorer opens would stay behind the other windows.
    // SAFETY: a plain call; it fails when this process may not set the foreground itself.
    let _ = unsafe { AllowSetForegroundWindow(process) };
    // SAFETY: posts two numbers.
    let _ = unsafe { PostMessageW(Some(explorer), WM_COMMAND, wparam, lparam) };
}

/// Sends the message on to Explorer's tray window and returns its answer; 0 when Explorer has
/// none or does not answer in time.
fn forward(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(explorer) = taskbar::primary() else {
        return LRESULT(0);
    };
    let mut result = 0usize;
    // SAFETY: the system copies the COPYDATASTRUCT `lparam` points to, and its data, to
    // Explorer; the wait is bounded and gives up on a hung Explorer.
    let sent = unsafe {
        SendMessageTimeoutW(
            explorer,
            WM_COPYDATA,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            FORWARD_TIMEOUT.as_millis() as u32,
            Some(&mut result),
        )
    };
    if sent.0 == 0 {
        LRESULT(0)
    } else {
        LRESULT(result as isize)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::DataExchange::{
        GlobalAddAtomW, GlobalDeleteAtom, GlobalGetAtomNameW,
    };

    use super::*;

    #[test]
    fn an_atom_of_another_program_is_left_alone() {
        // SAFETY: the name is a valid null-terminated constant.
        let atom = unsafe { GlobalAddAtomW(w!("LitebriskTrayTest")) };
        assert_ne!(atom, 0);
        assert!(!free_block(LPARAM(atom as isize)));
        let mut name = [0; 32];
        // SAFETY: the buffer is writable for its length.
        let length = unsafe { GlobalGetAtomNameW(atom, &mut name) };
        // SAFETY: added above, deleted once.
        unsafe { GlobalDeleteAtom(atom) };
        assert_eq!(length, 17);
    }

    #[test]
    fn only_an_atom_is_freed_as_a_shared_block() {
        assert!(is_shared_block(LPARAM(0xC1C0)));
        for other in [0, 0x2d8, 0xBFFF, 0x1_0000, 0x7ff6_1234_5678, -1] {
            assert!(!is_shared_block(LPARAM(other)), "{other:#x}");
        }
    }

    #[test]
    fn programs_are_asked_again_rarely() {
        let second = Duration::from_secs(1);
        assert_eq!(announce_delay(0, None, false, None), Some(Duration::ZERO));
        // Ahead of Explorer, nothing to ask.
        assert_eq!(announce_delay(1, Some(second), false, None), None);
        // Behind: not sooner than the gap after the last time.
        assert_eq!(
            announce_delay(1, Some(second), true, None),
            Some(ANNOUNCE_GAP - second)
        );
        assert_eq!(
            announce_delay(1, Some(ANNOUNCE_GAP * 2), true, None),
            Some(Duration::ZERO)
        );
        // And not more than the limit, however often Explorer gets ahead.
        assert_eq!(
            announce_delay(MAX_ANNOUNCEMENTS, Some(ANNOUNCE_GAP * 2), true, None),
            None
        );
        // A new round after Explorer restarted starts at once.
        assert_eq!(
            announce_delay(0, Some(second), true, None),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn programs_are_asked_again_after_explorer_held_the_place() {
        let long = Some(HELD_BACK);
        let short = Some(HELD_BACK / 10);
        // Past the limit, a long hold still asks once more.
        assert_eq!(
            announce_delay(MAX_ANNOUNCEMENTS, Some(HELD_BACK), true, long),
            Some(Duration::ZERO)
        );
        // A short turn, as while a panel opens, does not.
        assert_eq!(
            announce_delay(MAX_ANNOUNCEMENTS, Some(HELD_BACK), true, short),
            None
        );
    }

    fn message(command: u32, data: &NotifyData) -> Vec<u8> {
        let mut bytes = vec![0u8; 8 + 956];
        let mut put = |offset: usize, value: u32| {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        };
        put(0, SIGNATURE);
        put(4, command);
        put(8, 956);
        put(12, data.owner);
        put(16, data.id);
        put(20, data.flags);
        put(24, data.callback);
        put(28, data.icon);
        put(288, data.state);
        put(292, data.state_mask);
        put(808, data.version);
        for (i, unit) in data.tip.encode_utf16().enumerate() {
            bytes[32 + 2 * i..34 + 2 * i].copy_from_slice(&unit.to_le_bytes());
        }
        bytes[944..960].copy_from_slice(&data.guid.to_le_bytes());
        bytes
    }

    fn data(flags: u32) -> NotifyData {
        NotifyData {
            owner: 0x1234,
            id: 7,
            flags,
            callback: 0x8001,
            tip: "Sync: up to date".into(),
            state: NIS_HIDDEN,
            state_mask: NIS_HIDDEN,
            version: 4,
            guid: 0xfeed,
            ..NotifyData::default()
        }
    }

    #[test]
    fn reads_every_field() {
        let sent = data(NIF_MESSAGE | NIF_TIP | NIF_STATE);
        assert_eq!(parse(&message(NIM_ADD, &sent)), Some((NIM_ADD, sent)));
    }

    #[test]
    fn refuses_foreign_and_short_messages() {
        let mut bytes = message(NIM_ADD, &data(0));
        assert!(parse(&bytes[..20]).is_none());
        bytes[0] = 0;
        assert!(parse(&bytes).is_none());
        assert!(parse(&[]).is_none());
    }

    #[test]
    fn a_short_message_leaves_the_rest_zero() {
        let bytes = message(NIM_ADD, &data(NIF_TIP));
        let (_, read) = parse(&bytes[..40]).unwrap();
        assert_eq!(read.tip, "Sync");
        assert_eq!(read.version, 0);
    }

    #[test]
    fn a_tip_without_terminator_ends_at_its_field() {
        let mut sent = data(NIF_TIP);
        sent.tip = "x".repeat(200);
        let (_, read) = parse(&message(NIM_ADD, &sent)).unwrap();
        assert_eq!(read.tip.len(), 128);
    }

    #[test]
    fn icons_are_added_changed_and_removed() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        let mut sent = data(NIF_MESSAGE | NIF_TIP);
        assert_ne!(
            apply(&mut icons, &mut places, NIM_ADD, &sent),
            Applied::Refused
        );
        assert_eq!(icons[0].callback, 0x8001);
        sent.tip = "Syncing".into();
        sent.flags = NIF_TIP;
        assert_ne!(
            apply(&mut icons, &mut places, NIM_MODIFY, &sent),
            Applied::Refused
        );
        assert_eq!(icons[0].tip, "Syncing");
        assert_ne!(
            apply(&mut icons, &mut places, NIM_SETVERSION, &sent),
            Applied::Refused
        );
        assert_eq!(icons[0].version, 4);
        assert_ne!(
            apply(&mut icons, &mut places, NIM_DELETE, &sent),
            Applied::Refused
        );
        assert!(icons.is_empty());
        assert_eq!(
            apply(&mut icons, &mut places, NIM_MODIFY, &sent),
            Applied::Refused
        );
        assert_eq!(
            apply(&mut icons, &mut places, NIM_DELETE, &sent),
            Applied::Refused
        );
    }

    #[test]
    fn an_icon_added_again_keeps_its_place() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        let mut sent = [data(NIF_TIP), data(NIF_TIP), data(NIF_TIP)];
        for (id, data) in sent.iter_mut().enumerate() {
            data.id = id as u32;
            apply(&mut icons, &mut places, NIM_ADD, data);
        }
        apply(&mut icons, &mut places, NIM_DELETE, &sent[0]);
        apply(&mut icons, &mut places, NIM_DELETE, &sent[1]);
        apply(&mut icons, &mut places, NIM_ADD, &sent[1]);
        apply(&mut icons, &mut places, NIM_ADD, &sent[0]);
        let ids: Vec<u32> = icons.iter().map(|icon| icon.id).collect();
        assert_eq!(ids, [0, 1, 2]);
    }

    #[test]
    fn adding_a_known_icon_updates_it() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        apply(&mut icons, &mut places, NIM_ADD, &data(NIF_TIP));
        let mut again = data(NIF_TIP);
        again.tip = "Again".into();
        assert_ne!(
            apply(&mut icons, &mut places, NIM_ADD, &again),
            Applied::Refused
        );
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].tip, "Again");
    }

    #[test]
    fn a_guid_names_the_icon_whatever_its_window() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        apply(&mut icons, &mut places, NIM_ADD, &data(NIF_GUID));
        let mut moved = data(NIF_GUID | NIF_TIP);
        moved.owner = 0x9999;
        assert_ne!(
            apply(&mut icons, &mut places, NIM_MODIFY, &moved),
            Applied::Refused
        );
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].owner, 0x9999);
    }

    #[test]
    fn state_changes_only_the_masked_bits() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        apply(&mut icons, &mut places, NIM_ADD, &data(NIF_STATE));
        assert!(icons[0].hidden());
        let mut shown = data(NIF_STATE);
        shown.state = 0;
        apply(&mut icons, &mut places, NIM_MODIFY, &shown);
        assert!(!icons[0].hidden());
        let mut unmasked = data(NIF_STATE);
        unmasked.state_mask = 0;
        apply(&mut icons, &mut places, NIM_MODIFY, &unmasked);
        assert!(!icons[0].hidden());
    }

    #[test]
    fn the_number_of_icons_is_bounded() {
        let mut icons = Vec::new();
        let mut places = Vec::new();
        for id in 0..MAX_ICONS as u32 + 5 {
            let mut sent = data(0);
            sent.id = id;
            apply(&mut icons, &mut places, NIM_ADD, &sent);
        }
        assert_eq!(icons.len(), MAX_ICONS);
    }

    #[test]
    fn a_missing_icon_handle_gives_no_image() {
        assert!(IconImage::copy(0).is_none());
        assert!(IconImage::copy(0x7fff_fff0).is_none());
    }

    #[test]
    fn a_lasting_name_survives_a_restart() {
        let mut by_guid = TrayIcon::new(IconKey::Guid(0xfeed), &data(0));
        assert_eq!(
            by_guid.lasting_name().as_deref(),
            Some("{0000000000000000000000000000feed}")
        );
        by_guid.key = IconKey::Window { owner: 1, id: 7 };
        by_guid.program = Some(Arc::from(r"C:\Apps\Sync.exe"));
        assert_eq!(
            by_guid.lasting_name().as_deref(),
            Some(r"c:\apps\sync.exe#7")
        );
        by_guid.program = None;
        assert_eq!(by_guid.lasting_name(), None);
    }

    #[test]
    fn only_a_visible_change_counts() {
        use windows::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, IDI_WARNING, LoadIconW};
        // SAFETY: shared system icons; they are copied, not destroyed.
        let app = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        // SAFETY: as above.
        let warning = unsafe { LoadIconW(None, IDI_WARNING) }.unwrap();
        let mut icons = Vec::new();
        let mut places = Vec::new();
        let mut sent = data(NIF_ICON | NIF_TIP);
        sent.icon = app.0 as usize as u32;
        assert_eq!(
            apply(&mut icons, &mut places, NIM_ADD, &sent),
            Applied::Changed
        );
        sent.tip = "Down: 2 MB/s".into();
        assert_eq!(
            apply(&mut icons, &mut places, NIM_MODIFY, &sent),
            Applied::Unchanged
        );
        assert_eq!(icons[0].tip, "Down: 2 MB/s");
        sent.icon = warning.0 as usize as u32;
        assert_eq!(
            apply(&mut icons, &mut places, NIM_MODIFY, &sent),
            Applied::Changed
        );
        sent.flags = NIF_STATE;
        assert_eq!(
            apply(&mut icons, &mut places, NIM_MODIFY, &sent),
            Applied::Changed
        );
        assert!(icons[0].hidden());
        assert_eq!(
            apply(&mut icons, &mut places, NIM_SETVERSION, &sent),
            Applied::Unchanged
        );
    }

    #[test]
    fn a_system_icon_is_drawn_with_alpha() {
        use windows::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};
        // SAFETY: a shared system icon; it is copied, not destroyed.
        let shared = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        let image = IconImage::copy(shared.0 as usize as u32).unwrap();
        let pixels = image.own_pixels().unwrap();
        // 32 at 100 % scale, more above.
        assert!(pixels.width >= 32 && pixels.width == pixels.height);
        assert_eq!(
            pixels.data.len(),
            (pixels.width * pixels.height * 4) as usize
        );
        let alphas: Vec<u8> = pixels
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .collect();
        assert!(alphas.contains(&0) && alphas.contains(&255));
        assert!(
            pixels
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|&c| c <= p[3]))
        );
    }
}
