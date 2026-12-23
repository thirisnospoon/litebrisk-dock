//! Stopping a dock that runs, so its files can be replaced and the taskbar is back.

use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use platform::process::SingleInstance;
use platform::window;

use crate::{Error, Result};

/// How long a dock gets to exit: it waits for Explorer to show the taskbar again.
const EXIT_WAIT: Duration = Duration::from_secs(15);
/// How often it is asked. A dock that has just been restarted has no window yet.
const ASK_EVERY: Duration = Duration::from_secs(1);
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// While it lives no dock starts in this session: it holds the lock a dock takes.
#[derive(Debug)]
pub(crate) struct Stopped {
    pub(crate) was_running: bool,
    _lock: SingleInstance,
}

/// Asks a running dock to exit, wherever it was started from, and waits until it has.
pub(crate) fn stop() -> Result<Stopped> {
    let started = Instant::now();
    let mut asked: Option<Instant> = None;
    loop {
        if let Some(lock) = SingleInstance::acquire(product::INSTANCE_LOCK)? {
            return Ok(Stopped {
                was_running: asked.is_some(),
                _lock: lock,
            });
        }
        if started.elapsed() > EXIT_WAIT {
            return Err(Error::Running);
        }
        if asked.is_none_or(|at| at.elapsed() >= ASK_EVERY) {
            window::request_close(product::DOCK_CLASS);
            asked = Some(Instant::now());
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// Has the installed dock give back a taskbar it left hidden, as after it was killed. Does
/// nothing when the taskbar is not hidden.
pub(crate) fn restore_taskbar(exe: &Path) {
    // A dock that cannot start cannot help here; the uninstall goes on without it.
    let _ = Command::new(exe).arg(product::RESTORE_TASKBAR).status();
}
