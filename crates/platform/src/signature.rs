//! ECDSA P-256 signatures through Windows' own cryptography.

use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCKEY_BLOB, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB,
    BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PRIVATE_P256_MAGIC, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
    BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCryptDestroyKey, BCryptExportKey, BCryptFinalizeKeyPair,
    BCryptGenerateKeyPair, BCryptImportKeyPair, BCryptSignHash, BCryptVerifySignature,
};
use windows::core::PCWSTR;

use crate::{Error, Result};

/// The curve point's X and Y, 32 bytes each.
pub type PublicKey = [u8; 64];
/// X, Y and the secret D, 32 bytes each.
pub type PrivateKey = [u8; 96];
/// r and s, 32 bytes each.
pub type Signature = [u8; 64];

const HEADER: usize = size_of::<BCRYPT_ECCKEY_BLOB>();

fn check(status: NTSTATUS, what: &'static str) -> Result<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(Error::from_code(what, status.to_hresult()))
    }
}

struct Key(BCRYPT_KEY_HANDLE);

impl Key {
    fn import(kind: PCWSTR, magic: u32, parts: &[u8]) -> Result<Self> {
        let mut blob = Vec::with_capacity(HEADER + parts.len());
        blob.extend_from_slice(&magic.to_le_bytes());
        blob.extend_from_slice(&32u32.to_le_bytes());
        blob.extend_from_slice(parts);
        let mut handle = BCRYPT_KEY_HANDLE::default();
        // SAFETY: the pseudo-handle needs no provider; CNG checks the blob, which is read
        // within the call.
        let status = unsafe {
            BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                None,
                kind,
                &mut handle,
                &blob,
                0,
            )
        };
        check(status, "read a signing key")?;
        Ok(Self(handle))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from CNG and is destroyed once.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

/// Whether `signature` is `key`'s signature of the SHA-256 hash `digest`.
pub fn verify(key: &PublicKey, digest: &[u8; 32], signature: &Signature) -> Result<bool> {
    let key = Key::import(BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, key)?;
    // SAFETY: the key is live; the digest and the signature are read within the call.
    let status = unsafe { BCryptVerifySignature(key.0, None, digest, signature, BCRYPT_FLAGS(0)) };
    Ok(status.is_ok())
}

/// Signs the SHA-256 hash `digest`.
pub fn sign(key: &PrivateKey, digest: &[u8; 32]) -> Result<Signature> {
    let key = Key::import(BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDSA_PRIVATE_P256_MAGIC, key)?;
    let mut signature = [0; 64];
    let mut written = 0;
    // SAFETY: the key is live; the output is the 64 bytes a P-256 signature takes.
    let status = unsafe {
        BCryptSignHash(
            key.0,
            None,
            digest,
            Some(&mut signature),
            &mut written,
            BCRYPT_FLAGS(0),
        )
    };
    check(status, "sign")?;
    Ok(signature)
}

/// Makes a new key pair.
pub fn generate() -> Result<PrivateKey> {
    let mut handle = BCRYPT_KEY_HANDLE::default();
    // SAFETY: the pseudo-handle needs no provider; `handle` receives the key.
    let status =
        unsafe { BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut handle, 256, 0) };
    check(status, "make a signing key")?;
    let key = Key(handle);
    // SAFETY: the key was just generated.
    let status = unsafe { BCryptFinalizeKeyPair(key.0, 0) };
    check(status, "make a signing key")?;
    let mut blob = [0; HEADER + size_of::<PrivateKey>()];
    let mut written = 0;
    // SAFETY: the key is live; the output has the size of a P-256 private blob.
    let status = unsafe {
        BCryptExportKey(
            key.0,
            None,
            BCRYPT_ECCPRIVATE_BLOB,
            Some(&mut blob),
            &mut written,
            0,
        )
    };
    check(status, "export the signing key")?;
    let mut parts = [0; 96];
    parts.copy_from_slice(&blob[HEADER..]);
    Ok(parts)
}

/// The public half of `key`.
#[must_use]
pub fn public_half(key: &PrivateKey) -> PublicKey {
    let mut public = [0; 64];
    public.copy_from_slice(&key[..64]);
    public
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::sha256;

    #[test]
    fn a_signature_verifies_and_a_changed_one_does_not() {
        let private = generate().unwrap();
        let public = public_half(&private);
        let digest = sha256(b"1.2.3").unwrap();
        let signature = sign(&private, &digest).unwrap();
        assert!(verify(&public, &digest, &signature).unwrap());

        let mut wrong = signature;
        wrong[10] ^= 1;
        assert!(!verify(&public, &digest, &wrong).unwrap());
        assert!(!verify(&public, &sha256(b"1.2.4").unwrap(), &signature).unwrap());
        let stranger = public_half(&generate().unwrap());
        assert!(!verify(&stranger, &digest, &signature).unwrap());
    }

    #[test]
    fn a_point_off_the_curve_is_no_key() {
        assert!(verify(&[7; 64], &[0; 32], &[1; 64]).is_err());
    }
}
