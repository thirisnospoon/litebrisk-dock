//! Litebrisk Dock: one executable, its role chosen by the command line (ADR 0003).

#![windows_subsystem = "windows"]

mod changeover;
mod dock;
mod minimizing;
mod product;
mod supervisor;
mod taskbar;
mod wallpaper;

use std::process::ExitCode;

/// The exit code that means "the user chose Exit and the taskbar is back".
const EXIT_BY_USER: u8 = 0;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => supervisor::run(),
        ["--dock"] => dock::run(false),
        ["--dock", product::BESIDE] => dock::run(true),
        [dock::ICONS] => dock::run_icons(),
        [dock::WALLPAPER] => dock::run_wallpaper(),
        [dock::LOOK] => dock::run_look(),
        [product::RESTORE_TASKBAR] => taskbar::run_restore(),
        // A GUI program has no console to print usage to; the exit code says it.
        _ => ExitCode::from(2),
    }
}
