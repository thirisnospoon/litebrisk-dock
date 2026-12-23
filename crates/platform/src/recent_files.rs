//! What the user opened last, from Windows' list of recent files.
//!
//! A program's own list is not to be had: Windows gives it to that program alone. This goes by
//! the program Windows opens each kind of file with instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows::Win32::UI::Shell::{
    ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE, AssocQueryStringW, FOLDERID_Recent,
    IShellItem2, SHCreateItemFromParsingName,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::Result;
use crate::shell::{known_folder, take_co_string};

/// Windows keeps about 150. Past these the older ones are not looked at.
const MOST_LINKS: usize = 1000;

/// Whose files to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenedBy {
    /// A program, by its path in lower case.
    Program(String),
    /// A Store app, by its id.
    App(String),
    /// Explorer: folders.
    Explorer,
}

/// The files `by` opens that were used last, the latest first. Windows keeps none when the user
/// turned recently opened items off in its settings. Call it from a worker thread
/// that has entered an [`Apartment`](crate::shell::Apartment).
pub fn find(by: &OpenedBy, most: usize) -> Result<Vec<PathBuf>> {
    find_in(Path::new(&known_folder(&FOLDERID_Recent)?), by, most)
}

fn find_in(folder: &Path, by: &OpenedBy, most: usize) -> Result<Vec<PathBuf>> {
    let entries =
        std::fs::read_dir(folder).map_err(|_| crate::Error::last("list the recent files"))?;
    let mut links: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .take(MOST_LINKS)
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(_, path)| has_extension(path, "lnk"))
        .collect();
    links.sort_by(|a, b| b.cmp(a));
    let mut kinds = HashMap::new();
    let mut found = Vec::new();
    for (_, link) in links {
        if found.len() >= most {
            break;
        }
        // A link is named after its file, so most need not be opened.
        let named = link.file_stem().map(PathBuf::from).unwrap_or_default();
        let kind = extension(&named);
        if !might_be(by, kind.as_deref(), &mut kinds) {
            continue;
        }
        if let Some(target) = target(&link)
            && is_near(&target)
            && !found.contains(&target)
            && match by {
                OpenedBy::Explorer => target.is_dir(),
                _ => target.is_file() && extension(&target) == kind,
            }
        {
            found.push(target);
        }
    }
    Ok(found)
}

fn might_be(by: &OpenedBy, kind: Option<&str>, kinds: &mut HashMap<String, bool>) -> bool {
    // A folder may have a dot in its name.
    if *by == OpenedBy::Explorer {
        return true;
    }
    let Some(kind) = kind else {
        return false;
    };
    if let Some(&known) = kinds.get(kind) {
        return known;
    }
    let opens = opens(by, kind);
    kinds.insert(kind.to_owned(), opens);
    opens
}

fn opens(by: &OpenedBy, kind: &str) -> bool {
    let (what, wanted) = match by {
        OpenedBy::Program(exe) => (ASSOCSTR_EXECUTABLE, exe),
        OpenedBy::App(id) => (ASSOCSTR_APPID, id),
        OpenedBy::Explorer => return false,
    };
    association(kind, what).is_some_and(|found| found.to_lowercase() == wanted.to_lowercase())
}

/// What Windows opens files of a kind, such as `.txt`, with.
fn association(kind: &str, what: ASSOCSTR) -> Option<String> {
    let mut text = vec![0u16; 1024];
    let mut length = text.len() as u32;
    // SAFETY: a string that outlives the call, and a buffer of the length given.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            what,
            &HSTRING::from(kind),
            PCWSTR::null(),
            Some(PWSTR(text.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    // The length counts the zero at the end.
    text.truncate((length as usize).saturating_sub(1));
    String::from_utf16(&text).ok()
}

fn target(link: &Path) -> Option<PathBuf> {
    // SAFETY: the name outlives the call; no bind context.
    let item: IShellItem2 =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(link), None) }.ok()?;
    // SAFETY: a live item and a known key; the string is freed by `take_co_string`.
    let target = unsafe { item.GetString(&PKEY_Link_TargetParsingPath) }.ok()?;
    Some(PathBuf::from(take_co_string(target)))
}

/// Whether a path is on a drive of this PC. Asking a server that is off about a file takes many
/// seconds.
fn is_near(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    let drive: String = text.chars().take(3).collect();
    // SAFETY: a string that outlives the call.
    drive.ends_with(r":\") && unsafe { GetDriveTypeW(&HSTRING::from(drive)) } != DRIVE_REMOTE
}

/// With its dot, in lower case.
fn extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    Some(format!(".{}", extension.to_lowercase()))
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::Interface;

    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn a_kind_of_file_belongs_to_the_program_that_opens_it() {
        let exe = association(".cmd", ASSOCSTR_EXECUTABLE);
        assert!(exe.is_some());
        assert!(!opens(&OpenedBy::Program(r"c:\none.exe".into()), ".txt"));
        assert!(association(".no-such-kind-of-file", ASSOCSTR_APPID).is_none());
    }

    #[test]
    fn files_elsewhere_are_not_asked_about() {
        assert!(!is_near(Path::new(r"\\server\share\a.txt")));
        assert!(!is_near(Path::new("a.txt")));
        assert!(is_near(Path::new(r"C:\a.txt")));
    }

    fn link(folder: &Path, target: &Path) {
        // SAFETY: a system class made in this thread's apartment.
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        // SAFETY: the string outlives the call.
        unsafe { link.SetPath(&HSTRING::from(target)) }.unwrap();
        let mut name = target.file_name().unwrap().to_owned();
        name.push(".lnk");
        let file: IPersistFile = link.cast().unwrap();
        // SAFETY: the string outlives the call.
        unsafe { file.Save(&HSTRING::from(folder.join(name).as_path()), true) }.unwrap();
        // Links of one moment have no order.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    #[test]
    fn the_latest_files_of_a_program_come_first() {
        let _apartment = Apartment::enter().unwrap();
        let folder = std::env::temp_dir().join(format!("recent-files-{}", std::process::id()));
        let (links, inside) = (folder.join("links"), folder.join("v1.cmd"));
        std::fs::create_dir_all(&links).unwrap();
        std::fs::create_dir_all(&inside).unwrap();
        let file = |name: &str| {
            let path = folder.join(name);
            std::fs::write(&path, "").unwrap();
            path
        };
        let kind = "recent-files-test";
        let [old, new, gone] = ["old.cmd", "new.cmd", "gone.cmd"].map(file);
        for target in [&old, &file(&format!("other.{kind}")), &gone, &inside, &new] {
            link(&links, target);
        }
        std::fs::remove_file(&gone).unwrap();
        let by = OpenedBy::Program(association(".cmd", ASSOCSTR_EXECUTABLE).unwrap());
        let found = find_in(&links, &by, 5);
        let folders = find_in(&links, &OpenedBy::Explorer, 5);
        let one = find_in(&links, &by, 1);
        // A link gives the long form of a path, and the temporary folder may be in the short one.
        let whole = |path: &Path| path.canonicalize().unwrap();
        let all = |found: Result<Vec<PathBuf>>| -> Vec<PathBuf> {
            found.unwrap().iter().map(|path| whole(path)).collect()
        };
        assert_eq!(all(found), [whole(&new), whole(&old)]);
        assert_eq!(all(folders), [whole(&inside)]);
        assert_eq!(all(one), [whole(&new)]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
