//! What happens in the sky by chance. It follows from the moment alone: a day looks the same
//! however often it is drawn, and no other day looks like it.

use crate::sky::{Place, Sky};
use crate::terrain::hash;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// The weather in numbers from 0 to 1, so that one can go over into another.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Weather {
    /// How much of the sky is covered.
    pub clouds: f32,
    pub fog: f32,
    pub rain: f32,
    pub snow: f32,
    /// How much snow lies.
    pub lying: f32,
}

impl Weather {
    /// `part` of the way from this to `other`.
    #[must_use]
    pub fn towards(self, other: Self, part: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * part.clamp(0.0, 1.0);
        Self {
            clouds: mix(self.clouds, other.clouds),
            fog: mix(self.fog, other.fog),
            rain: mix(self.rain, other.rain),
            snow: mix(self.snow, other.snow),
            lying: mix(self.lying, other.lying),
        }
    }
}

/// The weather of a place nobody has asked about: some clouds that come and go, now and then a
/// morning in fog.
#[must_use]
pub fn weather(moment: i64, sky: &Sky) -> Weather {
    let clouds = drifting(moment, 7 * HOUR, 1) * 0.65 + drifting(moment, 2 * HOUR, 2) * 0.25;
    let fog = if one_in(4, day(moment, 0), 3) {
        // Thickest as the sun comes up, gone when it stands a hand high.
        let before_noon = sky.sun.hour < 0.0;
        let low = 1.0 - (sky.sun.height.abs() as f32 / 14.0).min(1.0);
        if before_noon { low } else { 0.0 }
    } else {
        0.0
    };
    Weather {
        clouds: (clouds - 0.08).clamp(0.0, 0.75),
        fog: fog * 0.8,
        ..Weather::default()
    }
}

/// Rare small things. Numbers over 0 say that it is there, and are the seed of how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sights {
    /// Goes on slowly, and with it the clouds.
    pub drift: f32,
    pub birds: f32,
    pub trail: f32,
    /// From 0 to 1, how brightly a tent is lit.
    pub tent: f32,
    pub aurora: f32,
    pub shooting_star: f32,
}

/// What there is to see at `moment` under a sky that is `clouds` covered.
#[must_use]
pub fn sights(moment: i64, place: Place, sky: &Sky, clouds: f32) -> Sights {
    let sun = sky.sun.height;
    // A picture is good for some minutes; what passes by is in one or two of them.
    let slot = moment.div_euclid(5 * 60);
    // The night belongs to the evening it began in, by the sun and not by the clock.
    let night = day(moment, (place.longitude * 240.0) as i64 - DAY / 2);
    let clear = clouds < 0.5;
    let when = |on: bool, seed: u32| {
        if on {
            0.02 + 0.98 * part(slot, seed)
        } else {
            0.0
        }
    };

    let far_north = place.latitude.abs() > 55.0;
    let aurora = clear && one_in(if far_north { 5 } else { 40 }, night, 11);
    // Comes up and goes with the deep of the night.
    let dark = ((-sun - 12.0) / 10.0).clamp(0.0, 1.0) as f32;
    let tent = one_in(9, night, 12) && sky.sun.hour > 0.0;
    let dusk = ((2.0 - sun) / 6.0).clamp(0.0, 1.0) as f32;
    Sights {
        drift: (moment.rem_euclid(97 * DAY) as f32) / (9 * HOUR) as f32,
        birds: when(
            (-3.0..25.0).contains(&sun) && clouds < 0.8 && one_in(12, slot, 13),
            14,
        ),
        trail: when(sun > -4.0 && clear && one_in(14, slot, 15), 16),
        tent: if tent { dusk } else { 0.0 },
        aurora: if aurora {
            dark * (0.45 + 0.55 * drifting(moment, HOUR, 17))
        } else {
            0.0
        },
        shooting_star: when(sun < -12.0 && clear && one_in(16, slot, 18), 19),
    }
}

/// From 0 to 1, changing smoothly over `every` seconds.
fn drifting(moment: i64, every: i64, seed: u32) -> f32 {
    let (step, into) = (moment.div_euclid(every), moment.rem_euclid(every));
    let t = into as f32 / every as f32;
    let t = t * t * (3.0 - 2.0 * t);
    part(step, seed) * (1.0 - t) + part(step + 1, seed) * t
}

fn day(moment: i64, shift: i64) -> i64 {
    (moment + shift).div_euclid(DAY)
}

fn one_in(count: u32, step: i64, seed: u32) -> bool {
    part(step, seed) * (count as f32) < 1.0
}

/// A number from 0 to 1 that looks random and is the same for the same step.
fn part(step: i64, seed: u32) -> f32 {
    hash(step as i32, (step >> 32) as i32, seed) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::over;

    const PLACE: Place = Place {
        latitude: 52.5,
        longitude: 13.4,
    };
    const START: i64 = 1_798_000_000;

    #[test]
    fn a_year_has_a_little_of_everything_and_much_of_nothing() {
        let (mut seen, mut count) = ([0u32; 5], 0u32);
        for step in 0..365 * 24 * 12 {
            let moment = START + step * 300;
            let sky = over(PLACE, moment);
            let sights = sights(moment, PLACE, &sky, weather(moment, &sky).clouds);
            let there = [
                sights.birds,
                sights.trail,
                sights.tent,
                sights.aurora,
                sights.shooting_star,
            ];
            for (seen, there) in seen.iter_mut().zip(there) {
                assert!((0.0..=1.0).contains(&there));
                *seen += u32::from(there > 0.0);
            }
            count += 1;
        }
        assert!(
            seen.iter().all(|&seen| seen > 30 && seen < count / 10),
            "{seen:?}"
        );
    }

    #[test]
    fn the_weather_changes_without_jumps() {
        let at = |moment| weather(moment, &over(PLACE, moment));
        let foggy = (0..60 * 24 * 60).filter(|minute| {
            let (a, b) = (at(START + minute * 60), at(START + (minute + 1) * 60));
            assert!((a.clouds - b.clouds).abs() < 0.03);
            assert!(
                (a.fog - b.fog).abs() < 0.03
                    || day(START + minute * 60, 0) != day(START + (minute + 1) * 60, 0)
            );
            a.fog > 0.3
        });
        assert!(foggy.count() > 100);
    }
}
