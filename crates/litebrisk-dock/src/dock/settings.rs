//! What the dock shows and how: `settings.json`.

use std::path::Path;

use store::{Loaded, Log, Pin, Settings};

/// File Explorer, shown when nothing else is pinned.
const EXPLORER: &str = r"shell:AppsFolder\Microsoft.Windows.Explorer";

/// The settings from `settings.json`. On first run the taskbar's pins are imported and
/// saved; an unreadable file is left untouched for the user, and this run uses the defaults
/// with the taskbar's pins.
pub(crate) fn load(path: &Path, log: &Log) -> Settings {
    match Settings::load(path) {
        Ok(Loaded::Present(settings)) => settings,
        Ok(Loaded::Missing) => {
            let settings = defaults(log);
            if let Err(error) = settings.save(path) {
                log.warn(format_args!("{error}"));
            }
            settings
        }
        Ok(Loaded::Corrupt) => {
            log.warn(format_args!(
                "settings unreadable; using the defaults and the taskbar's pins for now"
            ));
            defaults(log)
        }
        Err(error) => {
            log.warn(format_args!(
                "{error}; using the defaults and the taskbar's pins for now"
            ));
            defaults(log)
        }
    }
}

/// The default settings with the taskbar's pinned shortcuts, or File Explorer alone when
/// there are none.
pub(crate) fn defaults(log: &Log) -> Settings {
    let mut pins: Vec<Pin> = match platform::shell::taskbar_pins() {
        Ok(paths) => paths
            .into_iter()
            .filter_map(|path| path.into_os_string().into_string().ok())
            .map(Pin)
            .collect(),
        Err(error) => {
            log.warn(format_args!("{error}"));
            Vec::new()
        }
    };
    pins.truncate(store::settings::MAX_PINS);
    if pins.is_empty() {
        pins.push(Pin(EXPLORER.into()));
    }
    Settings {
        pins,
        ..Settings::default()
    }
}
