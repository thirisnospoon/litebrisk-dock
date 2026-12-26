//! The journals of what the dock changes in Windows: the state from before, of the taskbar
//! (ADR 0002), of the minimize animation (ADR 0022) and of the wallpaper (ADR 0033).
//!
//! A file exists exactly while the dock owns what it is about. Its presence means "restore from
//! here"; restoring ends by deleting it.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Loaded, Result, fs};

pub(crate) const FILE: &str = "taskbar.json";
pub(crate) const ANIMATION_FILE: &str = "animation.json";
pub(crate) const WALLPAPER_FILE: &str = "wallpaper.json";

/// A journal is one small object, at most a path per monitor; anything larger was not written by
/// the dock.
const LIMIT: u64 = 64 * 1024;

/// The parts of the taskbar's state the dock changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskbarState {
    /// Whether "Automatically hide the taskbar" was on.
    pub auto_hide: bool,
}

impl TaskbarState {
    /// What to restore when the journal is unreadable: the Windows default.
    pub const FALLBACK: Self = Self { auto_hide: false };
}

/// Windows' own minimize animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationState {
    pub minimize: bool,
}

/// The user's own wallpaper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallpaperState {
    /// Windows' name of each monitor and its picture; empty for a plain colour.
    pub pictures: Vec<(String, String)>,
    /// How pictures fit the screen, as Windows numbers it.
    pub position: i32,
}

/// The journal file of one state.
#[derive(Debug, Clone)]
pub struct Journal<T> {
    path: PathBuf,
    file: &'static str,
    state: PhantomData<T>,
}

impl<T: Serialize + DeserializeOwned> Journal<T> {
    pub(crate) fn new(folder: &Path, file: &'static str) -> Self {
        Self {
            path: folder.join(file),
            file,
            state: PhantomData,
        }
    }

    pub fn load(&self) -> Result<Loaded<T>> {
        Ok(match fs::read_bounded(&self.path, LIMIT, self.file)? {
            None => Loaded::Missing,
            Some(None) => Loaded::Corrupt,
            Some(Some(bytes)) => match serde_json::from_slice(&bytes) {
                Ok(state) => Loaded::Present(state),
                Err(_) => Loaded::Corrupt,
            },
        })
    }

    /// Records `state` unless a journal already exists. Returns whether it wrote.
    ///
    /// An existing journal, even a corrupt one, came from an earlier run that changed the
    /// state; the one now is the dock's, not the user's, and must not replace it.
    pub fn record_if_absent(&self, state: &T) -> Result<bool> {
        if self.path.exists() {
            return Ok(false);
        }
        self.replace(state)?;
        Ok(true)
    }

    /// Records `state` in place of what is there: for one that has grown.
    pub fn replace(&self, state: &T) -> Result<()> {
        let bytes = serde_json::to_vec(state).map_err(|source| crate::Error::Encode {
            file: self.file,
            source,
        })?;
        fs::write_atomic(&self.path, &bytes, self.file)
    }

    /// Deletes the journal once the state it holds is back.
    pub fn clear(&self) -> Result<()> {
        fs::remove(&self.path, self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataDir;
    use crate::fs::testing::TempDir;

    fn journal(dir: &TempDir) -> Journal<TaskbarState> {
        DataDir::at(dir.0.clone()).unwrap().journal()
    }

    #[test]
    fn records_once_and_keeps_the_first_state() {
        let dir = TempDir::new();
        let journal = journal(&dir);
        assert_eq!(journal.load().unwrap(), Loaded::Missing);
        assert!(
            journal
                .record_if_absent(&TaskbarState { auto_hide: false })
                .unwrap()
        );
        // A later run sees the auto-hide the dock turned on; it must not overwrite.
        assert!(
            !journal
                .record_if_absent(&TaskbarState { auto_hide: true })
                .unwrap()
        );
        assert_eq!(
            journal.load().unwrap(),
            Loaded::Present(TaskbarState { auto_hide: false })
        );
    }

    #[test]
    fn clear_removes_it_and_is_idempotent() {
        let dir = TempDir::new();
        let journal = journal(&dir);
        journal
            .record_if_absent(&TaskbarState { auto_hide: true })
            .unwrap();
        journal.clear().unwrap();
        journal.clear().unwrap();
        assert_eq!(journal.load().unwrap(), Loaded::Missing);
    }

    #[test]
    fn garbage_unknown_fields_and_huge_files_are_corrupt() {
        let dir = TempDir::new();
        let journal = journal(&dir);
        let path = dir.0.join(FILE);
        for content in [
            b"not json".to_vec(),
            br#"{"auto_hide": "yes"}"#.to_vec(),
            br#"{"auto_hide": true, "extra": 1}"#.to_vec(),
            [br#"{"auto_hide": true}"#.as_slice(), &vec![b' '; 70_000]].concat(),
        ] {
            std::fs::write(&path, content).unwrap();
            assert_eq!(journal.load().unwrap(), Loaded::Corrupt);
        }
    }

    #[test]
    fn a_corrupt_journal_is_not_overwritten() {
        let dir = TempDir::new();
        let journal = journal(&dir);
        std::fs::write(dir.0.join(FILE), b"{").unwrap();
        assert!(
            !journal
                .record_if_absent(&TaskbarState { auto_hide: true })
                .unwrap()
        );
        assert_eq!(journal.load().unwrap(), Loaded::Corrupt);
    }
}
