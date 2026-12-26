//! Windows go back to where they were when a monitor is connected again (ADR 0028).

use std::time::Duration;

use domain::places::Places;
use platform::apps::{self, WindowId};
use platform::monitor::Monitor;
use platform::places::{self, Outline, Place};
use platform::window::WindowRef;
use platform::{RectPx, input};

use super::Dock;

pub(super) const PLACES_TIMER: usize = 17;
/// After the monitors changed Windows moves windows itself, and says so more than once.
const SETTLE: Duration = Duration::from_millis(1500);
/// A window that comes to a monitor with another scale resizes itself, so it is told again.
const TRIES: u32 = 3;
const AGAIN: Duration = Duration::from_millis(400);

/// The monitors by their ids and where they are.
type Setup = Vec<(String, RectPx)>;

#[derive(Debug, Default)]
pub(super) struct WindowPlaces {
    places: Places<Setup, WindowId, Place>,
    /// The monitors the windows are laid out for.
    settled: Option<(Outline, Setup)>,
    /// The monitors changed; how often the windows were told to go back since.
    tries: Option<u32>,
}

impl Dock {
    /// Notes where the windows are, unless the monitors have just changed: Windows may have moved
    /// them already.
    pub(super) fn note_places(&mut self, window: WindowRef) {
        if !self.settings.window_places || self.is_side() || self.window_places.tries.is_some() {
            return;
        }
        let outline = Outline::now();
        let Some((settled, setup)) = &self.window_places.settled else {
            self.window_places.settled = setup().map(|setup| (outline, setup));
            return;
        };
        if *settled != outline {
            return self.monitors_changed(window);
        }
        let windows = self.running.iter().map(|running| running.window);
        let places = windows.filter_map(|window| Some((window, places::of(window)?)));
        self.window_places.places.note(setup.clone(), places);
    }

    pub(super) fn monitors_changed(&mut self, window: WindowRef) {
        if self.settings.window_places && !self.is_side() {
            self.window_places.tries = Some(0);
            window.set_timer(PLACES_TIMER, SETTLE);
        }
    }

    /// The monitors have settled: sends the windows back to where they were with these.
    pub(super) fn places_due(&mut self, window: WindowRef) {
        window.kill_timer(PLACES_TIMER);
        let Some(tries) = self.window_places.tries else {
            return;
        };
        let Some(now) = setup() else {
            self.window_places.tries = None;
            return;
        };
        let changed = self
            .window_places
            .settled
            .as_ref()
            .is_none_or(|(_, before)| *before != now);
        let mut moved = 0;
        if (changed || tries > 0)
            && let Some(known) = self.window_places.places.of(&now)
        {
            let front = apps::foreground();
            moved = known
                .iter()
                .filter(|&(&window, place)| places::put(window, place))
                .count();
            // Maximizing a window brings it forward.
            if let Some(front) = front.filter(|_| moved > 0) {
                input::send_no_key();
                apps::activate(front);
            }
        }
        if tries == 0 && moved > 0 {
            self.log.info(format_args!(
                "the monitors changed: {moved} windows go back to their places"
            ));
        }
        self.window_places.settled = Some((Outline::now(), now));
        if moved > 0 && tries + 1 < TRIES {
            self.window_places.tries = Some(tries + 1);
            window.set_timer(PLACES_TIMER, AGAIN);
        } else {
            self.window_places.tries = None;
        }
    }

    pub(super) fn toggle_window_places(&mut self, window: WindowRef) {
        self.settings.window_places = !self.settings.window_places;
        self.window_places = WindowPlaces::default();
        window.kill_timer(PLACES_TIMER);
        self.save_settings();
        self.note_places(window);
        self.show_panel();
    }
}

fn setup() -> Option<Setup> {
    let monitors = Monitor::all().ok()?;
    let mut setup: Setup = monitors
        .into_iter()
        .map(|monitor| (monitor.id, monitor.bounds))
        .collect();
    setup.sort_by(|a, b| a.0.cmp(&b.0));
    Some(setup)
}
