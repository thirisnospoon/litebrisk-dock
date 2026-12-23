//! Project tasks: `cargo xtask <task>`.

use std::path::PathBuf;
use std::process::ExitCode;

mod budget;
mod dist;
mod layers;
mod metadata;
mod notices;

/// The app crate, which is also the name of its executable.
const APP: &str = "litebrisk-dock";
/// The crate of the installer.
const SETUP: &str = "setup";

const USAGE: &str = "usage: cargo xtask <task>

tasks:
  budget [--build] [--exe PATH]   measure the release build against docs/budget.md
  dist [--key FILE]               build the release files into dist/, and sign the setup for
                                  updates
  layers                          check which crates depend on which
  notices [--check]               write THIRD-PARTY-NOTICES.txt, or check it is current
  update-key FILE                 make the key that signs updates, outside the repository";

#[derive(Debug)]
enum Failure {
    /// The task was called wrongly.
    Usage(String),
    /// The task ran and found the project breaks a rule.
    Check(String),
    /// The task could not run.
    Broken(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("budget") => budget::run(&args[1..]),
        Some("dist") => dist::run(&args[1..]),
        Some("layers") => layers::run(&args[1..]),
        Some("notices") => notices::run(&args[1..]),
        Some("update-key") => dist::make_key(&args[1..]),
        Some(other) => Err(Failure::Usage(format!("unknown task `{other}`"))),
        None => Err(Failure::Usage("no task given".into())),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage(message)) => {
            eprintln!("{message}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Check(message) | Failure::Broken(message)) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// The workspace root: xtask lives one level below it.
fn root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().map_or(manifest.clone(), PathBuf::from)
}
