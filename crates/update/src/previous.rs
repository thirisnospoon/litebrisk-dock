//! The program an update replaced, kept next to the new one until that has proven itself.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use platform::install::{self, UserKey};
use product::{OLD, OLDER, PREVIOUS_VERSION, VERSION};

use crate::Version;

fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// Puts the program from before the last update back in place of `exe`, which may be running.
/// `false` when there is none.
pub fn go_back(exe: &Path) -> io::Result<bool> {
    let old = beside(exe, OLD);
    if !old.is_file() {
        return Ok(false);
    }
    if fs::remove_file(exe).is_err() {
        // It runs: the supervisor may be of the failed version.
        fs::rename(exe, beside(exe, OLDER))?;
    }
    fs::rename(&old, exe)?;
    Ok(true)
}

/// Has the list of installed apps show the version before the last update again, and returns the
/// one it showed.
pub fn restore_version() -> Option<Version> {
    let entry = product::installed_apps_key();
    let before = install::read_string(&entry, PREVIOUS_VERSION)?;
    let failed = install::read_string(&entry, VERSION)?;
    // Only what the list shows; the program is back either way.
    let _ = UserKey::create(&entry).and_then(|key| key.set_string(Some(VERSION), &before));
    Version::parse(&failed)
}

/// Deletes what updates left next to `exe`. A program still running stays.
pub fn forget(exe: &Path) {
    for suffix in [OLD, OLDER] {
        let _ = fs::remove_file(beside(exe, suffix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("dock-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_program_before_comes_back_once() {
        let folder = Folder::new("back");
        let exe = folder.0.join("a.exe");
        fs::write(&exe, "new").unwrap();
        assert!(!go_back(&exe).unwrap());
        fs::write(folder.0.join("a.exe.old"), "old").unwrap();
        assert!(go_back(&exe).unwrap());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
        assert!(!go_back(&exe).unwrap());
    }

    #[test]
    fn a_running_program_is_moved_aside() {
        let folder = Folder::new("runs");
        let exe = folder.0.join("a.exe");
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        fs::copy(system.join("PING.EXE"), &exe).unwrap();
        fs::write(folder.0.join("a.exe.old"), "old").unwrap();
        let mut running = std::process::Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let back = go_back(&exe);
        let read = fs::read_to_string(&exe);
        forget(&exe);
        let stays = folder.0.join("a.exe.older").exists();
        running.kill().unwrap();
        running.wait().unwrap();
        assert!(back.unwrap());
        assert_eq!(read.unwrap(), "old");
        assert!(stays);
        forget(&exe);
        assert!(!folder.0.join("a.exe.older").exists());
    }
}
