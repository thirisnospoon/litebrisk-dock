//! Text on the clipboard.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;

use crate::Result;
use crate::error::Context;
use crate::window::WindowRef;

const COPY: &str = "copy the text";

/// Closes the clipboard when dropped, so other programs can use it again.
struct Opened;

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: made only after this thread opened the clipboard.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Replaces what is on the clipboard with `text`. Fails while another program has it open.
pub fn set_text(window: WindowRef, text: &str) -> Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: a live window of this thread.
    unsafe { OpenClipboard(Some(window.hwnd())) }.context(COPY)?;
    let _opened = Opened;
    // SAFETY: this thread has the clipboard open.
    unsafe { EmptyClipboard() }.context(COPY)?;
    // SAFETY: a plain allocation.
    let memory =
        unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice())) }.context(COPY)?;
    let given = fill(memory, &units).and_then(|()| {
        // SAFETY: the memory holds text that ends in a zero; on success Windows owns it.
        unsafe { SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) }
    });
    if let Err(error) = given {
        // SAFETY: Windows did not take the memory, so it is freed here, once.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(error).context(COPY);
    }
    Ok(())
}

/// The text on the clipboard, when there is some, up to `most` UTF-16 units of it.
pub fn text(window: WindowRef, most: usize) -> Result<Option<String>> {
    const READ: &str = "read the clipboard";
    // SAFETY: a live window of this thread.
    unsafe { OpenClipboard(Some(window.hwnd())) }.context(READ)?;
    let _opened = Opened;
    // SAFETY: this thread has the clipboard open. The memory stays the clipboard's.
    let Ok(data) = (unsafe { GetClipboardData(u32::from(CF_UNICODETEXT.0)) }) else {
        return Ok(None);
    };
    let memory = HGLOBAL(data.0);
    // SAFETY: a live handle, as the clipboard is still open.
    let units = unsafe { GlobalSize(memory) } / size_of::<u16>();
    // SAFETY: as above.
    let source = unsafe { GlobalLock(memory) }.cast::<u16>();
    if source.is_null() {
        return Err(windows::core::Error::from_thread()).context(READ);
    }
    // SAFETY: the memory is this long and does not change while it is locked.
    let units = unsafe { std::slice::from_raw_parts(source, units.min(most)) };
    let end = units.iter().position(|&unit| unit == 0);
    let text = String::from_utf16_lossy(&units[..end.unwrap_or(units.len())]);
    // SAFETY: locked above. The error it reports for the last unlock is none.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(Some(text))
}

fn fill(memory: HGLOBAL, units: &[u16]) -> windows::core::Result<()> {
    // SAFETY: `memory` was just allocated as movable.
    let target = unsafe { GlobalLock(memory) }.cast::<u16>();
    if target.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: the memory has room for all of `units`, and is new, so they do not overlap.
    unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len()) };
    // SAFETY: locked above. The error it reports for the last unlock is none.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(())
}
