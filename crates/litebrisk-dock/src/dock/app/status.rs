//! The battery with its power modes, the sound and the network next to the clock (ADR 0009).

use platform::network::Network;
use platform::power::{self, Battery, KeepAwake, PowerMode, PowerWatch};
use platform::signal::Signal;
use platform::sound::{SourceVolume, Volume};
use platform::volume_keys::VolumeKey;
use platform::window::WindowRef;

use super::Dock;
use crate::dock::level_panel::Shown;
use crate::dock::menu::{Channel, Command, Level, Row};
use crate::dock::panel::Part;
use crate::dock::status::{self, Charge, Known, Sign};
use crate::dock::worker::{Job, SoundChange};

const POWER_SETTINGS: &str = "ms-settings:powersleep";
const SOUND_SETTINGS: &str = "ms-settings:sound";
/// Windows' own list of programs with sound.
const MIXER_SETTINGS: &str = "ms-settings:apps-volume";
/// The most programs the sound's menu lists.
const MAX_SOURCES: usize = 8;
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
    /// A volume key was pressed, and the answer is for the panel.
    volume_pressed: bool,
    network: Known<Network>,
    /// Raised when the sound or the network may have changed; `None` until they are watched.
    pub(super) signals: Option<(Signal, Signal)>,
    power_watch: Option<PowerWatch>,
    /// While the user has the PC kept awake.
    awake: Option<KeepAwake>,
    setting_level: bool,
    /// Set once the one being set is done.
    next_level: Option<(Channel, u8)>,
}

impl Status {
    pub(super) fn network_sign(&self) -> Sign {
        status::network_sign(&self.network)
    }

    pub(super) fn sound_sign(&self) -> Sign {
        status::sound_sign(&self.sound)
    }

    pub(super) fn describe_network(&self) -> Option<String> {
        status::describe_network(&self.network)
    }

    pub(super) fn describe_sound(&self) -> Option<String> {
        status::describe_sound(&self.sound)
    }

    /// Reads the battery for the first picture.
    pub(super) fn read_first(&mut self) {
        (self.battery, self.charge) = self.read_battery().unzip();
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
        let text = status::describe_battery(&battery);
        Some(if self.notifications.status.awake.is_some() {
            text + ", kept awake"
        } else {
            text
        })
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
            if let Known::Is(volume) = sound {
                self.show_device_level(volume.percent, volume.muted);
            }
            self.notifications.status.sound = sound;
            self.relayout(window);
            self.refresh_tip(window);
        }
        if std::mem::take(&mut self.notifications.status.volume_pressed)
            && let Known::Is(volume) = self.notifications.status.sound
        {
            self.show_key_level(Shown::Sound(volume));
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

    /// The wheel turned: over the sound it changes the volume.
    pub(super) fn turn_volume(&mut self, window: WindowRef, turn: i32) {
        if self.is_over(Part::Sound) {
            // The label says what the volume is now.
            self.show_tip_now(window);
            self.change_sound(SoundChange::Volume(-(turn as f32) / NOTCH * VOLUME_STEP));
        }
    }

    /// A volume key does what it does without the dock, and the panel shows it.
    pub(super) fn press_volume(&mut self, key: VolumeKey) {
        let muted = matches!(self.notifications.status.sound, Known::Is(volume) if volume.muted);
        self.notifications.status.volume_pressed = true;
        self.change_sound(match key {
            VolumeKey::Up => SoundChange::Volume(VOLUME_STEP),
            VolumeKey::Down => SoundChange::Volume(-VOLUME_STEP),
            VolumeKey::Mute => SoundChange::Muted(!muted),
        });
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

    /// Reads the volume of each program; the sound's menu opens with the answer.
    pub(super) fn ask_mixer(&self) {
        if let (Some((sound, _)), Some(worker)) = (&self.notifications.status.signals, &self.worker)
        {
            worker.submit(Job::Mixer {
                signal: sound.clone(),
            });
        }
    }

    pub(super) fn mixer_answered(
        &mut self,
        window: WindowRef,
        result: platform::Result<Vec<(String, SourceVolume)>>,
    ) {
        if self.menu_is_open() || self.is_carrying() {
            return;
        }
        let sources = result.unwrap_or_else(|error| {
            self.log.warn(format_args!("{error}"));
            Vec::new()
        });
        let mut rows = Vec::new();
        let now = &self.notifications.status;
        if let Known::Is(volume) = now.sound {
            let level = Level {
                channel: Channel::Device,
                percent: volume.percent,
                muted: volume.muted,
            };
            rows.push(Row::level(level, "Volume").with_button(Command::Mute(!volume.muted)));
        } else {
            rows.extend(now.describe_sound().map(Row::note));
        }
        let more = sources.len() > MAX_SOURCES;
        if !sources.is_empty() {
            rows.push(Row {
                separated: !rows.is_empty(),
                ..Row::note("Mixer")
            });
        }
        for (name, source) in sources.into_iter().take(MAX_SOURCES) {
            let level = Level {
                channel: Channel::Source(source.source),
                percent: source.volume.percent,
                muted: source.volume.muted,
            };
            rows.push(Row::level(level, &name));
        }
        if more {
            rows.push(Row::new(Command::Settings(MIXER_SETTINGS), "More programs"));
        }
        rows.push(Row {
            separated: !rows.is_empty(),
            ..Row::new(Command::Settings(SOUND_SETTINGS), "Sound settings")
        });
        self.open_part_menu(window, Part::Sound, rows);
    }

    /// Sets a level of the mixer. While one is being set only the last of the next ones waits,
    /// so the sound keeps up with a dragged slider.
    pub(super) fn set_level(&mut self, channel: Channel, percent: u8) {
        let now = &mut self.notifications.status;
        if now.setting_level {
            now.next_level = Some((channel, percent));
            return;
        }
        if let (Some((sound, _)), Some(worker)) = (&now.signals, &self.worker) {
            now.setting_level = true;
            worker.submit(Job::Level {
                signal: sound.clone(),
                channel,
                percent,
            });
        }
    }

    pub(super) fn level_set(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("{error}"));
        }
        let now = &mut self.notifications.status;
        now.setting_level = false;
        if let Some((channel, percent)) = now.next_level.take() {
            self.set_level(channel, percent);
        }
    }

    pub(super) fn network_menu(&mut self, window: WindowRef) {
        let now = &self.notifications.status;
        let mut rows: Vec<Row> = now.describe_network().map(Row::note).into_iter().collect();
        rows.push(Row {
            separated: !rows.is_empty(),
            ..Row::new(Command::Settings(NETWORK_SETTINGS), "Network settings")
        });
        self.open_part_menu(window, Part::Network, rows);
    }

    /// Reads the power mode; the battery's menu opens with the answer.
    pub(super) fn ask_power_mode(&self) {
        self.submit_power_mode(None);
    }

    pub(super) fn keep_awake(&mut self, on: bool) {
        self.notifications.status.awake = None;
        if on {
            match KeepAwake::new() {
                Ok(awake) => self.notifications.status.awake = Some(awake),
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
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
        brightness: Option<u8>,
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
        if let Some(percent) = brightness {
            let level = Level {
                channel: Channel::Screen,
                percent,
                muted: false,
            };
            rows.push(Row {
                separated: true,
                ..Row::level(level, "Brightness")
            });
        }
        let awake = self.notifications.status.awake.is_some();
        rows.push(Row {
            checked: awake,
            separated: true,
            ..Row::new(Command::KeepAwake(!awake), "Keep awake")
        });
        rows.push(Row {
            separated: true,
            ..Row::new(Command::Settings(POWER_SETTINGS), "Power settings")
        });
        self.open_part_menu(window, Part::Battery, rows);
    }
}
