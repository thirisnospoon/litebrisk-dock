//! The data folder and what lives in it.
//!
//! Everything the dock keeps is in one folder (see `docs/architecture.md`). Files that matter
//! are replaced atomically, read with a size limit and parsed as untrusted input.

pub mod cache;
mod fs;
pub mod journal;
pub mod launchpad;
pub mod log;
pub mod settings;

use std::path::{Path, PathBuf};

pub use journal::{AnimationState, Journal, TaskbarState, WallpaperState};
pub use log::{Level, Log};
pub use settings::{Look, MonitorSettings, Pin, Place, Settings};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the data folder could not be found: {0} is not set")]
    NoHome(&'static str),
    #[error("could not {action} {file}")]
    Io {
        action: &'static str,
        /// The file's name inside the data folder; never a full user path.
        file: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("could not encode {file}")]
    Encode {
        file: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

/// What reading a file the dock wrote earlier found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded<T> {
    Missing,
    Present(T),
    /// The file exists but is too large or does not parse. It is left in place for the user to
    /// look at; the caller decides the fallback.
    Corrupt,
}

/// The folder that holds everything the dock keeps.
#[derive(Debug, Clone)]
pub struct DataDir {
    root: PathBuf,
    overridden: bool,
}

impl DataDir {
    /// The folder named by the environment variable `override_var` if it is set and not empty,
    /// otherwise `%USERPROFILE%\<folder>`. Created if missing.
    pub fn locate(override_var: &str, folder: &str) -> Result<Self> {
        let named = std::env::var_os(override_var).filter(|dir| !dir.is_empty());
        let overridden = named.is_some();
        let root = match named {
            Some(dir) => PathBuf::from(dir),
            None => {
                let home = std::env::var_os("USERPROFILE")
                    .filter(|home| !home.is_empty())
                    .ok_or(Error::NoHome("USERPROFILE"))?;
                PathBuf::from(home).join(folder)
            }
        };
        Ok(Self {
            overridden,
            ..Self::at(root)?
        })
    }

    /// The folder at `root`, created if missing.
    pub fn at(root: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&root).map_err(|source| Error::Io {
            action: "create",
            file: "the data folder",
            source,
        })?;
        Ok(Self {
            root,
            overridden: false,
        })
    }

    /// Whether the environment named the folder. A dock started without that variable, as at
    /// sign-in, uses another one.
    #[must_use]
    pub fn is_overridden(&self) -> bool {
        self.overridden
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn journal(&self) -> Journal<TaskbarState> {
        Journal::new(&self.root, journal::FILE)
    }

    #[must_use]
    pub fn animation_journal(&self) -> Journal<AnimationState> {
        Journal::new(&self.root, journal::ANIMATION_FILE)
    }

    #[must_use]
    pub fn wallpaper_journal(&self) -> Journal<WallpaperState> {
        Journal::new(&self.root, journal::WALLPAPER_FILE)
    }

    #[must_use]
    pub fn settings_path(&self) -> PathBuf {
        self.root.join(settings::FILE)
    }

    #[must_use]
    pub fn launchpad_path(&self) -> PathBuf {
        self.root.join(launchpad::FILE)
    }

    #[must_use]
    pub fn launchpad_cache_path(&self) -> PathBuf {
        self.root.join(cache::FILE)
    }

    /// The icons the dock starts with.
    #[must_use]
    pub fn icon_cache_path(&self) -> PathBuf {
        self.root.join(cache::PINS_FILE)
    }

    /// The living wallpaper: the shape of the landscape and the next pictures (ADR 0033).
    #[must_use]
    pub fn wallpaper(&self) -> PathBuf {
        self.root.join("wallpaper")
    }

    /// Where an update is downloaded to.
    #[must_use]
    pub fn updates(&self) -> PathBuf {
        self.root.join("updates")
    }

    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::TempDir;

    #[test]
    fn a_folder_named_by_the_environment_is_told_apart() {
        let dir = TempDir::new();
        // Any variable that names an existing folder will do; tests do not change their own.
        let named = DataDir::locate("USERPROFILE", "unused").unwrap();
        assert!(named.is_overridden());
        assert!(!DataDir::at(dir.0.clone()).unwrap().is_overridden());
    }
}
