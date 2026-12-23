//! `launchpad.json`: the launchpad's order of programs and its folders.

use std::path::{Path, PathBuf};

use domain::launchpad::{Entry, Folder, Order};
use serde::{Deserialize, Serialize};

use crate::{Error, Loaded, Result, fs};

pub(crate) const FILE: &str = "launchpad.json";
/// The most programs with the longest names come to well under this.
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct Document {
    entries: Vec<Stored>,
}

/// A program is a string, a folder an object.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Stored {
    App(String),
    Folder {
        name: String,
        apps: Vec<String>,
        /// The folder new tools go into.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tools: bool,
    },
}

/// Reads the order. [`Loaded::Corrupt`] when the file is not one this version understands.
pub fn load(path: &Path) -> Result<Loaded<Order>> {
    Ok(match fs::read_bounded(path, LIMIT, FILE)? {
        None => Loaded::Missing,
        Some(None) => Loaded::Corrupt,
        Some(Some(bytes)) => match serde_json::from_slice::<Document>(&bytes) {
            Ok(document) => Loaded::Present(Order::new(
                document
                    .entries
                    .into_iter()
                    .map(|entry| match entry {
                        Stored::App(id) => Entry::App(id),
                        Stored::Folder { name, apps, tools } => {
                            Entry::Folder(Folder { name, apps, tools })
                        }
                    })
                    .collect(),
            )),
            Err(_) => Loaded::Corrupt,
        },
    })
}

pub fn save(order: &Order, path: &Path) -> Result<()> {
    let document = Document {
        entries: order
            .entries()
            .iter()
            .cloned()
            .map(|entry| match entry {
                Entry::App(id) => Stored::App(id),
                Entry::Folder(Folder { name, apps, tools }) => Stored::Folder { name, apps, tools },
            })
            .collect(),
    };
    let mut bytes = serde_json::to_vec_pretty(&document)
        .map_err(|source| Error::Encode { file: FILE, source })?;
    bytes.push(b'\n');
    fs::write_atomic(path, &bytes, FILE)
}

/// Moves an unreadable file aside, so the next save does not destroy what the user had.
/// Returns where it is now; an older one set aside is replaced.
pub fn set_aside(path: &Path) -> Result<PathBuf> {
    let aside = path.with_extension("damaged.json");
    std::fs::rename(path, &aside).map_err(|source| Error::Io {
        action: "set aside",
        file: FILE,
        source,
    })?;
    Ok(aside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::TempDir;

    #[test]
    fn round_trips_with_folders() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let order = Order::new(vec![
            Entry::App("a".into()),
            Entry::Folder(Folder {
                name: "Игры".into(),
                apps: vec!["b".into(), "c".into()],
                tools: true,
            }),
        ]);
        save(&order, &path).unwrap();
        assert!(matches!(load(&path).unwrap(), Loaded::Present(read) if read == order));
    }

    #[test]
    fn a_missing_file_is_not_an_error() {
        let dir = TempDir::new();
        assert!(matches!(load(&dir.0.join(FILE)).unwrap(), Loaded::Missing));
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_kept() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, "{\"entries\": [1").unwrap();
        assert!(matches!(load(&path).unwrap(), Loaded::Corrupt));
        let aside = set_aside(&path).unwrap();
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{\"entries\": [1");
    }
}
