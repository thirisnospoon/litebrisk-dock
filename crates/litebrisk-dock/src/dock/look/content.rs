//! What a file has to show, read away from the window's thread.

use std::fs::{File, Metadata};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use platform::pictures::{self, Document};
use platform::shell::{self, Apartment, Pixels};
use platform::window::Waker;
use platform::{explorer, text};

use crate::dock::status::size;

/// Of a text, no more than this is read and shown.
const MOST_TEXT: usize = 64 * 1024;
const ICON: u32 = 128;
const FIRST_TRIES: u32 = 8;
const BETWEEN_TRIES: Duration = Duration::from_millis(100);
/// The file is in the cloud, and reading it would download it.
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
/// Files Windows is asked to play.
const PLAYED: [&str; 19] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "3gp", "mp3", "m4a", "aac",
    "flac", "wav", "wma", "ogg", "opus", "m2ts",
];

pub(super) enum Content {
    Picture(Pixels),
    Page(Pixels),
    Text(String),
    /// To be played from this path.
    Film(String),
    /// Nothing but its icon.
    Icon(Option<Pixels>),
}

pub(super) struct Shown {
    pub(super) name: String,
    /// Said next to the name, such as the size.
    pub(super) about: String,
    pub(super) content: Content,
}

pub(super) enum Request {
    /// Looks what is selected now.
    Follow,
    /// The page so many further in the PDF that shows.
    Turn(i32),
    /// The file that shows cannot be played.
    IconOnly,
}

/// What to show; `None` when nothing is selected.
type Answer = platform::Result<Option<Shown>>;

/// Reads on a thread of its own. An answer comes only when something else is to be shown.
pub(super) struct Loader {
    requests: Sender<Request>,
    answers: Receiver<Answer>,
}

impl Loader {
    /// Nothing it shows is larger than `room`, in pixels.
    pub(super) fn spawn(waker: Waker, room: (u32, u32)) -> Self {
        let (requests, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        // Not joined: a slow disk must not hold the window, and the process ends with it.
        thread::spawn(move || {
            let _apartment = Apartment::enter();
            let mut reader = Reader {
                room,
                path: None,
                document: None,
            };
            for request in inbox {
                if let Some(answer) = reader.answer(&request)
                    && (outbox.send(answer).is_err() || !waker.wake())
                {
                    break;
                }
            }
        });
        Self { requests, answers }
    }

    pub(super) fn ask(&self, request: Request) {
        // A thread that has ended answers nothing, and the window stays as it is.
        let _ = self.requests.send(request);
    }

    /// The newest answer, if there is one.
    pub(super) fn take(&self) -> Option<Answer> {
        self.answers.try_iter().last()
    }
}

struct Reader {
    room: (u32, u32),
    path: Option<String>,
    document: Option<(Document, u32)>,
}

impl Reader {
    fn answer(&mut self, request: &Request) -> Option<Answer> {
        match request {
            Request::Follow => match self.selection() {
                // Between two files nothing is selected for a moment, and a busy Explorer may
                // not answer.
                Ok(None) | Err(_) if self.path.is_some() => None,
                Ok(path) if path == self.path => None,
                Ok(Some(path)) => {
                    self.document = None;
                    let shown = self.read(&path);
                    self.path = Some(path);
                    Some(Ok(Some(shown)))
                }
                Ok(None) => Some(Ok(None)),
                Err(error) => Some(Err(error)),
            },
            Request::Turn(by) => {
                let (document, index) = self.document.as_mut()?;
                let next = index.saturating_add_signed(*by).min(document.pages - 1);
                if next == *index {
                    return None;
                }
                *index = next;
                self.page().map(|page| Ok(Some(page)))
            }
            Request::IconOnly => Some(Ok(Some(plain(self.path.as_ref()?)))),
        }
    }

    /// The selected file. For the first one a busy Explorer is asked again for a while.
    fn selection(&self) -> platform::Result<Option<String>> {
        let mut found = explorer::selected();
        for _ in 0..FIRST_TRIES {
            if self.path.is_some() || matches!(found, Ok(Some(_))) {
                break;
            }
            thread::sleep(BETWEEN_TRIES);
            found = explorer::selected();
        }
        found
    }

    fn read(&mut self, path: &str) -> Shown {
        let Ok(metadata) = std::fs::metadata(path) else {
            return plain(path);
        };
        if !metadata.is_file() || is_away(&metadata) || metadata.len() == 0 {
            return plain(path);
        }
        let Ok(start) = start_of(path) else {
            return plain(path);
        };
        let shown = |about, content| Shown {
            name: name(path),
            about,
            content,
        };
        if start.starts_with(b"%PDF-") {
            self.document = open_document(path).map(|document| (document, 0));
            self.path = Some(path.to_owned());
            return self.page().unwrap_or_else(|| plain(path));
        }
        let extension = Path::new(path).extension().unwrap_or_default();
        let extension = extension.to_string_lossy().to_lowercase();
        if PLAYED.contains(&extension.as_str()) {
            return shown(size(metadata.len()), Content::Film(path.to_owned()));
        }
        if let Some(text) = readable(&start, metadata.len() as usize > start.len()) {
            let about = if metadata.len() as usize > start.len() {
                format!("the beginning, {} in all", size(metadata.len()))
            } else {
                size(metadata.len())
            };
            return shown(about, Content::Text(text));
        }
        match pictures::read(path, self.room) {
            Ok(picture) => {
                let (width, height) = picture.full;
                let about = format!("{width} × {height}, {}", size(metadata.len()));
                shown(about, Content::Picture(picture.pixels))
            }
            Err(_) => plain(path),
        }
    }

    fn page(&self) -> Option<Shown> {
        let (document, index) = self.document.as_ref()?;
        let pixels = apart(|| document.page(*index, self.room).ok())?;
        Some(Shown {
            name: name(self.path.as_ref()?),
            about: format!("page {} of {}", index + 1, document.pages),
            content: Content::Page(pixels),
        })
    }
}

fn open_document(path: &str) -> Option<Document> {
    apart(|| Document::open(path).ok()).filter(|document| document.pages > 0)
}

/// Windows answers about a PDF through the thread that asks, unless that has no apartment.
fn apart<T: Send>(work: impl FnOnce() -> Option<T> + Send) -> Option<T> {
    thread::scope(|scope| scope.spawn(work).join().ok().flatten())
}

fn is_away(metadata: &Metadata) -> bool {
    const AWAY: u32 = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    metadata.file_attributes() & AWAY != 0
}

fn start_of(path: &str) -> std::io::Result<Vec<u8>> {
    let mut start = Vec::new();
    File::open(path)?
        .take(MOST_TEXT as u64)
        .read_to_end(&mut start)?;
    Ok(start)
}

/// The text in `bytes`, unless they are something else. `cut` when the file goes on.
fn readable(bytes: &[u8], cut: bool) -> Option<String> {
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            if bytes.contains(&0) {
                return None;
            }
            match std::str::from_utf8(bytes) {
                Ok(text) => text.to_owned(),
                // A character cut in half at the end.
                Err(error) if cut && error.error_len().is_none() => {
                    String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()
                }
                Err(_) => text::from_ansi(bytes),
            }
        }
    };
    let controls = text
        .chars()
        .filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}' | '\u{1b}'))
        .count();
    (controls * 100 <= text.chars().count()).then_some(text)
}

fn wide(bytes: &[u8], read: impl Fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| read(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn plain(path: &str) -> Shown {
    let metadata = std::fs::metadata(path).ok();
    let about = match &metadata {
        Some(metadata) if metadata.is_dir() => "folder".into(),
        Some(metadata) if is_away(metadata) => {
            format!("{}, not on this PC", size(metadata.len()))
        }
        Some(metadata) => size(metadata.len()),
        None => String::new(),
    };
    Shown {
        name: name(path),
        about,
        content: Content::Icon(shell::icon(path, ICON).ok()),
    }
}

/// The last part of a path; of a drive, the whole.
fn name(path: &str) -> String {
    let last = Path::new(path).file_name();
    last.map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_other_files() {
        assert_eq!(
            readable("наш\nтекст".as_bytes(), false).as_deref(),
            Some("наш\nтекст")
        );
        assert_eq!(readable(b"\xFF\xFEa\0b\0", false).as_deref(), Some("ab"));
        assert_eq!(readable(b"\xEF\xBB\xBFa", false).as_deref(), Some("a"));
        assert_eq!(readable(b"\x89PNG\r\n\x1a\n\0\0", false), None);
        assert_eq!(readable(b"\x01\x02\x03\x04", false), None);
    }

    #[test]
    fn a_character_cut_in_half_is_left_out() {
        let bytes = "аб".as_bytes();
        assert_eq!(readable(&bytes[..3], true).as_deref(), Some("а"));
    }

    #[test]
    fn a_drive_is_called_by_its_letter() {
        assert_eq!(name(r"C:\"), r"C:\");
        assert_eq!(name(r"C:\a\b.txt"), "b.txt");
    }

    #[test]
    fn a_text_is_read_with_its_size() {
        let mut reader = Reader {
            room: (100, 100),
            path: None,
            document: None,
        };
        let shown = reader.read(concat!(env!("CARGO_MANIFEST_DIR"), r"\Cargo.toml"));
        assert_eq!(shown.name, "Cargo.toml");
        assert!(matches!(shown.content, Content::Text(text) if text.contains("[package]")));
    }
}
