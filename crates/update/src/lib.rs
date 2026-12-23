//! Newer releases (ADR 0014): finding one on GitHub, downloading its setup, checking it before
//! anything runs it, and going back to the program before. Nothing here starts on its own.

mod previous;
mod signed;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use platform::hash::sha256;
use platform::http::{self, HttpError, Request};
use platform::install;
use platform::signature::PublicKey;
use product::{BESIDE, EXE};
use serde_json::Value;

pub use previous::{forget, go_back, restore_version};
pub use signed::{Signed, hex, unhex};

/// The public half of the key `cargo xtask update-key` made. Without one no update can be
/// installed, only downloaded by hand.
const PUBLIC_KEY: Option<&str> = Some(
    "5629a0831ce233db8b2ea8f26eca227f0505d04c95bc2c4442b1147b4e3853ffc6bfe20f41488674b328f641db380f917ccdff9ed97ac1863969647ba8992bb4",
);

const MAX_ANSWER: u64 = 1024 * 1024;
const MAX_SIGNATURE: u64 = 4 * 1024;
const MAX_SETUP: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
/// What a program needs of the environment; the rest stays here.
const ENVIRONMENT: [&str; 6] = [
    "SystemRoot",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
];
const FILE_SHARE_READ: u32 = 1;

/// Why an update failed, in words for the user.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("GitHub could not be reached")]
    Network(#[from] HttpError),
    #[error("GitHub's answer was not understood")]
    Answer,
    #[error("The download could not be verified")]
    Unverified,
    #[error("The download could not be saved")]
    Disk(#[from] io::Error),
    #[error("The files could not be replaced")]
    Setup(Option<i32>),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A release version: major, minor, patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// `1.2.3` or `v1.2.3`; anything else, a pre-release included, is no version here.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut next = || {
            let part = parts.next()?;
            let plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            plain.then(|| part.parse().ok()).flatten()
        };
        let version = Self(next()?, next()?, next()?);
        parts.next().is_none().then_some(version)
    }

    /// The version of this build.
    #[must_use]
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A newer release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// Its setup and signature are both there.
    installable: bool,
}

impl Release {
    /// Its page on GitHub, with the notes and the files.
    #[must_use]
    pub fn page(&self) -> String {
        format!("{}/releases/tag/v{}", product::REPOSITORY, self.version)
    }

    /// Whether this copy of the program can be replaced by it.
    #[must_use]
    pub fn can_install(&self) -> bool {
        self.installable && public_key().is_some() && is_installed()
    }

    fn url(&self, file: &str) -> String {
        let repository = product::REPOSITORY;
        format!("{repository}/releases/download/v{}/{file}", self.version)
    }
}

/// The file name of a version's setup.
#[must_use]
pub fn setup_name(version: Version) -> String {
    format!("{}-{version}-setup.exe", EXE.trim_end_matches(".exe"))
}

/// The file name of the signature of `setup`.
#[must_use]
pub fn signature_name(setup: &str) -> String {
    format!("{setup}.sig")
}

/// The key this build takes updates by; `None` when it has none.
pub fn public_key() -> Option<PublicKey> {
    PUBLIC_KEY.and_then(unhex)
}

/// Whether this program is the one the setup installed.
fn is_installed() -> bool {
    let folder = install::read_string(&product::installed_apps_key(), "InstallLocation");
    match (folder, platform::process::this_executable()) {
        (Some(folder), Ok(exe)) => exe == Path::new(&folder).join(EXE),
        _ => false,
    }
}

/// Asks GitHub for the latest release; `None` when it is not newer than this build.
pub fn check(cancel: &AtomicBool) -> Result<Option<Release>> {
    let path = product::REPOSITORY.trim_start_matches("https://github.com/");
    let url = format!("https://api.github.com/repos/{path}/releases/latest");
    let answer = fetch(
        &url,
        "application/vnd.github+json",
        MAX_ANSWER,
        cancel,
        |_| (),
    )?;
    newer(&answer, Version::current())
}

fn fetch(
    url: &str,
    accept: &str,
    max_bytes: u64,
    cancel: &AtomicBool,
    progress: impl FnMut(u64),
) -> Result<Vec<u8>> {
    let wanted = Request {
        url,
        agent: product::NAME,
        accept,
        max_bytes,
        timeout: TIMEOUT,
    };
    Ok(http::get(&wanted, cancel, progress)?)
}

/// The release GitHub describes in `answer`, when it is newer than `current`.
fn newer(answer: &[u8], current: Version) -> Result<Option<Release>> {
    let answer: Value = serde_json::from_slice(answer).map_err(|_| Error::Answer)?;
    let tag = answer["tag_name"].as_str().ok_or(Error::Answer)?;
    let version = Version::parse(tag).filter(|_| tag.starts_with('v'));
    let Some(version) = version.filter(|version| *version > current) else {
        return Ok(None);
    };
    let assets = answer["assets"].as_array().ok_or(Error::Answer)?;
    let has = |name: &str| assets.iter().any(|asset| asset["name"] == name);
    let setup = setup_name(version);
    Ok(Some(Release {
        version,
        installable: has(&setup) && has(&signature_name(&setup)),
    }))
}

/// Downloads the release's setup into `folder`, checks it and has it put the new files in place
/// of this program's, which goes on running. `progress` hears how much has come, in percent.
pub fn install(
    release: &Release,
    folder: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u8),
) -> Result<()> {
    let key = public_key().ok_or(Error::Unverified)?;
    let name = setup_name(release.version);
    let any = "application/octet-stream";
    let signature = release.url(&signature_name(&name));
    let signature = fetch(&signature, any, MAX_SIGNATURE, cancel, |_| ())?;
    let signed = Signed::parse(&signature).ok_or(Error::Unverified)?;
    if signed.version != release.version || signed.file != name || !signed.verify(&key) {
        return Err(Error::Unverified);
    }
    let setup = fetch(&release.url(&name), any, MAX_SETUP, cancel, |bytes| {
        progress((bytes * 100 / signed.size.max(1)).min(100) as u8);
    })?;
    fs::create_dir_all(folder)?;
    let file = Temporary(folder.join(&name));
    fs::write(&file.0, setup)?;
    run(&file.0, &signed)
}

/// Runs the setup at `path` when it is the signed one. It is read again from the disk, and
/// nobody can write to it from then until it has ended.
fn run(path: &Path, signed: &Signed) -> Result<()> {
    let mut held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    if !matches(&mut held, signed)? {
        return Err(Error::Unverified);
    }
    let mut command = Command::new(path);
    command.env_clear().arg(BESIDE);
    for name in ENVIRONMENT {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Setup(status.code()))
    }
}

fn matches(file: &mut File, signed: &Signed) -> Result<bool> {
    if signed.size > MAX_SETUP || file.metadata()?.len() != signed.size {
        return Ok(false);
    }
    let mut data = Vec::new();
    file.take(MAX_SETUP).read_to_end(&mut data)?;
    let hash = sha256(&data).map_err(|_| Error::Unverified)?;
    Ok(hash == signed.sha256)
}

/// A file deleted when it is not needed any more.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        // One that stays is replaced by the next download.
        let _ = fs::remove_file(&self.0);
        if let Some(folder) = self.0.parent() {
            let _ = fs::remove_dir(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURRENT: Version = Version(0, 1, 0);

    fn answer(tag: &str, files: &[&str]) -> Vec<u8> {
        let assets: Vec<_> = files
            .iter()
            .map(|name| serde_json::json!({ "name": name }))
            .collect();
        serde_json::json!({ "tag_name": tag, "assets": assets })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn the_public_key_can_be_read() {
        assert!(public_key().is_some());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(Version::parse("v0.10.0") > Version::parse("0.9.9"));
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.3-rc1",
            "1.2.x",
            "v",
            "1..3",
            "99999999999.0.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert_eq!(Version(1, 2, 3).to_string(), "1.2.3");
    }

    #[test]
    fn a_newer_release_with_both_files_can_be_installed() {
        let files = [
            "litebrisk-dock-0.2.0-setup.exe",
            "litebrisk-dock-0.2.0-setup.exe.sig",
        ];
        let release = newer(&answer("v0.2.0", &files), CURRENT).unwrap().unwrap();
        assert!(release.installable);
        assert_eq!(
            release.url("a.exe"),
            "https://github.com/thirisnospoon/litebrisk-dock/releases/download/v0.2.0/a.exe"
        );
        assert!(release.page().ends_with("/releases/tag/v0.2.0"));

        let unsigned = newer(&answer("v0.2.0", &files[..1]), CURRENT).unwrap();
        assert!(!unsigned.unwrap().installable);
    }

    #[test]
    fn the_same_and_older_and_odd_releases_are_not_offered() {
        for tag in ["v0.1.0", "v0.0.9", "v0.2.0-rc1", "nightly", "0.2.0"] {
            assert_eq!(newer(&answer(tag, &[]), CURRENT).unwrap(), None, "{tag}");
        }
    }

    #[test]
    fn an_answer_that_is_not_a_release_is_an_error() {
        for bad in [&b"<html>"[..], b"{}", b"[]", b"{\"tag_name\":\"v9.0.0\"}"] {
            assert!(matches!(newer(bad, CURRENT), Err(Error::Answer)));
        }
    }

    #[test]
    fn a_file_other_than_the_signed_one_does_not_run() {
        let folder = std::env::temp_dir().join(format!("dock-update-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = Temporary(folder.join("setup.exe"));
        fs::write(&file.0, b"not it").unwrap();
        let mut signed = Signed {
            version: Version(0, 2, 0),
            file: "setup.exe".into(),
            size: 6,
            sha256: sha256(b"this i").unwrap(),
            signature: [0; 64],
        };
        assert!(matches!(run(&file.0, &signed), Err(Error::Unverified)));
        signed.sha256 = sha256(b"not it").unwrap();
        signed.size = 7;
        assert!(matches!(run(&file.0, &signed), Err(Error::Unverified)));
        drop(file);
        assert!(!folder.exists());
    }

    /// The release of this very version is the newest one, or one is offered.
    #[test]
    #[ignore = "uses the network"]
    fn github_is_understood() {
        let found = check(&AtomicBool::new(false)).unwrap();
        assert!(found.is_none_or(|release| release.version > Version::current()));
    }
}
