//! The launchpad's own order of programs, with folders, and the search over their names.

use std::collections::HashSet;

/// Far past any real number of installed programs; more are ignored.
pub const MAX_APPS: usize = 2000;
/// The longest folder name, in characters.
pub const MAX_FOLDER_NAME: usize = 64;

/// One place in the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A program, by its id in the shell's list.
    App(String),
    Folder(Folder),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Folder {
    /// Empty until the user names it.
    pub name: String,
    pub apps: Vec<String>,
    /// New tools go here (see [`Order::add_missing`]).
    pub tools: bool,
}

/// Where a program goes that has no place yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place<'a> {
    Grid,
    /// In a folder with the other programs of this product.
    Suite(&'a str),
    Tools,
}

/// The name the folder of tools begins with; the user may change it.
const TOOLS: &str = "Tools";

/// Every program once, in the user's order. Programs that are not installed now keep their
/// place, since Store programs disappear from the shell's list while they update.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Order {
    entries: Vec<Entry>,
}

impl Order {
    /// An order read from a file: programs named twice, empty ids and empty folders are
    /// dropped, names cut, and everything past [`MAX_APPS`] ignored.
    #[must_use]
    pub fn new(entries: Vec<Entry>) -> Self {
        let mut seen = HashSet::new();
        let mut fresh = |id: &String| {
            !id.trim().is_empty() && seen.len() < MAX_APPS && seen.insert(id.to_lowercase())
        };
        let entries = entries
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::App(id) => fresh(&id).then_some(Entry::App(id)),
                Entry::Folder(mut folder) => {
                    folder.apps.retain(&mut fresh);
                    folder.name = folder_name(&folder.name);
                    (!folder.apps.is_empty()).then_some(Entry::Folder(folder))
                }
            })
            .collect();
        Self { entries }
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[must_use]
    pub fn folder(&self, index: usize) -> Option<&Folder> {
        match self.entries.get(index)? {
            Entry::Folder(folder) => Some(folder),
            Entry::App(_) => None,
        }
    }

    /// Adds the programs of `installed` that are in no place yet, in that order: at the end,
    /// in the folder of their product, or in the folder of tools. A product gets a folder when
    /// two of its programs are new.
    pub fn add_missing<'a>(&mut self, installed: impl IntoIterator<Item = (&'a str, Place<'a>)>) {
        let mut known: HashSet<String> = self
            .entries
            .iter()
            .flat_map(|entry| match entry {
                Entry::App(id) => std::slice::from_ref(id),
                Entry::Folder(folder) => folder.apps.as_slice(),
            })
            .map(|id| id.to_lowercase())
            .collect();
        let new: Vec<(&str, Place<'_>)> = installed
            .into_iter()
            .filter(|(id, _)| known.len() < MAX_APPS && known.insert(id.to_lowercase()))
            .collect();
        for &(id, place) in new.iter().filter(|(_, place)| *place != Place::Tools) {
            let id = id.to_owned();
            let Place::Suite(name) = place else {
                self.entries.push(Entry::App(id));
                continue;
            };
            let folder = self.entries.iter_mut().find_map(|entry| match entry {
                Entry::Folder(folder) if !folder.tools && folder.name == folder_name(name) => {
                    Some(folder)
                }
                _ => None,
            });
            if let Some(folder) = folder {
                folder.apps.push(id);
            } else if new.iter().filter(|(_, other)| *other == place).count() > 1 {
                self.entries.push(Entry::Folder(Folder {
                    name: folder_name(name),
                    apps: vec![id],
                    tools: false,
                }));
            } else {
                self.entries.push(Entry::App(id));
            }
        }
        // Last, so that a new folder of tools stands at the end.
        for (id, _) in new.iter().filter(|(_, place)| *place == Place::Tools) {
            self.push_tool((*id).to_owned());
        }
    }

    fn push_tool(&mut self, id: String) {
        let tools = self.entries.iter_mut().find_map(|entry| match entry {
            Entry::Folder(folder) if folder.tools => Some(folder),
            _ => None,
        });
        match tools {
            Some(folder) => folder.apps.push(id),
            None => self.entries.push(Entry::Folder(Folder {
                name: TOOLS.into(),
                apps: vec![id],
                tools: true,
            })),
        }
    }

    /// Where a program is: its entry, and its place in the folder when that is one.
    fn find(&self, id: &str) -> Option<(usize, Option<usize>)> {
        let id = id.to_lowercase();
        let is_it = |app: &String| app.to_lowercase() == id;
        self.entries.iter().enumerate().find_map(|(at, entry)| {
            let inside = match entry {
                Entry::App(app) => is_it(app).then_some(None),
                Entry::Folder(folder) => folder.apps.iter().position(is_it).map(Some),
            };
            inside.map(|inside| (at, inside))
        })
    }

    /// Whether the program is in the folder of tools.
    #[must_use]
    pub fn is_tool(&self, id: &str) -> bool {
        self.find(id)
            .and_then(|(at, _)| self.folder(at))
            .is_some_and(|folder| folder.tools)
    }

    /// Moves a program to the end of the folder of tools.
    pub fn move_to_tools(&mut self, id: &str) {
        if self.is_tool(id) {
            return;
        }
        let at = match self.find(id) {
            Some((at, None)) => Some(at),
            Some((folder, Some(app))) => self.take_out(folder, app),
            None => None,
        };
        if let Some(at) = at {
            self.entries.remove(at);
            self.push_tool(id.to_owned());
        }
    }

    /// Moves a program out of the folder of tools, to stand before it.
    pub fn move_from_tools(&mut self, id: &str) {
        if self.is_tool(id)
            && let Some((folder, Some(app))) = self.find(id)
            && let Some(at) = self.take_out(folder, app)
        {
            self.move_entry(at, folder);
        }
    }

    /// Moves the entry at `from` so that it stands before the entry now at `before`, or last.
    pub fn move_entry(&mut self, from: usize, before: usize) {
        move_before(&mut self.entries, from, before);
    }

    /// Drops the program at `from` on the entry at `onto`: into a folder, or making one with
    /// the program there. Returns the folder's index; `None` when nothing changed, as for a
    /// folder dropped on something.
    pub fn join(&mut self, from: usize, onto: usize) -> Option<usize> {
        if from == onto || onto >= self.entries.len() {
            return None;
        }
        let Some(Entry::App(id)) = self.entries.get(from).cloned() else {
            return None;
        };
        match &mut self.entries[onto] {
            Entry::Folder(folder) => folder.apps.push(id),
            Entry::App(first) => {
                let apps = vec![std::mem::take(first), id];
                self.entries[onto] = Entry::Folder(Folder {
                    apps,
                    ..Folder::default()
                });
            }
        }
        self.entries.remove(from);
        Some(if from < onto { onto - 1 } else { onto })
    }

    /// Moves a program inside the folder at `folder`, as [`Order::move_entry`] does.
    pub fn move_in_folder(&mut self, folder: usize, from: usize, before: usize) {
        if let Some(Entry::Folder(folder)) = self.entries.get_mut(folder) {
            move_before(&mut folder.apps, from, before);
        }
    }

    /// Takes a program out of the folder at `folder` and places it right after it. A folder
    /// left with one program becomes that program again. Returns the program's new index.
    pub fn take_out(&mut self, folder: usize, app: usize) -> Option<usize> {
        let Some(Entry::Folder(inside)) = self.entries.get_mut(folder) else {
            return None;
        };
        if app >= inside.apps.len() {
            return None;
        }
        let id = inside.apps.remove(app);
        match inside.apps.len() {
            0 => {
                self.entries[folder] = Entry::App(id);
                return Some(folder);
            }
            1 => {
                let last = inside.apps.remove(0);
                self.entries[folder] = Entry::App(last);
            }
            _ => {}
        }
        self.entries.insert(folder + 1, Entry::App(id));
        Some(folder + 1)
    }

    pub fn rename(&mut self, folder: usize, name: &str) {
        if let Some(Entry::Folder(folder)) = self.entries.get_mut(folder) {
            folder.name = folder_name(name);
        }
    }
}

fn folder_name(name: &str) -> String {
    let printable = name.trim().chars().filter(|c| !c.is_control());
    printable.take(MAX_FOLDER_NAME).collect()
}

fn move_before<T>(list: &mut Vec<T>, from: usize, before: usize) {
    if from >= list.len() || before > list.len() {
        return;
    }
    let item = list.remove(from);
    list.insert(if from < before { before - 1 } else { before }, item);
}

/// How well `name` answers `query`, lower is better: it begins with the query, one of its
/// words does, or every word of the query begins one of its words. `None` when it does not.
/// Both must be in lower case.
#[must_use]
pub fn rank(name: &str, query: &str) -> Option<u32> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    if name.starts_with(query) {
        return Some(0);
    }
    let starts: Vec<&str> = word_starts(name).collect();
    if starts.iter().any(|rest| rest.starts_with(query)) {
        return Some(1);
    }
    query
        .split_whitespace()
        .all(|part| starts.iter().any(|rest| rest.starts_with(part)))
        .then_some(2)
}

/// The rest of `name` from the start of each of its words.
fn word_starts(name: &str) -> impl Iterator<Item = &str> {
    let mut inside = false;
    name.char_indices().filter_map(move |(at, c)| {
        let word = c.is_alphanumeric();
        let starts = word && !inside;
        inside = word;
        starts.then(|| &name[at..])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> Entry {
        Entry::App(id.into())
    }

    fn order(ids: &[&str]) -> Order {
        Order::new(ids.iter().map(|id| app(id)).collect())
    }

    fn folder(name: &str, apps: &[&str]) -> Entry {
        Entry::Folder(Folder {
            name: name.into(),
            apps: apps.iter().map(|&a| a.to_owned()).collect(),
            tools: false,
        })
    }

    #[test]
    fn a_file_with_repeats_and_empty_folders_is_cleaned() {
        let order = Order::new(vec![
            app("a"),
            folder("Tools\n", &["A", "b", " "]),
            folder("Empty", &["b"]),
            app("c"),
        ]);
        assert_eq!(
            order.entries(),
            [app("a"), folder("Tools", &["b"]), app("c")]
        );
    }

    #[test]
    fn new_programs_go_to_the_end_and_known_ones_stay() {
        let mut order = Order::new(vec![app("gone"), folder("F", &["x", "y"])]);
        order.add_missing([
            ("X", Place::Grid),
            ("new", Place::Grid),
            ("gone", Place::Tools),
        ]);
        assert_eq!(
            order.entries(),
            [app("gone"), folder("F", &["x", "y"]), app("new")]
        );
    }

    #[test]
    fn new_tools_go_into_their_folder_even_after_it_was_renamed() {
        let mut list = Order::default();
        list.add_missing([("t", Place::Tools), ("a", Place::Grid)]);
        assert_eq!(list.entries()[0], app("a"));
        assert_eq!(list.folder(1).unwrap().name, TOOLS);
        list.rename(1, "Junk");
        list.add_missing([("b", Place::Grid), ("u", Place::Tools)]);
        assert_eq!(list.folder(1).unwrap().apps, ["t", "u"]);
        assert_eq!(list.entries()[2], app("b"));
        // One the user took out stays out.
        list.take_out(1, 0);
        let before = list.clone();
        list.add_missing([("t", Place::Tools)]);
        assert_eq!(list, before);
    }

    #[test]
    fn two_new_programs_of_a_product_share_a_folder() {
        let mut list = Order::default();
        list.add_missing([
            ("bash", Place::Suite("Git")),
            ("a", Place::Grid),
            ("gui", Place::Suite("Git")),
            ("one", Place::Suite("Alone")),
        ]);
        let git = folder("Git", &["bash", "gui"]);
        assert_eq!(list.entries(), [git, app("a"), app("one")]);
        // A later one joins them; one the user took out stays out.
        list.take_out(0, 0);
        assert_eq!(list.entries()[..2], [app("gui"), app("bash")]);
        let mut list = Order::new(vec![folder("Git", &["bash", "gui"])]);
        list.add_missing([("gui", Place::Suite("Git")), ("lfs", Place::Suite("Git"))]);
        assert_eq!(list.entries(), [folder("Git", &["bash", "gui", "lfs"])]);
    }

    #[test]
    fn a_program_goes_to_the_tools_and_back() {
        let mut list = Order::new(vec![app("a"), folder("F", &["x", "y"]), app("b")]);
        list.move_to_tools("a");
        list.move_to_tools("x");
        assert_eq!(list.entries()[..2], [app("y"), app("b")]);
        assert_eq!(list.folder(2).unwrap().apps, ["a", "x"]);
        assert!(list.is_tool("X") && !list.is_tool("y") && !list.is_tool("none"));
        list.move_from_tools("x");
        assert_eq!(list.entries(), [app("y"), app("b"), app("x"), app("a")]);
        let before = list.clone();
        list.move_from_tools("y");
        list.move_to_tools("none");
        assert_eq!(list, before);
    }

    #[test]
    fn the_number_of_programs_is_bounded() {
        let mut order = Order::default();
        let ids: Vec<String> = (0..MAX_APPS + 10).map(|i| i.to_string()).collect();
        order.add_missing(ids.iter().map(|id| (id.as_str(), Place::Grid)));
        assert_eq!(order.entries().len(), MAX_APPS);
    }

    #[test]
    fn an_entry_moves_before_another_in_both_directions() {
        let mut list = order(&["a", "b", "c", "d"]);
        list.move_entry(0, 2);
        assert_eq!(list, order(&["b", "a", "c", "d"]));
        list.move_entry(3, 0);
        assert_eq!(list, order(&["d", "b", "a", "c"]));
        list.move_entry(0, 4);
        assert_eq!(list, order(&["b", "a", "c", "d"]));
        list.move_entry(9, 0);
        list.move_entry(0, 9);
        assert_eq!(list, order(&["b", "a", "c", "d"]));
    }

    #[test]
    fn dropping_a_program_on_another_makes_a_folder() {
        let mut list = order(&["a", "b", "c"]);
        assert_eq!(list.join(0, 2), Some(1));
        assert_eq!(list.entries(), [app("b"), folder("", &["c", "a"])]);
        assert_eq!(list.join(0, 1), Some(0));
        assert_eq!(list.entries(), [folder("", &["c", "a", "b"])]);
    }

    #[test]
    fn a_folder_is_not_dropped_into_anything() {
        let mut list = Order::new(vec![folder("F", &["x", "y"]), app("a")]);
        let before = list.clone();
        assert_eq!(list.join(0, 1), None);
        assert_eq!(list.join(1, 1), None);
        assert_eq!(list, before);
    }

    #[test]
    fn a_folder_with_one_program_left_dissolves() {
        let mut list = Order::new(vec![folder("F", &["x", "y", "z"]), app("a")]);
        assert_eq!(list.take_out(0, 1), Some(1));
        assert_eq!(
            list.entries(),
            [folder("F", &["x", "z"]), app("y"), app("a")]
        );
        assert_eq!(list.take_out(0, 0), Some(1));
        assert_eq!(list.entries(), [app("z"), app("x"), app("y"), app("a")]);
        assert_eq!(list.take_out(0, 0), None);
    }

    #[test]
    fn a_folder_name_is_cut_and_has_no_control_characters() {
        let mut list = Order::new(vec![folder("F", &["x", "y"])]);
        list.rename(0, &format!(" a\tb{}", "ж".repeat(100)));
        let name = &list.folder(0).unwrap().name;
        assert_eq!(name.chars().count(), MAX_FOLDER_NAME);
        assert!(name.starts_with("abж"));
    }

    #[test]
    fn search_prefers_the_beginning_of_the_name() {
        assert_eq!(rank("visual studio code", "vis"), Some(0));
        assert_eq!(rank("visual studio code", "studio c"), Some(1));
        assert_eq!(rank("visual studio code", "code vis"), Some(2));
        assert_eq!(rank("visual studio code", "isual"), None);
        assert_eq!(rank("visual studio code", "  "), None);
        assert_eq!(rank("блокнот (старый)", "стар"), Some(1));
    }
}
