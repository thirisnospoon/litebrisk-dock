//! What is on the screen, as pixels.

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject,
};

use crate::error::Context;
use crate::shell::Pixels;
use crate::{Error, RectPx, Result};

/// The longest side copied, in pixels.
const MOST: i32 = 16_384;

/// The screen's DC, given back on drop.
struct ScreenDc(HDC);

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: got from `GetDC` for the screen and given back once.
        unsafe { ReleaseDC(None, self.0) };
    }
}

struct MemoryDc(HDC);

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: made by `CreateCompatibleDC` and deleted once.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: made by `CreateDIBSection`, no longer selected into a DC, deleted once.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

/// Copies what `rect` of the screen shows now, opaque. Takes some milliseconds for a large one.
pub fn copy(rect: RectPx) -> Result<Pixels> {
    const COPY: &str = "copy a part of the screen";
    let (width, height) = (rect.width(), rect.height());
    if !(1..=MOST).contains(&width) || !(1..=MOST).contains(&height) {
        return Err(Error::from_code(
            COPY,
            windows::Win32::Foundation::E_INVALIDARG,
        ));
    }
    // SAFETY: the screen's DC, released on drop.
    let screen = ScreenDc(unsafe { GetDC(None) });
    // SAFETY: a DC compatible with the screen, deleted on drop.
    let memory = MemoryDc(unsafe { CreateCompatibleDC(Some(screen.0)) });
    if screen.0.is_invalid() || memory.0.is_invalid() {
        return Err(Error::last(COPY));
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: rows top to bottom.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: `info` describes a 32-bit top-down bitmap; `bits` receives its memory, which lives
    // as long as the bitmap.
    let bitmap =
        unsafe { CreateDIBSection(Some(memory.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .context(COPY)?;
    let bitmap = Bitmap(bitmap);
    // SAFETY: both are live and owned here; the old object is put back below.
    let old = unsafe { SelectObject(memory.0, HGDIOBJ(bitmap.0.0)) };
    // SAFETY: plain copy between two live DCs.
    let copied = unsafe {
        BitBlt(
            memory.0,
            0,
            0,
            width,
            height,
            Some(screen.0),
            rect.left,
            rect.top,
            SRCCOPY,
        )
    };
    // SAFETY: GDI may batch the copy; the bits are read only after it is flushed.
    let _ = unsafe { GdiFlush() };
    // SAFETY: puts the DC's own bitmap back so ours can be deleted.
    unsafe { SelectObject(memory.0, old) };
    copied.context(COPY)?;
    let len = width as usize * height as usize * 4;
    // SAFETY: the bitmap's memory is `len` bytes, as `info` describes, and lives until `bitmap`
    // is dropped below.
    let mut data = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), len) }.to_vec();
    // GDI leaves the alpha as it finds it.
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel[3] = u8::MAX;
    }
    Ok(Pixels {
        width: width.unsigned_abs(),
        height: height.unsigned_abs(),
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_opaque_and_as_large_as_asked() {
        let rect = RectPx {
            left: 0,
            top: 0,
            right: 7,
            bottom: 5,
        };
        // No screen to copy in a session without a desktop.
        let Ok(pixels) = copy(rect) else {
            return;
        };
        assert_eq!((pixels.width, pixels.height), (7, 5));
        assert_eq!(pixels.data.len(), 7 * 5 * 4);
        assert!(pixels.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn an_empty_or_huge_part_is_refused() {
        assert!(copy(RectPx::default()).is_err());
        let huge = RectPx {
            left: 0,
            top: 0,
            right: MOST + 1,
            bottom: 1,
        };
        assert!(copy(huge).is_err());
    }
}
