//! The recycle bin at the end of the row (ADR 0011).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use platform::recycle_bin::{self, BinWatch};
use platform::shell::Apartment;
use platform::window::WindowRef;

use super::Dock;
use crate::dock::menu::{Command, Row};
use crate::dock::worker::Job;

#[derive(Default)]
pub(super) struct Bin {
    watch: Option<BinWatch>,
    /// Its icon was asked for again and has not come.
    asked: bool,
    /// It changed since.
    stale: bool,
    /// Windows is asking whether to empty it, or doing so.
    emptying: Arc<AtomicBool>,
}

impl Bin {
    /// The icon asked for is no longer wanted, and its answer will not be heard.
    pub(super) fn forget_request(&mut self) {
        self.asked = false;
        self.stale = false;
    }
}

/// The rows of its menu; `name` opens it.
pub(super) fn menu(name: String) -> Vec<Row> {
    let mut rows = vec![Row::new(Command::Open(name), "Open")];
    if recycle_bin::count().is_ok_and(|count| count > 0) {
        rows.push(Row::new(Command::EmptyBin, "Empty Recycle Bin"));
    }
    rows
}

impl Dock {
    /// Hears of changes in the bin while it is on the dock.
    pub(super) fn watch_bin(&mut self, window: WindowRef) {
        self.bin.watch = None;
        if self.settings.recycle_bin {
            match BinWatch::new(window) {
                Ok(watch) => self.bin.watch = Some(watch),
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
    }

    /// Asks for the bin's icon as it is now, full or empty. Deleting many files changes the
    /// bin many times: one request is on its way at a time.
    pub(super) fn update_bin_icon(&mut self) {
        if !self.settings.recycle_bin {
            return;
        }
        if self.bin.asked {
            self.bin.stale = true;
            return;
        }
        if let Some(worker) = &self.worker {
            self.bin.asked = true;
            self.icons_awaited += 1;
            worker.submit(Job::Icon {
                generation: self.generation,
                name: recycle_bin::ITEM.into(),
                size: self.icons_at,
            });
        }
    }

    pub(super) fn bin_icon_answered(&mut self, name: &str) {
        if name == recycle_bin::ITEM {
            self.bin.asked = false;
            if std::mem::take(&mut self.bin.stale) {
                self.update_bin_icon();
            }
        }
    }

    /// Has Windows ask whether to empty the bin, and do it. That waits for the user, so it has
    /// a thread of its own.
    pub(super) fn empty_bin(&self) {
        if self.bin.emptying.swap(true, Ordering::AcqRel) {
            return;
        }
        let emptying = Arc::clone(&self.bin.emptying);
        let started = std::thread::Builder::new()
            .name("recycle bin".into())
            .spawn(move || {
                // Refused by the user or failed: Windows has said so itself.
                let _ = Apartment::enter().and_then(|_apartment| recycle_bin::empty());
                emptying.store(false, Ordering::Release);
            });
        if let Err(error) = started {
            self.bin.emptying.store(false, Ordering::Release);
            self.log
                .warn(format_args!("recycle bin not emptied: {error}"));
        }
    }

    pub(super) fn toggle_bin(&mut self, window: WindowRef) {
        self.settings.recycle_bin = !self.settings.recycle_bin;
        self.save_settings();
        self.watch_bin(window);
        self.rearrange(window);
        self.show_panel();
    }
}
