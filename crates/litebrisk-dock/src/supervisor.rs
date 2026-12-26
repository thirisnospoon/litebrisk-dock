//! The supervisor (ADR 0003): starts the dock, restarts it after a crash, and gives the taskbar
//! back when it keeps crashing. It also has one dock take over from another, and goes back to the
//! program before an update when the new one fails (ADR 0014).

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::restart::{Decision, RestartPolicy};
use platform::event_loop::{self, Flow};
use platform::process::{self, Child, Job, SingleInstance, Wake};
use platform::window::{Event, Handler, Options, Window, WindowRef};
use store::{DataDir, Loaded, Log, Settings};
use update::Version;

use crate::changeover::{self, EXIT_REPLACED};
use crate::wallpaper::WallpaperOwner;
use crate::{EXIT_BY_USER, minimizing, product, taskbar};

/// How long the dock runs after this process has started before the program an update replaced
/// is deleted.
const PROVEN_AFTER: Duration = Duration::from_secs(60);

/// What this process was told. The window is a hidden top-level one, because message-only
/// windows do not hear that the session is ending.
#[derive(Default)]
struct Told {
    ending: Cell<bool>,
    /// A dock wants a successor.
    change: Cell<bool>,
}

struct Listener(Rc<Told>);

impl Handler for Listener {
    fn event(&mut self, _window: WindowRef, event: Event) {
        match event {
            Event::SessionEnding => self.0.ending.set(true),
            Event::SessionEnd { ending } => self.0.ending.set(ending),
            Event::Asked(changeover::CHANGE) => self.0.change.set(true),
            _ => {}
        }
    }
}

pub(crate) fn run() -> ExitCode {
    let (data, log) = product::open("supervisor");
    let lock = match SingleInstance::acquire(product::INSTANCE_LOCK) {
        Ok(Some(lock)) => lock,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            log.error(format_args!("{error}"));
            return ExitCode::FAILURE;
        }
    };
    let job = match Job::new() {
        Ok(job) => job,
        Err(error) => {
            log.error(format_args!("{error}"));
            return ExitCode::FAILURE;
        }
    };
    // The dock dies with this process, and it still has the taskbar to deal with.
    if let Err(error) = process::end_after_children() {
        log.warn(format_args!("{error}"));
    }
    let told = Rc::new(Told::default());
    let listener = Window::create(
        Options {
            class: product::SESSION_CLASS,
            title: product::TITLE,
            topmost: false,
            tool: true,
            no_activate: true,
            composited: false,
            click_through: false,
        },
        |_| Ok(Listener(Rc::clone(&told))),
    );
    if let Err(error) = &listener {
        // Without it a session end looks like a crash; restarts during shutdown are harmless.
        log.warn(format_args!("{error}"));
    }

    let supervisor = Supervisor {
        job,
        told,
        data,
        log,
        unproven: Cell::new(true),
        failed: Cell::new(None),
    };
    let code = supervisor.supervise();
    drop(listener);
    drop(lock);
    code
}

struct Supervisor {
    job: Job,
    told: Rc<Told>,
    data: Option<DataDir>,
    log: Log,
    /// No dock of this process has run for [`PROVEN_AFTER`] yet, nor has one been replaced.
    unproven: Cell<bool>,
    /// The version an update brought that failed, until the settings say so. Only a dock
    /// writes them while one runs.
    failed: Cell<Option<Version>>,
}

/// How a dock ended.
enum End {
    Code(u32),
    /// It left; its successor runs on.
    Replaced(Child),
    /// This process was asked to quit.
    Quit,
}

/// A dock about to take over, and when it must have.
struct Successor {
    child: Child,
    deadline: Instant,
}

impl Supervisor {
    fn supervise(&self) -> ExitCode {
        let log = &self.log;
        let started = Instant::now();
        let mut policy = RestartPolicy::standard();
        let mut successor = None;
        loop {
            let dock = match successor.take() {
                Some(child) => Ok(child),
                None => {
                    if let Some(failed) = self.failed.take() {
                        self.skip(failed);
                    }
                    self.start(&["--dock"])
                }
            };
            let code = match dock.map(|dock| self.watch(&dock)) {
                Ok(End::Code(code)) => code,
                Ok(End::Replaced(child)) => {
                    log.info(format_args!("dock replaced (pid {})", child.id()));
                    successor = Some(child);
                    continue;
                }
                Ok(End::Quit) => return ExitCode::SUCCESS,
                Err(error) => {
                    log.error(format_args!("{error}"));
                    1
                }
            };
            if code == u32::from(EXIT_BY_USER) {
                log.info(format_args!("dock exited by the user"));
                return ExitCode::SUCCESS;
            }
            if self.told.ending.get() {
                log.info(format_args!("session ending; dock exited with {code:#x}"));
                return ExitCode::SUCCESS;
            }
            log.error(format_args!("dock exited unexpectedly with {code:#x}"));
            match policy.on_failure(started.elapsed()) {
                Decision::Restart { after } => {
                    if !sleep_pumping(after) || self.told.ending.get() {
                        return ExitCode::SUCCESS;
                    }
                }
                Decision::GiveUp if self.go_back() => policy = RestartPolicy::standard(),
                Decision::GiveUp => {
                    log.error(format_args!("dock keeps failing; giving the taskbar back"));
                    self.restore_taskbar();
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    fn start(&self, args: &[&str]) -> platform::Result<Child> {
        let child = Child::spawn_self(&self.job, args)?;
        self.log
            .info(format_args!("dock started (pid {})", child.id()));
        Ok(child)
    }

    /// Waits for `dock` to end, keeping this thread's messages flowing, and has a successor
    /// take over when it asks for one.
    fn watch(&self, dock: &Child) -> End {
        let mut successor: Option<Successor> = None;
        let started = Instant::now();
        loop {
            let mut children = vec![dock];
            children.extend(successor.as_ref().map(|next| &next.child));
            let proven = self.unproven.get().then(|| started + PROVEN_AFTER);
            let deadline = successor.as_ref().map(|next| next.deadline).or(proven);
            let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
            match process::wait(&children, left) {
                Wake::ChildExited(0) => {
                    let code = dock.exit_code().unwrap_or(1);
                    return match successor {
                        Some(next) if code == u32::from(EXIT_REPLACED) => End::Replaced(next.child),
                        Some(next) => {
                            next.child.kill();
                            if code == u32::from(EXIT_BY_USER) {
                                // It may have hidden the taskbar again meanwhile.
                                self.restore_taskbar();
                            } else {
                                // It yielded and nobody came, or crashed on the way.
                                self.log
                                    .error(format_args!("the new dock did not take over"));
                                self.go_back();
                            }
                            End::Code(code)
                        }
                        None if code == u32::from(EXIT_REPLACED) => End::Code(1),
                        None => End::Code(code),
                    };
                }
                Wake::ChildExited(_) => {
                    self.log
                        .error(format_args!("the new dock ended before it took over"));
                    successor = None;
                    self.go_back();
                }
                Wake::TimedOut => match successor.take() {
                    Some(next) => {
                        self.log
                            .error(format_args!("the new dock did not take over in time"));
                        next.child.kill();
                        self.go_back();
                        // It may have yielded already, or be the one that hangs.
                        dock.kill();
                    }
                    None => {
                        self.unproven.set(false);
                        self.forget_previous();
                    }
                },
                Wake::Message => {
                    if let Flow::Quit(_) = event_loop::pump() {
                        return End::Quit;
                    }
                }
            }
            if self.told.change.take() && successor.is_none() && !self.told.ending.get() {
                self.unproven.set(false);
                match self.start(&["--dock", product::BESIDE]) {
                    Ok(child) => {
                        successor = Some(Successor {
                            child,
                            deadline: Instant::now() + changeover::LIMIT,
                        });
                    }
                    Err(error) => {
                        self.log.error(format_args!("{error}"));
                        self.go_back();
                    }
                }
            }
        }
    }

    fn restore_taskbar(&self) {
        platform::flyout::give_back();
        platform::opening::give_back();
        platform::taskband::give_back();
        if let Some(data) = &self.data {
            minimizing::restore(&data.animation_journal(), &self.log);
            WallpaperOwner::new(data).give_back(&self.log);
            taskbar::restore(&data.journal(), &self.log);
        }
    }

    /// Puts the program from before the last update back. `false` when there is no such program.
    fn go_back(&self) -> bool {
        let back = process::this_executable()
            .map_err(|error| error.to_string())
            .and_then(|exe| update::go_back(&exe).map_err(|error| error.to_string()));
        match back {
            Ok(true) => {}
            Ok(false) => return false,
            Err(error) => {
                self.log
                    .error(format_args!("the program before the update: {error}"));
                return false;
            }
        }
        match update::restore_version() {
            Some(failed) => {
                self.log
                    .error(format_args!("{failed} fails; the version before is back"));
                self.failed.set(Some(failed));
            }
            None => self.log.error(format_args!("the version before is back")),
        }
        true
    }

    fn skip(&self, version: Version) {
        let Some(path) = self.data.as_ref().map(DataDir::settings_path) else {
            return;
        };
        let saved = match Settings::load(&path) {
            Ok(Loaded::Present(mut settings)) => {
                settings.skip_update = Some(version.to_string());
                settings.save(&path)
            }
            // Nothing was chosen, checking for updates included.
            Ok(_) => return,
            Err(error) => Err(error),
        };
        if let Err(error) = saved {
            self.log.warn(format_args!("{error}"));
        }
    }

    /// The program an update replaced is not needed once this one, the new one, has run.
    fn forget_previous(&self) {
        match process::this_executable() {
            Ok(exe) => update::forget(&exe),
            Err(error) => self.log.warn(format_args!("{error}")),
        }
    }
}

/// Sleeps for `duration` while handling messages. False if this process was asked to quit.
fn sleep_pumping(duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        if process::wait(&[], Some(left)) == Wake::Message && event_loop::pump() != Flow::Continue {
            return false;
        }
    }
}
