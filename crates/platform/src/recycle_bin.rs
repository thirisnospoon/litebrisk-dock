//! The recycle bin: whether it has anything, hearing of changes, and emptying it (ADR 0011).

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, SHCNE_ALLEVENTS, SHCNRF_InterruptLevel,
    SHCNRF_SOURCE, SHCNRF_ShellLevel, SHChangeNotifyDeregister, SHChangeNotifyEntry,
    SHChangeNotifyRegister, SHEmptyRecycleBinW, SHGetKnownFolderIDList, SHQUERYRBINFO,
    SHQueryRecycleBinW,
};
use windows::core::PCWSTR;

use crate::error::Context;
use crate::window::{WM_RECYCLE_BIN, WindowRef};
use crate::{Error, Result};

/// The bin's name for the shell, which opens it and gives its icon, full or empty.
pub const ITEM: &str = "shell:RecycleBinFolder";

/// Has a window hear of changes in the bin as
/// [`Event::RecycleBinChanged`](crate::window::Event::RecycleBinChanged). Stops when dropped.
#[derive(Debug)]
pub struct BinWatch(u32);

impl BinWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        const WATCH: &str = "watch the recycle bin";
        // SAFETY: a known folder; the list returned is freed below.
        let bin = unsafe {
            SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT.0 as u32, None)
        }
        .context(WATCH)?;
        let entry = SHChangeNotifyEntry {
            pidl: bin,
            fRecursive: true.into(),
        };
        // SAFETY: a live window of this thread and one entry, copied by the call; undone in
        // `drop`.
        let id = unsafe {
            SHChangeNotifyRegister(
                window.hwnd(),
                SHCNRF_SOURCE(SHCNRF_InterruptLevel.0 | SHCNRF_ShellLevel.0),
                SHCNE_ALLEVENTS.0 as i32,
                WM_RECYCLE_BIN,
                1,
                &entry,
            )
        };
        // SAFETY: allocated by the call above and not used after this.
        unsafe { CoTaskMemFree(Some(bin.cast_const().cast())) };
        if id == 0 {
            return Err(Error::last(WATCH));
        }
        Ok(Self(id))
    }
}

impl Drop for BinWatch {
    fn drop(&mut self) {
        // SAFETY: registered in `new` and undone once.
        let _ = unsafe { SHChangeNotifyDeregister(self.0) };
    }
}

/// How many items are in the bins of all drives.
pub fn count() -> Result<u64> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is initialized with its size; no path means all drives.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }
        .context("look into the recycle bin")?;
    Ok(u64::try_from(info.i64NumItems).unwrap_or(0))
}

/// Empties the bin once the user has agreed in Windows' own question. Returns when it is done
/// or refused, so call it from a thread that may wait.
pub fn empty() -> Result<()> {
    // SAFETY: no owner window, no path for all drives, and no flags, so Windows asks.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0) }.context("empty the recycle bin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bin_can_be_counted_and_has_an_icon() {
        let _apartment = crate::shell::Apartment::enter().unwrap();
        count().unwrap();
        let icon = crate::shell::icon(ITEM, 48).unwrap();
        assert!(icon.data.iter().any(|byte| *byte != 0));
        assert!(!crate::shell::title(ITEM).unwrap().is_empty());
    }
}
