//! Owning the Windows taskbar while the dock runs, and giving it back (ADR 0002).

use std::process::ExitCode;

use platform::taskbar;
use store::{Journal, Loaded, Log, TaskbarState};

use crate::wallpaper::WallpaperOwner;
use crate::{minimizing, product};

/// Keeps the taskbar hidden while the dock owns it.
#[derive(Debug)]
pub(crate) struct TaskbarOwner {
    journal: Journal<TaskbarState>,
    /// The user's state is in the journal: changing the taskbar is safe from here on.
    recorded: bool,
}

impl TaskbarOwner {
    pub(crate) fn new(journal: Journal<TaskbarState>) -> Self {
        Self {
            journal,
            recorded: false,
        }
    }

    /// Hides the taskbar if it exists, recording the user's state first. Cheap and idempotent:
    /// called again on every hint that Explorer changed something.
    pub(crate) fn hide(&mut self, log: &Log) {
        if !taskbar::is_present() {
            // Early in sign-in or under another shell; TaskbarCreated brings us back.
            return;
        }
        if !self.recorded {
            let current = match taskbar::auto_hide() {
                Ok(current) => current,
                Err(error) => {
                    log.error(format_args!("taskbar left alone: {error}"));
                    return;
                }
            };
            match self
                .journal
                .record_if_absent(&TaskbarState { auto_hide: current })
            {
                Ok(wrote) => {
                    self.recorded = true;
                    if wrote {
                        log.info(format_args!("taskbar state recorded (auto-hide {current})"));
                    }
                }
                Err(error) => {
                    // Changing what could not be restored is worse than a visible taskbar.
                    log.error(format_args!("taskbar left alone: {error}"));
                    return;
                }
            }
        }
        if !taskbar::auto_hide().unwrap_or(false)
            && let Err(error) = taskbar::set_auto_hide(true)
        {
            log.warn(format_args!("{error}"));
        }
        taskbar::set_visible(false);
    }

    /// Gives the taskbar back as the journal recorded it.
    pub(crate) fn restore(&mut self, log: &Log) {
        restore(&self.journal, log);
        self.recorded = false;
    }
}

/// Puts the taskbar back from `journal` and removes it. Without a journal the taskbar windows
/// are shown anyway, which is harmless and fixes a taskbar a killed dock left hidden. Returns
/// whether the taskbar is back.
pub(crate) fn restore(journal: &Journal<TaskbarState>, log: &Log) -> bool {
    let state = match journal.load() {
        Ok(Loaded::Present(state)) => Some(state),
        Ok(Loaded::Missing) => None,
        Ok(Loaded::Corrupt) => {
            log.warn(format_args!(
                "taskbar journal unreadable; restoring the Windows default"
            ));
            Some(TaskbarState::FALLBACK)
        }
        Err(error) => {
            log.warn(format_args!("{error}; restoring the Windows default"));
            Some(TaskbarState::FALLBACK)
        }
    };
    if !taskbar::is_present() {
        log.warn(format_args!("no taskbar to restore; the journal is kept"));
        return false;
    }
    if let Some(state) = state
        && let Err(error) = taskbar::set_auto_hide(state.auto_hide)
    {
        log.error(format_args!("{error}; the journal is kept"));
        taskbar::set_visible(true);
        return false;
    }
    taskbar::set_visible(true);
    if state.is_some() {
        if let Err(error) = journal.clear() {
            log.error(format_args!("{error}"));
        }
        log.info(format_args!("taskbar restored"));
    }
    true
}

/// `--restore-taskbar`: the escape hatch for the uninstaller and for experiments.
pub(crate) fn run_restore() -> ExitCode {
    let (data, log) = product::open("dock");
    let Some(data) = data else {
        // No data folder means no journal; showing the windows is all there is to do.
        platform::taskbar::set_visible(true);
        return ExitCode::FAILURE;
    };
    platform::flyout::give_back();
    platform::opening::give_back();
    platform::taskband::give_back();
    minimizing::restore(&data.animation_journal(), &log);
    WallpaperOwner::new(&data).give_back(&log);
    if restore(&data.journal(), &log) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
