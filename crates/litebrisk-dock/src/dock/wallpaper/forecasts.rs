//! When to ask for the weather of the user's town, and what is known of it.

use std::time::{Duration, Instant};

use scenery::chance::Weather;
use store::settings::Town;

const FRESH: Duration = Duration::from_secs(50 * 60);
/// After a request that failed.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// An older forecast says nothing about now.
const USABLE: Duration = Duration::from_secs(4 * 60 * 60);

/// The forecast of one town. It is kept while the weather is turned off, so turning it on again
/// asks for nothing that is known.
#[derive(Debug, Default)]
pub(super) struct Forecasts {
    town: Option<Town>,
    known: Option<(Weather, Instant)>,
    asked: Option<Instant>,
    /// Asked, and the answer has not come. The request has a time limit, so one always does.
    pending: bool,
    failed: bool,
}

/// What to do before the next pictures are drawn.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Ask,
    /// An answer is on its way.
    Wait,
    Draw,
}

impl Forecasts {
    /// Another town makes what is known, and an answer on its way, worthless.
    pub(super) fn set_town(&mut self, town: Option<&Town>) {
        if self.town.as_ref() != town {
            *self = Self {
                town: town.cloned(),
                ..Self::default()
            };
        }
    }

    /// The user has just chosen something: a request that failed is not held against the next.
    pub(super) fn chosen(&mut self, now: Instant) {
        if !self.pending && self.usable(now).is_none() {
            self.asked = None;
        }
    }

    pub(super) fn step(&mut self, now: Instant) -> Step {
        if self.pending {
            return Step::Wait;
        }
        let wait = if self.failed { AGAIN } else { FRESH };
        if self.town.is_none() || self.asked.is_some_and(|at| now.duration_since(at) < wait) {
            return Step::Draw;
        }
        self.asked = Some(now);
        self.pending = true;
        Step::Ask
    }

    /// Takes the answer for `town`; `None` when there is no forecast. Returns whether it was
    /// the one waited for.
    pub(super) fn received(&mut self, town: &Town, weather: Option<Weather>, now: Instant) -> bool {
        if self.town.as_ref() != Some(town) {
            return false;
        }
        self.pending = false;
        self.failed = weather.is_none();
        if let Some(weather) = weather {
            self.known = Some((weather, now));
        }
        true
    }

    pub(super) fn usable(&self, now: Instant) -> Option<Weather> {
        self.known
            .filter(|(_, at)| now.duration_since(*at) < USABLE)
            .map(|(weather, _)| weather)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAIN: Weather = Weather {
        clouds: 0.95,
        fog: 0.1,
        rain: 0.8,
        snow: 0.0,
        lying: 0.0,
    };

    fn town(name: &str) -> Town {
        Town {
            name: name.into(),
            latitude: 52.5,
            longitude: 13.4,
        }
    }

    fn of(town: &Town) -> Forecasts {
        let mut forecasts = Forecasts::default();
        forecasts.set_town(Some(town));
        forecasts
    }

    #[test]
    fn a_forecast_outlives_the_weather_being_turned_off_and_on() {
        let (berlin, now) = (town("Berlin"), Instant::now());
        let mut forecasts = of(&berlin);
        assert_eq!(forecasts.step(now), Step::Ask);
        assert!(forecasts.received(&berlin, Some(RAIN), now));
        for _ in 0..3 {
            forecasts.set_town(Some(&berlin));
            forecasts.chosen(now);
            assert_eq!(forecasts.step(now), Step::Draw);
            assert_eq!(forecasts.usable(now), Some(RAIN));
        }
    }

    #[test]
    fn a_choice_made_while_the_answer_is_on_its_way_waits_for_it() {
        let (berlin, now) = (town("Berlin"), Instant::now());
        let mut forecasts = of(&berlin);
        assert_eq!(forecasts.step(now), Step::Ask);
        forecasts.chosen(now);
        assert_eq!(forecasts.step(now), Step::Wait);
        assert!(forecasts.received(&berlin, Some(RAIN), now));
        assert_eq!(forecasts.step(now), Step::Draw);
    }

    #[test]
    fn a_failure_is_tried_again_in_minutes_or_when_the_user_chooses() {
        let (berlin, now) = (town("Berlin"), Instant::now());
        let mut forecasts = of(&berlin);
        assert_eq!(forecasts.step(now), Step::Ask);
        assert!(forecasts.received(&berlin, None, now));
        assert_eq!(forecasts.step(now + Duration::from_secs(60)), Step::Draw);
        forecasts.chosen(now);
        assert_eq!(forecasts.step(now), Step::Ask);
        assert!(forecasts.received(&berlin, None, now));
        assert_eq!(forecasts.step(now + AGAIN), Step::Ask);
    }

    #[test]
    fn a_forecast_is_asked_for_anew_and_grows_old() {
        let (berlin, now) = (town("Berlin"), Instant::now());
        let mut forecasts = of(&berlin);
        assert_eq!(forecasts.step(now), Step::Ask);
        assert!(forecasts.received(&berlin, Some(RAIN), now));
        assert_eq!(forecasts.step(now + FRESH), Step::Ask);
        assert_eq!(forecasts.usable(now + FRESH), Some(RAIN));
        assert_eq!(forecasts.usable(now + USABLE), None);
    }

    #[test]
    fn another_town_starts_over() {
        let (berlin, oslo, now) = (town("Berlin"), town("Oslo"), Instant::now());
        let mut forecasts = of(&berlin);
        assert_eq!(forecasts.step(now), Step::Ask);
        forecasts.set_town(Some(&oslo));
        assert_eq!(forecasts.step(now), Step::Ask);
        assert!(!forecasts.received(&berlin, Some(RAIN), now));
        assert_eq!(forecasts.usable(now), None);
        forecasts.set_town(None);
        assert_eq!(forecasts.step(now), Step::Draw);
    }
}
