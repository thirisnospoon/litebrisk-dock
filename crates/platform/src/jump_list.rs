//! What a program offers on its taskbar button: the tasks and lists it gave Windows with
//! `ICustomDestinationList` (ADR 0020).
//!
//! Windows has no call to read them for another program. They are files, one per program, named
//! after its AppUserModelID; the layout is not documented and is read with care.

use std::path::Path;
use std::sync::Arc;

use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistStream, STREAM_SEEK_CUR,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, FOLDERID_Recent, IContextMenu, IShellLinkW,
    SEE_MASK_NOASYNC, SHCreateMemStream, SHLoadIndirectString, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuDefaultItem, HMENU, SW_SHOWNORMAL,
};
use windows::core::{GUID, HSTRING, Interface, PCSTR, PWSTR};

use crate::error::Context;
use crate::shell::known_folder;
use crate::{Error, Result};

/// Real files have a few kilobytes.
const MAX_FILE: u64 = 1024 * 1024;
const MAX_GROUPS: usize = 16;
/// The most entries read of a group.
const MAX_ENTRIES: usize = 32;
const MAX_TITLE: usize = 256;

const VERSION: u32 = 2;
/// Ends every group.
const FOOTER: [u8; 4] = 0xBABF_FBAB_u32.to_le_bytes();

/// Something a program can be asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub title: String,
    pub link: Link,
}

/// A shortcut as the program saved it, for [`run`].
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Link(Arc<[u8]>);

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Link").field(&self.0.len()).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JumpList {
    /// The program's own lists, each under its title, such as the pages visited most.
    pub groups: Vec<(String, Vec<Action>)>,
    /// What it can do at any time, such as opening a private window.
    pub tasks: Vec<Action>,
}

/// The jump list of the app Windows knows by one of `ids`: its AppUserModelID, or what
/// [`program_ids`](crate::shell::program_ids) finds for a program without one. Empty when the
/// app gave none. Call it from a worker thread that has entered an
/// [`Apartment`](crate::shell::Apartment).
pub fn read(ids: &[String]) -> Result<JumpList> {
    let folder = known_folder(&FOLDERID_Recent)?.join("CustomDestinations");
    for id in ids {
        if let Some(data) = contents(&folder.join(file_name(id)))? {
            let list = parse(&data, load);
            if list != JumpList::default() {
                return Ok(list);
            }
        }
    }
    Ok(JumpList::default())
}

/// Does what a click on the entry in the taskbar's menu does.
pub fn run(link: &Link) -> Result<()> {
    const ACTION: &str = "run the program's action";
    /// The first id given to the menu; 0 stands for no entry.
    const FIRST: u32 = 1;
    let (shortcut, _) = shortcut(&link.0).context(ACTION)?;
    let menu: IContextMenu = shortcut.cast().context(ACTION)?;
    let entries = Popup::new()?;
    // SAFETY: a live menu that outlives the call.
    unsafe { menu.QueryContextMenu(entries.0, 0, FIRST, 0x7FFF, CMF_DEFAULTONLY) }
        .ok()
        .context(ACTION)?;
    // SAFETY: a live menu.
    let chosen = unsafe { GetMenuDefaultItem(entries.0, 0, Default::default()) };
    let verb = chosen
        .checked_sub(FIRST)
        .filter(|_| chosen != u32::MAX)
        .ok_or_else(|| Error::from_code(ACTION, windows::Win32::Foundation::E_FAIL))?;
    let command = CMINVOKECOMMANDINFO {
        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
        // The worker thread goes on to other work; this finishes the launch inside the call.
        fMask: SEE_MASK_NOASYNC,
        // An offset in place of a name, as documented.
        lpVerb: PCSTR(verb as usize as *const u8),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `command` is initialized and its verb is an offset the menu just gave.
    unsafe { menu.InvokeCommand(&command) }.context(ACTION)
}

struct Popup(HMENU);

impl Popup {
    fn new() -> Result<Self> {
        // SAFETY: no arguments; destroyed in `Drop`.
        unsafe { CreatePopupMenu() }
            .map(Self)
            .context("make a menu")
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: made in `new` and destroyed once.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn contents(file: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::metadata(file) {
        Ok(about) if about.len() <= MAX_FILE => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::last("read the program's actions")),
    }
    std::fs::read(file)
        .map(Some)
        .map_err(|_| Error::last("read the program's actions"))
}

/// The name Windows gives the file of an AppUserModelID: a CRC-64 of it in upper case.
fn file_name(id: &str) -> String {
    const POLYNOMIAL: u64 = 0x92C6_4265_D321_39A4;
    let sum = id
        .to_uppercase()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .fold(u64::MAX, |sum, byte| {
            (0..8).fold(sum ^ u64::from(byte), |sum, _| {
                (sum >> 1) ^ if sum & 1 == 1 { POLYNOMIAL } else { 0 }
            })
        });
    format!("{sum:x}.customDestinations-ms")
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<u32> {
        let bytes = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    fn text(&mut self) -> Option<String> {
        let length = u16::from_le_bytes(self.take(2)?.try_into().ok()?);
        let units: Vec<u16> = self
            .take(usize::from(length) * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// Goes past the end of the group.
    fn next_group(&mut self) -> Option<()> {
        let at = self.0.windows(FOOTER.len()).position(|w| w == FOOTER)?;
        self.take(at + FOOTER.len()).map(|_| ())
    }
}

/// Reads a file as far as it makes sense. `load` reads the shortcut at the start of a slice and
/// says how long it is; the action is `None` for one that is not to be shown.
fn parse(data: &[u8], load: impl Fn(&[u8]) -> Option<(Option<Action>, usize)>) -> JumpList {
    const OWN_GROUP: u32 = 0;
    const KNOWN_GROUP: u32 = 1;
    const TASKS: u32 = 2;
    let mut list = JumpList::default();
    let mut reader = Reader(data);
    let Some((VERSION, count, _)) =
        (|| Some((reader.number()?, reader.number()?, reader.number()?)))()
    else {
        return list;
    };
    for _ in 0..(count as usize).min(MAX_GROUPS) {
        let title = match reader.number() {
            Some(OWN_GROUP) => reader.text(),
            // Windows' own recent or frequent files.
            Some(KNOWN_GROUP) => {
                if reader.next_group().is_none() {
                    break;
                }
                continue;
            }
            Some(TASKS) => None,
            _ => break,
        };
        let Some(entries) = reader.number() else {
            break;
        };
        let mut actions = Vec::new();
        for _ in 0..(entries as usize).min(MAX_ENTRIES) {
            // Another kind of entry is of unknown length: the rest of the group is left out.
            let Some((action, length)) = load_entry(&reader, &load) else {
                break;
            };
            if reader.take(length).is_none() {
                break;
            }
            actions.extend(action);
        }
        match title.map(|title| readable(&title)) {
            Some(Some(title)) if !actions.is_empty() => list.groups.push((title, actions)),
            Some(_) => {}
            None => list.tasks.extend(actions),
        }
        if reader.next_group().is_none() {
            break;
        }
    }
    list
}

/// The entry at the reader's place, with its length.
fn load_entry(
    reader: &Reader<'_>,
    load: impl Fn(&[u8]) -> Option<(Option<Action>, usize)>,
) -> Option<(Option<Action>, usize)> {
    let (class, link) = reader.0.split_at_checked(size_of::<GUID>())?;
    if class != class_bytes(&ShellLink) {
        return None;
    }
    let (action, length) = load(link)?;
    Some((action, class.len() + length))
}

fn class_bytes(class: &GUID) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&class.data1.to_le_bytes());
    bytes[4..6].copy_from_slice(&class.data2.to_le_bytes());
    bytes[6..8].copy_from_slice(&class.data3.to_le_bytes());
    bytes[8..].copy_from_slice(&class.data4);
    bytes
}

fn load(data: &[u8]) -> Option<(Option<Action>, usize)> {
    let (link, length) = shortcut(data).ok()?;
    let saved = data.get(..length).filter(|_| length > 0)?;
    let action = title(&link).map(|title| Action {
        title,
        link: Link(saved.into()),
    });
    Some((action, length))
}

/// The shortcut at the start of `data`, and how much of it that is.
fn shortcut(data: &[u8]) -> windows::core::Result<(IShellLinkW, usize)> {
    // SAFETY: a system class made in this thread's apartment.
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let saved: IPersistStream = link.cast()?;
    // SAFETY: the bytes are copied by the call.
    let stream =
        unsafe { SHCreateMemStream(Some(data)) }.ok_or_else(windows::core::Error::empty)?;
    // SAFETY: a live stream.
    unsafe { saved.Load(&stream) }?;
    let mut place = 0;
    // SAFETY: `place` is a valid out pointer.
    unsafe { stream.Seek(0, STREAM_SEEK_CUR, Some(&mut place)) }?;
    Ok((link, place as usize))
}

/// What a shortcut is called in the menu; `None` for a line between tasks, or without a name.
fn title(link: &IShellLinkW) -> Option<String> {
    let about: IPropertyStore = link.cast().ok()?;
    // SAFETY: a known key.
    let line = unsafe { about.GetValue(&PKEY_AppUserModel_IsDestListSeparator) };
    if line.is_ok_and(|value| bool::try_from(&value).unwrap_or(false)) {
        return None;
    }
    // SAFETY: a known key.
    let title = unsafe { about.GetValue(&PKEY_Title) }.ok()?;
    readable(&title.to_string())
}

/// A title as shown: some name a text in a program's file, as `@program.exe,-12`.
fn readable(title: &str) -> Option<String> {
    let mut found = title.trim().to_owned();
    if found.starts_with('@') {
        let mut text = [0u16; 512];
        // SAFETY: a string that outlives the call, and a buffer with its length.
        unsafe { SHLoadIndirectString(&HSTRING::from(found), &mut text, None) }.ok()?;
        // SAFETY: the call succeeded, so the buffer holds a string with its zero.
        found = unsafe { PWSTR(text.as_mut_ptr()).to_string() }.ok()?;
    }
    let shown: String = found
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE)
        .collect();
    let shown = shown.trim();
    (!shown.is_empty()).then(|| shown.to_owned())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    use super::*;
    use crate::shell::Apartment;

    fn number(value: u32) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }

    fn text(value: &str) -> Vec<u8> {
        let units: Vec<u16> = value.encode_utf16().collect();
        let mut bytes = (units.len() as u16).to_le_bytes().to_vec();
        bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        bytes
    }

    /// An entry whose shortcut is one byte long, for [`letter`].
    fn entry(letter: u8) -> Vec<u8> {
        [&class_bytes(&ShellLink)[..], &[letter]].concat()
    }

    fn letter(data: &[u8]) -> Option<(Option<Action>, usize)> {
        let action = Action {
            title: char::from(*data.first()?).to_string(),
            link: Link(data[..1].into()),
        };
        Some((Some(action), 1))
    }

    fn titles(actions: &[Action]) -> String {
        actions.iter().map(|action| action.title.as_str()).collect()
    }

    fn sample() -> Vec<u8> {
        [
            [number(2), number(3), number(0)].concat(),
            [
                number(0),
                text("Visited"),
                number(2),
                entry(b'a'),
                entry(b'b'),
            ]
            .concat(),
            FOOTER.to_vec(),
            [number(1), number(2), FOOTER.to_vec()].concat(),
            [number(2), number(1), entry(b'c'), FOOTER.to_vec()].concat(),
        ]
        .concat()
    }

    #[test]
    fn files_are_named_as_windows_names_them() {
        let name = file_name("Microsoft.Windows.Explorer");
        assert_eq!(name, "f01b4d95cf55d32a.customDestinations-ms");
        assert_eq!(name, file_name("microsoft.windows.explorer"));
    }

    #[test]
    fn lists_and_tasks_are_told_apart() {
        let list = parse(&sample(), letter);
        assert_eq!(list.groups.len(), 1);
        assert_eq!(list.groups[0].0, "Visited");
        assert_eq!(titles(&list.groups[0].1), "ab");
        assert_eq!(titles(&list.tasks), "c");
    }

    #[test]
    fn an_entry_of_another_kind_ends_its_list_only() {
        let mut data = sample();
        let second = data
            .windows(17)
            .position(|window| window == entry(b'b'))
            .unwrap();
        data[second] ^= 0xFF;
        let list = parse(&data, letter);
        assert_eq!(titles(&list.groups[0].1), "a");
        assert_eq!(titles(&list.tasks), "c");
    }

    #[test]
    fn a_damaged_file_gives_what_can_be_read() {
        let data = sample();
        for end in 0..data.len() {
            parse(&data[..end], letter);
        }
        assert_eq!(parse(&number(9), letter), JumpList::default());
        let endless = [
            number(2),
            number(u32::MAX),
            number(0),
            number(2),
            number(u32::MAX),
        ];
        assert_eq!(parse(&endless.concat(), letter), JumpList::default());
    }

    #[test]
    fn a_saved_shortcut_is_read_and_run() {
        let _apartment = Apartment::enter().unwrap();
        let made = std::env::temp_dir().join(format!("jump-list-{}", std::process::id()));
        let _ = std::fs::remove_dir(&made);
        // SAFETY: a system class made in this thread's apartment.
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let system = std::env::var("SystemRoot").unwrap();
        let arguments = format!("/c mkdir \"{}\"", made.display());
        // SAFETY: the strings outlive the calls.
        unsafe { link.SetPath(&HSTRING::from(format!(r"{system}\System32\cmd.exe"))) }.unwrap();
        // SAFETY: as above.
        unsafe { link.SetArguments(&HSTRING::from(arguments)) }.unwrap();
        let about: IPropertyStore = link.cast().unwrap();
        // SAFETY: a known key and a live value.
        unsafe { about.SetValue(&PKEY_Title, &PROPVARIANT::from("Make it")) }.unwrap();
        // SAFETY: a live store.
        unsafe { about.Commit() }.unwrap();
        // SAFETY: an empty stream that grows as it is written.
        let stream = unsafe { SHCreateMemStream(None) }.unwrap();
        let saved: IPersistStream = link.cast().unwrap();
        // SAFETY: a live stream.
        unsafe { saved.Save(&stream, true) }.unwrap();
        let mut length = 0;
        // SAFETY: `length` is a valid out pointer.
        unsafe { stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length)) }.unwrap();
        // SAFETY: a live stream.
        unsafe { stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None) }.unwrap();
        let mut bytes = vec![0u8; length as usize];
        // SAFETY: the buffer has the length given.
        unsafe { stream.Read(bytes.as_mut_ptr().cast(), length as u32, None) }.unwrap();
        // What follows a shortcut in the file is not its own.
        bytes.extend([7; 40]);

        let (action, read) = load(&bytes).unwrap();
        let action = action.unwrap();
        assert_eq!((action.title.as_str(), read), ("Make it", length as usize));
        run(&action.link).unwrap();
        let ran = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::fs::remove_dir(&made).is_ok()
        });
        assert!(ran, "the shortcut did not run");
    }

    #[test]
    #[ignore = "prints what the apps on this PC offer"]
    fn show() {
        let _apartment = Apartment::enter().unwrap();
        for id in std::env::var("JUMP_LISTS").unwrap().split(';') {
            let began = std::time::Instant::now();
            let list = if id.contains(r":\") {
                read(&crate::shell::program_ids(id).unwrap())
            } else {
                read(&[id.to_owned()])
            }
            .unwrap();
            println!("{id} {:?}", began.elapsed());
            for (title, actions) in &list.groups {
                println!("  [{title}] {}", actions.len());
            }
            for action in &list.tasks {
                println!("  {}", action.title);
            }
        }
    }
}
