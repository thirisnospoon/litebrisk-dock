//! Installing the dock for the current user, updating it in place and removing it (ADR 0008).

pub mod payload;
mod running;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use platform::autostart;
use platform::install::{self as os, UserKey};
use platform::process::SingleInstance;
use product::{
    AUTOSTART_TASK, EXE, NAME, OLD, OLDER, PREVIOUS_VERSION, SETUP_LOCK, VERSION,
    installed_apps_key,
};

use crate::payload::Payload;

/// The uninstaller in the install folder: the setup without its payload.
pub const UNINSTALLER: &str = "uninstall.exe";
/// Everything a release installs besides the uninstaller.
pub const FILES: [&str; 4] = [EXE, "LICENSE", "NOTICE", "THIRD-PARTY-NOTICES.txt"];

/// Why a step failed, in words the setup shows.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error("Cannot delete {path}: {source}")]
    Delete { path: PathBuf, source: io::Error },
    #[error("Cannot change the list of installed apps: {0}")]
    Registry(io::Error),
    #[error("This setup is damaged ({0}). Download it again.")]
    Payload(String),
    #[error("Windows did not say where programs are installed.")]
    NoFolder,
    #[error("{NAME} is still running. Right-click it, choose Exit, and try again.")]
    Running,
    #[error("Another setup is replacing the files. Try again in a moment.")]
    Busy,
    #[error("Cannot start {path}: {source}")]
    Start { path: PathBuf, source: io::Error },
    #[error("Cannot find the Start menu folder: {0}")]
    StartMenu(io::Error),
    #[error("{0}")]
    Windows(#[from] platform::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The folder of the current install, if its executable is still there.
#[must_use]
pub fn installed() -> Option<PathBuf> {
    os::read_string(&installed_apps_key(), "InstallLocation")
        .map(PathBuf::from)
        .filter(|dir| dir.join(EXE).is_file())
}

/// Where a first install goes: `%LOCALAPPDATA%\Programs\<name>`.
pub fn default_dir() -> Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("Programs").join(NAME))
        .ok_or(Error::NoFolder)
}

/// Whether the dock installed in `dir` starts when the user signs in.
#[must_use]
pub fn starts_at_sign_in(dir: &Path) -> bool {
    autostart::is_on(AUTOSTART_TASK, &dir.join(EXE)).unwrap_or(false)
}

/// Installs the dock in `dir` from the setup `setup_exe` and its `payload`, or replaces the
/// one there, and returns whether a dock was running. That one is asked to exit first, which
/// gives the taskbar back.
///
/// `at_sign_in` turns the start at sign-in on or off; `None` leaves it as it is.
pub fn install(
    setup_exe: &Path,
    payload: &Payload,
    dir: &Path,
    at_sign_in: Option<bool>,
) -> Result<bool> {
    check(payload)?;
    let _alone = SingleInstance::acquire(SETUP_LOCK)?.ok_or(Error::Busy)?;
    // Held until the files are in place, so a dock cannot start from half of them.
    let stopped = running::stop()?;
    fs::create_dir_all(dir).map_err(|source| Error::Write {
        path: dir.to_path_buf(),
        source,
    })?;
    unpack(setup_exe, payload, dir)?;
    for name in [OLD, OLDER] {
        // Nothing runs them now; one that cannot be deleted is replaced by the next update.
        let _ = fs::remove_file(side(dir, EXE, name));
    }
    register(dir, payload).map_err(Error::Registry)?;
    let shortcut = shortcut().map_err(Error::StartMenu)?;
    let exe = dir.join(EXE);
    os::create_shortcut(&shortcut, &exe, NAME).map_err(|source| Error::Write {
        path: shortcut,
        source,
    })?;
    match at_sign_in {
        Some(true) => autostart::turn_on(AUTOSTART_TASK, &exe)?,
        // Another copy's task is that copy's business.
        Some(false) if autostart::is_on(AUTOSTART_TASK, &exe)? => {
            autostart::turn_off(AUTOSTART_TASK)?;
        }
        _ => {}
    }
    Ok(stopped.was_running)
}

/// Replaces the files of the dock installed in `dir` while it runs. Its program stays next to
/// the new one, to go back to (ADR 0014).
pub fn replace(setup_exe: &Path, payload: &Payload, dir: &Path) -> Result<()> {
    check(payload)?;
    let _alone = SingleInstance::acquire(SETUP_LOCK)?.ok_or(Error::Busy)?;
    let before = os::read_string(&installed_apps_key(), VERSION);
    let (old, older) = (side(dir, EXE, OLD), side(dir, EXE, OLDER));
    if old.exists() && fs::remove_file(&old).is_err() {
        // The supervisor still runs from it, after an update in this session.
        fs::rename(&old, &older).map_err(|source| Error::Write {
            path: older,
            source,
        })?;
    }
    unpack(setup_exe, payload, dir)?;
    register(dir, payload).map_err(Error::Registry)?;
    if let Some(before) = before {
        UserKey::create(&installed_apps_key())
            .and_then(|key| key.set_string(Some(PREVIOUS_VERSION), &before))
            .map_err(Error::Registry)?;
    }
    Ok(())
}

/// Whether the setup carries everything a release installs.
fn check(payload: &Payload) -> Result<()> {
    let has = |name: &str| payload.entries.iter().any(|entry| entry.name == name);
    match FILES.iter().find(|name| !has(name)) {
        Some(missing) => Err(Error::Payload(format!("{missing} is missing"))),
        None => Ok(()),
    }
}

fn side(dir: &Path, name: &str, suffix: &str) -> PathBuf {
    dir.join(format!("{name}.{suffix}"))
}

/// Writes every file next to its place, then swaps them all in.
fn unpack(setup_exe: &Path, payload: &Payload, dir: &Path) -> Result<()> {
    let files = payload
        .entries
        .iter()
        .filter(|entry| FILES.contains(&entry.name.as_str()))
        .map(|entry| (entry.name.as_str(), entry.offset, entry.size))
        .chain([(UNINSTALLER, 0, payload.head)]);
    let mut names = Vec::new();
    for (name, offset, size) in files {
        let new = side(dir, name, "new");
        names.push(name);
        if let Err(source) = payload::copy_range(setup_exe, offset, size, &new) {
            discard(dir, &names);
            return Err(Error::Write { path: new, source });
        }
    }
    swap_in(dir, &names)
}

/// Deletes what an install that stopped had written.
fn discard(dir: &Path, names: &[&str]) {
    for name in names {
        // One that was swapped in or never written is not there.
        let _ = fs::remove_file(side(dir, name, "new"));
    }
}

/// Puts every `<name>.new` in place of `<name>`, all or none: a failure puts back what was
/// already swapped.
fn swap_in(dir: &Path, names: &[&str]) -> Result<()> {
    for (index, name) in names.iter().enumerate() {
        if let Err(source) = swap(dir, name) {
            for done in &names[..index] {
                let (target, old) = (dir.join(done), side(dir, done, OLD));
                if old.exists() {
                    // Best effort: the failure that is reported is the first one.
                    let _ = fs::rename(&old, &target);
                } else {
                    let _ = fs::remove_file(&target);
                }
            }
            discard(dir, names);
            return Err(Error::Write {
                path: dir.join(name),
                source,
            });
        }
    }
    for name in names.iter().filter(|name| **name != EXE) {
        // One still open somewhere stays; the next install replaces it.
        let _ = fs::remove_file(side(dir, name, OLD));
    }
    Ok(())
}

/// Moves `<name>` aside and `<name>.new` into its place, or leaves `<name>` as it was.
fn swap(dir: &Path, name: &str) -> io::Result<()> {
    let (target, old) = (dir.join(name), side(dir, name, OLD));
    let had = target.exists();
    if had {
        fs::rename(&target, &old)?;
    } else if old.exists() {
        // Left by an earlier install; taken for this one's on a failure.
        fs::remove_file(&old)?;
    }
    fs::rename(side(dir, name, "new"), &target).inspect_err(|_| {
        if had {
            let _ = fs::rename(&old, &target);
        }
    })
}

fn register(dir: &Path, payload: &Payload) -> io::Result<()> {
    let size = payload.size() + payload.head;
    let uninstaller = dir.join(UNINSTALLER).display().to_string();
    let key = UserKey::create(&installed_apps_key())?;
    for (name, value) in [
        ("DisplayName", NAME.to_owned()),
        (VERSION, env!("CARGO_PKG_VERSION").to_owned()),
        ("Publisher", product::PUBLISHER.to_owned()),
        ("DisplayIcon", dir.join(EXE).display().to_string()),
        ("InstallLocation", dir.display().to_string()),
        ("UninstallString", format!("\"{uninstaller}\"")),
        (
            "QuietUninstallString",
            format!("\"{uninstaller}\" --silent"),
        ),
        ("URLInfoAbout", product::REPOSITORY.to_owned()),
    ] {
        key.set_string(Some(name), &value)?;
    }
    key.set_number(
        "EstimatedSize",
        u32::try_from(size / 1024).unwrap_or(u32::MAX),
    )?;
    key.set_number("NoModify", 1)?;
    key.set_number("NoRepair", 1)
}

fn shortcut() -> io::Result<PathBuf> {
    Ok(os::start_menu()?.join(format!("{NAME}.lnk")))
}

/// Removes the install in `dir`. A running dock is asked to exit first, and a taskbar a
/// crashed one left hidden is given back. The entry in the list of installed apps goes last,
/// so an uninstall that stops half way can be run again from there.
pub fn uninstall(dir: &Path) -> Result<()> {
    let stopped = running::stop()?;
    running::restore_taskbar(&dir.join(EXE));
    if autostart::is_on(AUTOSTART_TASK, &dir.join(EXE))? {
        autostart::turn_off(AUTOSTART_TASK)?;
    }
    let mut files = vec![shortcut().map_err(Error::StartMenu)?];
    for name in FILES.iter().chain([&UNINSTALLER]) {
        files.push(dir.join(name));
        files.push(side(dir, name, "new"));
        files.push(side(dir, name, OLD));
    }
    files.push(side(dir, EXE, OLDER));
    for path in files {
        delete_file(path)?;
    }
    // Fails when the user put something there, which stays.
    let _ = fs::remove_dir(dir);
    os::delete_key(&installed_apps_key()).map_err(Error::Registry)?;
    drop(stopped);
    Ok(())
}

/// How long a file may stay in use: a program that has just ended, the uninstaller that
/// started this one among them, is let go of a moment later.
const IN_USE: Duration = Duration::from_secs(5);

/// Deletes `path`; one that is not there is no error.
fn delete_file(path: PathBuf) -> Result<()> {
    let started = Instant::now();
    loop {
        match fs::remove_file(&path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    && started.elapsed() < IN_USE =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            Err(source) => return Err(Error::Delete { path, source }),
        }
    }
}

/// The files and folders the dock makes in its data folder.
const DATA: [&str; 10] = [
    "settings.json",
    "launchpad.json",
    "launchpad.cache",
    "dock.cache",
    "taskbar.json",
    "animation.json",
    "wallpaper.json",
    "wallpaper",
    "updates",
    "logs",
];

/// Where the dock keeps its settings, if it has any yet.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(product::DATA_FOLDER))
        .filter(|dir| dir.is_dir())
}

/// Deletes what the dock keeps in `dir`, and the folder when nothing else is in it.
pub fn delete_data(dir: &Path) -> Result<()> {
    for path in DATA.map(|name| dir.join(name)) {
        let deleted = if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        match deleted {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                return Err(Error::Delete { path, source });
            }
            _ => {}
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("litebrisk-setup-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_files_replace_old_ones_and_leave_nothing_beside_them() {
        let dir = Dir::new("swap");
        dir.write("a", "old");
        dir.write("a.new", "new");
        dir.write("b.new", "new");
        swap_in(&dir.0, &["a", "b"]).unwrap();
        assert_eq!(dir.read("a").as_deref(), Some("new"));
        assert_eq!(dir.names(), ["a", "b"]);
    }

    #[test]
    fn the_replaced_program_stays_to_go_back_to() {
        let dir = Dir::new("keep");
        dir.write(EXE, "old");
        dir.write(&format!("{EXE}.new"), "new");
        swap_in(&dir.0, &[EXE]).unwrap();
        assert_eq!(dir.read(EXE).as_deref(), Some("new"));
        assert_eq!(dir.read(&format!("{EXE}.{OLD}")).as_deref(), Some("old"));
    }

    #[test]
    fn a_failure_half_way_puts_the_old_files_back() {
        let dir = Dir::new("undo");
        dir.write("a", "old a");
        dir.write("a.new", "new a");
        dir.write("fresh.new", "was not there before");
        dir.write("b", "old b");
        // There is no b.new, so its turn fails.
        assert!(swap_in(&dir.0, &["a", "fresh", "b"]).is_err());
        assert_eq!(dir.read("a").as_deref(), Some("old a"));
        assert_eq!(dir.read("b").as_deref(), Some("old b"));
        assert_eq!(dir.names(), ["a", "b"]);
    }

    #[test]
    fn a_setup_without_every_file_changes_nothing() {
        let dir = Dir::new("missing");
        let target = dir.0.join("app");
        let payload = Payload {
            head: 0,
            entries: Vec::new(),
        };
        let result = install(&dir.0.join("setup.exe"), &payload, &target, None);
        assert!(matches!(result, Err(Error::Payload(_))));
        assert!(!target.exists());
    }

    #[test]
    fn deleting_the_data_leaves_other_files() {
        let dir = Dir::new("data");
        dir.write("settings.json", "{}");
        dir.write("mine.txt", "keep");
        fs::create_dir(dir.0.join("logs")).unwrap();
        dir.write("logs/dock.log", "");
        delete_data(&dir.0).unwrap();
        assert_eq!(dir.names(), ["mine.txt"]);
    }
}
