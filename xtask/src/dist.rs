//! The release files, in `dist/` (docs/adr/0008-installer.md):
//!
//! - `litebrisk-dock-<version>-setup.exe`: the setup with the release at its end;
//! - `litebrisk-dock-<version>-windows-x64.zip`: the same files, for running without
//!   installing;
//! - `SHA256SUMS`.
//!
//! A code signature, once there is a certificate, is added to the setup after this step; the
//! setup finds the release in front of it.

use std::fmt::{Display, Write as _};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use setup::payload;

use crate::{APP, Failure, SETUP, root};

const SETUP_EXE: &str = "litebrisk-dock-setup.exe";
/// About twice the size today: a setup past it carries something it should not.
const MAX_SETUP: u64 = 5_000_000;

pub(crate) fn run(args: &[String]) -> Result<(), Failure> {
    if let Some(extra) = args.first() {
        return Err(Failure::Usage(format!(
            "dist takes no arguments, got `{extra}`"
        )));
    }
    let root = root();
    build()?;
    let release = root.join("target/release");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).map_err(|e| broken("dist", &e))?;

    let files = setup::FILES.map(|name| {
        let folder = if name == product::EXE {
            &release
        } else {
            &root
        };
        (name, folder.join(name))
    });
    let version = env!("CARGO_PKG_VERSION");
    let installer = dist.join(format!("{APP}-{version}-setup.exe"));
    fs::copy(release.join(SETUP_EXE), &installer).map_err(|e| broken(SETUP_EXE, &e))?;
    let sources = files.each_ref().map(|(name, path)| (*name, path.as_path()));
    payload::append(&installer, &sources).map_err(|e| broken("the setup's files", &e))?;
    check(&installer)?;

    let zip = dist.join(format!("{APP}-{version}-windows-x64.zip"));
    make_zip(&zip, &sources)?;

    let mut sums = String::new();
    for path in [&installer, &zip] {
        let data = fs::read(path).map_err(|e| broken("a release file", &e))?;
        let hash = platform::hash::sha256(&data).map_err(|e| broken("the checksum", &e))?;
        for byte in hash {
            let _ = write!(sums, "{byte:02x}");
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let _ = writeln!(sums, "  {name}");
        println!("dist: {name}, {:.2} MB", data.len() as f64 / 1e6);
    }
    fs::write(dist.join("SHA256SUMS"), sums).map_err(|e| broken("SHA256SUMS", &e))
}

fn broken(what: &str, error: &dyn Display) -> Failure {
    Failure::Broken(format!("{what}: {error}"))
}

fn build() -> Result<(), Failure> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "--locked"])
        .args(["--package", APP, "--package", SETUP])
        .status()
        .map_err(|e| broken("cargo", &e))?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Broken("the release build failed".into()))
    }
}

/// Reads the setup back the way it reads itself.
fn check(installer: &Path) -> Result<(), Failure> {
    let found = payload::find(installer)
        .map_err(|e| broken("the setup", &e))?
        .ok_or_else(|| Failure::Broken("the setup does not find its files".into()))?;
    let size = found.head + found.size();
    if size > MAX_SETUP {
        return Err(Failure::Check(format!(
            "the setup is {size} bytes, over the limit of {MAX_SETUP}"
        )));
    }
    Ok(())
}

/// Makes the zip with Windows' own `tar.exe`, from a folder that holds nothing else.
fn make_zip(zip: &Path, sources: &[(&str, &Path)]) -> Result<(), Failure> {
    let stage = zip.with_extension("stage");
    // Left by a run that was stopped.
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| broken("the zip's folder", &e))?;
    for (name, path) in sources {
        fs::copy(path, stage.join(name)).map_err(|e| broken(name, &e))?;
    }
    let windows = std::env::var_os("SystemRoot")
        .ok_or_else(|| Failure::Broken("SystemRoot is not set".into()))?;
    let status = Command::new(PathBuf::from(windows).join("System32/tar.exe"))
        .args(["-a", "-c", "-f"])
        .arg(zip)
        .arg("-C")
        .arg(&stage)
        .args(sources.iter().map(|(name, _)| name))
        .status();
    let _ = fs::remove_dir_all(&stage);
    if status.map_err(|e| broken("tar.exe", &e))?.success() {
        Ok(())
    } else {
        Err(Failure::Broken("tar.exe could not make the zip".into()))
    }
}
