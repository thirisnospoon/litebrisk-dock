//! `launchpad.json`: the launchpad's order of programs and its folders.

use std::collections::HashSet;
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
    /// The places in `entries` where a new page begins. Apart from them, so version 0.1.0
    /// reads the file too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<usize>,
    /// Programs not shown in the grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<String>,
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
            Ok(document) => Loaded::Present(order(document)),
            Err(_) => Loaded::Corrupt,
        },
    })
}

fn order(document: Document) -> Order {
    let starts: HashSet<usize> = document.pages.into_iter().collect();
    let mut entries = Vec::with_capacity(document.entries.len() + starts.len());
    for (at, entry) in document.entries.into_iter().enumerate() {
        if starts.contains(&at) {
            entries.push(Entry::PageBreak);
        }
        entries.push(match entry {
            Stored::App(id) => Entry::App(id),
            Stored::Folder { name, apps, tools } => Entry::Folder(Folder { name, apps, tools }),
        });
    }
    Order::new(entries).with_hidden(document.hidden)
}

pub fn save(order: &Order, path: &Path) -> Result<()> {
    let mut document = Document {
        entries: Vec::with_capacity(order.entries().len()),
        pages: Vec::new(),
        hidden: order.hidden().map(str::to_owned).collect(),
    };
    for entry in order.entries().iter().cloned() {
        document.entries.push(match entry {
            Entry::App(id) => Stored::App(id),
            Entry::Folder(Folder { name, apps, tools }) => Stored::Folder { name, apps, tools },
            Entry::PageBreak => {
                document.pages.push(document.entries.len());
                continue;
            }
        });
    }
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
            Entry::PageBreak,
            Entry::Folder(Folder {
                name: "Игры".into(),
                apps: vec!["b".into(), "c".into()],
                tools: true,
            }),
        ])
        .with_hidden(["b".to_owned()]);
        save(&order, &path).unwrap();
        assert!(matches!(load(&path).unwrap(), Loaded::Present(read) if read == order));
    }

    #[test]
    fn a_file_of_version_0_1_0_has_one_run_of_pages() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, r#"{"entries": ["a", "b"]}"#).unwrap();
        let order = Order::new(vec![Entry::App("a".into()), Entry::App("b".into())]);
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
