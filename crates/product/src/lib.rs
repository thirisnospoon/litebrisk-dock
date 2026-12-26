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
/// Held by a setup while it replaces files.
pub const SETUP_LOCK: &str = "Litebrisk Dock Setup";
pub const LOOK_LOCK: &str = "Litebrisk Dock Quick Look";
/// The task that starts the dock at sign-in.
pub const AUTOSTART_TASK: &str = NAME;
/// The argument that puts the taskbar back and exits.
pub const RESTORE_TASKBAR: &str = "--restore-taskbar";
/// The argument of the setup that installs next to a running dock, and of the dock that takes
/// over from it.
pub const BESIDE: &str = "--beside";
/// The names an update gives the programs it replaced, after the executable's.
pub const OLD: &str = "old";
pub const OLDER: &str = "older";
/// Values in the entry in Windows' list of installed apps.
pub const VERSION: &str = "DisplayVersion";
pub const PREVIOUS_VERSION: &str = "PreviousVersion";
/// Window classes, one per kind of window.
pub const DOCK_CLASS: &str = "LitebriskDock";
/// The docks on the other monitors, which nothing looks for from outside.
pub const SIDE_CLASS: &str = "LitebriskDockSide";
pub const LAUNCHPAD_CLASS: &str = "LitebriskDockPrograms";
pub const SWITCHER_CLASS: &str = "LitebriskDockSwitcher";
pub const LAYOUTS_CLASS: &str = "LitebriskDockLayouts";
pub const LEVEL_CLASS: &str = "LitebriskDockLevel";
pub const DAY_CLASS: &str = "LitebriskDockDay";
pub const GENIE_CLASS: &str = "LitebriskDockGenie";
pub const ARRIVAL_CLASS: &str = "LitebriskDockArrival";
pub const BANNER_CLASS: &str = "LitebriskDockNotice";
pub const LOOK_CLASS: &str = "LitebriskDockLook";
pub const MENUS_CLASS: &str = "LitebriskDockMenus";
pub const SESSION_CLASS: &str = "LitebriskDockSession";
pub const TITLE: &str = NAME;
pub const LAUNCHPAD_TITLE: &str = "Programs";
pub const SWITCHER_TITLE: &str = "Open windows";
pub const LAYOUTS_TITLE: &str = "Keyboard layouts";
pub const DAY_TITLE: &str = "Calendar";
pub const LOOK_TITLE: &str = "Quick look";
/// How the names of the calendars' addresses in Credential Manager begin.
pub const CALENDARS: &str = "Litebrisk Dock/calendar/";

/// The entry in Windows' list of installed apps, under the user's registry.
#[must_use]
pub fn installed_apps_key() -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{NAME}")
}
