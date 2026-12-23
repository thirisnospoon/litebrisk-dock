//! The `.sig` file next to a release's setup.

use platform::hash::sha256;
use platform::signature::{self, PrivateKey, PublicKey, Signature};
use serde_json::{Value, json};

use crate::Version;

/// What the project's key vouches for: this file is the setup of this version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub version: Version,
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub signature: Signature,
}

impl Signed {
    /// Signs `data`, the setup `file` of `version`.
    pub fn new(
        version: Version,
        file: &str,
        data: &[u8],
        key: &PrivateKey,
    ) -> platform::Result<Self> {
        let mut signed = Self {
            version,
            file: file.to_owned(),
            size: data.len() as u64,
            sha256: sha256(data)?,
            signature: [0; 64],
        };
        signed.signature = signature::sign(key, &signed.digest()?)?;
        Ok(signed)
    }

    /// The hash the signature is of. It covers everything, so a signature cannot be moved to
    /// another version, file or product.
    fn digest(&self) -> platform::Result<[u8; 32]> {
        let text = format!(
            "{} update\n{}\n{}\n{}\n{}\n",
            product::NAME,
            self.version,
            self.file,
            self.size,
            hex(&self.sha256)
        );
        sha256(text.as_bytes())
    }

    /// Whether `key` signed it.
    #[must_use]
    pub fn verify(&self, key: &PublicKey) -> bool {
        self.digest()
            .and_then(|digest| signature::verify(key, &digest, &self.signature))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn parse(json: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(json).ok()?;
        let text = |name: &str| value.get(name)?.as_str();
        Some(Self {
            version: Version::parse(text("version")?)?,
            file: text("file")?.to_owned(),
            size: value.get("size")?.as_u64()?,
            sha256: unhex(text("sha256")?)?,
            signature: unhex(text("signature")?)?,
        })
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        json!({
            "version": self.version.to_string(),
            "file": self.file,
            "size": self.size,
            "sha256": hex(&self.sha256),
            "signature": hex(&self.signature),
        })
        .to_string()
    }
}

#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[must_use]
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.as_bytes();
    if text.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = [0; N];
    for (byte, [high, low]) in out.iter_mut().zip(text.as_chunks::<2>().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_signed_verifies_and_nothing_else() {
        let private = signature::generate().unwrap();
        let public = signature::public_half(&private);
        let version = Version::parse("1.2.3").unwrap();
        let signed = Signed::new(version, "setup.exe", b"the setup", &private).unwrap();
        assert!(signed.verify(&public));
        let read = Signed::parse(signed.to_json().as_bytes()).unwrap();
        assert_eq!(read, signed);

        let changed: [fn(&mut Signed); 4] = [
            |s| s.version = Version::parse("1.2.4").unwrap(),
            |s| s.file = "other.exe".into(),
            |s| s.size += 1,
            |s| s.sha256[0] ^= 1,
        ];
        for change in changed {
            let mut other = signed.clone();
            change(&mut other);
            assert!(!other.verify(&public), "{other:?}");
        }
        let stranger = signature::public_half(&signature::generate().unwrap());
        assert!(!signed.verify(&stranger));
    }

    #[test]
    fn damaged_files_are_refused() {
        for bad in [&b""[..], b"{}", br#"{"version":"1.2.3","file":"a"}"#] {
            assert_eq!(Signed::parse(bad), None);
        }
        assert_eq!(unhex::<2>("00ff"), Some([0, 0xff]));
        assert_eq!(unhex::<2>("00f"), None);
        assert_eq!(unhex::<2>("00fg"), None);
    }
}
