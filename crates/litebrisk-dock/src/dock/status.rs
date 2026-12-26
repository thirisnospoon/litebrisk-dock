//! The battery, the sound and the network as signs and words (ADR 0009). The signs of the
//! sound and the network are glyphs of Segoe Fluent Icons.

use platform::load::Load;
use platform::network::{Link, Network};
use platform::power::{Battery, PowerMode};
use platform::sound::Volume;

use super::style::LOAD_STEPS;

pub(crate) const BRIGHTNESS: &str = "\u{E706}";
const MUTED: &str = "\u{E74F}";
/// A speaker with no wave to three.
const LOUDER: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];
const WIFI: &str = "\u{E701}";
const OFFLINE: &str = "\u{F384}";
/// The charge from which the battery is shown as low, in percent.
const LOW: u8 = 20;

/// Something read on the shell thread.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Known<T> {
    /// Not read yet, or it could not be.
    #[default]
    No,
    /// There is none: no output device, no network.
    Absent,
    Is(T),
}

/// Two glyphs in the same place: what applies now over a faint one of all there could be, so
/// a sign keeps its shape whatever it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sign {
    pub(crate) faint: Option<&'static str>,
    pub(crate) lit: Option<&'static str>,
}

impl Sign {
    fn lit(glyph: &'static str) -> Self {
        Self {
            faint: None,
            lit: Some(glyph),
        }
    }

    fn faint(glyph: &'static str) -> Self {
        Self {
            faint: Some(glyph),
            lit: None,
        }
    }
}

pub(crate) fn network_sign(network: &Known<Network>) -> Sign {
    match network {
        Known::No => Sign::faint(WIFI),
        Known::Absent => Sign::lit(OFFLINE),
        Known::Is(network) => Sign::lit(match (network.link, network.internet) {
            (Link::Wired, true) => "\u{E839}",
            (Link::Wired, false) => "\u{EB56}",
            (Link::WiFi, true) => WIFI,
            (Link::WiFi, false) => "\u{EB63}",
            (Link::Cellular, _) => "\u{EC3B}",
        }),
    }
}

/// What the button that turns the sound off shows: whether it is.
pub(crate) fn mute_glyph(muted: bool) -> &'static str {
    if muted { MUTED } else { LOUDER[3] }
}

pub(crate) fn sound_sign(sound: &Known<Volume>) -> Sign {
    let all = LOUDER[3];
    match sound {
        Known::No => Sign::faint(all),
        Known::Absent => Sign::lit(MUTED),
        Known::Is(volume) if volume.muted => Sign::lit(MUTED),
        // As the taskbar draws it: a wave more from 1%, 33% and 66%.
        Known::Is(volume) => {
            let waves = match volume.percent {
                0 => 0,
                1..=32 => 1,
                33..=65 => 2,
                _ => return Sign::lit(all),
            };
            Sign {
                faint: Some(all),
                lit: Some(LOUDER[waves]),
            }
        }
    }
}

/// The charge as shown. At the edge of a percent, or with a charger that comes and goes,
/// Windows gives two neighbouring numbers in turn every few seconds; one percent back from
/// the last step is therefore not shown until the charge goes further that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Charge {
    pub(crate) percent: u8,
    /// Whether the last step was up; `None` before the first one.
    rose: Option<bool>,
}

impl Charge {
    pub(crate) fn new(percent: u8) -> Self {
        Self {
            percent,
            rose: None,
        }
    }

    pub(crate) fn after(self, percent: u8) -> Self {
        let rises = percent > self.percent;
        let back = self.rose.is_some_and(|rose| rose != rises);
        if percent == self.percent || (back && percent.abs_diff(self.percent) == 1) {
            return self;
        }
        Self {
            percent,
            rose: Some(rises),
        }
    }
}

/// What the battery's colour and sign tell besides the charge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Supply {
    PluggedIn,
    Saving,
    Low,
    OnBattery,
}

pub(crate) fn supply(battery: &Battery) -> Supply {
    if battery.plugged_in {
        Supply::PluggedIn
    } else if battery.percent <= LOW {
        Supply::Low
    } else if battery.saver {
        Supply::Saving
    } else {
        Supply::OnBattery
    }
}

/// "45%, about 2 h 5 min left".
pub(crate) fn describe_battery(battery: &Battery) -> String {
    let percent = battery.percent;
    let text = match battery.minutes_left {
        _ if battery.plugged_in && percent >= 100 => "Fully charged".into(),
        _ if battery.plugged_in => format!("{percent}%, plugged in"),
        Some(minutes) if minutes >= 60 => {
            format!(
                "{percent}%, about {} h {} min left",
                minutes / 60,
                minutes % 60
            )
        }
        Some(minutes) => format!("{percent}%, about {minutes} min left"),
        None => format!("{percent}%, on battery"),
    };
    if battery.saver {
        text + ", battery saver on"
    } else {
        text
    }
}

pub(crate) fn describe_sound(sound: &Known<Volume>) -> Option<String> {
    match sound {
        Known::No => None,
        Known::Absent => Some("No sound device".into()),
        Known::Is(volume) if volume.muted => Some("Muted".into()),
        Known::Is(volume) => Some(format!("Volume {}%", volume.percent)),
    }
}

pub(crate) fn describe_network(network: &Known<Network>) -> Option<String> {
    match network {
        Known::No => None,
        Known::Absent => Some("Not connected".into()),
        Known::Is(network) => {
            let name = network.name.as_deref().unwrap_or(match network.link {
                Link::Wired => "Ethernet",
                Link::WiFi => "Wi-Fi",
                Link::Cellular => "Cellular",
            });
            Some(if network.internet {
                name.to_owned()
            } else {
                format!("{name}, no internet")
            })
        }
    }
}

/// How far the bars of the load are filled, in steps of `style::LOAD_STEPS`: a change too small
/// to see draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LoadBars {
    pub(crate) cpu: u8,
    pub(crate) memory: u8,
}

pub(crate) fn load_bars(load: Option<&Load>) -> LoadBars {
    let steps = |part: f32| (part.clamp(0.0, 1.0) * f32::from(LOAD_STEPS)).round() as u8;
    load.map_or_else(LoadBars::default, |load| LoadBars {
        cpu: steps(load.cpu),
        memory: steps(load.memory_used as f32 / load.memory.max(1) as f32),
    })
}

pub(crate) fn describe_load(load: &Load) -> Vec<String> {
    vec![
        format!("Processor {:.0}%", load.cpu * 100.0),
        format!("Memory {} of {}", size(load.memory_used), size(load.memory)),
        format!(
            "Network {}/s in, {}/s out",
            size(load.received),
            size(load.sent)
        ),
    ]
}

/// "14.2 GB": in units of 1024, as Windows shows memory.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit >= 1 && value < 99.95 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

/// As Windows' settings call it.
pub(crate) fn mode_name(mode: PowerMode) -> &'static str {
    match mode {
        PowerMode::Efficiency => "Best power efficiency",
        PowerMode::Balanced => "Balanced",
        PowerMode::Performance => "Best performance",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_have_a_unit_that_keeps_them_short() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(300 * 1024), "300 KB");
        assert_eq!(size(1020 * 1024), "1.0 MB");
        assert_eq!(size(350 << 20), "350 MB");
        assert_eq!(size(15_247_000_000), "14.2 GB");
    }

    #[test]
    fn the_bars_move_in_steps() {
        let load = |cpu| Load {
            cpu,
            memory_used: 5,
            memory: 15,
            received: 0,
            sent: 0,
        };
        let bars = load_bars(Some(&load(1.0)));
        assert_eq!((bars.cpu, bars.memory), (LOAD_STEPS, LOAD_STEPS / 3));
        assert_eq!(load_bars(Some(&load(0.5))), load_bars(Some(&load(0.51))));
    }

    fn battery(percent: u8, plugged_in: bool, minutes_left: Option<u32>) -> Battery {
        Battery {
            percent,
            plugged_in,
            saver: false,
            minutes_left,
        }
    }

    #[test]
    fn a_charge_between_two_percents_stays_still() {
        let shown = |readings: &[u8]| {
            let mut charge = Charge::new(readings[0]);
            let mut shown = vec![charge.percent];
            for &percent in &readings[1..] {
                charge = charge.after(percent);
                shown.push(charge.percent);
            }
            shown
        };
        assert_eq!(shown(&[20, 21, 20, 21, 20]), [20, 21, 21, 21, 21]);
        assert_eq!(shown(&[21, 20, 21, 20, 19]), [21, 20, 20, 20, 19]);
        // Turning for good shows one percent late, a jump at once.
        assert_eq!(shown(&[20, 21, 20, 19, 18]), [20, 21, 21, 19, 18]);
        assert_eq!(shown(&[50, 51, 80, 79]), [50, 51, 80, 80]);
    }

    #[test]
    fn a_low_battery_shows_as_low_unless_it_is_plugged_in() {
        assert_eq!(supply(&battery(21, false, None)), Supply::OnBattery);
        assert_eq!(supply(&battery(20, false, None)), Supply::Low);
        assert_eq!(supply(&battery(20, true, None)), Supply::PluggedIn);
        let saving = |percent| Battery {
            saver: true,
            ..battery(percent, false, None)
        };
        assert_eq!(supply(&saving(60)), Supply::Saving);
        assert_eq!(supply(&saving(20)), Supply::Low);
    }

    #[test]
    fn the_battery_is_described_with_what_is_known() {
        let text = |percent, plugged, left| describe_battery(&battery(percent, plugged, left));
        assert_eq!(text(45, false, Some(125)), "45%, about 2 h 5 min left");
        assert_eq!(text(5, false, Some(9)), "5%, about 9 min left");
        assert_eq!(text(45, false, None), "45%, on battery");
        assert_eq!(text(80, true, None), "80%, plugged in");
        assert_eq!(text(100, true, None), "Fully charged");
        let saving = Battery {
            saver: true,
            ..battery(45, false, None)
        };
        assert_eq!(
            describe_battery(&saving),
            "45%, on battery, battery saver on"
        );
    }

    #[test]
    fn a_muted_device_shows_as_muted_whatever_its_volume() {
        let at = |percent, muted| Known::Is(Volume { percent, muted });
        assert_eq!(sound_sign(&at(80, true)), Sign::lit(MUTED));
        assert_eq!(sound_sign(&at(80, false)), Sign::lit(LOUDER[3]));
        assert_eq!(sound_sign(&at(0, false)).lit, Some(LOUDER[0]));
        assert_eq!(describe_sound(&at(80, true)).as_deref(), Some("Muted"));
        assert_eq!(sound_sign(&Known::No).lit, None);
    }

    #[test]
    fn a_network_without_a_name_is_called_by_its_kind() {
        let network = |name: Option<&str>, internet| {
            Known::Is(Network {
                link: Link::WiFi,
                internet,
                name: name.map(str::to_owned),
            })
        };
        assert_eq!(
            describe_network(&network(Some("Home"), true)).as_deref(),
            Some("Home")
        );
        assert_eq!(
            describe_network(&network(None, false)).as_deref(),
            Some("Wi-Fi, no internet")
        );
        assert_ne!(
            network_sign(&network(None, false)),
            network_sign(&network(None, true))
        );
    }
}
