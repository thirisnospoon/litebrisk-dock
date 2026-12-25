//! Secrets in Windows Credential Manager, encrypted for the user who saved them.

use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
    CredDeleteW, CredEnumerateW, CredFree, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

use crate::Result;
use crate::error::Context;

/// The longest secret, in bytes.
pub const MOST: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;
/// The longest label, in UTF-16 units.
const MOST_LABEL: usize = 200;

/// A secret under a name of the program's own.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    pub name: String,
    /// What the user knows it by; Credential Manager shows it.
    pub label: String,
    pub value: String,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Saves `secret`, over the one with its name. It stays on this PC.
pub fn save(secret: &Secret) -> Result<()> {
    let mut name = wide(&secret.name, usize::MAX);
    let mut label = wide(&secret.label, MOST_LABEL);
    let mut value = secret.value.clone().into_bytes();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: value.len() as u32,
        CredentialBlob: value.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(label.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: the structure and what it points to outlive the call, which copies them.
    unsafe { CredWriteW(&credential, 0) }.context("save to Credential Manager")
}

/// The secrets whose names begin with `prefix`, by name.
pub fn all(prefix: &str) -> Result<Vec<Secret>> {
    /// Far more than anybody saves.
    const MOST_FOUND: usize = 1000;
    let filter = HSTRING::from(format!("{prefix}*"));
    let mut count = 0;
    let mut found: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: the filter outlives the call; the out pointers are valid.
    let read = unsafe { CredEnumerateW(&filter, None, &mut count, &mut found) };
    match read {
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
        other => other.context("read from Credential Manager")?,
    }
    let count = (count as usize).min(MOST_FOUND);
    // SAFETY: on success `found` points to that many pointers, until it is freed below.
    let list = unsafe { std::slice::from_raw_parts(found, count) };
    let mut secrets: Vec<Secret> = list
        .iter()
        .filter_map(|&credential| {
            // SAFETY: each pointer is to a credential in the same allocation.
            let credential = unsafe { &*credential };
            read_one(credential)
        })
        .collect();
    // SAFETY: allocated by the call above and freed once; nothing points into it any more.
    unsafe { CredFree(found.cast::<c_void>()) };
    secrets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(secrets)
}

fn read_one(credential: &CREDENTIALW) -> Option<Secret> {
    // SAFETY: a string that ends in a zero, or null.
    let text = |text: PWSTR| (!text.is_null()).then(|| unsafe { text.to_string() }.ok())?;
    if credential.CredentialBlob.is_null() {
        return None;
    }
    let size = credential.CredentialBlobSize as usize;
    // SAFETY: the credential says how many bytes there are.
    let value = unsafe { std::slice::from_raw_parts(credential.CredentialBlob, size) };
    Some(Secret {
        name: text(credential.TargetName)?,
        label: text(credential.UserName).unwrap_or_default(),
        value: String::from_utf8(value.to_vec()).ok()?,
    })
}

/// Deletes the secret with this name; one that is not there is fine.
pub fn delete(name: &str) -> Result<()> {
    // SAFETY: the name outlives the call.
    match unsafe { CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None) } {
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        other => other.context("delete from Credential Manager"),
    }
}

fn wide(text: &str, most: usize) -> Vec<u16> {
    let mut used = 0;
    let fitting = text.chars().take_while(|c| {
        used += c.len_utf16();
        used <= most
    });
    let mut units: Vec<u16> = Vec::new();
    for c in fitting {
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    units.push(0);
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_until_it_is_deleted() {
        let prefix = format!("platform test {}/", std::process::id());
        let secret = Secret {
            name: format!("{prefix}1"),
            label: "Робота".repeat(100),
            value: "https://example.com/ключ".into(),
        };
        assert_eq!(all(&prefix).unwrap(), []);
        save(&secret).unwrap();
        let found = all(&prefix).unwrap();
        delete(&secret.name).unwrap();
        delete(&secret.name).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&found[0].name, &found[0].value),
            (&secret.name, &secret.value)
        );
        assert_eq!(found[0].label.chars().count(), MOST_LABEL);
        assert_eq!(all(&prefix).unwrap(), []);
        assert!(!format!("{secret:?}").contains("example"));
    }
}
