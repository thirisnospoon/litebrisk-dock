//! The programs known, their order, and the tiles made from them.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use domain::launchpad::{Entry, Folder, Order, Place, rank};
use platform::account::Account;
use platform::shell::{Pixels, Program};
use store::cache::{Cache, CachedIcon, CachedProgram};

use super::board::{Cell, CellId};
use super::icons::Key;
use super::look;

/// Names are any program's to choose; longer ones do not fit a tile anyway.
const MOST_LABEL: usize = 128;
/// The name shown for a folder the user has not named.
const UNNAMED: &str = "Folder";

#[derive(Default)]
pub(super) struct Library {
    /// `None` until its file has been read.
    pub(super) order: Option<Order>,
    /// Whether the file may be written.
    pub(super) writable: bool,
    /// Sorted by name; `None` until the shell has listed them.
    programs: Option<Vec<Program>>,
    /// Their names in lower case, for the search.
    names: Vec<String>,
    /// Their places in `programs`, by id in lower case.
    places: HashMap<String, usize>,
    pub(super) backdrop: Option<Pixels>,
    pub(super) account: Option<Account>,
    /// The icons known while the launchpad is open; between openings those of the first page,
    /// so the next one begins with them, while the rest wait in the cache on disk.
    pub(super) icons: HashMap<Key, Known>,
    /// Something in the cache on disk is out of date.
    pub(super) news: bool,
}

/// How long an icon is taken as it is before the shell is asked for it again.
const FRESH: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) struct Known {
    pub(super) pixels: Pixels,
    /// When the shell gave it.
    pub(super) at: SystemTime,
}

impl Known {
    /// A time in the future means the clock was changed, and says nothing.
    pub(super) fn is_old(&self) -> bool {
        self.at.elapsed().map_or(true, |age| age > FRESH)
    }
}

/// The sizes in pixels icons are asked for: a program's, and one inside a folder's tile.
#[derive(Debug, Clone, Copy)]
pub(super) struct IconSizes {
    pub(super) full: u32,
    pub(super) small: u32,
    /// In a folder with few programs.
    pub(super) few: u32,
}

impl IconSizes {
    pub(super) fn at(scale: f32) -> Self {
        let pixels = |length: f32| (length * scale).round() as u32;
        Self {
            full: pixels(look::ICON),
            small: pixels(look::SMALL_ICON),
            few: pixels(look::FEW_ICON),
        }
    }

    pub(super) fn has(self, size: u32) -> bool {
        [self.full, self.small, self.few].contains(&size)
    }
}

impl Library {
    /// Every icon the grid and its folders show.
    pub(super) fn all_icons(&self, sizes: IconSizes) -> Vec<Key> {
        let programs = self.programs.as_deref().unwrap_or_default();
        let small = self
            .shown(sizes)
            .into_values()
            .filter(|cell| matches!(cell.id, CellId::Folder(_)))
            .flat_map(|cell| cell.icons);
        programs
            .iter()
            .map(|program| (program.id.clone(), sizes.full))
            .chain(small)
            .collect()
    }

    /// Whether there is something to show: programs and their order.
    pub(super) fn is_ready(&self) -> bool {
        self.order.is_some() && self.programs.is_some()
    }

    /// Returns whether the programs are others than before.
    pub(super) fn set_programs(&mut self, programs: Vec<Program>) -> bool {
        if self.programs.as_ref() == Some(&programs) {
            return false;
        }
        self.names = programs.iter().map(|p| p.name.to_lowercase()).collect();
        self.places = programs
            .iter()
            .enumerate()
            .map(|(at, program)| (program.id.to_lowercase(), at))
            .collect();
        self.programs = Some(programs);
        self.news = true;
        self.complete();
        true
    }

    /// Adds what the cache on disk has. What is known already is newer and stays.
    pub(super) fn add_cache(&mut self, cache: Cache, sizes: IconSizes) {
        if self.programs.is_none() && !cache.programs.is_empty() {
            self.set_programs(
                cache
                    .programs
                    .into_iter()
                    .map(|program| Program {
                        id: program.id,
                        name: program.name,
                        tool: program.tool,
                        suite: program.suite,
                    })
                    .collect(),
            );
            self.news = false;
        }
        for icon in cache.icons {
            if sizes.has(icon.size) {
                self.icons
                    .entry((icon.id, icon.size))
                    .or_insert_with(|| Known {
                        pixels: Pixels {
                            width: icon.width,
                            height: icon.height,
                            data: icon.data,
                        },
                        at: icon.at,
                    });
            }
        }
    }

    /// What to keep on disk: the programs and the icons of those still installed.
    pub(super) fn to_cache(&self) -> Cache {
        let programs = self.programs.as_deref().unwrap_or_default();
        Cache {
            programs: programs
                .iter()
                .cloned()
                .map(|program| CachedProgram {
                    id: program.id,
                    name: program.name,
                    tool: program.tool,
                    suite: program.suite,
                })
                .collect(),
            icons: self
                .icons
                .iter()
                .filter(|((id, _), _)| self.program(id).is_some())
                .map(|((id, size), known)| CachedIcon {
                    id: id.clone(),
                    size: *size,
                    at: known.at,
                    width: known.pixels.width,
                    height: known.pixels.height,
                    data: known.pixels.data.clone(),
                })
                .collect(),
        }
    }

    /// Forgets all icons but `first`.
    pub(super) fn keep_icons(&mut self, first: &HashSet<&Key>) {
        self.icons.retain(|key, _| first.contains(key));
    }

    pub(super) fn set_order(&mut self, order: Order, writable: bool) {
        self.order = Some(order);
        self.writable = writable;
        self.complete();
    }

    /// Gives every program known a place in the order.
    fn complete(&mut self) {
        if let (Some(order), Some(programs)) = (&mut self.order, &self.programs) {
            order.add_missing(
                programs
                    .iter()
                    .map(|program| (program.id.as_str(), place(program))),
            );
        }
    }

    /// Takes an order made from this one while a tile is dragged; programs listed since then
    /// get their places.
    pub(super) fn rearrange(&mut self, order: Order) {
        self.order = Some(order);
        self.complete();
    }

    fn program(&self, id: &str) -> Option<&Program> {
        let at = *self.places.get(&id.to_lowercase())?;
        self.programs.as_ref()?.get(at)
    }

    /// The program, when it is installed and the user has not hidden it.
    fn visible(&self, id: &str) -> Option<&Program> {
        let hidden = self.order.as_ref().is_some_and(|order| order.is_hidden(id));
        self.program(id).filter(|_| !hidden)
    }

    /// The tiles by their place in the order: entries with nothing to show have none.
    fn shown(&self, sizes: IconSizes) -> HashMap<usize, Cell> {
        let entries = self.order.as_ref().map_or(&[][..], Order::entries);
        entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| {
                let cell = match entry {
                    Entry::App(id) => app_cell(self.visible(id)?, sizes),
                    Entry::Folder(folder) => self.folder_cell(folder, sizes)?,
                    Entry::PageBreak => return None,
                };
                Some((at, cell))
            })
            .collect()
    }

    /// The tiles of the grid, page after page, and the place of each in the order. A page that
    /// is not full ends in blanks, which have none. While a tile is dragged, `all` shows empty
    /// pages too, and blanks on the last one.
    pub(super) fn cells(
        &self,
        sizes: IconSizes,
        per_page: usize,
        all: bool,
    ) -> (Vec<Cell>, Vec<Option<usize>>) {
        let Some(order) = &self.order else {
            return Default::default();
        };
        let mut shown = self.shown(sizes);
        let mut pages = order.pages(per_page, |at| shown.contains_key(&at));
        if !all {
            pages.retain(|page| !page.is_empty());
        }
        let last = pages.len().saturating_sub(1);
        let (mut cells, mut places) = (Vec::new(), Vec::new());
        for (number, page) in pages.into_iter().enumerate() {
            for at in page {
                cells.extend(shown.remove(&at));
                places.push(Some(at));
            }
            while (all || number < last) && cells.len() < (number + 1) * per_page {
                cells.push(Cell::blank(cells.len()));
                places.push(None);
            }
        }
        (cells, places)
    }

    /// Makes the pages as they show now the user's own, so moving a tile changes no other page
    /// than it has to.
    pub(super) fn keep_pages(&mut self, sizes: IconSizes, per_page: usize) {
        let shown = self.shown(sizes);
        if let Some(order) = &mut self.order {
            let pages = order.pages(per_page, |at| shown.contains_key(&at));
            order.keep_pages(&pages);
        }
    }

    fn folder_cell(&self, folder: &Folder, sizes: IconSizes) -> Option<Cell> {
        let installed: Vec<&Program> = folder
            .apps
            .iter()
            .filter_map(|id| self.visible(id))
            .collect();
        let first = installed.first()?;
        let size = if installed.len() <= look::FEW_ICONS {
            sizes.few
        } else {
            sizes.small
        };
        let label = if folder.name.is_empty() {
            UNNAMED
        } else {
            &folder.name
        };
        Some(Cell {
            id: CellId::Folder(first.id.clone()),
            label: label.into(),
            icons: installed
                .iter()
                .take(look::SMALL_ICONS)
                .map(|program| (program.id.clone(), size))
                .collect(),
        })
    }

    /// The tiles inside the folder at `folder`, and the place of each among its programs.
    pub(super) fn folder_cells(&self, folder: usize, sizes: IconSizes) -> (Vec<Cell>, Vec<usize>) {
        let folder = self.order.as_ref().and_then(|order| order.folder(folder));
        folder
            .map_or(&[][..], |folder| &folder.apps)
            .iter()
            .enumerate()
            .filter_map(|(at, id)| Some((app_cell(self.visible(id)?, sizes), at)))
            .unzip()
    }

    /// The programs a search finds, best first, those in folders too.
    pub(super) fn found(&self, query: &str, sizes: IconSizes) -> Vec<Cell> {
        let query = query.to_lowercase();
        let programs = self.programs.as_deref().unwrap_or_default();
        let mut found: Vec<(u32, &str, &Program)> = self
            .names
            .iter()
            .zip(programs)
            .filter_map(|(name, program)| Some((rank(name, &query)?, name.as_str(), program)))
            .collect();
        found.sort_by_key(|(rank, name, _)| (*rank, *name));
        found
            .into_iter()
            .map(|(_, _, program)| app_cell(program, sizes))
            .collect()
    }
}

fn place(program: &Program) -> Place<'_> {
    match &program.suite {
        _ if program.tool => Place::Tools,
        Some(suite) => Place::Suite(suite),
        None => Place::Grid,
    }
}

fn app_cell(program: &Program, sizes: IconSizes) -> Cell {
    Cell {
        id: CellId::App(program.id.clone()),
        label: program.name.chars().take(MOST_LABEL).collect(),
        icons: vec![(program.id.clone(), sizes.full)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: IconSizes = IconSizes {
        full: 64,
        small: 16,
        few: 24,
    };

    fn library(entries: Vec<Entry>, names: &[&str]) -> Library {
        let mut library = Library::default();
        library.set_order(Order::new(entries), true);
        library.set_programs(
            names
                .iter()
                .map(|name| Program {
                    id: format!("id.{name}"),
                    name: (*name).into(),
                    tool: false,
                    suite: None,
                })
                .collect(),
        );
        library
    }

    fn folder(name: &str, apps: &[&str]) -> Entry {
        Entry::Folder(Folder {
            name: name.into(),
            apps: apps.iter().map(|a| (*a).into()).collect(),
            tools: false,
        })
    }

    #[test]
    fn what_is_not_installed_is_not_shown_and_keeps_its_place() {
        let library = library(
            vec![
                Entry::App("gone".into()),
                folder("Empty now", &["gone.too"]),
                folder("", &["gone.three", "ID.B"]),
            ],
            &["A", "B"],
        );
        let (cells, places) = library.cells(SIZES, 10, false);
        assert_eq!(places, [Some(2), Some(3)]);
        assert_eq!(cells[0].label, UNNAMED);
        assert_eq!(cells[0].icons, [("id.B".to_owned(), 24)]);
        assert_eq!(cells[1].id, CellId::App("id.A".into()));
        assert_eq!(library.folder_cells(2, SIZES).1, [1]);
        assert_eq!(library.order.as_ref().unwrap().entries().len(), 4);
    }

    #[test]
    fn a_page_with_room_ends_in_blanks() {
        let mut library = library(
            vec![
                Entry::App("id.A".into()),
                Entry::PageBreak,
                Entry::App("id.B".into()),
            ],
            &["A", "B"],
        );
        let (cells, places) = library.cells(SIZES, 3, false);
        assert_eq!(places, [Some(0), None, None, Some(2)]);
        assert!(cells[1].is_blank() && cells[1].id != cells[2].id);
        library.order.as_mut().unwrap().add_page();
        assert_eq!(library.cells(SIZES, 3, false).1, places);
        assert_eq!(library.cells(SIZES, 3, true).1.len(), 9);
    }

    #[test]
    fn a_hidden_program_is_found_only_by_the_search() {
        let mut library = library(vec![folder("F", &["id.A", "id.B"])], &["A", "B"]);
        library.order.as_mut().unwrap().set_hidden("id.A", true);
        assert_eq!(library.folder_cells(0, SIZES).1, [1]);
        library.order.as_mut().unwrap().set_hidden("id.B", true);
        assert!(library.cells(SIZES, 10, false).0.is_empty());
        assert_eq!(library.found("a", SIZES).len(), 1);
    }

    #[test]
    fn nothing_shows_before_both_lists_are_there() {
        let mut library = Library::default();
        assert!(library.set_programs(Vec::new()));
        assert!(!library.set_programs(Vec::new()), "the same list again");
        assert!(!library.is_ready());
        library.set_order(Order::default(), true);
        assert!(library.is_ready());
    }

    #[test]
    fn the_cache_fills_what_is_not_known_and_is_not_news() {
        let picture = |shade: u8| Pixels {
            width: 1,
            height: 1,
            data: vec![shade; 4],
        };
        let mut old = library(Vec::new(), &["A", "B"]);
        assert!(old.news);
        for (id, size) in [("id.A", 64), ("id.B", 64), ("id.gone", 64), ("id.A", 99)] {
            let known = Known {
                pixels: picture(1),
                at: SystemTime::now(),
            };
            old.icons.insert((id.into(), size), known);
        }
        let cache = old.to_cache();
        assert_eq!(cache.icons.len(), 3, "not that of a program that is gone");

        let mut new = Library::default();
        new.icons.insert(
            ("id.A".into(), 64),
            Known {
                pixels: picture(2),
                at: SystemTime::UNIX_EPOCH,
            },
        );
        new.add_cache(cache, SIZES);
        new.set_order(Order::default(), true);
        assert!(!new.news && new.is_ready());
        assert_eq!(new.cells(SIZES, 10, false).0.len(), 2);
        assert_eq!(new.icons.len(), 2, "not one of another size");
        let first = &new.icons[&("id.A".to_owned(), 64)];
        assert_eq!(first.pixels, picture(2));
        assert!(first.is_old());
        assert!(!new.icons[&("id.B".to_owned(), 64)].is_old());
    }

    #[test]
    fn a_search_looks_into_folders_and_puts_the_best_first() {
        let library = library(
            vec![folder("F", &["id.My Notes"])],
            &["My Notes", "Notepad", "Paint"],
        );
        let labels: Vec<String> = library
            .found("NOT", SIZES)
            .into_iter()
            .map(|cell| cell.label)
            .collect();
        assert_eq!(labels, ["Notepad", "My Notes"]);
        assert!(library.found("xyz", SIZES).is_empty());
    }
}
