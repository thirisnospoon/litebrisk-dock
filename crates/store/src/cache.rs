//! `launchpad.cache`: the installed programs and their icons as last seen, so the launchpad
//! opens with them at once. `dock.cache` has the icons of the pins alone, in the same form, for
//! the dock's first picture. Everything in it can be found again; a file that does not read
//! right is ignored and replaced.

use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{Result, fs};

pub(crate) const FILE: &str = "launchpad.cache";
pub(crate) const PINS_FILE: &str = "dock.cache";
/// Changes with the format, so another version's file is ignored.
const MAGIC: &[u8; 8] = b"LBDPAD02";
/// Room for a thousand icons at 150% scale. What does not fit is not kept.
const LIMIT: u64 = 48 * 1024 * 1024;
const MAX_PROGRAMS: usize = 4096;
/// Ids are paths or shorter; names are shorter still.
const MAX_TEXT: usize = 4096;
const MAX_EDGE: u32 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedProgram {
    pub id: String,
    pub name: String,
    pub tool: bool,
    /// The product it is a part of.
    pub suite: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedIcon {
    /// The program's id.
    pub id: String,
    /// The size asked for; the picture may be smaller.
    pub size: u32,
    /// When it was read from the shell, to the second.
    pub at: SystemTime,
    pub width: u32,
    pub height: u32,
    /// Rows of four bytes a pixel.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cache {
    pub programs: Vec<CachedProgram>,
    pub icons: Vec<CachedIcon>,
}

impl Cache {
    /// Reads the file; `None` when there is none, or one this version does not understand.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        Ok(fs::read_bounded(path, LIMIT, FILE)?
            .flatten()
            .and_then(|bytes| parse(&bytes)))
    }

    /// Whether there is a file this version wrote, without reading all of it.
    #[must_use]
    pub fn exists(path: &Path) -> bool {
        let mut start = [0; MAGIC.len()];
        std::fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut start))
            .is_ok_and(|()| start == *MAGIC)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        fs::write_atomic(path, &self.encode(), FILE)
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let programs: Vec<_> = self
            .programs
            .iter()
            .filter(|program| {
                let suite = program.suite.as_deref().unwrap_or_default();
                [&program.id, &program.name, suite]
                    .iter()
                    .all(|text| text.len() <= MAX_TEXT)
            })
            .take(MAX_PROGRAMS)
            .collect();
        put(&mut out, programs.len() as u32);
        for program in programs {
            put_text(&mut out, &program.id);
            put_text(&mut out, &program.name);
            put(&mut out, u32::from(program.tool));
            put_text(&mut out, program.suite.as_deref().unwrap_or_default());
        }
        for icon in &self.icons {
            let whole = icon.width as usize * icon.height as usize * 4 == icon.data.len();
            let room = out.len() + icon.id.len() + icon.data.len() + 64 <= LIMIT as usize;
            if !whole || !room || icon.id.len() > MAX_TEXT || icon.width.max(icon.height) > MAX_EDGE
            {
                continue;
            }
            put_text(&mut out, &icon.id);
            put(&mut out, icon.size);
            let seconds = icon
                .at
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            out.extend(seconds.to_le_bytes());
            put(&mut out, icon.width);
            put(&mut out, icon.height);
            out.extend(&icon.data);
        }
        out
    }
}

fn put(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put(out, text.len() as u32);
    out.extend(text.as_bytes());
}

/// What is left to read of the file.
struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<String> {
        let length = self.number()? as usize;
        if length > MAX_TEXT {
            return None;
        }
        String::from_utf8(self.take(length)?.to_vec()).ok()
    }
}

fn parse(bytes: &[u8]) -> Option<Cache> {
    let mut input = Input(bytes.strip_prefix(MAGIC)?);
    let count = input.number()? as usize;
    if count > MAX_PROGRAMS {
        return None;
    }
    let mut cache = Cache::default();
    for _ in 0..count {
        cache.programs.push(CachedProgram {
            id: input.text()?,
            name: input.text()?,
            tool: input.number()? != 0,
            suite: Some(input.text()?).filter(|suite| !suite.is_empty()),
        });
    }
    while !input.0.is_empty() {
        let id = input.text()?;
        let size = input.number()?;
        let seconds = u64::from_le_bytes(input.take(8)?.try_into().ok()?);
        let (width, height) = (input.number()?, input.number()?);
        if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
            return None;
        }
        cache.icons.push(CachedIcon {
            id,
            size,
            at: UNIX_EPOCH.checked_add(Duration::from_secs(seconds))?,
            width,
            height,
            data: input.take(width as usize * height as usize * 4)?.to_vec(),
        });
    }
    Some(cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::TempDir;

    fn icon(id: &str, edge: u32) -> CachedIcon {
        CachedIcon {
            id: id.into(),
            size: 85,
            at: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
            width: edge,
            height: edge,
            data: vec![7; (edge * edge * 4) as usize],
        }
    }

    fn cache() -> Cache {
        Cache {
            programs: vec![CachedProgram {
                id: "a".into(),
                name: "Блокнот".into(),
                tool: false,
                suite: Some("Git".into()),
            }],
            icons: vec![icon("a", 3), icon("b", 2)],
        }
    }

    #[test]
    fn round_trips() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        assert_eq!(Cache::load(&path).unwrap(), None);
        assert!(!Cache::exists(&path));
        std::fs::write(&path, b"LBDPAD01 of old").unwrap();
        assert!(!Cache::exists(&path));
        cache().save(&path).unwrap();
        assert!(Cache::exists(&path));
        assert_eq!(Cache::load(&path).unwrap(), Some(cache()));
    }

    #[test]
    fn a_cut_or_changed_file_is_ignored_or_reads_within_bounds() {
        let whole = cache().encode();
        assert!(parse(&whole[..whole.len() - 1]).is_none());
        assert!(parse(b"something else").is_none());
        for at in 0..whole.len() {
            let mut damaged = whole.clone();
            damaged[at] = 0xFF;
            // Nothing to expect but an answer: no panic, no huge allocation.
            let _ = parse(&damaged);
            let _ = parse(&whole[..at]);
        }
    }

    #[test]
    fn a_picture_that_is_not_whole_is_not_kept() {
        let mut cache = cache();
        cache.icons[0].data.pop();
        assert_eq!(parse(&cache.encode()).unwrap().icons, [icon("b", 2)]);
    }
}
