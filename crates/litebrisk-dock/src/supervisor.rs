//! The supervisor (ADR 0003): starts the dock, restarts it after a crash, and gives the taskbar
//! back when it keeps crashing.

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::restart::{Decision, RestartPolicy};
use platform::event_loop::{self, Flow};
use platform::process::{self, Child, Job, SingleInstance, Wake};
use platform::window::{Event, Handler, Options, Window, WindowRef};

use crate::{EXIT_BY_USER, product, taskbar};

/// Hears that the session is ending. A hidden top-level window, because message-only windows
/// are not told.
struct SessionWatch {
    ending: Rc<Cell<bool>>,
}

impl Handler for SessionWatch {
    fn event(&mut self, _window: WindowRef, event: Event) {
        match event {
            Event::SessionEnding => self.ending.set(true),
            Event::SessionEnd { ending } => self.ending.set(ending),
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
    let ending = Rc::new(Cell::new(false));
    let session = Window::create(
        Options {
            class: product::SESSION_CLASS,
            title: product::TITLE,
            topmost: false,
            tool: true,
            no_activate: true,
            composited: false,
        },
        |_| {
            Ok(SessionWatch {
                ending: Rc::clone(&ending),
            })
        },
    );
    if let Err(error) = &session {
        // Without it a session end looks like a crash; restarts during shutdown are harmless.
        log.warn(format_args!("{error}"));
    }

    let started = Instant::now();
    let mut policy = RestartPolicy::standard();
    loop {
        let code = match Child::spawn_self(&job, &["--dock"]) {
            Ok(child) => {
                log.info(format_args!("dock started (pid {})", child.id()));
                match wait_for_exit(&child) {
                    Some(code) => code,
                    None => return ExitCode::SUCCESS,
                }
            }
            Err(error) => {
                log.error(format_args!("{error}"));
                1
            }
        };
        if code == u32::from(EXIT_BY_USER) {
            log.info(format_args!("dock exited by the user"));
            break;
        }
        if ending.get() {
            log.info(format_args!("session ending; dock exited with {code:#x}"));
            break;
        }
        log.error(format_args!("dock exited unexpectedly with {code:#x}"));
        match policy.on_failure(started.elapsed()) {
            Decision::Restart { after } => {
                if !sleep_pumping(after) || ending.get() {
                    break;
                }
            }
            Decision::GiveUp => {
                log.error(format_args!("dock keeps failing; giving the taskbar back"));
                if let Some(data) = &data {
                    taskbar::restore(&data.journal(), &log);
                }
                drop(lock);
                return ExitCode::FAILURE;
            }
        }
    }
    drop(session);
    drop(lock);
    ExitCode::SUCCESS
}

/// Waits for the child to end, keeping this thread's messages flowing. `None` if this process
/// was asked to quit meanwhile.
fn wait_for_exit(child: &Child) -> Option<u32> {
    loop {
        match process::wait(Some(child), None) {
            Wake::ChildExited => return Some(child.exit_code().unwrap_or(1)),
            Wake::Message | Wake::TimedOut => {
                if let Flow::Quit(_) = event_loop::pump() {
                    return None;
                }
            }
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
        if process::wait(None, Some(left)) == Wake::Message && event_loop::pump() != Flow::Continue
        {
            return false;
        }
    }
}
