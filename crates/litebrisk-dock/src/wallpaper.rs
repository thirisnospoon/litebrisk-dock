//! The user's own wallpaper: recorded before the dock shows another, and given back (ADR 0033).

use std::path::{Path, PathBuf};

use platform::shell::Apartment;
use platform::wallpaper::{Desktop, Shown};
use store::{DataDir, Journal, Loaded, Log, WallpaperState};

/// Whose pictures are on the desktop.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The dock's, or the recorded ones.
    Known,
    /// Monitors that came later show pictures of the user's too: what to record now.
    Grown(WallpaperState),
    /// The user has chosen another one since.
    Chosen,
}

/// Records the user's wallpaper and tells it from the dock's own.
#[derive(Debug, Clone)]
pub(crate) struct WallpaperOwner {
    journal: Journal<WallpaperState>,
    folder: PathBuf,
}

impl WallpaperOwner {
    pub(crate) fn new(data: &DataDir) -> Self {
        Self {
            journal: data.wallpaper_journal(),
            folder: data.wallpaper(),
        }
    }

    /// Where the dock's pictures are.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether something waits to be given back.
    pub(crate) fn has_recorded(&self) -> bool {
        !matches!(self.journal.load(), Ok(Loaded::Missing))
    }

    /// Records what is shown unless that is done. Returns `false` when the user has chosen
    /// another wallpaper since; the record is dropped then.
    pub(crate) fn record(&self, desktop: &Desktop) -> Result<bool, String> {
        let failed = |error: store::Error| error.to_string();
        let shown = desktop.shown().map_err(|error| error.to_string())?;
        match self.journal.load().map_err(failed)? {
            Loaded::Missing => {
                // Left behind by a dock whose record is gone: nothing to come back to.
                let pictures = shown.pictures.into_iter();
                let state = WallpaperState {
                    pictures: pictures
                        .filter(|(_, picture)| !is_in(&self.folder, picture))
                        .collect(),
                    position: shown.position,
                };
                self.journal.record_if_absent(&state).map_err(failed)?;
                Ok(true)
            }
            Loaded::Corrupt => Ok(true),
            Loaded::Present(recorded) => match whose(&shown, &recorded, &self.folder) {
                Whose::Known => Ok(true),
                Whose::Grown(state) => {
                    self.journal.replace(&state).map_err(failed)?;
                    Ok(true)
                }
                Whose::Chosen => {
                    self.journal.clear().map_err(failed)?;
                    Ok(false)
                }
            },
        }
    }

    /// Gives the wallpaper back where the dock's is still shown. Returns whether it did
    /// something.
    pub(crate) fn restore(&self) -> Result<bool, String> {
        let failed = |error: store::Error| error.to_string();
        let recorded = match self.journal.load().map_err(failed)? {
            Loaded::Missing => return Ok(false),
            Loaded::Present(recorded) => recorded,
            Loaded::Corrupt => {
                self.journal.clear().map_err(failed)?;
                return Err("its record is unreadable; the last picture stays".into());
            }
        };
        let failed_there = |error: platform::Error| format!("{error}; the record is kept");
        let _apartment = Apartment::enter().map_err(failed_there)?;
        let desktop = Desktop::open().map_err(failed_there)?;
        let shown = desktop.shown().map_err(failed_there)?;
        let back = to_give_back(&shown, &recorded, &self.folder);
        if !back.pictures.is_empty() {
            desktop.show(&back).map_err(failed_there)?;
        }
        self.journal.clear().map_err(failed)?;
        Ok(true)
    }

    /// As [`restore`](Self::restore), for one who only logs what came of it.
    pub(crate) fn give_back(&self, log: &Log) {
        match self.restore() {
            Ok(true) => log.info(format_args!("wallpaper restored")),
            Ok(false) => {}
            Err(error) => log.error(format_args!("the wallpaper: {error}")),
        }
    }
}

fn whose(shown: &Shown, recorded: &WallpaperState, folder: &Path) -> Whose {
    let mut later = Vec::new();
    for (monitor, picture) in &shown.pictures {
        if is_in(folder, picture) {
            continue;
        }
        match recorded.pictures.iter().find(|(known, _)| known == monitor) {
            Some((_, own)) if same(own, picture) => {}
            Some(_) => return Whose::Chosen,
            None => later.push((monitor.clone(), picture.clone())),
        }
    }
    if later.is_empty() {
        return Whose::Known;
    }
    let mut grown = recorded.clone();
    grown.pictures.extend(later);
    Whose::Grown(grown)
}

/// What to show in place of the dock's pictures. A monitor that never showed one of the user's
/// gets the first of them.
fn to_give_back(shown: &Shown, recorded: &WallpaperState, folder: &Path) -> Shown {
    let own = |monitor: &str| {
        let known = recorded.pictures.iter().find(|(known, _)| known == monitor);
        known.or(recorded.pictures.first()).map(|(_, own)| own)
    };
    let pictures = shown.pictures.iter();
    Shown {
        pictures: pictures
            .filter(|(_, picture)| is_in(folder, picture))
            .filter_map(|(monitor, _)| Some((monitor.clone(), own(monitor)?.clone())))
            .collect(),
        position: recorded.position,
    }
}

fn is_in(folder: &Path, picture: &str) -> bool {
    let parent = Path::new(picture).parent();
    parent.is_some_and(|parent| same(&parent.to_string_lossy(), &folder.to_string_lossy()))
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = r"C:\Users\me\Litebrisk Dock\wallpaper";
    const OURS: &str = r"c:\users\me\Litebrisk Dock\wallpaper\1798000000.png";
    const OWN: &str = r"C:\Pictures\sea.jpg";

    fn pictures(of: &[(&str, &str)]) -> Vec<(String, String)> {
        of.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
    }

    fn shown(of: &[(&str, &str)]) -> Shown {
        Shown {
            pictures: pictures(of),
            position: 4,
        }
    }

    fn recorded(of: &[(&str, &str)]) -> WallpaperState {
        WallpaperState {
            pictures: pictures(of),
            position: 2,
        }
    }

    #[test]
    fn another_picture_is_the_users_choice() {
        let folder = Path::new(FOLDER);
        let before = recorded(&[("a", OWN), ("b", "")]);
        let whose = |of: &[(&str, &str)]| whose(&shown(of), &before, folder);
        assert_eq!(whose(&[("a", OURS), ("b", OURS)]), Whose::Known);
        // Not changed yet, or given back in part.
        assert_eq!(whose(&[("a", OWN), ("b", "")]), Whose::Known);
        assert_eq!(whose(&[("a", OURS), ("b", OWN)]), Whose::Chosen);
        // A folder of a longer name is not the dock's.
        assert_eq!(
            whose(&[("a", &format!(r"{FOLDER} old\1.jpg")), ("b", OURS)]),
            Whose::Chosen
        );
    }

    #[test]
    fn a_monitor_that_comes_later_is_recorded_too() {
        let before = recorded(&[("a", OWN)]);
        let now = shown(&[("a", OURS), ("b", "x.png")]);
        assert_eq!(
            whose(&now, &before, Path::new(FOLDER)),
            Whose::Grown(recorded(&[("a", OWN), ("b", "x.png")]))
        );
    }

    #[test]
    fn only_the_docks_pictures_are_replaced() {
        let before = recorded(&[("a", OWN), ("b", "x.png")]);
        let now = shown(&[("a", OURS), ("b", "chosen.png"), ("c", OURS)]);
        assert_eq!(
            to_give_back(&now, &before, Path::new(FOLDER)),
            Shown {
                pictures: pictures(&[("a", OWN), ("c", OWN)]),
                position: 2,
            }
        );
    }
}
