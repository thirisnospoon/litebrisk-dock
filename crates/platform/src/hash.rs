//! SHA-256 through Windows' own cryptography.

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use crate::{Error, Result};

/// The SHA-256 of `data`.
pub fn sha256(data: &[u8]) -> Result<[u8; 32]> {
    let mut hash = [0; 32];
    // SAFETY: the pseudo-handle needs no provider; the output is the 32 bytes SHA-256 makes.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    if status.is_ok() {
        Ok(hash)
    } else {
        Err(Error::from_code("hash data", status.to_hresult()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_of_a_known_text() {
        // The example in FIPS 180-2, appendix B.1.
        let hash = sha256(b"abc").unwrap();
        assert_eq!(hash[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(hash[28..], [0xf2, 0x00, 0x15, 0xad]);
    }
}
