//! The launchpad's shell thread, for its lists, and its icon loader. Both live as long as the
//! window; what is still to look up when it closes is skipped. Launching and saving run on
//! the dock's own thread, which outlives the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use domain::launchpad::{MAX_APPS, Order};
use platform::shell::{self, Apartment, Pixels, Program};
use platform::window::Waker;
use store::cache::Cache;
use store::{Loaded, launchpad as file};

use super::icons::Key;
use super::{loader, picture};

pub(super) enum Job {
    /// The order from its file; asked for once per run of the dock.
    Order(PathBuf),
    /// The programs and icons last seen.
    Cache(PathBuf),
    Programs,
    /// The backdrop for the monitor with this id.
    Backdrop(String),
}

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
    Icon(Key, Option<Pixels>),
}

pub(super) struct Worker {
    jobs: Sender<Job>,
    icons: Sender<Key>,
    done: Receiver<Done>,
}

impl Worker {
    pub(super) fn spawn(waker: Waker) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel::<Done>();
        let icons = {
            let (outbox, waker) = (outbox.clone(), waker.clone());
            loader::start(false, move |(key, icon)| {
                // Nobody listens once the window is closed.
                let _ = outbox.send(Done::Icon(key, icon));
                waker.wake();
            })?
        };
        thread::Builder::new()
            .name("launchpad".into())
            .spawn(move || {
                // Without COM every call below fails and says so.
                let _apartment = Apartment::enter();
                for job in inbox {
                    if outbox.send(run(job)).is_err() || !waker.wake() {
                        break;
                    }
                }
            })?;
        Ok(Self { jobs, icons, done })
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

fn run(job: Job) -> Done {
    match job {
        Job::Order(path) => load(&path),
        Job::Cache(path) => Done::Cache(Cache::load(&path)),
        Job::Programs => Done::Programs(shell::programs(MAX_APPS).map(sorted)),
        Job::Backdrop(monitor) => {
            Done::Backdrop(shell::wallpaper(&monitor).map(|picture| picture.map(picture::soften)))
        }
    }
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
