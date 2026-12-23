//! What a per-user install needs from Windows (ADR 0008): values under `HKEY_CURRENT_USER`
//! and shell shortcuts. The setup decides what goes where.

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW,
    RegGetValueW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

fn wide_path(path: &Path) -> HSTRING {
    HSTRING::from_wide(&path.as_os_str().encode_wide().collect::<Vec<u16>>())
}

fn win32(code: WIN32_ERROR) -> io::Result<()> {
    if code.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

/// A key under `HKEY_CURRENT_USER`, opened for reading and writing; closed on drop.
#[derive(Debug)]
pub struct UserKey(HKEY);

impl UserKey {
    /// Opens `path`, creating it and its parents when missing.
    pub fn create(path: &str) -> io::Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: a valid key path and out pointer; the handle is closed by `UserKey`.
        win32(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(key))
    }

    fn set(&self, name: Option<&str>, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
        let name = name.map(HSTRING::from);
        let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        // SAFETY: the key is open for writing; the data slice is read within the call.
        win32(unsafe { RegSetValueExW(self.0, name, None, kind, Some(data)) })
    }

    /// Sets a string value; `None` is the key's default value.
    pub fn set_string(&self, name: Option<&str>, value: &str) -> io::Result<()> {
        let bytes: Vec<u8> = value
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set(name, REG_SZ, &bytes)
    }

    /// Sets a number value.
    pub fn set_number(&self, name: &str, value: u32) -> io::Result<()> {
        self.set(Some(name), REG_DWORD, &value.to_le_bytes())
    }
}

impl Drop for UserKey {
    fn drop(&mut self) {
        // SAFETY: the key came from RegCreateKeyExW and is closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// A string value under `HKEY_CURRENT_USER\path`, if it is there.
pub fn read_string(path: &str, name: &str) -> Option<String> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let mut size = 0u32;
    // SAFETY: a size query: no buffer, the size comes back in `size`.
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &path,
            &name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if found.is_err() || size > 64 * 1024 {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer` is writable for `size` bytes.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &path,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// Deletes `HKEY_CURRENT_USER\path` with everything under it. A missing key is fine.
pub fn delete_key(path: &str) -> io::Result<()> {
    let wide = HSTRING::from(path);
    // SAFETY: a valid key path under the user's hive.
    let emptied = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &wide) };
    if emptied == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    win32(emptied)?;
    // SAFETY: as above; RegDeleteTreeW leaves the key itself.
    let deleted = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &wide) };
    if deleted == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    win32(deleted)
}

/// The Start menu's Programs folder.
pub fn start_menu() -> io::Result<PathBuf> {
    // SAFETY: a known folder id; the returned string is freed below.
    let path: PWSTR = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) }?;
    // SAFETY: the shell returned a terminated string it allocated.
    let text = unsafe { path.to_hstring() };
    // SAFETY: the string came from the shell's allocator and is freed once.
    unsafe { CoTaskMemFree(Some(path.0 as *const c_void)) };
    Ok(PathBuf::from(text.to_os_string()))
}

/// Creates or replaces the shortcut `link` to `target`, with its icon. The caller has entered an
/// [`Apartment`](crate::shell::Apartment).
pub fn create_shortcut(link: &Path, target: &Path, description: &str) -> io::Result<()> {
    // SAFETY: plain in-process activation; the caller entered an apartment.
    let shell_link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let target_wide = wide_path(target);
    // SAFETY: the interface is live; the string outlives the call.
    unsafe { shell_link.SetPath(&target_wide) }?;
    if let Some(dir) = target.parent() {
        // SAFETY: as above.
        unsafe { shell_link.SetWorkingDirectory(&wide_path(dir)) }?;
    }
    // SAFETY: as above.
    unsafe { shell_link.SetIconLocation(&target_wide, 0) }?;
    // SAFETY: as above.
    unsafe { shell_link.SetDescription(&HSTRING::from(description)) }?;
    let file: IPersistFile = shell_link.cast()?;
    // SAFETY: the interface is live; the path outlives the call.
    unsafe { file.Save(&wide_path(link), true) }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn registry_values_round_trip_under_a_test_key() {
        let path = format!(r"Software\Litebrisk test {}", std::process::id());
        let inner = format!(r"{path}\inner");
        {
            let key = UserKey::create(&inner).unwrap();
            key.set_string(Some("Text"), "Ünïcode \\ path").unwrap();
            key.set_number("Number", 7).unwrap();
        }
        assert_eq!(
            read_string(&inner, "Text").as_deref(),
            Some("Ünïcode \\ path")
        );
        assert_eq!(read_string(&inner, "Missing"), None);
        delete_key(&path).unwrap();
        assert_eq!(read_string(&inner, "Text"), None);
        delete_key(&path).unwrap();
    }

    #[test]
    fn a_shortcut_is_written() {
        let _apartment = Apartment::enter().unwrap();
        assert!(start_menu().unwrap().is_dir());
        let dir = std::env::temp_dir().join(format!("litebrisk-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test.lnk");
        create_shortcut(&link, &std::env::current_exe().unwrap(), "Test").unwrap();
        assert!(std::fs::metadata(&link).unwrap().len() > 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
