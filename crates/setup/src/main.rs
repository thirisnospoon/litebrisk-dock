//! The setup: with a release at its end it installs or updates the dock for the current user.
//! The same executable without the release, in the install folder as `uninstall.exe`, removes
//! it (ADR 0008).
//!
//! `--beside` replaces the files of the installed dock while it runs, without asking (ADR 0014).
//! `--silent` does either without asking: an install leaves the start at sign-in as it is, an
//! uninstall keeps the settings.

#![windows_subsystem = "windows"]

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use platform::dialog::{self, Dialog};
use platform::shell::Apartment;
use product::{BESIDE, EXE, NAME};
use setup::payload::{self, Payload};
use setup::{Error, UNINSTALLER};

const SILENT: &str = "--silent";
/// The start of the name of the uninstaller's temporary copies.
const TEMPORARY: &str = "litebrisk-dock-uninstall-";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == [BESIDE] {
        return match replace() {
            Ok(()) => ExitCode::SUCCESS,
            // The dock that started it says so.
            Err(_) => ExitCode::FAILURE,
        };
    }
    let silent = match args.as_slice() {
        [] => false,
        [flag] if flag == SILENT => true,
        // A GUI program has no console to print usage to; the exit code says it.
        _ => return ExitCode::from(2),
    };
    match run(silent) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !silent {
                tell("Setup could not finish", &error.to_string());
            }
            ExitCode::FAILURE
        }
    }
}

fn run(silent: bool) -> setup::Result<()> {
    let _apartment = Apartment::enter()?;
    let exe = platform::process::this_executable()?;
    delete_temporary_copies(&exe);
    match payload::find(&exe).map_err(|error| Error::Payload(error.to_string()))? {
        Some(payload) => install(&exe, &payload, silent),
        None => uninstall(&exe, silent),
    }
}

fn replace() -> setup::Result<()> {
    let exe = platform::process::this_executable()?;
    let payload = payload::find(&exe)
        .map_err(|error| Error::Payload(error.to_string()))?
        .ok_or_else(|| Error::Payload("it carries no files".into()))?;
    let dir = setup::installed().ok_or(Error::NoFolder)?;
    setup::replace(&exe, &payload, &dir)
}

fn install(exe: &Path, payload: &Payload, silent: bool) -> setup::Result<()> {
    let present = setup::installed();
    let update = present.is_some();
    let dir = present.map_or_else(setup::default_dir, Ok)?;
    if silent {
        let was_running = setup::install(exe, payload, &dir, None)?;
        if was_running {
            start(&dir)?;
        }
        return Ok(());
    }

    let version = env!("CARGO_PKG_VERSION");
    let answer = dialog::ask(&Dialog {
        title: &format!("{NAME} Setup"),
        heading: &if update {
            format!("Update {NAME} to {version}")
        } else {
            format!("Install {NAME} {version}")
        },
        text: &format!(
            "The dock takes the place of the Windows taskbar while it runs. Exit in its \
             right-click menu brings the taskbar back.\n\n\
             Folder: {}\n\
             Size: {:.1} MB. For your user only, no administrator rights needed.",
            dir.display(),
            (payload.size() + payload.head) as f64 / 1e6,
        ),
        buttons: &[if update { "Update" } else { "Install" }, "Cancel"],
        check: Some(("Start when I sign in", setup::starts_at_sign_in(&dir))),
    })?;
    if answer.button != Some(0) {
        return Ok(());
    }
    // The dock itself is the sign that it worked.
    try_until_done(|| setup::install(exe, payload, &dir, Some(answer.checked)).map(drop))
        .and_then(|done| if done { start(&dir) } else { Ok(()) })
}

fn uninstall(exe: &Path, silent: bool) -> setup::Result<()> {
    let Some(dir) = setup::installed() else {
        if !silent {
            tell(
                &format!("{NAME} is not installed"),
                "There is nothing to remove.",
            );
        }
        return Ok(());
    };
    // Windows does not delete a program that runs, so the uninstaller hands over to a copy.
    if *exe == dir.join(UNINSTALLER) {
        return hand_over(exe, silent);
    }
    let data = setup::data_dir();
    let mut delete_data = false;
    if !silent {
        let kept = data.as_ref().map(|data| {
            format!(
                " Your settings stay in {} unless you delete them too.",
                data.display()
            )
        });
        let answer = dialog::ask(&Dialog {
            title: &format!("{NAME} Setup"),
            heading: &format!("Uninstall {NAME}?"),
            text: &format!(
                "The Windows taskbar comes back as it was.{}",
                kept.unwrap_or_default()
            ),
            buttons: &["Uninstall", "Cancel"],
            check: data.is_some().then_some(("Delete my settings too", false)),
        })?;
        if answer.button != Some(0) {
            return Ok(());
        }
        delete_data = answer.checked;
    }
    let remove = || {
        setup::uninstall(&dir)?;
        match &data {
            Some(data) if delete_data => setup::delete_data(data),
            _ => Ok(()),
        }
    };
    if silent {
        return remove();
    }
    if try_until_done(remove)? {
        tell(&format!("{NAME} was removed"), "");
    }
    Ok(())
}

/// Does `step`, and offers to do it again when it fails. False when the user gave up.
fn try_until_done(step: impl Fn() -> setup::Result<()>) -> setup::Result<bool> {
    loop {
        let Err(error) = step() else {
            return Ok(true);
        };
        let answer = dialog::ask(&Dialog {
            title: &format!("{NAME} Setup"),
            heading: "Setup could not finish",
            text: &error.to_string(),
            buttons: &["Try again", "Close"],
            check: None,
        })?;
        if answer.button != Some(0) {
            return Ok(false);
        }
    }
}

fn tell(heading: &str, text: &str) {
    // Without a dialog there is no other way to say it.
    let _ = dialog::ask(&Dialog {
        title: &format!("{NAME} Setup"),
        heading,
        text,
        buttons: &["Close"],
        check: None,
    });
}

/// Starts the installed dock.
fn start(dir: &Path) -> setup::Result<()> {
    let exe = dir.join(EXE);
    Command::new(&exe)
        .current_dir(dir)
        .spawn()
        .map(drop)
        .map_err(|source| Error::Start { path: exe, source })
}

/// Continues in a copy of this program in the temporary folder.
fn hand_over(exe: &Path, silent: bool) -> setup::Result<()> {
    let copy = temporary(std::process::id());
    let started = std::fs::copy(exe, &copy).and_then(|_| {
        Command::new(&copy)
            .current_dir(std::env::temp_dir())
            .args(silent.then_some(SILENT))
            .spawn()
    });
    // This program ends at once: the copy cannot delete it before that.
    started
        .map(drop)
        .map_err(|source| Error::Start { path: copy, source })
}

fn temporary(id: u32) -> PathBuf {
    std::env::temp_dir().join(format!("{TEMPORARY}{id}.exe"))
}

/// Deletes the copies earlier uninstalls left. Having Windows delete one at the next restart
/// needs administrator rights, so the next setup does it. One that runs cannot be deleted.
fn delete_temporary_copies(own: &Path) {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(TEMPORARY) && name.ends_with(".exe"));
        if ours && path != own {
            let _ = std::fs::remove_file(path);
        }
    }
}
