//! The battery with its power modes, the sound and the network next to the clock (ADR 0009).

use platform::network::Network;
use platform::power::{self, Battery, PowerMode, PowerWatch};
use platform::signal::Signal;
use platform::sound::Volume;
use platform::window::WindowRef;

use super::Dock;
use crate::dock::menu::{Command, Row};
use crate::dock::panel::Part;
use crate::dock::status::{self, Charge, Known};
use crate::dock::style;
use crate::dock::worker::{Job, SoundChange};

const POWER_SETTINGS: &str = "ms-settings:powersleep";
const SOUND_SETTINGS: &str = "ms-settings:sound";
const NETWORK_SETTINGS: &str = "ms-settings:network";
/// How much of the range one notch of the wheel changes the volume by, as on the taskbar.
const VOLUME_STEP: f32 = 0.02;
/// What Windows reports for one notch.
const NOTCH: f32 = 120.0;

/// What was read last, and what tells when to read again.
#[derive(Debug, Default)]
pub(super) struct Status {
    /// With the percent as shown, `charge`'s.
    battery: Option<Battery>,
    charge: Option<Charge>,
    sound: Known<Volume>,
    network: Known<Network>,
    /// Raised when the sound or the network may have changed; `None` until they are watched.
    signals: Option<(Signal, Signal)>,
    power_watch: Option<PowerWatch>,
}

impl Status {
    /// The glyphs on the quick settings button.
    pub(super) fn signs(&self) -> Vec<&'static str> {
        let signs: Vec<&str> = [
            status::network_sign(&self.network),
            status::sound_sign(&self.sound),
        ]
        .into_iter()
        .flatten()
        .collect();
        if signs.is_empty() {
            vec![style::QUICK_SETTINGS_GLYPH]
        } else {
            signs
        }
    }

    /// The network and the sound in words, a line each.
    pub(super) fn describe(&self) -> Vec<String> {
        [
            status::describe_network(&self.network),
            status::describe_sound(&self.sound),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The battery now and the charge to show for it. A new power source starts it anew.
    fn read_battery(&self) -> Option<(Battery, Charge)> {
        let battery = power::battery()?;
        let same_source = self
            .battery
            .is_some_and(|before| before.plugged_in == battery.plugged_in);
        let charge = match self.charge.filter(|_| same_source) {
            Some(charge) => charge.after(battery.percent),
            None => Charge::new(battery.percent),
        };
        let shown = Battery {
            percent: charge.percent,
            ..battery
        };
        Some((shown, charge))
    }

    /// The battery as shown, when there is one.
    pub(super) fn battery(&self) -> Option<Battery> {
        self.battery
    }
}

impl Dock {
    /// Reads all of it and has the window told of changes.
    pub(super) fn watch_status(&mut self, window: WindowRef) {
        match PowerWatch::new(window) {
            Ok(watch) => self.notifications.status.power_watch = Some(watch),
            Err(error) => self.log.warn(format_args!("{error}")),
        }
        self.update_battery(window);
        let sound = Signal::new(window.waker());
        let network = Signal::new(window.waker());
        if let Some(worker) = &self.worker {
            worker.submit(Job::Sound {
                signal: sound.clone(),
                change: None,
            });
            worker.submit(Job::Network {
                signal: network.clone(),
            });
        }
        self.notifications.status.signals = Some((sound, network));
    }

    pub(super) fn update_battery(&mut self, window: WindowRef) {
        let now = &mut self.notifications.status;
        let (battery, charge) = now.read_battery().unzip();
        now.charge = charge;
        let before = std::mem::replace(&mut now.battery, battery);
        let source = |battery: Option<Battery>| battery.map(|battery| battery.plugged_in);
        if source(before) != source(battery) {
            self.close_power_menu(window);
        }
        // The time left changes far more often, and nothing drawn shows it.
        let shown = |battery: Option<Battery>| {
            battery.map(|battery| (battery.percent, battery.plugged_in, battery.saver))
        };
        if shown(before) != shown(battery) {
            self.relayout(window);
            self.refresh_tip(window);
        }
    }

    /// The battery in words, read now: the time left is not kept up to date.
    pub(super) fn describe_battery(&self) -> Option<String> {
        let (battery, _) = self.notifications.status.read_battery()?;
        Some(status::describe_battery(&battery))
    }

    /// Reads again what a signal was raised for.
    pub(super) fn poll_status(&self) {
        let (Some((sound, network)), Some(worker)) =
            (&self.notifications.status.signals, &self.worker)
        else {
            return;
        };
        if sound.take() {
            worker.submit(Job::Sound {
                signal: sound.clone(),
                change: None,
            });
        }
        if network.take() {
            worker.submit(Job::Network {
                signal: network.clone(),
            });
        }
    }

    pub(super) fn sound_answered(
        &mut self,
        window: WindowRef,
        result: platform::Result<Option<Volume>>,
    ) {
        let sound = self.known(result);
        if self.notifications.status.sound != sound {
            self.notifications.status.sound = sound;
            self.relayout(window);
            self.refresh_tip(window);
        }
    }

    pub(super) fn network_answered(
        &mut self,
        window: WindowRef,
        result: platform::Result<Option<Network>>,
    ) {
        let network = self.known(result);
        if self.notifications.status.network != network {
            self.notifications.status.network = network;
            self.relayout(window);
            self.refresh_tip(window);
        }
    }

    fn known<T>(&self, result: platform::Result<Option<T>>) -> Known<T> {
        match result {
            Ok(Some(value)) => Known::Is(value),
            Ok(None) => Known::Absent,
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                Known::No
            }
        }
    }

    /// The wheel turned: over the quick settings button it changes the volume.
    pub(super) fn turn_volume(&mut self, window: WindowRef, turn: i32) {
        if self.is_over(Part::QuickSettings) {
            // The label says what the volume is now.
            self.show_tip_now(window);
            self.change_sound(SoundChange::Volume(-(turn as f32) / NOTCH * VOLUME_STEP));
        }
    }

    pub(super) fn mute(&self, muted: bool) {
        self.change_sound(SoundChange::Muted(muted));
    }

    fn change_sound(&self, change: SoundChange) {
        if let (Some((sound, _)), Some(worker)) = (&self.notifications.status.signals, &self.worker)
        {
            worker.submit(Job::Sound {
                signal: sound.clone(),
                change: Some(change),
            });
        }
    }

    /// The quick settings button's menu.
    pub(super) fn quick_menu(&mut self, window: WindowRef) {
        let now = &self.notifications.status;
        let mut rows: Vec<Row> = now.describe().into_iter().map(Row::note).collect();
        if let Known::Is(volume) = now.sound {
            rows.push(Row {
                checked: volume.muted,
                separated: true,
                ..Row::new(Command::Mute(!volume.muted), "Mute")
            });
        }
        rows.push(Row {
            separated: !rows.is_empty(),
            ..Row::new(Command::Settings(SOUND_SETTINGS), "Sound settings")
        });
        rows.push(Row::new(
            Command::Settings(NETWORK_SETTINGS),
            "Network settings",
        ));
        self.open_part_menu(window, Part::QuickSettings, rows);
    }

    /// Reads the power mode; the battery's menu opens with the answer.
    pub(super) fn ask_power_mode(&self) {
        self.submit_power_mode(None);
    }

    pub(super) fn set_power_mode(&self, mode: PowerMode) {
        self.submit_power_mode(Some(mode));
    }

    fn submit_power_mode(&self, set: Option<PowerMode>) {
        if let (Some(battery), Some(worker)) = (self.notifications.status.battery, &self.worker) {
            worker.submit(Job::PowerMode {
                plugged_in: battery.plugged_in,
                set,
            });
        }
    }

    pub(super) fn power_mode_answered(
        &mut self,
        window: WindowRef,
        plugged_in: bool,
        set: Option<PowerMode>,
        result: platform::Result<Option<PowerMode>>,
    ) {
        let current = match result {
            Ok(mode) => mode,
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                None
            }
        };
        if let Some(wanted) = set {
            if current.is_some() && current != Some(wanted) {
                self.log
                    .warn(format_args!("Windows kept another power mode"));
            }
            return;
        }
        // Read again: the time left is not kept up to date.
        let Some((battery, _)) = self.notifications.status.read_battery() else {
            return;
        };
        if self.menu_is_open() || self.is_carrying() || battery.plugged_in != plugged_in {
            return;
        }
        let mut rows = vec![Row::note(status::describe_battery(&battery))];
        if current.is_some() {
            rows.extend(PowerMode::ALL.into_iter().map(|mode| Row {
                checked: current == Some(mode),
                separated: mode == PowerMode::ALL[0],
                ..Row::new(Command::PowerMode(mode), status::mode_name(mode))
            }));
        }
        rows.push(Row {
            separated: true,
            ..Row::new(Command::Settings(POWER_SETTINGS), "Power settings")
        });
        self.open_part_menu(window, Part::Battery, rows);
    }
}
