//! The release files, in `dist/` (docs/adr/0008-installer.md):
//!
//! - `litebrisk-dock-<version>-setup.exe`: the setup with the release at its end;
//! - `litebrisk-dock-<version>-windows-x64.zip`: the same files, for running without
//!   installing;
//! - with the update key, `<setup>.sig` (docs/adr/0014-updates.md);
//! - `SHA256SUMS`.
//!
//! A code signature, once there is a certificate, is added to the setup after this step; the
//! setup finds the release in front of it. The `.sig` has to be made after that.

use std::fmt::{Display, Write as _};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use platform::signature::{self, PrivateKey};
use setup::payload;
use update::Signed;

use crate::{APP, Failure, SETUP, root};

const SETUP_EXE: &str = "litebrisk-dock-setup.exe";
/// About twice the size today: a setup past it carries something it should not.
const MAX_SETUP: u64 = 5_000_000;

pub(crate) fn run(args: &[String]) -> Result<(), Failure> {
    let key = match args {
        [] => None,
        [flag, file] if flag == "--key" => Some(read_key(Path::new(file))?),
        _ => return Err(Failure::Usage("dist takes --key FILE or nothing".into())),
    };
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
    let setup_name = update::setup_name(update::Version::current());
    let installer = dist.join(&setup_name);
    fs::copy(release.join(SETUP_EXE), &installer).map_err(|e| broken(SETUP_EXE, &e))?;
    let sources = files.each_ref().map(|(name, path)| (*name, path.as_path()));
    payload::append(&installer, &sources).map_err(|e| broken("the setup's files", &e))?;
    check(&installer)?;

    let signature = dist.join(update::signature_name(&setup_name));
    match &key {
        Some(key) => sign(&installer, &setup_name, key, &signature)?,
        // One from an earlier run would be of another setup.
        None => drop(fs::remove_file(&signature)),
    }

    let zip = dist.join(format!("{APP}-{version}-windows-x64.zip"));
    make_zip(&zip, &sources)?;

    let mut sums = String::new();
    for path in [&installer, &zip] {
        let data = fs::read(path).map_err(|e| broken("a release file", &e))?;
        let hash = platform::hash::sha256(&data).map_err(|e| broken("the checksum", &e))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let _ = writeln!(sums, "{}  {name}", update::hex(&hash));
        println!("dist: {name}, {:.2} MB", data.len() as f64 / 1e6);
    }
    fs::write(dist.join("SHA256SUMS"), sums).map_err(|e| broken("SHA256SUMS", &e))
}

fn sign(setup: &Path, name: &str, key: &PrivateKey, out: &Path) -> Result<(), Failure> {
    let data = fs::read(setup).map_err(|e| broken("the setup", &e))?;
    let signed = Signed::new(update::Version::current(), name, &data, key)
        .map_err(|e| broken("the signature", &e))?;
    // Against the key in the dock, not the other half of this one: a setup signed with some other
    // key would be refused by every installed dock.
    if !update::public_key().is_some_and(|public| signed.verify(&public)) {
        return Err(Failure::Broken(
            "the dock would refuse this signature: it is not from the key in crates/update".into(),
        ));
    }
    fs::write(out, signed.to_json()).map_err(|e| broken("the signature", &e))?;
    println!("dist: {name}.sig");
    Ok(())
}

fn read_key(file: &Path) -> Result<PrivateKey, Failure> {
    let text = fs::read_to_string(file).map_err(|e| broken("the key file", &e))?;
    update::unhex(text.trim()).ok_or_else(|| Failure::Broken("the key file holds no key".into()))
}

/// Makes the key pair that signs updates: the private half goes to a new file, the public one is
/// printed for `crates/update/src/lib.rs`.
pub(crate) fn make_key(args: &[String]) -> Result<(), Failure> {
    let [file] = args else {
        return Err(Failure::Usage("update-key takes the file to write".into()));
    };
    let file = std::path::absolute(file).map_err(|e| broken("the key file", &e))?;
    let folder = file
        .parent()
        .and_then(|folder| folder.canonicalize().ok())
        .ok_or_else(|| Failure::Usage("the key file's folder does not exist".into()))?;
    let root = root()
        .canonicalize()
        .map_err(|e| broken("the repository", &e))?;
    if folder.starts_with(root) {
        return Err(Failure::Usage(
            "the key must be outside the repository".into(),
        ));
    }
    let key = signature::generate().map_err(|e| broken("the key", &e))?;
    // Never over a key that is there: without it no installed dock takes an update.
    fs::File::create_new(&file)
        .and_then(|mut out| out.write_all(update::hex(&key).as_bytes()))
        .map_err(|e| broken("the key file", &e))?;
    println!(
        "Private key: {}. Keep a copy somewhere else, and never publish it.\n\
         Public key, for PUBLIC_KEY in crates/update/src/lib.rs:\n{}",
        file.display(),
        update::hex(&signature::public_half(&key))
    );
    Ok(())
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
