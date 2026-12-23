//! Live pictures of other programs' windows, drawn by the desktop compositor. This process
//! never sees their pixels.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};

use crate::apps::WindowId;
use crate::error::Context;
use crate::window::WindowRef;
use crate::{RectPx, Result};

/// A window's picture on a window of this process, above what that window draws itself. Gone
/// when dropped.
#[derive(Debug)]
pub struct Thumbnail(isize);

impl Thumbnail {
    /// Not shown until it is given a place.
    pub fn new(on: WindowRef, of: WindowId) -> Result<Self> {
        // SAFETY: a live top-level window of this process; a source that has gone is an error.
        let thumbnail = unsafe { DwmRegisterThumbnail(on.hwnd(), of.hwnd()) }
            .context("show a window's picture")?;
        Ok(Self(thumbnail))
    }

    /// The size of the picture in pixels; `None` when there is none.
    #[must_use]
    pub fn size(&self) -> Option<(u32, u32)> {
        // SAFETY: a thumbnail registered in `new`.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.0) }.ok()?;
        let side = |length: i32| u32::try_from(length).ok().filter(|&length| length > 0);
        Some((side(size.cx)?, side(size.cy)?))
    }

    /// Shows it scaled into `place`, in client pixels of the window it is on.
    pub fn show(&self, place: RectPx, opacity: u8) -> Result<()> {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            opacity,
            rcDestination: RECT {
                left: place.left,
                top: place.top,
                right: place.right,
                bottom: place.bottom,
            },
            fVisible: true.into(),
            ..Default::default()
        };
        // SAFETY: a thumbnail registered in `new` and an initialized structure.
        unsafe { DwmUpdateThumbnailProperties(self.0, &properties) }
            .context("place a window's picture")
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: registered in `new` and removed once.
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}
