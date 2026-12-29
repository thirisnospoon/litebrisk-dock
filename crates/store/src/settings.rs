//! `settings.json`: what the user chose.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, Loaded, Result, fs};

pub(crate) const FILE: &str = "settings.json";

/// Settings are a short list and a few options; a megabyte is far past any real file.
const LIMIT: u64 = 1024 * 1024;

/// The most pins kept; more than fit on any screen.
pub const MAX_PINS: usize = 128;

/// Icon sizes the user may choose, in DIPs. Below 32 an icon is hard to hit; above 96 the
/// dock with magnification takes a fifth of a 1080p screen.
pub const ICON_SIZES: RangeInclusive<u32> = 32..=96;
pub const DEFAULT_ICON_SIZE: u32 = 48;

/// How large the icon under the pointer grows, in percent of its resting size. Below 120 the
/// growth is hard to see; above 250 an icon covers its neighbours.
pub const MAGNIFIED_SIZES: RangeInclusive<u32> = 120..=250;
pub const DEFAULT_MAGNIFIED_SIZE: u32 = 170;

/// Space between the dock and the bottom of the screen, in DIPs.
pub const BOTTOM_MARGINS: RangeInclusive<u32> = 0..=24;
pub const DEFAULT_BOTTOM_MARGIN: u32 = 6;

/// The most tray icons kept shown; more than fit next to the clock.
pub const MAX_TRAY_SHOWN: usize = 64;
/// Tray icon names are a GUID or a program path and a number; longer ones are not names.
const MAX_TRAY_NAME: usize = 1024;

/// The most monitors with settings of their own that are kept.
pub const MAX_MONITORS: usize = 32;
/// Monitor ids are device paths of about a hundred characters; longer keys are not ids.
const MAX_MONITOR_ID: usize = 512;

/// The most apps whose places are kept, as many as pins.
pub const MAX_PLACES: usize = 128;
/// An AppUserModelID has 128 characters at most, and a path rarely more than a few hundred.
const MAX_APP_NAME: usize = 1024;

/// The longest name of a town kept.
const MAX_TOWN: usize = 200;

/// Longer than any version.
const MAX_VERSION: usize = 64;

/// A pinned item: a shell parsing name, such as a path to a shortcut or
/// `shell:AppsFolder\<AppUserModelID>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Pin(pub String);

/// Where the weather is shown for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Town {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// Where an app that is not pinned goes when it runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// How many of the pins it is shown after.
    pub after: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MinimizeAnimation {
    /// Shrunk in its own proportions.
    #[default]
    Shrink,
    /// Poured into the icon along a curve.
    Genie,
    /// Windows' own animation, towards the place of the hidden taskbar.
    Off,
}

impl MinimizeAnimation {
    pub const ALL: [Self; 3] = [Self::Shrink, Self::Genie, Self::Off];
}

/// What the living wallpaper shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Landscape {
    #[default]
    Mountains,
    Volcano,
    Coast,
    Canyon,
    Forest,
    Pillars,
    Fjord,
    Glacier,
    Basalt,
}

impl Landscape {
    pub const ALL: [Self; 9] = [
        Self::Mountains,
        Self::Volcano,
        Self::Coast,
        Self::Canyon,
        Self::Forest,
        Self::Pillars,
        Self::Fjord,
        Self::Glacier,
        Self::Basalt,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub pins: Vec<Pin>,
    /// The apps that are not pinned, as the user last arranged them, in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
    /// The edge of an icon at rest, in DIPs, within [`ICON_SIZES`]. The dock may shrink icons
    /// below it to fit a narrow screen.
    pub icon_size: u32,
    /// Whether icons grow under the pointer. Off, the row stays still.
    pub magnification: bool,
    /// How large the icon under the pointer grows, in percent, within [`MAGNIFIED_SIZES`].
    pub magnified_size: u32,
    /// Space below the dock, in DIPs, within [`BOTTOM_MARGINS`].
    pub bottom_margin: u32,
    /// Whether the other monitors have a dock too, of the same programs.
    pub every_monitor: bool,
    /// Whether the recycle bin is at the end of the dock.
    pub recycle_bin: bool,
    /// Whether the charge is shown in percent next to the battery.
    pub battery_percent: bool,
    /// Whether the Windows key pressed alone opens the launchpad instead of the Start menu.
    pub windows_key: bool,
    /// Whether the dock shows its own switcher for Alt+Tab instead of Windows'.
    pub alt_tab: bool,
    /// Whether Win+1 to 9 and Win+T are for the dock instead of the hidden taskbar.
    pub dock_keys: bool,
    /// Whether the dock shows its own panel of keyboard layouts for Win+Space and Alt+Shift
    /// instead of Windows'.
    pub layout_panel: bool,
    /// Whether the volume keys show the dock's own panel instead of Windows'.
    pub volume_panel: bool,
    /// How windows go into their icons as they are minimized.
    pub minimize_animation: MinimizeAnimation,
    /// Whether a window that comes to the front does so softly.
    pub switch_animation: bool,
    /// Whether new notifications show as cards of the dock's.
    pub notice_cards: bool,
    /// Whether Space shows the file selected in Explorer.
    pub quick_look: bool,
    /// Whether the area next to the clock shows how busy the PC is.
    pub load_icon: bool,
    /// Whether windows go back to where they were when a monitor is connected again.
    pub window_places: bool,
    /// Whether the menus Windows draws for other programs get round corners and open softly.
    pub soft_menus: bool,
    /// Whether a card shows each Bluetooth device that connects.
    pub bluetooth_card: bool,
    /// Whether the wallpaper is a landscape in the light of the hour.
    pub living_wallpaper: bool,
    pub landscape: Landscape,
    /// Whether the weather in it is that of the town in `weather`, asked for once an hour.
    pub landscape_weather: bool,
    /// Whether the dock looks for a newer version once a day.
    pub check_updates: bool,
    /// Whether it installs one by itself while nobody uses the PC.
    pub idle_updates: bool,
    /// The town whose weather the calendar shows; while there is none, nothing is asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<Town>,
    /// The version not to offer: the user skipped it, or it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_update: Option<String>,
    /// The monitor the dock is on, by its id; the primary monitor when unset or when that
    /// monitor is not connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// Settings for one monitor that differ from the ones above, by monitor id. They apply
    /// while the dock is on that monitor.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub monitors: BTreeMap<String, MonitorSettings>,
    /// Tray icons shown next to the clock, in order, by `platform::tray::TrayIcon::
    /// lasting_name`. Every other icon is under the arrow, as on the taskbar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tray_shown: Vec<String>,
}

/// What one monitor changes; anything unset comes from the general settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnification: Option<bool>,
}

/// How the dock looks on one monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub icon_size: u32,
    pub magnification: bool,
    pub magnified_size: u32,
    pub bottom_margin: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            places: Vec::new(),
            icon_size: DEFAULT_ICON_SIZE,
            magnification: true,
            magnified_size: DEFAULT_MAGNIFIED_SIZE,
            bottom_margin: DEFAULT_BOTTOM_MARGIN,
            every_monitor: true,
            recycle_bin: true,
            battery_percent: true,
            windows_key: true,
            alt_tab: false,
            dock_keys: false,
            layout_panel: false,
            volume_panel: false,
            minimize_animation: MinimizeAnimation::Shrink,
            switch_animation: true,
            notice_cards: false,
            quick_look: false,
            load_icon: false,
            window_places: false,
            soft_menus: false,
            bluetooth_card: false,
            living_wallpaper: false,
            landscape: Landscape::Mountains,
            landscape_weather: false,
            check_updates: false,
            idle_updates: false,
            weather: None,
            skip_update: None,
            monitor: None,
            monitors: BTreeMap::new(),
            tray_shown: Vec::new(),
        }
    }
}

impl Settings {
    /// How the dock looks on monitor `id`: that monitor's settings over the general ones.
    #[must_use]
    pub fn look(&self, id: &str) -> Look {
        let own = self.own(id);
        Look {
            icon_size: own.and_then(|own| own.icon_size).unwrap_or(self.icon_size),
            magnification: own
                .and_then(|own| own.magnification)
                .unwrap_or(self.magnification),
            magnified_size: self.magnified_size,
            bottom_margin: self.bottom_margin,
        }
    }

    /// Sets the icon size on monitor `id`: in that monitor's own settings when it has its
    /// own size, else in the general ones, so the change shows where it was made.
    pub fn set_icon_size(&mut self, id: &str, size: u32) {
        let size = clamp_icon_size(size);
        match self.own_mut(id).and_then(|own| own.icon_size.as_mut()) {
            Some(own) => *own = size,
            None => self.icon_size = size,
        }
    }

    /// Turns magnification on or off on monitor `id`, likewise.
    pub fn set_magnification(&mut self, id: &str, on: bool) {
        match self.own_mut(id).and_then(|own| own.magnification.as_mut()) {
            Some(own) => *own = on,
            None => self.magnification = on,
        }
    }

    pub fn set_magnified_size(&mut self, size: u32) {
        self.magnified_size = clamp(size, &MAGNIFIED_SIZES);
    }

    pub fn set_bottom_margin(&mut self, margin: u32) {
        self.bottom_margin = clamp(margin, &BOTTOM_MARGINS);
    }

    fn own(&self, id: &str) -> Option<&MonitorSettings> {
        self.monitors
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(id))
            .map(|(_, own)| own)
    }

    fn own_mut(&mut self, id: &str) -> Option<&mut MonitorSettings> {
        self.monitors
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(id))
            .map(|(_, own)| own)
    }

    /// Reads the settings. Pins past [`MAX_PINS`], empty ones and duplicates are dropped; an
    /// icon size, magnified size or bottom margin out of range is brought to the nearest end
    /// of it; monitor entries past
    /// [`MAX_MONITORS`] and ones without a usable id are dropped.
    pub fn load(path: &Path) -> Result<Loaded<Self>> {
        Ok(match fs::read_bounded(path, LIMIT, FILE)? {
            None => Loaded::Missing,
            Some(None) => Loaded::Corrupt,
            Some(Some(bytes)) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(mut settings) => {
                    settings.normalize();
                    Loaded::Present(settings)
                }
                Err(_) => Loaded::Corrupt,
            },
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)
            .map_err(|source| Error::Encode { file: FILE, source })?;
        bytes.push(b'\n');
        fs::write_atomic(path, &bytes, FILE)
    }

    fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.pins
            .retain(|pin| !pin.0.trim().is_empty() && seen.insert(pin.0.to_lowercase()));
        self.pins.truncate(MAX_PINS);
        self.places.retain(|place| {
            let names = [&place.app_id, &place.exe];
            names.iter().any(|name| name.is_some())
                && names
                    .iter()
                    .all(|name| name.as_ref().is_none_or(|name| name.len() <= MAX_APP_NAME))
        });
        self.places.truncate(MAX_PLACES);
        self.weather = self.weather.take().filter(|town| {
            !town.name.trim().is_empty()
                && town.name.len() <= MAX_TOWN
                && town.latitude.abs() <= 90.0
                && town.longitude.abs() <= 180.0
        });
        self.icon_size = clamp_icon_size(self.icon_size);
        self.magnified_size = clamp(self.magnified_size, &MAGNIFIED_SIZES);
        self.bottom_margin = clamp(self.bottom_margin, &BOTTOM_MARGINS);
        if self.monitor.as_ref().is_some_and(|id| !usable_id(id)) {
            self.monitor = None;
        }
        self.monitors.retain(|id, _| usable_id(id));
        while self.monitors.len() > MAX_MONITORS {
            self.monitors.pop_last();
        }
        for own in self.monitors.values_mut() {
            own.icon_size = own.icon_size.map(clamp_icon_size);
        }
        if self
            .skip_update
            .as_ref()
            .is_some_and(|version| version.len() > MAX_VERSION)
        {
            self.skip_update = None;
        }
        let mut shown = std::collections::HashSet::new();
        self.tray_shown.retain(|name| {
            !name.trim().is_empty() && name.len() <= MAX_TRAY_NAME && shown.insert(name.clone())
        });
        self.tray_shown.truncate(MAX_TRAY_SHOWN);
    }
}

fn clamp_icon_size(size: u32) -> u32 {
    clamp(size, &ICON_SIZES)
}

fn clamp(value: u32, range: &RangeInclusive<u32>) -> u32 {
    value.clamp(*range.start(), *range.end())
}

fn usable_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_MONITOR_ID
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::TempDir;

    #[test]
    fn shown_tray_icons_are_bounded_and_unique() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let mut names: Vec<String> = (0..MAX_TRAY_SHOWN + 5)
            .map(|i| format!("{{{i}}}"))
            .collect();
        names.insert(1, "{0}".into());
        names.insert(2, " ".into());
        names.insert(3, "x".repeat(MAX_TRAY_NAME + 1));
        let text = serde_json::json!({ "tray_shown": names }).to_string();
        std::fs::write(&path, text).unwrap();
        let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
            panic!("settings did not load");
        };
        assert_eq!(settings.tray_shown.len(), MAX_TRAY_SHOWN);
        assert_eq!(settings.tray_shown[..2], ["{0}", "{1}"]);
    }

    #[test]
    fn round_trips() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let settings = Settings {
            pins: vec![
                Pin(r"C:\a.lnk".into()),
                Pin(r"shell:AppsFolder\X!App".into()),
            ],
            places: vec![Place {
                app_id: Some("chrome".into()),
                exe: None,
                after: 1,
            }],
            icon_size: 64,
            magnification: false,
            magnified_size: 200,
            bottom_margin: 0,
            every_monitor: false,
            recycle_bin: false,
            battery_percent: false,
            windows_key: false,
            alt_tab: true,
            dock_keys: true,
            layout_panel: true,
            volume_panel: true,
            minimize_animation: MinimizeAnimation::Genie,
            switch_animation: false,
            notice_cards: true,
            quick_look: true,
            load_icon: true,
            window_places: true,
            soft_menus: true,
            bluetooth_card: true,
            living_wallpaper: true,
            landscape: Landscape::Coast,
            landscape_weather: true,
            check_updates: true,
            idle_updates: true,
            weather: Some(Town {
                name: "Berlin".into(),
                latitude: 52.52,
                longitude: 13.41,
            }),
            skip_update: Some("0.2.0".into()),
            monitor: Some(r"\\?\DISPLAY#A".into()),
            monitors: BTreeMap::from([(
                r"\\?\DISPLAY#B".into(),
                MonitorSettings {
                    icon_size: Some(40),
                    magnification: None,
                },
            )]),
            tray_shown: vec!["{0000000000000000000000000000feed}".into()],
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Loaded::Present(settings));
    }

    #[test]
    fn missing_fields_take_defaults_and_unknown_ones_are_ignored() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, br#"{"later_option": true}"#).unwrap();
        assert_eq!(
            Settings::load(&path).unwrap(),
            Loaded::Present(Settings::default())
        );
    }

    #[test]
    fn places_are_bounded_and_name_an_app() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let mut places = vec![
            serde_json::json!({ "after": 3 }),
            serde_json::json!({ "exe": "x".repeat(MAX_APP_NAME + 1) }),
        ];
        places.extend((0..MAX_PLACES + 5).map(|i| serde_json::json!({ "app_id": i.to_string() })));
        let text = serde_json::json!({ "places": places }).to_string();
        std::fs::write(&path, text).unwrap();
        let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
            panic!("settings did not load");
        };
        assert_eq!(settings.places.len(), MAX_PLACES);
        assert_eq!(settings.places[0].app_id.as_deref(), Some("0"));
    }

    #[test]
    fn empty_and_duplicate_pins_are_dropped() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(
            &path,
            br#"{"pins": ["C:\\A.lnk", " ", "c:\\a.lnk", "C:\\b.lnk"]}"#,
        )
        .unwrap();
        let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(
            settings.pins,
            vec![Pin(r"C:\A.lnk".into()), Pin(r"C:\b.lnk".into())]
        );
    }

    #[test]
    fn the_pin_count_is_capped() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let pins: Vec<String> = (0..MAX_PINS + 10).map(|i| format!("C:\\{i}.lnk")).collect();
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({ "pins": pins })).unwrap(),
        )
        .unwrap();
        let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(settings.pins.len(), MAX_PINS);
    }

    #[test]
    fn an_icon_size_out_of_range_is_brought_into_it() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        for (written, read) in [(0, 32), (31, 32), (40, 40), (97, 96), (100_000, 96)] {
            std::fs::write(&path, format!(r#"{{"icon_size": {written}}}"#)).unwrap();
            let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
                panic!("expected settings");
            };
            assert_eq!(settings.icon_size, read, "written {written}");
        }
    }

    #[test]
    fn a_negative_icon_size_makes_the_file_corrupt() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, br#"{"icon_size": -5}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Loaded::Corrupt);
    }

    #[test]
    fn a_monitor_takes_what_it_sets_and_the_rest_from_the_general_settings() {
        let settings = Settings {
            icon_size: 48,
            magnification: true,
            monitors: BTreeMap::from([
                (
                    "laptop".into(),
                    MonitorSettings {
                        icon_size: Some(36),
                        magnification: None,
                    },
                ),
                (
                    "Big".into(),
                    MonitorSettings {
                        icon_size: None,
                        magnification: Some(false),
                    },
                ),
            ]),
            ..Settings::default()
        };
        let look = |icon_size, magnification| Look {
            icon_size,
            magnification,
            magnified_size: DEFAULT_MAGNIFIED_SIZE,
            bottom_margin: DEFAULT_BOTTOM_MARGIN,
        };
        assert_eq!(settings.look("laptop"), look(36, true));
        assert_eq!(settings.look("BIG"), look(48, false));
        assert_eq!(settings.look("other"), look(48, true));
    }

    #[test]
    fn a_change_goes_where_the_monitor_takes_its_value_from() {
        let mut settings = Settings {
            monitors: BTreeMap::from([(
                "laptop".into(),
                MonitorSettings {
                    icon_size: Some(36),
                    magnification: None,
                },
            )]),
            ..Settings::default()
        };
        settings.set_icon_size("LAPTOP", 40);
        settings.set_magnification("laptop", false);
        assert_eq!(settings.monitors["laptop"].icon_size, Some(40));
        assert_eq!(settings.monitors["laptop"].magnification, None);
        assert_eq!(settings.icon_size, DEFAULT_ICON_SIZE);
        assert!(!settings.magnification);
        settings.set_icon_size("other", 1000);
        assert_eq!(settings.icon_size, 96);
        assert_eq!(settings.look("laptop").icon_size, 40);
    }

    #[test]
    fn magnified_size_and_bottom_margin_are_kept_in_range() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, br#"{"magnified_size": 900, "bottom_margin": 60}"#).unwrap();
        let Loaded::Present(mut settings) = Settings::load(&path).unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(settings.magnified_size, 250);
        assert_eq!(settings.bottom_margin, 24);
        settings.set_magnified_size(10);
        settings.set_bottom_margin(3);
        assert_eq!((settings.magnified_size, settings.bottom_margin), (120, 3));
    }

    #[test]
    fn monitor_entries_are_bounded_and_checked() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        let mut monitors = serde_json::Map::new();
        for i in 0..MAX_MONITORS + 5 {
            monitors.insert(format!("m{i:03}"), serde_json::json!({ "icon_size": 500 }));
        }
        monitors.insert(" ".into(), serde_json::json!({}));
        monitors.insert("x".repeat(MAX_MONITOR_ID + 1), serde_json::json!({}));
        let json = serde_json::json!({ "monitor": "", "monitors": monitors });
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let Loaded::Present(settings) = Settings::load(&path).unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(settings.monitor, None);
        assert_eq!(settings.monitors.len(), MAX_MONITORS);
        assert!(settings.monitors.values().all(|m| m.icon_size == Some(96)));
    }

    #[test]
    fn unset_monitor_fields_are_not_written() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        Settings::default().save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("\"monitor"), "{text}");
    }

    #[test]
    fn a_broken_file_is_corrupt() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE);
        std::fs::write(&path, b"{\"pins\": [1]}").unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Loaded::Corrupt);
    }
}
