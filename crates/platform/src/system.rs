//! Where Windows' own programs are, and which drives there are. Nothing here waits for a disk.

use windows::Win32::Foundation::MAX_PATH;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::core::HSTRING;

/// What `GetDriveTypeW` says of a stick and of a disk in the PC. The `windows` crate files them
/// under a feature this crate does not otherwise need.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// Windows' folder of its programs, such as `C:\Windows\System32`.
#[must_use]
pub fn system_folder() -> Option<String> {
    let mut path = [0; MAX_PATH as usize];
    // SAFETY: the buffer is writable for its length.
    let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    // A longer path gives the length it needs; none gives 0.
    let path = path.get(..length).filter(|path| !path.is_empty())?;
    String::from_utf16(path).ok()
}

/// The letters of the drives in this PC and plugged into it. Network drives are left out. Touches
/// no drive.
#[must_use]
pub fn drives() -> Vec<char> {
    // SAFETY: no arguments.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, _)| present & (1 << index) != 0)
        .map(|(_, letter)| letter)
        .filter(|letter| {
            let root = HSTRING::from(format!(r"{letter}:\"));
            // SAFETY: the name outlives the call.
            let kind = unsafe { GetDriveTypeW(&root) };
            kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn windows_and_its_drive_are_found() {
        let system = system_folder().unwrap();
        assert!(Path::new(&system).join("Taskmgr.exe").exists());
        assert!(drives().contains(&system.chars().next().unwrap().to_ascii_uppercase()));
    }
}
