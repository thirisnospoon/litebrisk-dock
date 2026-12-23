//! The icons on screen and near it. Few are asked for at a time, so the page the user turned
//! to does not wait behind the ones passed on the way.

use std::collections::{HashMap, HashSet};

use platform::compose::{Compositor, Image};
use platform::shell::{Pixels, program_item};

/// How many are with the shell thread at once.
const ASKED: usize = 8;
/// Past this many, those far from the page shown are dropped.
const MOST: usize = 400;

/// A program's icon at a size in pixels, or a file's: see [`file_id`].
pub(super) type Key = (String, u32);

/// Before the path of a file; no program's id begins with it.
const FILE: &str = "file:";

/// What names a file's icon.
pub(super) fn file_id(path: &str) -> String {
    format!("{FILE}{path}")
}

/// The shell name of what an icon is of.
pub(super) fn shell_name(id: &str) -> String {
    match id.strip_prefix(FILE) {
        Some(path) => path.to_owned(),
        None => program_item(id),
    }
}

enum Slot {
    Asked,
    Ready(Image),
    /// Read from the shell long ago; asked for again after those there are none of, since the
    /// program may have a new one.
    Old(Image),
    /// Old, and asked for.
    Renewing(Image),
    /// The shell has none; it is not asked again.
    Missing,
}

#[derive(Default)]
pub(super) struct Icons {
    slots: HashMap<Key, Slot>,
    asked: usize,
}

impl Icons {
    pub(super) fn image(&self, key: &Key) -> Option<&Image> {
        match self.slots.get(key)? {
            Slot::Ready(image) | Slot::Old(image) | Slot::Renewing(image) => Some(image),
            Slot::Asked | Slot::Missing => None,
        }
    }

    /// The next icons to ask for, of `wanted` in the order they matter.
    pub(super) fn ask<'a>(&mut self, wanted: impl Iterator<Item = &'a Key> + Clone) -> Vec<Key> {
        let room = ASKED.saturating_sub(self.asked);
        let mut next = Vec::new();
        if room == 0 {
            return next;
        }
        for key in wanted.clone() {
            if next.len() == room {
                break;
            }
            if !self.slots.contains_key(key) {
                self.slots.insert(key.clone(), Slot::Asked);
                next.push(key.clone());
            }
        }
        for key in wanted {
            if next.len() == room {
                break;
            }
            if let Some(slot) = self.slots.get_mut(key)
                && let Slot::Old(image) = slot
            {
                *slot = Slot::Renewing(image.clone());
                next.push(key.clone());
            }
        }
        self.asked += next.len();
        next
    }

    pub(super) fn is_known(&self, key: &Key) -> bool {
        self.slots.contains_key(key)
    }

    /// Shows an icon kept from an earlier opening; an `old` one is asked for again.
    pub(super) fn keep(
        &mut self,
        compositor: &Compositor,
        key: &Key,
        pixels: &Pixels,
        old: bool,
    ) -> platform::Result<()> {
        let image = compositor.image_from_pixels(pixels, key.1, key.1)?;
        let slot = if old {
            Slot::Old(image)
        } else {
            Slot::Ready(image)
        };
        self.slots.insert(key.clone(), slot);
        Ok(())
    }

    /// The icon asked for is the one shown already.
    pub(super) fn unchanged(&mut self, key: &Key) {
        self.asked = self.asked.saturating_sub(1);
        if let Some(slot) = self.slots.get_mut(key)
            && let Slot::Renewing(image) = slot
        {
            *slot = Slot::Ready(image.clone());
        }
    }

    pub(super) fn receive(
        &mut self,
        compositor: &Compositor,
        key: &Key,
        pixels: Option<&Pixels>,
    ) -> platform::Result<()> {
        self.asked = self.asked.saturating_sub(1);
        let slot = match pixels {
            Some(pixels) => Slot::Ready(compositor.image_from_pixels(pixels, key.1, key.1)?),
            None => Slot::Missing,
        };
        self.slots.insert(key.clone(), slot);
        Ok(())
    }

    /// Drops the icons outside `near` when there are too many.
    pub(super) fn trim<'a>(&mut self, near: impl Iterator<Item = &'a Key>) {
        if self.slots.len() <= MOST {
            return;
        }
        let near: HashSet<&Key> = near.collect();
        self.slots.retain(|key, slot| {
            matches!(slot, Slot::Asked | Slot::Renewing(_)) || near.contains(key)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_programs_are_told_apart() {
        assert_eq!(shell_name(&file_id(r"C:\a.txt")), r"C:\a.txt");
        assert_eq!(shell_name(r"C:\a.exe"), r"shell:AppsFolder\C:\a.exe");
    }

    #[test]
    fn a_few_are_asked_for_at_a_time_and_once() {
        let keys: Vec<Key> = (0..10).map(|i| (i.to_string(), 64)).collect();
        let mut icons = Icons::default();
        assert_eq!(icons.ask(keys.iter()), keys[..ASKED]);
        assert!(icons.ask(keys.iter()).is_empty());
        icons.slots.insert(keys[0].clone(), Slot::Missing);
        icons.asked -= 1;
        assert_eq!(icons.ask(keys.iter()), keys[ASKED..=ASKED]);
    }

    #[test]
    fn far_icons_go_only_when_there_are_many() {
        let keys: Vec<Key> = (0..=MOST as u32).map(|i| (String::new(), i)).collect();
        let mut icons = Icons::default();
        for key in &keys[..MOST] {
            icons.slots.insert(key.clone(), Slot::Missing);
        }
        icons.trim(keys[..5].iter());
        assert_eq!(icons.slots.len(), MOST);
        icons.slots.insert(keys[MOST].clone(), Slot::Missing);
        icons.trim(keys[..5].iter());
        assert_eq!(icons.slots.len(), 5);
    }
}
