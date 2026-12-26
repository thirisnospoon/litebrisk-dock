//! The pictures on the desktop, one per monitor.

use std::path::Path;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    DESKTOP_WALLPAPER_POSITION, DSS_ENABLED, DSS_SLIDESHOW, DWPOS_FILL, DesktopWallpaper,
    IDesktopWallpaper,
};
use windows::core::{HSTRING, w};

use crate::Result;
use crate::error::Context;
use crate::shell::take_co_string;

const READ: &str = "read the wallpaper";
const SET: &str = "set the wallpaper";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Every monitor Windows knows, connected or not, and its picture; an empty path is a plain
    /// colour.
    pub pictures: Vec<(String, String)>,
    /// How pictures fit the screen, as Windows numbers it.
    pub position: i32,
}

/// The connection to Explorer, which owns the wallpaper.
#[derive(Debug)]
pub struct Desktop(IDesktopWallpaper);

impl Desktop {
    pub fn open() -> Result<Self> {
        // SAFETY: plain activation; the caller entered an apartment.
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER) }
            .context(READ)
            .map(Self)
    }

    /// Whether Windows changes the picture by itself: a slideshow, or its Spotlight.
    pub fn changes_by_itself(&self) -> Result<bool> {
        // SAFETY: a plain call on a live interface, here and below.
        let state = unsafe { self.0.GetStatus() }.context(READ)?;
        let on = DSS_ENABLED.0 | DSS_SLIDESHOW.0;
        Ok(state.0 & on == on || is_spotlight())
    }

    pub fn shown(&self) -> Result<Shown> {
        // SAFETY: as above.
        let count = unsafe { self.0.GetMonitorDevicePathCount() }.context(READ)?;
        let mut pictures = Vec::new();
        for index in 0..count {
            // SAFETY: as above; the string is taken and freed.
            let monitor = unsafe { self.0.GetMonitorDevicePathAt(index) }
                .map(take_co_string)
                .context(READ)?;
            // SAFETY: as above; the string is taken and freed.
            let picture = unsafe { self.0.GetWallpaper(&HSTRING::from(&monitor)) }
                .map(take_co_string)
                .context(READ)?;
            pictures.push((monitor, picture));
        }
        // SAFETY: as above.
        let position = unsafe { self.0.GetPosition() }.context(READ)?;
        Ok(Shown {
            pictures,
            position: position.0,
        })
    }

    /// Shows the picture at `path` on every monitor, filling it.
    pub fn fill(&self, path: &str) -> Result<()> {
        // SAFETY: as above.
        if unsafe { self.0.GetPosition() }.context(READ)? != DWPOS_FILL {
            // SAFETY: as above.
            unsafe { self.0.SetPosition(DWPOS_FILL) }.context(SET)?;
        }
        // SAFETY: no monitor means all; both strings outlive the call.
        unsafe { self.0.SetWallpaper(None, &HSTRING::from(path)) }.context(SET)
    }

    /// Shows what was shown before. A picture whose file is gone is left out.
    pub fn show(&self, before: &Shown) -> Result<()> {
        // SAFETY: a value Windows returned earlier; it refuses any other.
        unsafe {
            self.0
                .SetPosition(DESKTOP_WALLPAPER_POSITION(before.position))
        }
        .context(SET)?;
        // The same on every monitor is one setting, which monitors to come get as well.
        if let [(_, first), others @ ..] = before.pictures.as_slice()
            && others.iter().all(|(_, picture)| picture == first)
            && Path::new(first).exists()
        {
            // SAFETY: no monitor means all; the string outlives the call.
            return unsafe { self.0.SetWallpaper(None, &HSTRING::from(first)) }.context(SET);
        }
        let mut shown = Ok(());
        for (monitor, picture) in &before.pictures {
            if !picture.is_empty() && !Path::new(picture).exists() {
                continue;
            }
            let (monitor, picture) = (HSTRING::from(monitor), HSTRING::from(picture));
            // SAFETY: both strings outlive the call.
            let set = unsafe { self.0.SetWallpaper(&monitor, &picture) }.context(SET);
            shown = shown.and(set);
        }
        shown
    }
}

/// Windows keeps the kind of background here: 0 a picture, 1 a colour, 2 a slideshow, 3
/// Spotlight. The interface above takes Spotlight for a picture.
fn is_spotlight() -> bool {
    const SPOTLIGHT: u32 = 3;
    let mut kind = 0u32;
    let mut size = 4u32;
    // SAFETY: constant names; `kind` takes the four bytes `size` says.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers"),
            w!("BackgroundType"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut kind).cast()),
            Some(&mut size),
        )
    };
    read == ERROR_SUCCESS && kind == SPOTLIGHT
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    /// Shows what is there already.
    #[test]
    #[ignore = "sets the wallpaper of this PC"]
    fn what_was_shown_comes_back() {
        let _apartment = Apartment::enter().unwrap();
        let desktop = Desktop::open().unwrap();
        let before = desktop.shown().unwrap();
        println!("{before:?} {:?}", desktop.changes_by_itself());
        let plain = Shown {
            pictures: before
                .pictures
                .iter()
                .map(|(monitor, _)| (monitor.clone(), String::new()))
                .collect(),
            position: before.position,
        };
        let set = desktop.show(&plain);
        let shown = desktop.shown();
        desktop.show(&before).unwrap();
        println!("{set:?} {shown:?}");
        assert_eq!(desktop.shown().unwrap(), before);
    }
}
