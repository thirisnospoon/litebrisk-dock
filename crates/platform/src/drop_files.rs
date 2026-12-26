//! Files dragged over a window from another program, and opening them with an app (ADR 0017).

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, BHID_DataObject, BHID_SFUIObject, DragQueryFileW, HDROP,
    IApplicationActivationManager, IShellItem, IShellItemArray, SHCreateItemFromParsingName,
    SHCreateShellItemArrayFromIDLists, SHGetIDListFromObject,
};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::core::{HSTRING, Ref, implement};

use crate::error::Context;
use crate::window::{WM_DRAGGED, WindowRef};
use crate::{PointPx, Result};

/// More files than this are refused as a whole.
const MOST_FILES: u32 = 256;
/// The longest path Windows can have, in UTF-16 units.
const LONGEST_PATH: u32 = 32_768;

/// What another program's drag does over the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dragged {
    /// It is at this point, in client pixels. It may hold something other than files, which
    /// cannot be dropped here but may be on the way to a window.
    Over(PointPx),
    /// It left, or the drag was cancelled.
    Left,
    Dropped(Vec<String>),
}

/// Has a window told of what is dragged over it, as
/// [`Event::FilesDragged`](crate::window::Event::FilesDragged). Stops when dropped.
#[derive(Debug)]
pub struct FileDrops {
    window: HWND,
    shared: Arc<Shared>,
    _not_send: PhantomData<*const ()>,
}

#[derive(Debug, Default)]
struct Shared {
    dragged: Mutex<Vec<Dragged>>,
    welcome: AtomicBool,
}

impl FileDrops {
    pub fn new(window: WindowRef) -> Result<Self> {
        const ACTION: &str = "accept files dropped on the dock";
        // SAFETY: starts OLE on this thread; balanced in `drop` or below.
        unsafe { OleInitialize(None) }.context(ACTION)?;
        let shared = Arc::new(Shared::default());
        let target: IDropTarget = Target {
            window: window.hwnd().0 as isize,
            holds_files: AtomicBool::new(false),
            last: Mutex::new(None),
            shared: Arc::clone(&shared),
        }
        .into();
        // SAFETY: a live window of this thread; Windows keeps its own reference to the target.
        if let Err(error) = unsafe { RegisterDragDrop(window.hwnd(), &target) }.context(ACTION) {
            // SAFETY: balances the call above.
            unsafe { OleUninitialize() };
            return Err(error);
        }
        Ok(Self {
            window: window.hwnd(),
            shared,
            _not_send: PhantomData,
        })
    }

    /// What happened since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<Dragged> {
        std::mem::take(&mut *lock(&self.shared.dragged))
    }

    /// Whether files could be let go where they are now. The pointer shows it.
    pub fn set_welcome(&self, welcome: bool) {
        self.shared.welcome.store(welcome, Ordering::Relaxed);
    }
}

/// What is behind these locks is whole after every change.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for FileDrops {
    fn drop(&mut self) {
        // SAFETY: registered in `new`; a window that is gone makes the call fail.
        let _ = unsafe { RevokeDragDrop(self.window) };
        // SAFETY: balances the call in `new`, on the same thread.
        unsafe { OleUninitialize() };
    }
}

/// Windows calls it on the thread that registered it, one call at a time.
#[implement(IDropTarget)]
struct Target {
    /// The handle as a number, which may be in an object any thread can release.
    window: isize,
    holds_files: AtomicBool,
    /// Windows asks again and again while the pointer rests.
    last: Mutex<Option<PointPx>>,
    shared: Arc<Shared>,
}

impl Target {
    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    /// Tells the window and waits until it has looked.
    fn tell(&self, dragged: Dragged) {
        lock(&self.shared.dragged).push(dragged);
        // SAFETY: a window of this thread, which the target does not outlive.
        unsafe { SendMessageW(self.hwnd(), WM_DRAGGED, Some(WPARAM(0)), Some(LPARAM(0))) };
    }

    fn over(&self, at: &POINTL, allowed: DROPEFFECT) -> DROPEFFECT {
        let mut point = POINT { x: at.x, y: at.y };
        // SAFETY: a valid pointer to a point.
        let _ = unsafe { ScreenToClient(self.hwnd(), &mut point) };
        let point = point.into();
        if lock(&self.last).replace(point) != Some(point) {
            self.tell(Dragged::Over(point));
        }
        if self.holds_files.load(Ordering::Relaxed) && self.shared.welcome.load(Ordering::Relaxed) {
            effect(allowed)
        } else {
            DROPEFFECT_NONE
        }
    }
}

/// Opening changes nothing about the files, so a program that would delete what was moved is
/// never told that it was.
fn effect(allowed: DROPEFFECT) -> DROPEFFECT {
    [DROPEFFECT_LINK, DROPEFFECT_COPY]
        .into_iter()
        .find(|effect| allowed.contains(*effect))
        .unwrap_or(DROPEFFECT_NONE)
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let holds = data
            .as_ref()
            // SAFETY: a live data object and a description of the format asked about.
            .is_some_and(|data| unsafe { data.QueryGetData(&FILES) }.is_ok());
        self.holds_files.store(holds, Ordering::Relaxed);
        *lock(&self.last) = None;
        self.answer(at, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.answer(at, effect);
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.tell(Dragged::Left);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let done = self.answer(at, effect);
        let files = data
            .as_ref()
            .filter(|_| done != DROPEFFECT_NONE)
            .map(paths)
            .unwrap_or_default();
        self.tell(if files.is_empty() {
            Dragged::Left
        } else {
            Dragged::Dropped(files)
        });
        Ok(())
    }
}

impl Target_Impl {
    fn answer(&self, at: &POINTL, effect: *mut DROPEFFECT) -> DROPEFFECT {
        // SAFETY: the caller passes what it allows and reads the answer from the same place.
        let allowed = unsafe { effect.read() };
        let answer = self.over(at, allowed);
        // SAFETY: as above.
        unsafe { effect.write(answer) };
        answer
    }
}

/// Files of a disk, by their paths.
const FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

/// The files of a drag; none when there are too many or a path is not text.
fn paths(data: &IDataObject) -> Vec<String> {
    // SAFETY: a live data object; what it gives is released below.
    let Ok(mut medium) = (unsafe { data.GetData(&FILES) }) else {
        return Vec::new();
    };
    let files = names(&medium);
    // SAFETY: filled by `GetData` and released once.
    unsafe { ReleaseStgMedium(&mut medium) };
    files.unwrap_or_default()
}

fn names(medium: &STGMEDIUM) -> Option<Vec<String>> {
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    // SAFETY: the kind of the medium says that this member is the one in use.
    let list = HDROP(unsafe { medium.u.hGlobal }.0);
    // SAFETY: a list of files; this index asks for their number.
    let count = unsafe { DragQueryFileW(list, u32::MAX, None) };
    if count > MOST_FILES {
        return None;
    }
    (0..count)
        .map(|index| {
            // SAFETY: an index below the count; without a buffer the length is returned.
            let length = unsafe { DragQueryFileW(list, index, None) };
            if length == 0 || length >= LONGEST_PATH {
                return None;
            }
            let mut path = vec![0; length as usize + 1];
            // SAFETY: a buffer with room for the path and the zero at its end.
            let written = unsafe { DragQueryFileW(list, index, Some(&mut path)) };
            path.truncate(written as usize);
            String::from_utf16(&path).ok()
        })
        .collect()
}

/// Opens `files` with the program at `exe`, as dropping them on it in Explorer does.
pub fn open_with_program(exe: &str, files: &[String]) -> Result<()> {
    const ACTION: &str = "open the files with the program";
    let files = array(files).context(ACTION)?;
    // SAFETY: the name outlives the call; no bind context.
    let program: IShellItem =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(exe), None) }.context(ACTION)?;
    // SAFETY: a live item, asked for a handler every program file has.
    let target: IDropTarget =
        unsafe { program.BindToHandler(None, &BHID_SFUIObject) }.context(ACTION)?;
    // SAFETY: a live array, asked for itself as data.
    let data: IDataObject =
        unsafe { files.BindToHandler(None, &BHID_DataObject) }.context(ACTION)?;
    let nowhere = POINTL::default();
    let mut effect = DROPEFFECT_COPY | DROPEFFECT_LINK;
    // SAFETY: live objects and a valid pointer, here and for the drop.
    unsafe {
        target.DragEnter(
            &data,
            MODIFIERKEYS_FLAGS(MK_LBUTTON.0),
            nowhere,
            &mut effect,
        )
    }
    .context(ACTION)?;
    let mut effect = DROPEFFECT_COPY | DROPEFFECT_LINK;
    // SAFETY: as above.
    unsafe { target.Drop(&data, MODIFIERKEYS_FLAGS(0), nowhere, &mut effect) }.context(ACTION)
}

/// Opens `files` with the Store app `app_id`, which decides whether it can.
pub fn open_with_app(app_id: &str, files: &[String]) -> Result<()> {
    const ACTION: &str = "open the files with the app";
    let files = array(files).context(ACTION)?;
    // SAFETY: a registered class of Windows.
    let manager: IApplicationActivationManager =
        unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
            .context(ACTION)?;
    // SAFETY: strings and an array that outlive the call. An empty verb is the usual one.
    unsafe { manager.ActivateForFile(&HSTRING::from(app_id), &files, &HSTRING::new()) }
        .context(ACTION)?;
    Ok(())
}

/// An id list that is freed when dropped.
struct List(*mut ITEMIDLIST);

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: allocated by the shell for this caller and freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

fn array(files: &[String]) -> windows::core::Result<IShellItemArray> {
    let lists = files
        .iter()
        .map(|file| {
            // SAFETY: the name outlives the call; no bind context.
            let item: IShellItem =
                unsafe { SHCreateItemFromParsingName(&HSTRING::from(file), None) }?;
            // SAFETY: a live item.
            unsafe { SHGetIDListFromObject(&item) }.map(List)
        })
        .collect::<windows::core::Result<Vec<_>>>()?;
    let pointers: Vec<*const ITEMIDLIST> = lists.iter().map(|list| list.0.cast_const()).collect();
    // SAFETY: full id lists owned by `lists`, which outlives the call, which copies them.
    unsafe { SHCreateShellItemArrayFromIDLists(&pointers) }
}
