//! Which pictures to draw next, and the weather in them.

use scenery::chance::{self, Weather};
use scenery::light::Light;
use scenery::sky::{self, Place};
use scenery::{Picture, Scene};
use store::settings::Landscape;
use weather::{Forecast, Sky};

/// How far ahead pictures are drawn, in seconds.
pub(super) const AHEAD: i64 = 60 * 60;
/// How long one weather takes to become another.
pub(super) const TURN: f32 = 40.0 * 60.0;
/// Warmer days than this melt the snow; in degrees Celsius.
const COLD: f64 = 1.0;

/// Pictures to draw, and what follows them.
#[derive(Debug, PartialEq)]
pub(super) struct Plan {
    pub(super) pictures: Vec<Picture>,
    /// Up to when they last.
    pub(super) until: i64,
    /// The weather in the last one.
    pub(super) weather: Weather,
}

/// The pictures from `from` on, one at least and up to `to`. The weather goes from `before` to
/// `forecast`; without a forecast it follows from the moment.
pub(super) fn plan(
    place: Place,
    from: i64,
    to: i64,
    before: Option<Weather>,
    forecast: Option<Weather>,
) -> Plan {
    let mut plan = Plan {
        pictures: Vec::new(),
        until: from,
        weather: before.or(forecast).unwrap_or_default(),
    };
    while plan.pictures.is_empty() || plan.until < to {
        let moment = plan.until;
        let sky = sky::over(place, moment);
        let lasts = sky::lasts(&sky);
        plan.weather = match forecast {
            Some(goal) => plan.weather.towards(goal, lasts as f32 / TURN),
            None => chance::weather(moment, &sky),
        };
        let sights = chance::sights(moment, place, &sky, plan.weather.clouds);
        plan.pictures.push(Picture {
            moment,
            light: Light::new(&sky, plan.weather, &sights),
        });
        plan.until += lasts;
    }
    plan
}

/// The forecast in the scenery's numbers. Its degrees are in Celsius.
pub(super) fn weather_of(forecast: &Forecast) -> Weather {
    let (clouds, fog, rain, snow) = match forecast.now.sky {
        Some(Sky::Clear) => (0.12, 0.0, 0.0, 0.0),
        Some(Sky::PartlyCloudy) | None => (0.45, 0.0, 0.0, 0.0),
        Some(Sky::Cloudy) => (0.85, 0.0, 0.0, 0.0),
        Some(Sky::Fog) => (0.6, 0.8, 0.0, 0.0),
        Some(Sky::Drizzle) => (0.9, 0.1, 0.35, 0.0),
        Some(Sky::Rain) => (0.95, 0.1, 0.8, 0.0),
        Some(Sky::Snow) => (0.92, 0.1, 0.0, 0.8),
        Some(Sky::Thunderstorm) => (1.0, 0.0, 1.0, 0.0),
    };
    let snowy = forecast
        .days
        .first()
        .is_some_and(|day| day.sky == Some(Sky::Snow));
    let lying = if forecast.now.degrees > COLD {
        0.0
    } else if snow > 0.0 || snowy {
        0.7
    } else {
        0.25
    };
    Weather {
        clouds,
        fog,
        rain,
        snow,
        lying,
    }
}

pub(super) fn scene_of(landscape: Landscape) -> Scene {
    match landscape {
        Landscape::Mountains => Scene::Mountains,
        Landscape::Volcano => Scene::Volcano,
        Landscape::Coast => Scene::Coast,
        Landscape::Canyon => Scene::Canyon,
        Landscape::Forest => Scene::Forest,
        Landscape::Pillars => Scene::Pillars,
        Landscape::Fjord => Scene::Fjord,
        Landscape::Glacier => Scene::Glacier,
        Landscape::Basalt => Scene::Basalt,
    }
}

#[cfg(test)]
mod tests {
    use weather::Now;

    use super::*;

    const PLACE: Place = Place {
        latitude: 52.5,
        longitude: 13.4,
    };
    const NOW: i64 = 1_798_000_000;

    fn forecast(sky: Sky, degrees: f64) -> Forecast {
        Forecast {
            now: Now {
                degrees,
                sky: Some(sky),
                daylight: true,
            },
            days: Vec::new(),
        }
    }

    #[test]
    fn pictures_follow_each_other_for_an_hour() {
        for hour in 0..24 {
            let now = NOW + hour * 3600;
            let plan = plan(PLACE, now, now + AHEAD, None, None);
            assert_eq!(plan.pictures[0].moment, now);
            assert!(plan.until >= now + AHEAD);
            assert!((4..=20).contains(&plan.pictures.len()));
            let steps = plan.pictures.windows(2);
            assert!(
                steps
                    .into_iter()
                    .all(|pair| pair[0].moment < pair[1].moment)
            );
            let next = super::plan(PLACE, plan.until, plan.until - 600 + AHEAD, None, None);
            assert_eq!(next.pictures[0].moment, plan.until);
        }
    }

    #[test]
    fn the_weather_turns_slowly_and_is_there_at_once_on_the_first_picture() {
        let rain = weather_of(&forecast(Sky::Rain, 12.0));
        assert_eq!(
            plan(PLACE, NOW, NOW + AHEAD, None, Some(rain)).weather,
            rain
        );
        let clear = weather_of(&forecast(Sky::Clear, 12.0));
        let first = plan(PLACE, NOW, NOW, Some(clear), Some(rain));
        assert_eq!(first.pictures.len(), 1);
        assert!(first.weather.clouds > clear.clouds && first.weather.clouds < rain.clouds);
    }

    #[test]
    fn snow_lies_only_in_the_cold() {
        assert_eq!(weather_of(&forecast(Sky::Snow, 3.0)).lying, 0.0);
        assert!(weather_of(&forecast(Sky::Snow, -3.0)).lying > 0.5);
        assert!(weather_of(&forecast(Sky::Clear, -3.0)).lying > 0.0);
    }
}
