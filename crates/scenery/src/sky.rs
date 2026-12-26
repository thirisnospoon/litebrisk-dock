//! Where the sun and the moon stand over a place at a moment, to a fraction of a degree, by the
//! short formulas of the Astronomical Almanac.

use std::f64::consts::{PI, TAU};

/// 1970-01-01 is this long before noon of 2000-01-01, from which the formulas count.
const TO_2000: f64 = 946_728_000.0;
const DAY: f64 = 86_400.0;

/// A place on the Earth, in degrees; north and east count up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    /// Where the user is, as far as it is known: the town they named, or the middle of their
    /// region, unless the clock is set to another part of the world. The time zone alone gives
    /// the longitude.
    #[must_use]
    pub fn here(town: Option<Self>, region: Option<Self>, zone_minutes: i32) -> Self {
        /// Zones follow borders and are up to this far off.
        const NEAR: f64 = 40.0;
        /// Of a region over several zones the middle is not where the user is.
        const SAME_ZONE: f64 = 15.0;
        const COMMON_LATITUDE: f64 = 45.0;
        let zone = f64::from(zone_minutes) / 4.0;
        let away = |place: &Self| {
            wrap((place.longitude - zone).to_radians())
                .to_degrees()
                .abs()
        };
        if let Some(town) = town.filter(|town| away(town) <= NEAR) {
            return town;
        }
        region
            .filter(|region| away(region) <= SAME_ZONE)
            .unwrap_or(Self {
                latitude: region
                    .or(town)
                    .map_or(COMMON_LATITUDE, |known| known.latitude),
                longitude: zone,
            })
    }
}

/// The sun or the moon in the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Degrees over the horizon, below 0 once set.
    pub height: f64,
    /// Where it is on its way, in radians: 0 when it is highest, below 0 before that.
    pub hour: f64,
    /// The `hour` at which it sets.
    pub sets_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    pub sun: Body,
    pub moon: Body,
    /// The age of the moon: 0 new, 0.5 full, 1 new again.
    pub phase: f64,
    /// How far the stars have turned, in radians.
    pub stars: f64,
}

/// The sky over `place` at `moment`, in seconds since 1970.
#[must_use]
pub fn over(place: Place, moment: i64) -> Sky {
    let days = (moment as f64 - TO_2000) / DAY;
    let sidereal = (280.460_618_37 + 360.985_647_366_29 * days + place.longitude).to_radians();
    let tilt = (23.439 - 0.000_000_4 * days).to_radians();

    let anomaly = (357.529 + 0.985_600_28 * days).to_radians();
    let mean = 280.459 + 0.985_647_36 * days;
    let sun = (mean + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();

    let term = |start: f64, speed: f64| (start + speed * days).to_radians();
    let moon_anomaly = term(134.963, 13.064_993);
    let elongation = term(297.850, 12.190_749);
    let from_node = term(93.272, 13.229_350);
    let moon = (218.316
        + 13.176_396 * days
        + 6.289 * moon_anomaly.sin()
        + 1.274 * (2.0 * elongation - moon_anomaly).sin()
        + 0.658 * (2.0 * elongation).sin()
        - 0.186 * anomaly.sin())
    .to_radians();
    let moon_latitude = (5.128 * from_node.sin()).to_radians();

    let body = |longitude: f64, latitude: f64| {
        let height = latitude.sin() * tilt.cos() + latitude.cos() * tilt.sin() * longitude.sin();
        let declination = height.asin();
        let ascension =
            (longitude.sin() * tilt.cos() - latitude.tan() * tilt.sin()).atan2(longitude.cos());
        seen_from(place, declination, wrap(sidereal - ascension))
    };
    Sky {
        sun: body(sun, 0.0),
        moon: body(moon, moon_latitude),
        phase: (moon - sun).rem_euclid(TAU) / TAU,
        stars: sidereal.rem_euclid(TAU),
    }
}

fn seen_from(place: Place, declination: f64, hour: f64) -> Body {
    let latitude = place.latitude.clamp(-89.9, 89.9).to_radians();
    let height =
        latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour.cos();
    Body {
        height: height.clamp(-1.0, 1.0).asin().to_degrees(),
        hour,
        sets_at: (-latitude.tan() * declination.tan())
            .clamp(-1.0, 1.0)
            .acos(),
    }
}

fn wrap(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Body {
    /// Towards it from the camera: right, up and into the picture. The camera is turned so that
    /// everything rises behind it on the left, is highest on the left and sets in the picture
    /// on the right.
    #[must_use]
    pub fn direction(&self) -> [f32; 3] {
        const HIGHEST: f64 = -80.0;
        const SETS: f64 = 28.0;
        const RISES: f64 = -150.0;
        // Where the sun is up all day or all night there is still a moment for each.
        let sets_at = self.sets_at.clamp(0.1 * PI, 0.95 * PI);
        let done = self.hour.abs() / sets_at;
        let turn = if done <= 1.0 {
            let end = if self.hour > 0.0 { SETS } else { RISES };
            HIGHEST + (end - HIGHEST) * done * done
        } else {
            // Below the horizon it goes on to the right and comes up on the left.
            let since = self.hour.rem_euclid(TAU) - sets_at;
            SETS + (RISES + 360.0 - SETS) * since / (TAU - 2.0 * sets_at)
        };
        towards(turn, self.height)
    }
}

/// The direction `turn` degrees to the right of the picture's middle and `height` degrees up.
pub(crate) fn towards(turn: f64, height: f64) -> [f32; 3] {
    let (turn, height) = (turn.to_radians(), height.to_radians());
    [
        (turn.sin() * height.cos()) as f32,
        height.sin() as f32,
        (turn.cos() * height.cos()) as f32,
    ]
}

/// How long a picture for this moment is good, in seconds: the light changes fastest while the
/// sun is near the horizon.
#[must_use]
pub fn lasts(sky: &Sky) -> i64 {
    match sky.sun.height {
        -9.0..=9.0 => 3 * 60,
        height if height > 0.0 => 10 * 60,
        _ => 15 * 60,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREENWICH: Place = Place {
        latitude: 51.48,
        longitude: 0.0,
    };

    #[test]
    fn the_sun_stands_where_the_almanac_says() {
        // Noon of the winter and the summer solstice of 2026.
        let winter = over(GREENWICH, 1_797_854_400).sun;
        assert!((winter.height - 15.1).abs() < 0.2, "{winter:?}");
        assert!(winter.hour.abs() < 0.03);
        let summer = over(GREENWICH, 1_782_043_200).sun;
        assert!((summer.height - 61.9).abs() < 0.2, "{summer:?}");
        // Sunset there on 21 December 2026 is at 15:53.
        let evening = over(GREENWICH, 1_797_868_380).sun;
        assert!((evening.height + 0.8).abs() < 0.5, "{evening:?}");
    }

    #[test]
    fn the_place_follows_the_clock() {
        let at = |latitude, longitude| {
            Some(Place {
                latitude,
                longitude,
            })
        };
        let berlin = at(52.5, 13.4);
        let germany = at(51.0, 9.0);
        let states = at(39.8, -98.6);
        assert_eq!(Place::here(berlin, germany, 60), berlin.unwrap());
        assert_eq!(Place::here(None, germany, 60), germany.unwrap());
        // New York, and Berlin's user on a journey to Tokyo.
        assert_eq!(Place::here(None, states, -300), at(39.8, -75.0).unwrap());
        assert_eq!(Place::here(berlin, germany, 540), at(51.0, 135.0).unwrap());
        assert_eq!(Place::here(None, None, 0), at(45.0, 0.0).unwrap());
    }

    #[test]
    fn the_moon_has_its_phase() {
        // The full moon of 24 December 2026, 01:28, and the new moon of 9 December, 00:52.
        let full = over(GREENWICH, 1_798_075_680).phase;
        assert!((full - 0.5).abs() < 0.01, "{full}");
        let new = over(GREENWICH, 1_796_777_520).phase;
        assert!(new < 0.01 || new > 0.99, "{new}");
        // The winter's full moon stands high at midnight.
        assert!(over(GREENWICH, 1_798_075_680).moon.height > 50.0);
    }

    #[test]
    fn the_sun_goes_over_the_sky_without_jumps() {
        for latitude in [-70.0, 0.0, 48.0, 80.0] {
            let place = Place {
                latitude,
                longitude: 30.0,
            };
            let at = |minute: i64| over(place, 1_782_000_000 + minute * 60).sun.direction();
            for minute in 0..1440 {
                let (a, b) = (at(minute), at(minute + 1));
                let step: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
                assert!(step.sqrt() < 0.12, "{latitude} {minute}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn it_sets_in_the_picture_and_rises_behind() {
        let sun = |hour: f64| Body {
            height: 0.0,
            hour,
            sets_at: 1.5,
        };
        let [right, _, ahead] = sun(1.5).direction();
        assert!(right > 0.0 && ahead > 0.8);
        assert!(sun(-1.5).direction()[2] < 0.0);
        assert!(sun(0.0).direction()[0] < -0.9);
    }
}
