//! The name and picture of the user's Windows account.

use std::path::PathBuf;

use windows::Win32::NetworkManagement::NetManagement::{
    NetApiBufferFree, NetUserGetInfo, USER_INFO_10,
};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::Win32::UI::Shell::FOLDERID_ProgramData;
use windows::core::{HSTRING, PWSTR, w};

use crate::Result;
use crate::autostart::user_sid;
use crate::shell::{Pixels, known_folder, picture};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The full name when the account has one, else the one to sign in with.
    pub name: String,
    /// `None` when Windows has no picture for it.
    pub picture: Option<Pixels>,
}

/// Reads the account, with its picture at most `size` pixels on a side. Call it from a worker
/// thread that has entered an [`Apartment`](crate::shell::Apartment).
pub fn current(size: u32) -> Result<Account> {
    let login = login_name()?;
    let name = display_name()
        .or_else(|| full_name(&login))
        .unwrap_or(login);
    Ok(Account {
        name,
        picture: picture_file()
            .into_iter()
            .chain(default_picture())
            .find_map(|file| picture(file.to_str()?, size).ok()),
    })
}

fn login_name() -> Result<String> {
    let mut buffer = [0u16; 257];
    let mut length = buffer.len() as u32;
    // SAFETY: a buffer with its length.
    unsafe { GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &mut length) }
        .map_err(|_| crate::Error::last("read the user's name"))?;
    Ok(until_zero(&buffer))
}

/// What the domain calls the user; a PC on its own does not answer.
fn display_name() -> Option<String> {
    let mut buffer = [0u16; 257];
    let mut length = buffer.len() as u32;
    // SAFETY: a buffer with its length.
    let read =
        unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(buffer.as_mut_ptr())), &mut length) };
    (read != 0)
        .then(|| until_zero(&buffer))
        .filter(|name| !name.trim().is_empty())
}

/// The full name this PC keeps for the user.
fn full_name(login: &str) -> Option<String> {
    let mut found = std::ptr::null_mut();
    // SAFETY: the name outlives the call, which points `found` at a USER_INFO_10 of its own.
    let status = unsafe { NetUserGetInfo(None, &HSTRING::from(login), 10, &mut found) };
    if status != 0 || found.is_null() {
        return None;
    }
    // SAFETY: level 10 was asked for, and the buffer is aligned for any structure.
    let info = unsafe { found.cast::<USER_INFO_10>().read() };
    // SAFETY: a string inside the buffer, still allocated.
    let name = unsafe { info.usri10_full_name.to_string() };
    // SAFETY: allocated by the call above and freed once.
    unsafe { NetApiBufferFree(Some(found.cast())) };
    name.ok().filter(|name| !name.trim().is_empty())
}

/// The picture chosen in Windows' settings.
fn picture_file() -> Option<PathBuf> {
    let key = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{}",
        user_sid().ok()?
    );
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: strings that outlive the call, and a buffer with its size in bytes.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            w!("Image192"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    Some(PathBuf::from(until_zero(&buffer)))
}

/// What Windows shows for an account without a picture.
fn default_picture() -> Option<PathBuf> {
    let folder = known_folder(&FOLDERID_ProgramData).ok()?;
    Some(folder.join(r"Microsoft\User Account Pictures\user-192.png"))
}

fn until_zero(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn the_account_has_a_name() {
        let _apartment = Apartment::enter().unwrap();
        let account = current(40).unwrap();
        assert!(!account.name.trim().is_empty());
        if let Some(picture) = account.picture {
            assert!(picture.width <= 40 && picture.height <= 40);
        }
    }
}
