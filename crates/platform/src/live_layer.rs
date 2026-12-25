//! Live pictures of other programs' windows as part of a visual tree, where they can be turned
//! and bent. A [`Thumbnail`](crate::thumbnail::Thumbnail) only goes into rectangles.
//!
//! The call is the one Explorer draws its previews with. It is exported by dwmapi.dll without a
//! name and is not documented: where it is missing or refuses, there is no layer.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{E_NOTIMPL, HWND, RECT};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual3;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmUnregisterThumbnail,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HRESULT, IUnknown, Interface, PCSTR, w};

use crate::apps::WindowId;
use crate::compose::{Compositor, Layer};
use crate::error::Context;
use crate::window::WindowRef;
use crate::{Error, Result};

/// `DwmpCreateSharedThumbnailVisual`: the window shown on, the window shown, flags, properties,
/// the composition device, and where the visual and the thumbnail go.
type CreateFn = unsafe extern "system" fn(
    HWND,
    HWND,
    u32,
    *const DWM_THUMBNAIL_PROPERTIES,
    *mut c_void,
    *mut *mut c_void,
    *mut isize,
) -> HRESULT;
const CREATE_ORDINAL: usize = 147;
/// What Explorer passes.
const FLAGS: u32 = 2;
/// The picture may be transformed in three dimensions.
const DWM_TNP_ENABLE3D: u32 = 0x0400_0000;

/// A window's picture as a layer. Gone from the tree when dropped.
#[derive(Debug)]
pub struct LiveLayer {
    layer: Layer,
    thumbnail: isize,
}

impl LiveLayer {
    /// The picture of `of`, `size` pixels large, for the tree of `compositor` on the window
    /// `on`. `size` is what [`Thumbnail::size`](crate::thumbnail::Thumbnail::size) says.
    pub fn new(
        compositor: &Compositor,
        on: WindowRef,
        of: WindowId,
        size: (u32, u32),
    ) -> Result<Self> {
        let create = create().ok_or_else(|| Error::from_code("find live layers", E_NOTIMPL))?;
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_ENABLE3D,
            opacity: 255,
            fVisible: true.into(),
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: size.0 as i32,
                bottom: size.1 as i32,
            },
            ..Default::default()
        };
        let mut visual = std::ptr::null_mut();
        let mut thumbnail = 0;
        // SAFETY: a window of this process, any window handle, an initialized structure, a live
        // device that outlives the call, and two valid out pointers.
        unsafe {
            create(
                on.hwnd(),
                of.hwnd(),
                FLAGS,
                &raw const properties,
                compositor.device().as_raw(),
                &raw mut visual,
                &raw mut thumbnail,
            )
        }
        .ok()
        .context("show a window's picture")?;
        if visual.is_null() {
            return Err(Error::from_code("show a window's picture", E_NOTIMPL));
        }
        // SAFETY: on success the call hands over one reference to a COM object.
        let visual = unsafe { IUnknown::from_raw(visual) };
        let layer = visual
            .cast::<IDCompositionVisual3>()
            .context("show a window's picture")
            .and_then(|visual| compositor.layer_of(visual));
        match layer {
            Ok(layer) => Ok(Self { layer, thumbnail }),
            Err(error) => {
                // SAFETY: made above and removed once.
                let _ = unsafe { DwmUnregisterThumbnail(thumbnail) };
                Err(error)
            }
        }
    }

    #[must_use]
    pub fn layer(&self) -> &Layer {
        &self.layer
    }
}

impl Drop for LiveLayer {
    fn drop(&mut self) {
        // SAFETY: made in `new` and removed once.
        let _ = unsafe { DwmUnregisterThumbnail(self.thumbnail) };
    }
}

/// Looked up once; `None` where this Windows lacks it.
fn create() -> Option<CreateFn> {
    static CREATE: OnceLock<Option<CreateFn>> = OnceLock::new();
    *CREATE.get_or_init(|| {
        // SAFETY: loads a system DLL from System32 only; it stays loaded for the life of the
        // process, which the pointer below relies on.
        let module =
            unsafe { LoadLibraryExW(w!("dwmapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
        // SAFETY: an ordinal in place of a name, as the call allows.
        let found =
            unsafe { GetProcAddress(module, PCSTR(std::ptr::without_provenance(CREATE_ORDINAL))) }?;
        // SAFETY: the function at this ordinal has this signature in every Windows 11.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFn>(found)
        })
    })
}
