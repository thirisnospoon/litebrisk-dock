//! Newer versions (ADR 0014): looking for one, the sign next to the clock with its menu, and
//! installing it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use platform::input;
use platform::window::{Waker, WindowRef};
use update::{Error, Release};

use super::Dock;
use crate::changeover;
use crate::dock::menu::{Command, Row, UpdateStep};
use crate::dock::panel::Part;

pub(super) const UPDATE_TIMER: usize = 13;
/// The session's start and the network come first.
const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// When there was no answer: the PC may have been offline.
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// Longer than the supervisor waits for the new dock.
const CHANGE_LIMIT: Duration = changeover::LIMIT.saturating_add(Duration::from_secs(5));
/// How long nobody has used the PC when an update installs itself.
const IDLE: Duration = Duration::from_secs(5 * 60);

pub(super) struct Updates {
    /// Where the setup is downloaded to; `None` without a data folder.
    folder: Option<PathBuf>,
    stage: Stage,
    work: Option<Work>,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Stage {
    /// Nothing newer is known, or the user put it off.
    #[default]
    None,
    Found(Release),
    /// Downloading, this many percent so far.
    Installing(Release, u8),
    /// The files are in place and a new dock starts.
    Changing(Release),
    Failed(Release, String),
}

/// What a thread of its own does.
struct Work {
    answers: Receiver<Answer>,
    cancel: Arc<AtomicBool>,
}

enum Answer {
    Checked(update::Result<Option<Release>>),
    Progress(u8),
    Installed(update::Result<()>),
}

impl Updates {
    pub(super) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            stage: Stage::None,
            work: None,
        }
    }

    fn start(&mut self, waker: Waker, work: impl FnOnce(&Reply, &AtomicBool) + Send + 'static) {
        let (answers, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let reply = Reply { answers, waker };
        let cancelled = Arc::clone(&cancel);
        let started = thread::Builder::new()
            .name("update".into())
            .spawn(move || work(&reply, &cancelled));
        self.work = started.ok().map(|_| Work {
            answers: receiver,
            cancel,
        });
    }

    fn cancel(&mut self) {
        if let Some(work) = self.work.take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }
}

struct Reply {
    answers: Sender<Answer>,
    waker: Waker,
}

impl Reply {
    fn send(&self, answer: Answer) {
        // Nobody listens any more when the user cancelled.
        if self.answers.send(answer).is_ok() {
            self.waker.wake();
        }
    }
}

impl Dock {
    /// Looks for a newer version in a while, if the user wants that.
    pub(super) fn watch_updates(&mut self, window: WindowRef) {
        if self.settings.check_updates {
            window.set_timer(UPDATE_TIMER, FIRST_CHECK);
        }
    }

    pub(super) fn update_timer_due(&mut self, window: WindowRef) {
        window.set_timer(UPDATE_TIMER, CHECK_EVERY);
        if let Stage::Changing(release) = &self.updates.stage {
            let release = release.clone();
            // Still here: the new dock did not take over, and the supervisor went back.
            self.log
                .error(format_args!("{} did not start", release.version));
            self.settings.skip_update = Some(release.version.to_string());
            self.save_settings();
            let failed = Stage::Failed(release, "The new version did not start".into());
            self.set_update(window, failed);
        } else if self.settings.check_updates && self.updates.work.is_none() {
            self.updates.start(window.waker(), |reply, cancel| {
                reply.send(Answer::Checked(update::check(cancel)));
            });
        }
    }

    pub(super) fn poll_updates(&mut self, window: WindowRef) {
        while let Some(answer) = self
            .updates
            .work
            .as_ref()
            .and_then(|work| work.answers.try_recv().ok())
        {
            match answer {
                Answer::Progress(percent) => {
                    if let Stage::Installing(_, shown) = &mut self.updates.stage {
                        *shown = percent;
                        self.refresh_tip(window);
                    }
                }
                Answer::Checked(found) => {
                    self.updates.work = None;
                    self.update_checked(window, found);
                }
                Answer::Installed(result) => {
                    self.updates.work = None;
                    self.update_installed(window, result);
                }
            }
        }
    }

    fn update_checked(&mut self, window: WindowRef, found: update::Result<Option<Release>>) {
        if !self.settings.check_updates {
            // Turned off while it was asking.
            return;
        }
        match found {
            Ok(found) => {
                let skipped = self.settings.skip_update.as_deref();
                let offered =
                    found.filter(|release| Some(release.version.to_string().as_str()) != skipped);
                if let Some(release) = &offered {
                    self.log.info(format_args!("{} is out", release.version));
                }
                self.set_update(window, offered.map_or(Stage::None, Stage::Found));
            }
            Err(error) => {
                window.set_timer(UPDATE_TIMER, RETRY_AFTER);
                self.log_update_error("looking for a newer version", &error);
            }
        }
    }

    fn install_update(&mut self, window: WindowRef) {
        let (Stage::Found(release) | Stage::Failed(release, _)) = &self.updates.stage else {
            return;
        };
        let Some(folder) = self.updates.folder.clone() else {
            return;
        };
        let release = release.clone();
        self.log
            .info(format_args!("installing {}", release.version));
        let wanted = release.clone();
        self.updates.start(window.waker(), move |reply, cancel| {
            let progress = |percent| reply.send(Answer::Progress(percent));
            let result = update::install(&wanted, &folder, cancel, progress);
            reply.send(Answer::Installed(result));
        });
        self.set_update(window, Stage::Installing(release, 0));
    }

    fn update_installed(&mut self, window: WindowRef, result: update::Result<()>) {
        let Stage::Installing(release, _) = std::mem::take(&mut self.updates.stage) else {
            return;
        };
        let stage = match result {
            Ok(()) => {
                window.set_timer(UPDATE_TIMER, CHANGE_LIMIT);
                if changeover::begin() {
                    Stage::Changing(release)
                } else {
                    // Run without a supervisor, as tests do.
                    Stage::Failed(release, "The dock has to be started again".into())
                }
            }
            Err(error) => {
                self.log_update_error("the update", &error);
                Stage::Failed(release, error.to_string())
            }
        };
        self.set_update(window, stage);
    }

    fn log_update_error(&self, what: &str, error: &Error) {
        self.log.warn(format_args!("{what}: {error} ({error:?})"));
    }

    /// Installs a version that was found, once nobody would notice.
    pub(super) fn update_when_idle(&mut self, window: WindowRef) {
        let ready = matches!(&self.updates.stage, Stage::Found(release) if release.can_install());
        let busy = self.covered
            || self.launchpad_open
            || self.menu_is_open()
            || self.notifications_open()
            || self.is_carrying();
        if ready && self.settings.idle_updates && !busy && input::idle_time() >= IDLE {
            self.install_update(window);
        }
    }

    /// Shows the stage: the sign is there while there is something to say.
    fn set_update(&mut self, window: WindowRef, stage: Stage) {
        self.notifications.update_sign = stage != Stage::None;
        self.updates.stage = stage;
        self.relayout(window);
        self.refresh_tip(window);
    }

    /// The stage in words, for the sign's label and the head of its menu.
    pub(super) fn describe_update(&self) -> Option<String> {
        Some(match &self.updates.stage {
            Stage::None => return None,
            Stage::Found(release) => format!("Version {} is out", release.version),
            Stage::Installing(release, percent) => {
                format!("Downloading {}: {percent}%", release.version)
            }
            Stage::Changing(release) => format!("Starting {}", release.version),
            Stage::Failed(release, why) => format!("{}: {why}", release.version),
        })
    }

    pub(super) fn update_menu(&mut self, window: WindowRef) {
        let Some(about) = self.describe_update() else {
            return;
        };
        let row = |step, label: &str| Row::new(Command::Update(step), label);
        let mut rows = vec![Row::note(about)];
        match &self.updates.stage {
            Stage::Found(release) | Stage::Failed(release, _) => {
                let failed = matches!(self.updates.stage, Stage::Failed(..));
                if release.can_install() {
                    let label = if failed { "Try again" } else { "Update now" };
                    rows.push(row(UpdateStep::Install, label));
                    rows.push(row(UpdateStep::ShowPage, "What's new"));
                } else {
                    rows.push(row(UpdateStep::ShowPage, "Open the download page"));
                }
                rows.push(Row {
                    separated: true,
                    ..row(UpdateStep::Later, "Later")
                });
                rows.push(row(UpdateStep::Skip, "Skip this version"));
            }
            Stage::Installing(..) => rows.push(row(UpdateStep::Cancel, "Cancel")),
            Stage::None | Stage::Changing(_) => {}
        }
        self.open_part_menu(window, Part::Update, rows);
    }

    pub(super) fn step_update(&mut self, window: WindowRef, step: UpdateStep) {
        match step {
            UpdateStep::Install => self.install_update(window),
            UpdateStep::ShowPage => {
                if let Stage::Found(release) | Stage::Failed(release, _) = &self.updates.stage {
                    self.open_settings_page(&release.page());
                }
            }
            UpdateStep::Later => self.set_update(window, Stage::None),
            UpdateStep::Skip => {
                if let Stage::Found(release) | Stage::Failed(release, _) = &self.updates.stage {
                    self.settings.skip_update = Some(release.version.to_string());
                    self.save_settings();
                }
                self.set_update(window, Stage::None);
            }
            UpdateStep::Cancel => {
                self.updates.cancel();
                if let Stage::Installing(release, _) = std::mem::take(&mut self.updates.stage) {
                    self.set_update(window, Stage::Found(release));
                }
            }
        }
    }

    pub(super) fn toggle_update_check(&mut self, window: WindowRef) {
        self.settings.check_updates = !self.settings.check_updates;
        self.save_settings();
        if self.settings.check_updates {
            // The answer comes while the user still looks.
            self.update_timer_due(window);
        } else if !matches!(self.updates.stage, Stage::Changing(_)) {
            window.kill_timer(UPDATE_TIMER);
            if matches!(self.updates.stage, Stage::Found(_) | Stage::Failed(..)) {
                self.set_update(window, Stage::None);
            }
        }
        self.show_panel();
    }

    pub(super) fn toggle_idle_updates(&mut self) {
        self.settings.idle_updates = !self.settings.idle_updates;
        self.save_settings();
        self.show_panel();
    }
}
