//! The taskbar journal (ADR 0002): the taskbar's state from before the dock changed it.
//!
//! The file exists exactly while the dock owns the taskbar. Its presence means "restore from
//! here"; restoring ends by deleting it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Loaded, Result, fs};

pub(crate) const FILE: &str = "taskbar.json";

/// A journal is one small object; anything larger was not written by the dock.
const LIMIT: u64 = 4 * 1024;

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

/// The journal file.
#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

impl Journal {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Result<Loaded<TaskbarState>> {
        Ok(match fs::read_bounded(&self.path, LIMIT, FILE)? {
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
    /// taskbar; the state now is the dock's, not the user's, and must not replace it.
    pub fn record_if_absent(&self, state: TaskbarState) -> Result<bool> {
        if self.path.exists() {
            return Ok(false);
        }
        let bytes = serde_json::to_vec(&state)
            .map_err(|source| crate::Error::Encode { file: FILE, source })?;
        fs::write_atomic(&self.path, &bytes, FILE)?;
        Ok(true)
    }

    /// Deletes the journal once the state it holds is back.
    pub fn clear(&self) -> Result<()> {
        fs::remove(&self.path, FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataDir;
    use crate::fs::testing::TempDir;

    fn journal(dir: &TempDir) -> Journal {
        DataDir::at(dir.0.clone()).unwrap().journal()
    }

    #[test]
    fn records_once_and_keeps_the_first_state() {
        let dir = TempDir::new();
        let journal = journal(&dir);
        assert_eq!(journal.load().unwrap(), Loaded::Missing);
        assert!(
            journal
                .record_if_absent(TaskbarState { auto_hide: false })
                .unwrap()
        );
        // A later run sees the auto-hide the dock turned on; it must not overwrite.
        assert!(
            !journal
                .record_if_absent(TaskbarState { auto_hide: true })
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
            .record_if_absent(TaskbarState { auto_hide: true })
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
            vec![b' '; 5000],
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
                .record_if_absent(TaskbarState { auto_hide: true })
                .unwrap()
        );
        assert_eq!(journal.load().unwrap(), Loaded::Corrupt);
    }
}
