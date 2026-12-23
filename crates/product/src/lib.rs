//! The product's names: the only place they appear in code, so a rename touches nothing else.

/// As shown in Windows: Installed apps, shortcuts, the install folder.
pub const NAME: &str = "Litebrisk Dock";
pub const PUBLISHER: &str = "Litebrisk";
/// The app's executable.
pub const EXE: &str = "litebrisk-dock.exe";
/// Where the source, releases and issues are.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// The data folder under the user's profile.
pub const DATA_FOLDER: &str = NAME;
/// Overrides the data folder, for tests and experiments.
pub const DATA_VARIABLE: &str = "LITEBRISK_DOCK_DATA";
/// The single-instance lock, in the session's namespace.
pub const INSTANCE_LOCK: &str = NAME;
/// The task that starts the dock at sign-in.
pub const AUTOSTART_TASK: &str = NAME;
/// The argument that puts the taskbar back and exits.
pub const RESTORE_TASKBAR: &str = "--restore-taskbar";
/// Window classes, one per kind of window.
pub const DOCK_CLASS: &str = "LitebriskDock";
pub const LAUNCHPAD_CLASS: &str = "LitebriskDockPrograms";
pub const SESSION_CLASS: &str = "LitebriskDockSession";
pub const TITLE: &str = NAME;
pub const LAUNCHPAD_TITLE: &str = "Programs";
