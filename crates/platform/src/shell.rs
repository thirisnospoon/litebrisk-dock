//! Shell items: their icons, launching them, and the taskbar's pinned shortcuts.
//!
//! The calls here can block on the disk, the network or a shell extension; call them from a
//! worker thread that has entered an [`Apartment`].

use std::collections::HashMap;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_CANCELLED, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_FileDescription, PKEY_Link_TargetParsingPath,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, DesktopWallpaper, FOLDERID_CommonPrograms, FOLDERID_Programs,
    FOLDERID_RoamingAppData, FOLDERID_Windows, IDesktopWallpaper, IEnumShellItems, IShellDispatch4,
    IShellItem, IShellItem2, IShellItemImageFactory, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC,
    SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_PIDL, SHGFI_SYSICONINDEX,
    SHGSI_SYSICONINDEX, SHGetFileInfoW, SHGetIDListFromObject, SHGetKnownFolderPath,
    SHGetStockIconInfo, SHOpenFolderAndSelectItems, SHSTOCKICONINFO, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, SIID_DOCNOASSOC, SIIGBF, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
    SIIGBF_THUMBNAILONLY, Shell, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::error::Context;
use crate::{Error, Result};

/// COM on this thread, in a single-threaded apartment as the shell expects. Leaves it on drop.
#[derive(Debug)]
pub struct Apartment {
    _not_send: PhantomData<*const ()>,
}

impl Apartment {
    pub fn enter() -> Result<Self> {
        // SAFETY: initializes COM for this thread; balanced by CoUninitialize in `Drop`, which
        // runs on the same thread because `Apartment` is not `Send`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .context("start COM")?;
        Ok(Self {
            _not_send: PhantomData,
        })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx in `enter` on this thread.
        unsafe { CoUninitialize() };
    }
}

/// An image as rows of premultiplied BGRA pixels, top row first.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pixels")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// The largest icon the shell is asked for; larger requests are clamped.
const MAX_ICON: u32 = 256;
/// The most programs looked through for one.
const MOST_ENTRIES: usize = 2000;

/// The icon of the shell item `name` (a path or a `shell:` name), `size` pixels square, scaled
/// by the shell from the closest size the item has; smaller when it only has a small one.
///
/// A shortcut may name an icon file that is not there, which some installers leave behind. The
/// shell then has only a blank sheet of paper, and the icon is that of the program it opens.
pub fn icon(name: &str, size: u32) -> Result<Pixels> {
    let size = size.clamp(16, MAX_ICON);
    let item = item(name)?;
    let pixels = item_image(&item, size, SIIGBF_ICONONLY)?;
    if is_blank(&item)
        && let Some(own) = target_icon(&item, size)
    {
        return Ok(own);
    }
    without_frame(&item, pixels)
}

/// The icon of the program a shortcut opens, when it has one.
fn target_icon(shortcut: &IShellItem2, size: u32) -> Option<Pixels> {
    // SAFETY: a known key; the string returned is taken and freed by `take_co_string`.
    let target = unsafe { shortcut.GetString(&PKEY_Link_TargetParsingPath) }
        .ok()
        .map(take_co_string)?;
    let program = item(&target).ok().filter(|program| !is_blank(program))?;
    let pixels = item_image(&program, size, SIIGBF_ICONONLY).ok()?;
    without_frame(&program, pixels).ok()
}

/// Whether the shell shows the item as a file nothing opens. Its icons are numbered, and that
/// one has a number that can be asked for.
fn is_blank(item: &IShellItem2) -> bool {
    let mut stock = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a valid out structure whose size is set; no icon handle is asked for.
    if unsafe { SHGetStockIconInfo(SIID_DOCNOASSOC, SHGSI_SYSICONINDEX, &mut stock) }.is_err() {
        return false;
    }
    // SAFETY: a live item; the list returned is freed below.
    let Ok(list) = (unsafe { SHGetIDListFromObject(item) }) else {
        return false;
    };
    let mut info = SHFILEINFOW::default();
    // SAFETY: with SHGFI_PIDL the first argument is an item list; `info` is a valid out buffer
    // of the size given.
    let read = unsafe {
        SHGetFileInfoW(
            PCWSTR(list.cast()),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX,
        )
    };
    // SAFETY: allocated by the call above and freed once.
    unsafe { CoTaskMemFree(Some(list.cast())) };
    read != 0 && info.iIcon == stock.iSysImageIndex
}

/// The size up to which the shell gives a small icon as it is.
const PLAIN_ICON: u32 = 48;

/// Asked for a large icon of an item that only has a small one, the shell draws the small one
/// in the middle of a thin frame; this gives the small one instead.
fn without_frame(item: &IShellItem2, pixels: Pixels) -> Result<Pixels> {
    if pixels.width > PLAIN_ICON && is_framed(&pixels) {
        item_image(item, PLAIN_ICON, SIIGBF_ICONONLY)
    } else {
        Ok(pixels)
    }
}

/// Whether there is a line along every edge and nothing right inside it.
fn is_framed(pixels: &Pixels) -> bool {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    let alpha = |x: usize, y: usize| pixels.data[(y * width + x) * 4 + 3];
    let gap = width.min(height) / 12;
    if gap < 3 || width != height {
        return false;
    }
    let line = (gap..width - gap).all(|at| {
        [
            (0..gap).any(|d| alpha(at, d) > 0),
            (0..gap).any(|d| alpha(at, width - 1 - d) > 0),
            (0..gap).any(|d| alpha(d, at) > 0),
            (0..gap).any(|d| alpha(width - 1 - d, at) > 0),
        ]
        .iter()
        .all(|drawn| *drawn)
    });
    line && (gap..width - gap).all(|at| {
        alpha(at, gap) == 0
            && alpha(at, width - 1 - gap) == 0
            && alpha(gap, at) == 0
            && alpha(width - 1 - gap, at) == 0
    })
}

/// A small copy of the picture on the desktop of the monitor with this device path
/// ([`Monitor::id`](crate::monitor::Monitor::id)), at most 256 pixels on a side, opaque.
/// `None` when the desktop there shows a plain colour.
pub fn wallpaper(monitor: &str) -> Result<Option<Pixels>> {
    // SAFETY: a known class; COM is initialized on this thread (see the module's note).
    let desktop: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
            .context("read the wallpaper")?;
    // SAFETY: the id outlives the call; the string returned is taken and freed below.
    let path = unsafe { desktop.GetWallpaper(&HSTRING::from(monitor)) }
        .map(take_co_string)
        .context("read the wallpaper")?;
    if path.is_empty() {
        return Ok(None);
    }
    let mut pixels = image(&path, MAX_ICON, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT)?;
    // Pictures without transparency come with any alpha.
    for pixel in pixels.data.as_chunks_mut::<4>().0 {
        pixel[3] = u8::MAX;
    }
    Ok(Some(pixels))
}

fn image(name: &str, size: u32, kind: SIIGBF) -> Result<Pixels> {
    item_image(&item(name)?, size, kind)
}

fn item(name: &str) -> Result<IShellItem2> {
    // SAFETY: the name outlives the call; no bind context.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }
        .context("find the shell item")
}

/// Waits, for a short time, when the shell is still getting the image ready.
fn item_image(item: &IShellItem2, size: u32, kind: SIIGBF) -> Result<Pixels> {
    /// The `windows` crate has it only among the calls of the URL moniker library.
    const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32 as i32);
    const WAIT: Duration = Duration::from_millis(20);
    const ATTEMPTS: usize = 25;
    let factory: IShellItemImageFactory = item.cast().context("find the item's image")?;
    let edge = size as i32;
    // SAFETY: plain values; the returned bitmap is owned below.
    let image = || unsafe { factory.GetImage(SIZE { cx: edge, cy: edge }, kind) };
    let mut bitmap = image();
    for _ in 1..ATTEMPTS {
        match &bitmap {
            Err(error) if error.code() == E_PENDING => std::thread::sleep(WAIT),
            _ => break,
        }
        bitmap = image();
    }
    let bitmap = bitmap.context("get the item's image")?;
    let bitmap = Bitmap(bitmap);
    read_pixels(&bitmap)
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the bitmap was returned to us by GetImage and is deleted once.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

fn read_pixels(bitmap: &Bitmap) -> Result<Pixels> {
    let mut info = BITMAP::default();
    // SAFETY: `info` is a valid out buffer of the size given.
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0.0),
            size_of::<BITMAP>() as i32,
            Some(std::ptr::from_mut(&mut info).cast()),
        )
    };
    if read == 0 || info.bmWidth <= 0 || info.bmHeight == 0 {
        return Err(Error::last("read the icon's size"));
    }
    let width = info.bmWidth.unsigned_abs();
    let height = info.bmHeight.unsigned_abs();
    if width > MAX_ICON || height > MAX_ICON {
        return Err(Error::from_code(
            "read the icon",
            windows::Win32::Foundation::E_UNEXPECTED,
        ));
    }
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // Negative: rows top to bottom.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: a screen DC, released below.
    let dc = unsafe { GetDC(None) };
    // SAFETY: `data` holds exactly `height` rows of `width` 32-bit pixels as `header` describes.
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap.0,
            0,
            height,
            Some(data.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: the DC was obtained above for the screen.
    unsafe { ReleaseDC(None, dc) };
    if lines != height as i32 {
        return Err(Error::last("read the icon's pixels"));
    }
    premultiply_if_straight(&mut data);
    Ok(Pixels {
        width,
        height,
        data,
    })
}

/// The shell hands out icons with either straight or premultiplied alpha depending on where
/// the icon came from. In premultiplied pixels no colour channel exceeds alpha; if any does,
/// the image is straight and is converted.
fn premultiply_if_straight(data: &mut [u8]) {
    let straight = data
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
    if !straight {
        return;
    }
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

/// A program in the shell's list of installed ones, as the Start menu shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// What names it in that list: an AppUserModelID or a path.
    pub id: String,
    pub name: String,
    /// It serves the system or a developer rather than being a program people open: a part of
    /// Windows, a console prepared for a tool, a second way to start a program listed anyway,
    /// the settings or the updater of something else.
    pub tool: bool,
    /// The product it came with, by its folder in the Start menu, when that has several
    /// programs. Never for a tool.
    pub suite: Option<String>,
}

/// The shell name of the program with this id, for [`icon`] and [`launch`].
#[must_use]
pub fn program_item(id: &str) -> String {
    format!(r"shell:AppsFolder\{id}")
}

/// The installed programs, desktop and Store ones alike, at most `limit`. What the list holds
/// besides programs is left out: documents, web pages, folders and uninstallers.
pub fn programs(limit: usize) -> Result<Vec<Program>> {
    let found = entries(limit)?;
    // SAFETY: a known folder id; the string returned is taken and freed by `take_co_string`.
    let windows = unsafe { SHGetKnownFolderPath(&FOLDERID_Windows, KF_FLAG_DEFAULT, None) }
        .map(take_co_string)
        .context("find the Windows folder")?;
    let gone = |target: &str| {
        Path::new(target).is_absolute() && matches!(Path::new(target).try_exists(), Ok(false))
    };
    Ok(sort_out(found, &windows, gone, &menu_folders()))
}

/// What Windows may know the program at `exe` as when its windows name no AppUserModelID: the
/// ids of its entries in the list of programs, then its path. Looking through the list takes
/// tenths of a second.
pub fn program_ids(exe: &str) -> Result<Vec<String>> {
    let wanted = exe.to_lowercase();
    let mut ids: Vec<String> = entries(MOST_ENTRIES)?
        .into_iter()
        .filter(|entry| entry.target.to_lowercase() == wanted)
        .map(|entry| entry.id)
        .collect();
    ids.push(exe.to_owned());
    Ok(ids)
}

fn entries(limit: usize) -> Result<Vec<Entry>> {
    // SAFETY: the name outlives the call; no bind context.
    let folder: IShellItem =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None) }
            .context("find the list of programs")?;
    // SAFETY: a known handler id; no bind context.
    let list: IEnumShellItems =
        unsafe { folder.BindToHandler(None, &BHID_EnumItems) }.context("list the programs")?;
    let mut found = Vec::new();
    while found.len() < limit {
        let mut next = [None];
        let mut fetched = 0;
        // SAFETY: room for the one item asked for; `fetched` is a valid out pointer.
        if unsafe { list.Next(&mut next, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        let [Some(item)] = next else { break };
        found.extend(entry(&item));
    }
    Ok(found)
}

/// The folder of the Start menu each shortcut is in, by the shortcut's name in lower case; the
/// outermost one when they are nested. A name found in two folders says nothing and is left
/// out, as is a folder that cannot be read.
fn menu_folders() -> HashMap<String, String> {
    /// Far past any real menu.
    const MOST_FOLDERS: usize = 1000;
    let mut found: HashMap<String, Option<String>> = HashMap::new();
    for root in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
        let Ok(root) = known_folder(root) else {
            continue;
        };
        let mut waiting = vec![(root, None::<String>)];
        for _ in 0..MOST_FOLDERS {
            let Some((folder, outermost)) = waiting.pop() else {
                break;
            };
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    waiting.push((path, outermost.clone().or(Some(name))));
                } else if let Some(outermost) = &outermost {
                    found
                        .entry(name.to_lowercase())
                        .and_modify(|other| {
                            if other.as_ref() != Some(outermost) {
                                *other = None;
                            }
                        })
                        .or_insert_with(|| Some(outermost.clone()));
                }
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(name, folder)| Some((name, folder?)))
        .collect()
}

/// An entry of the list of programs.
#[derive(Debug, Clone)]
struct Entry {
    id: String,
    name: String,
    /// What it opens; empty for a Store program.
    target: String,
}

/// Leaves out what is not a program and a second entry for the same one, marks the tools, and
/// finds the programs of one product by `menu`, the Start menu's folders (see
/// [`menu_folders`]).
fn sort_out(
    found: Vec<Entry>,
    windows: &str,
    gone: impl Fn(&str) -> bool,
    menu: &HashMap<String, String>,
) -> Vec<Program> {
    let found: Vec<Entry> = found
        .into_iter()
        .filter(|entry| opens_program(&entry.target))
        .collect();
    // Windows makes up an id for a shortcut whose program it cannot tell by its path alone,
    // as when it starts one with arguments.
    let made_up = |entry: &Entry| entry.id.starts_with("Microsoft.AutoGenerated.");
    let same =
        |a: &Entry, b: &Entry| !a.target.is_empty() && a.target.eq_ignore_ascii_case(&b.target);
    let repeats = |at: usize, entry: &Entry| {
        found.iter().enumerate().any(|(other_at, other)| {
            // Of two alike the one with an id of its own stays, as its windows carry that id.
            let better = other.id != other.target && entry.id == entry.target;
            let earlier = (other.id == other.target) == (entry.id == entry.target) && other_at < at;
            same(entry, other) && entry.name == other.name && (better || earlier)
        })
    };
    let kept: Vec<(&Entry, bool)> = found
        .iter()
        .enumerate()
        .filter(|(at, entry)| !repeats(*at, entry))
        .map(|(_, entry)| {
            // The program itself has an id of its own, or the name of the product's folder.
            let product = menu.get(&entry.name.to_lowercase());
            let second = found.iter().any(|other| {
                let main = made_up(entry) && !made_up(other)
                    || product.is_some_and(|product| *product == other.name);
                other.id != entry.id && main && same(entry, other)
            });
            let tool =
                second || is_tool(entry, windows) || serves(&entry.name) || gone(&entry.target);
            (entry, tool)
        })
        .collect();
    let folder = |&(entry, tool): &(&Entry, bool)| {
        menu.get(&entry.name.to_lowercase())
            // A store's games are not parts of the store.
            .filter(|_| !tool && !entry.target.contains("://"))
            .filter(|folder| !COMMON_FOLDERS.contains(&folder.as_str()))
    };
    let folders: Vec<Option<&String>> = kept.iter().map(folder).collect();
    kept.iter()
        .zip(&folders)
        .map(|((entry, tool), folder)| {
            // Web apps share a folder too, but all open the browser: programs of their own.
            let several = kept
                .iter()
                .zip(&folders)
                .filter(|(_, other)| *other == folder)
                .any(|((other, _), _)| !same(entry, other));
            let several = several && folder.is_some();
            Program {
                id: entry.id.clone(),
                name: entry.name.clone(),
                tool: *tool,
                suite: folder.filter(|_| several).cloned(),
            }
        })
        .collect()
}

/// Folders of the Start menu that hold programs of any product.
const COMMON_FOLDERS: [&str; 3] = ["Accessories", "Maintenance", "Startup"];

/// Whether a name says that the program looks after another one. Only English names do; the
/// rest stay among the programs.
fn serves(name: &str) -> bool {
    const ENDS: [&str; 13] = [
        " activation manager",
        " cmd",
        " command prompt",
        " configuration",
        " control panel",
        " diagnostics",
        " install manager",
        " installer",
        " library manager",
        " settings",
        " setup",
        " uninstaller",
        " updater",
    ];
    let name = name.to_lowercase();
    ENDS.iter().any(|end| name.ends_with(end))
}

fn is_tool(entry: &Entry, windows: &str) -> bool {
    /// The publisher part of the ids of packages that are parts of Windows; programs that
    /// only come with it, such as Calculator, have another.
    const PART_OF_WINDOWS: &str = "_cw5n1h2txyewy!";
    const SETTINGS: &str = "windows.immersivecontrolpanel_";
    const EXPLORER: &str = "::{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
    let id = entry.id.to_lowercase();
    let target = entry.target.to_lowercase();
    if target.is_empty() {
        return id.contains(PART_OF_WINDOWS) && !id.starts_with(SETTINGS);
    }
    if target.starts_with("::") {
        return target != EXPLORER;
    }
    if target.contains("://") {
        return false;
    }
    let in_windows = target
        .strip_prefix(&windows.to_lowercase())
        .is_some_and(|rest| rest.starts_with('\\'));
    in_windows
        || target.contains(r"\windows kits\")
        || !(target.ends_with(".exe") || target.ends_with(".appref-ms"))
}

fn entry(item: &IShellItem) -> Option<Entry> {
    let named = |form: SIGDN| {
        // SAFETY: a known form; the string returned is taken and freed by `take_co_string`.
        unsafe { item.GetDisplayName(form) }
            .ok()
            .map(take_co_string)
            .filter(|text| !text.is_empty())
    };
    let id = named(SIGDN_PARENTRELATIVEPARSING)?;
    let name = named(SIGDN_NORMALDISPLAY)?;
    // SAFETY: a known key; the string returned is taken and freed by `take_co_string`.
    let target = item
        .cast::<IShellItem2>()
        .ok()
        .and_then(|item| unsafe { item.GetString(&PKEY_Link_TargetParsingPath) }.ok())
        .map(take_co_string)
        .unwrap_or_default();
    Some(Entry { id, name, target })
}

/// Whether a target from the list of programs is one. Store programs have no target; a few
/// parts of Windows have a class id (`::{...}`), and games may have an address of their
/// store's (`steam://`).
fn opens_program(target: &str) -> bool {
    let target = target.to_lowercase();
    if target.is_empty() || target.starts_with("::") {
        return true;
    }
    if let Some((scheme, _)) = target.split_once("://") {
        return !matches!(scheme, "http" | "https" | "file");
    }
    let (folder, file) = target.rsplit_once('\\').unwrap_or(("", &target));
    let Some((stem, extension)) = file.rsplit_once('.') else {
        return false;
    };
    let runs = matches!(
        extension,
        "exe" | "msc" | "bat" | "cmd" | "com" | "cpl" | "ps1" | "vbs" | "jar" | "appref-ms"
    );
    let removes = stem.starts_with("unins")
        || stem == "unwise"
        || stem == "msiexec"
        || folder.ends_with(r"\uninstall");
    runs && !removes
}

/// What the user knows the shell item `name` as. A bare program goes by the description in its
/// version information, as in Task Manager, when it has one.
pub fn title(name: &str) -> Result<String> {
    const READ: &str = "read an app's name";
    // SAFETY: the string outlives the call; no bind context.
    let item: IShellItem2 =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }.context(READ)?;
    let program = Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    if program {
        // SAFETY: a known key; the string is freed by `take_co_string`.
        if let Ok(text) = unsafe { item.GetString(&PKEY_FileDescription) } {
            let description = take_co_string(text);
            if !description.trim().is_empty() {
                return Ok(description);
            }
        }
        if let Some(stem) = Path::new(name).file_stem() {
            return Ok(stem.to_string_lossy().into_owned());
        }
    }
    // SAFETY: a query on a live item; the string is freed by `take_co_string`.
    let text = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.context(READ)?;
    Ok(take_co_string(text))
}

/// Opens the shell item `name` as a double click in Explorer would.
pub fn launch(name: &str) -> Result<()> {
    execute(name, PCWSTR::null()).context("open the item")
}

/// Opens it as administrator. Windows asks the user, whose refusal is not an error.
pub fn launch_elevated(name: &str) -> Result<()> {
    match execute(name, w!("runas")) {
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
        result => result.context("open the item as administrator"),
    }
}

/// Opens the folder a file is in, with the file selected.
pub fn reveal(path: &str) -> Result<()> {
    const SHOW: &str = "show the file in its folder";
    // SAFETY: the name outlives the call.
    let item: IShellItem2 =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.context(SHOW)?;
    // SAFETY: a live item; the list is freed below.
    let list = unsafe { SHGetIDListFromObject(&item) }.context(SHOW)?;
    // SAFETY: `list` is a full id list; without children it names the item to select.
    let shown = unsafe { SHOpenFolderAndSelectItems(list, None, 0) };
    // SAFETY: the list was allocated for this caller and is freed once.
    unsafe { CoTaskMemFree(Some(list.cast())) };
    shown.context(SHOW)
}

/// Shows the desktop, or brings the windows back, as the end of the taskbar does.
pub fn toggle_desktop() -> Result<()> {
    const ACTION: &str = "show the desktop";
    // SAFETY: a registered class of this thread's apartment.
    let shell: IShellDispatch4 =
        unsafe { CoCreateInstance(&Shell, None, CLSCTX_ALL) }.context(ACTION)?;
    // SAFETY: a live interface.
    unsafe { shell.ToggleDesktop() }.context(ACTION)
}

fn execute(name: &str, verb: PCWSTR) -> windows::core::Result<()> {
    let file = HSTRING::from(name);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The worker thread may go on to other work right away; NOASYNC finishes the launch
        // inside the call.
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` is initialized, and `file` and the verb outlive the call.
    unsafe { ShellExecuteExW(&mut info) }
}

/// The shortcuts pinned to the Windows taskbar, sorted by name. Empty if there are none.
///
/// Windows keeps the taskbar's own order elsewhere, in a format it does not document.
pub fn taskbar_pins() -> Result<Vec<PathBuf>> {
    let folder = known_folder(&FOLDERID_RoamingAppData)?
        .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(Error::last("list the taskbar's pins")),
    };
    let mut pins: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        })
        .take(256)
        .collect();
    pins.sort_by_key(|path| path.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    Ok(pins)
}

/// What names the app a shell item opens, the same way a window's app is named (ADR 0005).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppIdentity {
    /// The item's AppUserModelID: a shortcut's own, or a Store app's.
    pub app_id: Option<String>,
    /// The program the item starts: a shortcut's target, or the item itself when it is one.
    pub exe: Option<String>,
}

/// The identity of the item at shell parsing name `name`.
pub fn identity(name: &str) -> Result<AppIdentity> {
    // SAFETY: the name outlives the call.
    let item: IShellItem2 = unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }
        .context("find the item")?;
    let read = |key| {
        // SAFETY: a known key; the string returned is taken and freed by `take_co_string`.
        unsafe { item.GetString(key) }
            .ok()
            .map(take_co_string)
            .filter(|text| !text.is_empty())
    };
    let app_id = read(&PKEY_AppUserModel_ID);
    // File Explorer's own shortcut leads to a part of Windows and gives its name, not a path.
    let target =
        read(&PKEY_Link_TargetParsingPath).filter(|target| Path::new(target).is_absolute());
    let exe = target.or_else(|| {
        name.to_ascii_lowercase()
            .ends_with(".exe")
            .then(|| name.to_owned())
    });
    Ok(AppIdentity { app_id, exe })
}

/// A shell name that opens the app with these ids: its entry in the Start menu's app list
/// when it has one (a Store app, a web app), else its program. `None` when neither exists.
#[must_use]
pub fn app_item(app_id: Option<&str>, exe: Option<&str>) -> Option<String> {
    let listed = app_id
        .map(|id| format!(r"shell:AppsFolder\{id}"))
        .filter(|name| {
            // SAFETY: the name outlives the call; the item is released when dropped.
            unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(name), None) }
                .is_ok()
        });
    listed.or_else(|| exe.map(str::to_owned))
}

/// Copies a string the shell allocated with `CoTaskMemAlloc` and frees it.
pub(crate) fn take_co_string(text: PWSTR) -> String {
    // SAFETY: `text` is a valid NUL-terminated string from the allocating call.
    let copy = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: the string was allocated with CoTaskMemAlloc and is not used after this.
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    copy
}

pub(crate) fn known_folder(id: &GUID) -> Result<PathBuf> {
    // SAFETY: the folder id is a valid value; the returned string is freed below.
    let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }
        .context("find a folder of Windows")?;
    // SAFETY: `raw` is a null-terminated string allocated by the shell.
    let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe { raw.as_wide() }));
    // SAFETY: the string was allocated with CoTaskMemAlloc and is freed once.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_goes_by_its_description() {
        let _apartment = Apartment::enter().unwrap();
        let title = title(r"C:\Windows\explorer.exe").unwrap();
        // In the language of this Windows, so only its shape is known.
        assert!(!title.trim().is_empty());
        assert!(!title.to_lowercase().ends_with(".exe"), "{title}");
    }

    #[test]
    fn a_program_path_is_its_own_target() {
        let _apartment = Apartment::enter().unwrap();
        let notepad = r"C:\Windows\System32\notepad.exe";
        let identity = identity(notepad).unwrap();
        assert_eq!(identity.exe.as_deref(), Some(notepad));
    }

    #[test]
    fn an_app_without_a_start_entry_is_named_by_its_program() {
        let _apartment = Apartment::enter().unwrap();
        let name = app_item(Some("No.Such.App.Id"), Some(r"C:\some.exe"));
        assert_eq!(name.as_deref(), Some(r"C:\some.exe"));
        assert_eq!(app_item(Some("No.Such.App.Id"), None), None);
    }

    #[test]
    fn explorer_has_a_start_entry() {
        let _apartment = Apartment::enter().unwrap();
        let name = app_item(Some("Microsoft.Windows.Explorer"), None);
        assert_eq!(
            name.as_deref(),
            Some(r"shell:AppsFolder\Microsoft.Windows.Explorer")
        );
    }

    #[test]
    fn a_missing_item_has_no_identity() {
        let _apartment = Apartment::enter().unwrap();
        assert!(identity(r"C:\no such folder\nothing.lnk").is_err());
    }

    #[test]
    fn premultiplied_pixels_are_left_alone() {
        let mut data = vec![10, 20, 30, 40, 0, 0, 0, 0, 255, 255, 255, 255];
        let before = data.clone();
        premultiply_if_straight(&mut data);
        assert_eq!(data, before);
    }

    #[test]
    fn straight_pixels_are_premultiplied() {
        let mut data = vec![200, 100, 50, 128, 255, 255, 255, 255];
        premultiply_if_straight(&mut data);
        assert_eq!(data, vec![100, 50, 25, 128, 255, 255, 255, 255]);
    }

    #[test]
    fn reads_an_icon_from_the_shell() {
        let _com = Apartment::enter().unwrap();
        let system = std::env::var("SystemRoot").unwrap();
        let pixels = icon(&format!(r"{system}\explorer.exe"), 64).unwrap();
        assert_eq!((pixels.width, pixels.height), (64, 64));
        assert_eq!(
            pixels.data.len(),
            (pixels.width * pixels.height * 4) as usize
        );
        assert!(
            pixels.data.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
            "the icon is empty"
        );
    }

    #[test]
    fn a_small_icon_in_a_frame_is_told_from_a_large_one() {
        let draw = |shown: &dyn Fn(usize, usize) -> bool| Pixels {
            width: 85,
            height: 85,
            data: (0..85 * 85)
                .flat_map(|i| [if shown(i % 85, i / 85) { 255 } else { 0 }; 4])
                .collect(),
        };
        let edge = |x: usize, y: usize| x.min(y).min(84 - x).min(84 - y);
        let middle = |x: usize, y: usize| edge(x, y) > 20;
        assert!(is_framed(&draw(&|x, y| edge(x, y) == 1 || middle(x, y))));
        assert!(!is_framed(&draw(&|_, _| true)));
        assert!(!is_framed(&draw(&middle)));
        assert!(!is_framed(&draw(&|x, y| edge(x, y) > 2)));
        assert!(!is_framed(&draw(&|_, _| false)));
    }

    #[test]
    fn documents_pages_folders_and_uninstallers_are_not_programs() {
        for target in [
            r"C:\App\Manual.pdf",
            r"C:\App\help.CHM",
            "https://example.com/app.exe",
            r"C:\Users\a\data",
            r"C:\App\unins000.exe",
            r"C:\GAMES\UNWISE.EXE",
            r"C:\Windows\System32\msiexec.exe",
            r"C:\App\uninstall\Installer.exe",
        ] {
            assert!(!opens_program(target), "{target}");
        }
        for target in [
            "",
            "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}",
            "steam://rungameid/1",
            r"C:\Windows\system32\services.msc",
            r"C:\App\app.exe",
        ] {
            assert!(opens_program(target), "{target}");
        }
    }

    fn listed(entries: &[(&str, &str, &str)]) -> Vec<(String, bool)> {
        let entries = entries
            .iter()
            .map(|(id, name, target)| Entry {
                id: (*id).into(),
                name: (*name).into(),
                target: (*target).into(),
            })
            .collect();
        let gone = |target: &str| target.contains("gone");
        sort_out(entries, r"C:\Windows", gone, &HashMap::new())
            .into_iter()
            .map(|program| (program.id, program.tool))
            .collect()
    }

    #[test]
    fn programs_of_one_product_are_told_by_their_folder() {
        let entry = |name: &str, target: &str| Entry {
            id: name.into(),
            name: name.into(),
            target: target.into(),
        };
        let chrome = r"C:\Chrome\chrome_proxy.exe";
        let found = vec![
            entry("Git Bash", r"C:\Git\git-bash.exe"),
            entry("Git GUI", r"C:\Git\cmd\git-gui.exe"),
            entry("Git CMD", r"C:\Git\git-cmd.exe"),
            entry("Mail", chrome),
            entry("Music", chrome),
            entry("Player", r"C:\Player\player.exe"),
            entry("Player Diff", r"C:\Player\player.exe"),
            entry("Store", r"C:\Store\store.exe"),
            entry("Game", "steam://rungameid/1"),
            entry("Player Settings", r"C:\Player\settings.exe"),
            entry("Agent", r"C:\Agent\agent.exe"),
            entry("Helper", r"C:\Helper\helper.exe"),
        ];
        let folders = [
            ("git bash", "Git"),
            ("git gui", "Git"),
            ("git cmd", "Git"),
            ("mail", "Chrome Apps"),
            ("music", "Chrome Apps"),
            ("player", "Player"),
            ("player diff", "Player"),
            ("player settings", "Player"),
            ("store", "Store"),
            ("game", "Store"),
            ("agent", "Startup"),
            ("helper", "Startup"),
        ];
        let menu = folders
            .map(|(name, folder)| (name.to_owned(), folder.to_owned()))
            .into();
        let sorted = sort_out(found, r"C:\Windows", |_| false, &menu);
        let suites: Vec<_> = sorted
            .iter()
            .filter_map(|program| Some((program.name.as_str(), program.suite.as_deref()?)))
            .collect();
        assert_eq!(suites, [("Git Bash", "Git"), ("Git GUI", "Git")]);
        let tools: Vec<_> = sorted.iter().filter(|p| p.tool).map(|p| &p.name).collect();
        assert_eq!(tools, ["Git CMD", "Player Diff", "Player Settings"]);
    }

    #[test]
    fn parts_of_windows_and_developer_consoles_are_tools() {
        for (id, target) in [
            ("a", r"C:\Windows\system32\cleanmgr.exe"),
            ("a", r"c:\WINDOWS\regedit.exe"),
            ("a", r"D:\Kit\setup.cmd"),
            ("a", r"C:\Program Files (x86)\Windows Kits\10\appcertui.exe"),
            ("a", r"C:\gone\game.exe"),
            ("a", "::{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}"),
            (
                "MicrosoftWindows.Client.CBS_cw5n1h2txyewy!WebExperienceHost",
                "",
            ),
        ] {
            assert_eq!(
                listed(&[(id, "n", target)]),
                [(id.to_owned(), true)],
                "{target}"
            );
        }
        for (id, target) in [
            ("a", r"C:\Program Files\App\app.exe"),
            ("a", r"C:\Windows Apps\app.exe"),
            ("a", "steam://rungameid/1"),
            ("a", "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}"),
            ("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""),
            (
                "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
                "",
            ),
        ] {
            assert_eq!(
                listed(&[(id, "n", target)]),
                [(id.to_owned(), false)],
                "{target}"
            );
        }
    }

    #[test]
    fn a_second_way_to_start_a_program_is_a_tool() {
        let vlc = r"C:\VLC\vlc.exe";
        assert_eq!(
            listed(&[
                ("Microsoft.AutoGenerated.{1}", "VLC skinned", vlc),
                ("{X}\\vlc.exe", "VLC", vlc),
                // Nothing else opens this one.
                (
                    "Microsoft.AutoGenerated.{2}",
                    "Git Bash",
                    r"C:\Git\git-bash.exe"
                ),
            ])
            .iter()
            .map(|(_, tool)| *tool)
            .collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn a_program_listed_twice_shows_once() {
        let path = r"C:\Telegram\Telegram.exe";
        let own = [("Telegram.Desktop".to_owned(), false)];
        let twice = [
            (path, "Telegram", path),
            ("Telegram.Desktop", "Telegram", path),
        ];
        assert_eq!(listed(&twice), own);
        assert_eq!(listed(&[twice[1], twice[0]]), own);
        assert_eq!(listed(&[twice[1], twice[1]]), own);
    }

    #[test]
    fn the_installed_programs_have_icons_and_can_be_found_again() {
        let _com = Apartment::enter().unwrap();
        let programs = programs(1000).unwrap();
        assert!(
            programs
                .iter()
                .any(|p| p.id == "Microsoft.Windows.Explorer")
        );
        let lost: Vec<_> = programs
            .iter()
            .filter(|p| identity(&program_item(&p.id)).is_err())
            .collect();
        assert!(lost.is_empty(), "{} of {}", lost.len(), programs.len());
        assert!(icon(&program_item("Microsoft.Windows.Explorer"), 64).is_ok());
        // Fewer when what is listed first is not a program.
        assert!(super::programs(3).unwrap().len() <= 3);
    }

    #[test]
    fn a_missing_item_is_an_error() {
        let _com = Apartment::enter().unwrap();
        assert!(icon(r"C:\does\not\exist\anywhere.lnk", 64).is_err());
    }
}
