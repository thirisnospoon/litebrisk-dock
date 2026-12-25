//! The launchpad's shell thread, for its lists, and its icon loader. Both live as long as the
//! window; what is still to look up when it closes is skipped. Launching and saving run on
//! the dock's own thread, which outlives the window.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use domain::launchpad::{MAX_APPS, Order, rank};
use platform::account::{self, Account};
use platform::files::{self, Files};
use platform::shell::{self, Apartment, Pixels, Program};
use platform::window::Waker;
use store::cache::Cache;
use store::{Loaded, launchpad as file};

use super::super::file_labels::labels;
use super::icons::Key;
use super::{icons, loader, picture};

pub(super) enum Job {
    /// The order from its file; asked for once per run of the dock.
    Order(PathBuf),
    /// The programs and icons last seen.
    Cache(PathBuf),
    Programs,
    /// The backdrop for the monitor with this id.
    Backdrop(String),
    /// The user's account, with a picture of this size.
    Account(u32),
    /// The user's files whose names answer this, in lower case. The first search walks their
    /// folders, and what it found lasts as long as the window.
    Files(String),
}

/// A file or a folder the search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FoundFile {
    pub(super) name: String,
    pub(super) path: String,
}

/// The most files one search shows.
const MOST_FILES: usize = 24;

pub(super) enum Done {
    Order {
        order: Order,
        /// Whether the file may be written: not when it is there and could not be read.
        writable: bool,
        /// For the log, when something was wrong with the file.
        problem: Option<String>,
    },
    Cache(store::Result<Option<Cache>>),
    Programs(platform::Result<Vec<Program>>),
    Backdrop(platform::Result<Option<Pixels>>),
    Account(platform::Result<Account>),
    Icon(Key, Option<Pixels>),
    /// Why no icon can be loaded.
    NoIcons(String),
    Files {
        query: String,
        found: Vec<FoundFile>,
    },
}

pub(super) struct Worker {
    jobs: Sender<Job>,
    icons: Sender<Key>,
    done: Receiver<Done>,
    /// Ends a walk over the files when the window closes in the middle of it.
    closed: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    pub(super) fn spawn(waker: Waker) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel::<Done>();
        let icons = {
            let (trouble, trouble_waker) = (outbox.clone(), waker.clone());
            let (outbox, waker) = (outbox.clone(), waker.clone());
            // Nobody listens once the window is closed.
            loader::start(
                false,
                move |(key, icon)| {
                    let _ = outbox.send(Done::Icon(key, icon));
                    waker.wake();
                },
                move |error| {
                    let _ = trouble.send(Done::NoIcons(error));
                    trouble_waker.wake();
                },
            )?
        };
        let closed = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&closed);
        thread::Builder::new()
            .name("launchpad".into())
            .spawn(move || {
                // Without COM every call below fails and says so.
                let _apartment = Apartment::enter();
                let mut files = None;
                for job in inbox {
                    if outbox.send(run(job, &mut files, &stopped)).is_err() || !waker.wake() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs,
            icons,
            done,
            closed,
        })
    }

    /// Queues `job`. A thread that has stopped drops it.
    pub(super) fn submit(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Queues an icon to load.
    pub(super) fn load(&self, icon: Key) {
        let _ = self.icons.send(icon);
    }

    pub(super) fn next(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

fn run(job: Job, files: &mut Option<Files>, stopped: &AtomicBool) -> Done {
    match job {
        Job::Order(path) => load(&path),
        Job::Cache(path) => Done::Cache(Cache::load(&path)),
        Job::Programs => Done::Programs(shell::programs(MAX_APPS).map(sorted)),
        Job::Backdrop(monitor) => Done::Backdrop(backdrop(&monitor)),
        Job::Account(size) => Done::Account(account::current(size).map(|account| Account {
            picture: account.picture.map(picture::round),
            ..account
        })),
        Job::Files(query) => {
            let files = files.get_or_insert_with(|| {
                files::walk(&files::places(), || stopped.load(Ordering::Relaxed))
            });
            Done::Files {
                found: search(files, &query),
                query,
            }
        }
    }
}

/// The softened wallpaper of a monitor; `None` when its desktop is a plain colour.
fn backdrop(monitor: &str) -> platform::Result<Option<Pixels>> {
    Ok(shell::wallpaper(monitor)?.map(picture::soften))
}

/// Makes the backdrop on a thread of its own, before the launchpad opens for the first time.
pub(super) fn prepare_backdrop(monitor: String) -> std::io::Result<Receiver<Pixels>> {
    let (sender, ready) = mpsc::channel();
    thread::Builder::new()
        .name("backdrop".into())
        .spawn(move || {
            let _apartment = Apartment::enter();
            // Without one the launchpad asks again as it opens, and says what is wrong.
            if let Ok(Some(pixels)) = backdrop(&monitor) {
                let _ = sender.send(pixels);
            }
        })?;
    Ok(ready)
}

/// The best answers among the files, the last changed first among equals.
fn search(files: &Files, query: &str) -> Vec<FoundFile> {
    let mut found: Vec<_> = files
        .found
        .iter()
        .filter_map(|file| Some((rank(&file.name.to_lowercase(), query)?, file)))
        .collect();
    found.sort_by_key(|(rank, file)| (*rank, Reverse(file.changed)));
    let paths: Vec<String> = found
        .into_iter()
        .filter_map(|(_, file)| files.path(file)?.into_os_string().into_string().ok())
        // Longer ones cannot be asked for an icon.
        .filter(|path| icons::file_id(path).len() <= loader::MAX_ID as usize)
        .take(MOST_FILES)
        .collect();
    labels(&paths)
        .into_iter()
        .zip(paths)
        .map(|(name, path)| FoundFile { name, path })
        .collect()
}

fn load(path: &Path) -> Done {
    let (order, writable, problem) = match file::load(path) {
        Ok(Loaded::Present(order)) => (order, true, None),
        Ok(Loaded::Missing) => (Order::default(), true, None),
        Ok(Loaded::Corrupt) => match file::set_aside(path) {
            Ok(_) => (
                Order::default(),
                true,
                Some("launchpad.json is damaged; set aside, using alphabetical order".into()),
            ),
            Err(error) => (Order::default(), false, Some(error.to_string())),
        },
        Err(error) => (Order::default(), false, Some(error.to_string())),
    };
    Done::Order {
        order,
        writable,
        problem,
    }
}

/// By name, those of one product together by its name: the order until the user makes one.
pub(super) fn sorted(mut programs: Vec<Program>) -> Vec<Program> {
    programs.sort_by_cached_key(|program| {
        let name = program.name.to_lowercase();
        let suite = program.suite.as_ref().map(|suite| suite.to_lowercase());
        (suite.unwrap_or_else(|| name.clone()), name)
    });
    programs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_read_is_never_written() {
        // A folder where the file should be: opening it fails. The path ends in a separator,
        // which Windows would answer with "not found".
        let path: PathBuf = std::env::temp_dir().components().collect();
        let Done::Order {
            writable, problem, ..
        } = load(&path)
        else {
            panic!("another answer");
        };
        assert!(!writable && problem.is_some());
    }
}
