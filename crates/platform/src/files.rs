//! The user's files by name, found by walking their folders (ADR 0015).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos,
};

use crate::shell::known_folder;

/// Past these a walk ends with what it has. The folders nearest the top come first.
const MAX_FILES: usize = 200_000;
const MAX_TIME: Duration = Duration::from_secs(5);
const MAX_DEPTH: u32 = 24;

/// Folders of programs' own files, which hold tens of thousands that nobody looks for by name.
const PASSED_OVER: [&str; 3] = ["node_modules", "__pycache__", "target"];

const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;

/// A file or a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub changed: SystemTime,
    /// The place of its folder in [`Files`].
    folder: u32,
}

/// What a walk found.
#[derive(Debug, Default)]
pub struct Files {
    folders: Vec<PathBuf>,
    pub found: Vec<Found>,
}

impl Files {
    #[must_use]
    pub fn path(&self, found: &Found) -> Option<PathBuf> {
        Some(self.folders.get(found.folder as usize)?.join(&found.name))
    }
}

/// The folders people keep their files in. Those inside another are left to it.
#[must_use]
pub fn places() -> Vec<PathBuf> {
    let known = [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
    ];
    let folders: Vec<PathBuf> = known
        .iter()
        .filter_map(|id| known_folder(id).ok())
        .collect();
    outermost(&folders)
}

fn outermost(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut kept: Vec<PathBuf> = Vec::new();
    for folder in folders {
        let covered = folders
            .iter()
            .any(|other| other != folder && folder.starts_with(other));
        if !covered && !kept.contains(folder) {
            kept.push(folder.clone());
        }
    }
    kept
}

/// Lists everything under `places` that is not hidden, until `stopped` says so. A folder that
/// cannot be read is passed over.
#[must_use]
pub fn walk(places: &[PathBuf], stopped: impl Fn() -> bool) -> Files {
    let until = Instant::now() + MAX_TIME;
    let mut files = Files::default();
    let mut waiting: VecDeque<(PathBuf, u32)> =
        places.iter().map(|place| (place.clone(), 0)).collect();
    while let Some((folder, depth)) = waiting.pop_front() {
        if stopped() || Instant::now() >= until {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let Ok(at) = u32::try_from(files.folders.len()) else {
            break;
        };
        for entry in entries.flatten() {
            if files.found.len() >= MAX_FILES {
                files.folders.push(folder);
                return files;
            }
            // Windows gives these with the name, without another look at the disk.
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if is_kept_away(&name, &about) {
                continue;
            }
            // A link may lead back to a folder above it.
            if about.is_dir() && !about.is_symlink() && depth < MAX_DEPTH {
                waiting.push_back((folder.join(&name), depth + 1));
            }
            files.found.push(Found {
                name,
                changed: about.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                folder: at,
            });
        }
        files.folders.push(folder);
    }
    files
}

fn is_kept_away(name: &str, about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    about.file_attributes() & HIDDEN_OR_SYSTEM != 0
        || name.starts_with(['.', '~'])
        || (about.is_dir() && PASSED_OVER.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_finds_what_is_in_plain_view() {
        let root = std::env::temp_dir().join(format!("dock-files-{}", std::process::id()));
        std::fs::create_dir_all(root.join(r"a\b")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        for file in [r"a\b\отчёт.txt", "top.txt", ".secret", r"node_modules\x.js"] {
            std::fs::write(root.join(file), "").unwrap();
        }
        let files = walk(std::slice::from_ref(&root), || false);
        let mut names: Vec<_> = files.found.iter().map(|f| f.name.as_str()).collect();
        // The nearest first, whatever the order inside one folder.
        assert_eq!(names.pop(), Some("отчёт.txt"));
        names.sort_unstable();
        assert_eq!(names, ["a", "b", "top.txt"]);
        let deep = files.found.last().unwrap();
        assert_eq!(files.path(deep), Some(root.join(r"a\b\отчёт.txt")));
        assert!(walk(std::slice::from_ref(&root), || true).found.is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_inside_another_is_walked_once() {
        let paths = [
            r"C:\u\Docs\Pictures",
            r"C:\u\Docs",
            r"C:\u\Docs",
            r"D:\Music",
        ];
        let folders = paths.map(PathBuf::from);
        assert_eq!(
            outermost(&folders),
            [folders[1].clone(), folders[3].clone()]
        );
    }

    #[test]
    #[ignore = "measures this PC"]
    fn how_long_a_walk_takes() {
        let started = Instant::now();
        let files = walk(&places(), || false);
        println!("{} in {:?}", files.found.len(), started.elapsed());
    }
}
