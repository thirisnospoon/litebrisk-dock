//! The light of a moment, as `shaders/light.hlsl` reads it.

use serde::{Deserialize, Serialize};

use crate::chance::{Sights, Weather};
use crate::sky::{Sky, towards};

type Color = [f32; 3];

/// The constants of `light.hlsl`, in their order there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Light(pub [[f32; 4]; 15]);

/// The colours of the sky with the sun at one height, without clouds.
#[derive(Debug, Clone, Copy)]
struct Tone {
    height: f32,
    sun: Color,
    top: Color,
    middle: Color,
    low: Color,
    fog: Color,
    glow: Color,
    ambient: Color,
    /// How thick the haze is.
    haze: f32,
    exposure: f32,
}

const NIGHT: Tone = Tone {
    height: -18.0,
    sun: [0.0; 3],
    top: [0.0022, 0.0045, 0.011],
    middle: [0.006, 0.012, 0.028],
    low: [0.042, 0.066, 0.125],
    fog: [0.026, 0.051, 0.108],
    glow: [0.03, 0.06, 0.12],
    ambient: [0.022, 0.038, 0.074],
    haze: 0.62,
    exposure: 1.15,
};

const NOON: Tone = Tone {
    height: 50.0,
    sun: [2.1, 1.98, 1.80],
    top: [0.035, 0.13, 0.36],
    middle: [0.10, 0.27, 0.58],
    low: [0.50, 0.66, 0.80],
    fog: [0.44, 0.58, 0.74],
    glow: [0.05, 0.05, 0.04],
    ambient: [0.17, 0.26, 0.42],
    haze: 0.28,
    exposure: 0.54,
};

const EVENING: [Tone; 7] = [
    NIGHT,
    Tone {
        height: -9.0,
        sun: [0.0; 3],
        top: [0.005, 0.01, 0.03],
        middle: [0.02, 0.032, 0.085],
        low: [0.21, 0.135, 0.15],
        fog: [0.055, 0.062, 0.12],
        glow: [0.2, 0.09, 0.07],
        ambient: [0.026, 0.036, 0.078],
        haze: 0.50,
        exposure: 1.02,
    },
    Tone {
        height: -4.0,
        sun: [1.0, 0.42, 0.34],
        top: [0.01, 0.022, 0.072],
        middle: [0.06, 0.07, 0.165],
        low: [0.66, 0.3, 0.2],
        fog: [0.135, 0.105, 0.165],
        glow: [0.6, 0.22, 0.11],
        ambient: [0.036, 0.046, 0.095],
        haze: 0.48,
        exposure: 0.95,
    },
    Tone {
        height: 2.0,
        sun: [2.6, 0.72, 0.26],
        top: [0.022, 0.04, 0.115],
        middle: [0.17, 0.125, 0.17],
        low: [0.95, 0.4, 0.15],
        fog: [0.26, 0.135, 0.125],
        glow: [0.95, 0.32, 0.08],
        ambient: [0.066, 0.066, 0.115],
        haze: 0.48,
        exposure: 0.92,
    },
    Tone {
        height: 11.0,
        sun: [2.7, 1.45, 0.55],
        top: [0.05, 0.13, 0.24],
        middle: [0.32, 0.32, 0.30],
        low: [0.98, 0.68, 0.34],
        fog: [0.55, 0.38, 0.22],
        glow: [0.60, 0.30, 0.08],
        ambient: [0.11, 0.13, 0.19],
        haze: 0.40,
        exposure: 0.78,
    },
    Tone {
        height: 24.0,
        sun: [2.35, 1.90, 1.40],
        top: [0.040, 0.13, 0.33],
        middle: [0.15, 0.30, 0.52],
        low: [0.66, 0.69, 0.68],
        fog: [0.48, 0.55, 0.62],
        glow: [0.16, 0.12, 0.07],
        ambient: [0.155, 0.22, 0.34],
        haze: 0.34,
        exposure: 0.66,
    },
    NOON,
];

const MORNING: [Tone; 7] = [
    NIGHT,
    Tone {
        height: -9.0,
        sun: [0.0; 3],
        top: [0.007, 0.012, 0.036],
        middle: [0.030, 0.035, 0.085],
        low: [0.17, 0.13, 0.17],
        fog: [0.075, 0.080, 0.155],
        glow: [0.12, 0.07, 0.12],
        ambient: [0.033, 0.042, 0.088],
        haze: 0.54,
        exposure: 1.02,
    },
    Tone {
        height: -4.0,
        sun: [1.5, 0.70, 0.62],
        top: [0.028, 0.042, 0.12],
        middle: [0.11, 0.13, 0.23],
        low: [0.58, 0.36, 0.32],
        fog: [0.23, 0.17, 0.25],
        glow: [0.42, 0.19, 0.16],
        ambient: [0.068, 0.072, 0.135],
        haze: 0.54,
        exposure: 0.92,
    },
    Tone {
        height: 3.0,
        sun: [2.1, 1.05, 0.72],
        top: [0.07, 0.10, 0.24],
        middle: [0.33, 0.27, 0.42],
        low: [0.98, 0.56, 0.48],
        fog: [0.46, 0.32, 0.40],
        glow: [0.75, 0.34, 0.20],
        ambient: [0.13, 0.13, 0.22],
        haze: 0.52,
        exposure: 0.82,
    },
    Tone {
        height: 13.0,
        sun: [2.3, 1.75, 1.25],
        top: [0.06, 0.17, 0.36],
        middle: [0.22, 0.40, 0.58],
        low: [0.82, 0.78, 0.70],
        fog: [0.52, 0.60, 0.66],
        glow: [0.28, 0.20, 0.10],
        ambient: [0.15, 0.21, 0.32],
        haze: 0.42,
        exposure: 0.72,
    },
    Tone {
        height: 26.0,
        sun: [2.25, 1.95, 1.60],
        top: [0.042, 0.14, 0.35],
        middle: [0.14, 0.31, 0.57],
        low: [0.60, 0.69, 0.76],
        fog: [0.47, 0.58, 0.70],
        glow: [0.12, 0.10, 0.06],
        ambient: [0.16, 0.24, 0.38],
        haze: 0.34,
        exposure: 0.65,
    },
    NOON,
];

const MOONLIGHT: Color = [0.19, 0.31, 0.54];
/// Without a moon the ground still has shape, by the light of the stars.
const STARLIGHT: f32 = 0.36;

impl Tone {
    /// With the sun at `height` and at `hour` on its way: by noon and by midnight the morning's
    /// light has gone over into the evening's.
    fn at(height: f32, hour: f32) -> Self {
        let evening = smooth(-0.4, 0.4, hour.sin());
        Self::of(&MORNING, height).towards(&Self::of(&EVENING, height), evening)
    }

    fn of(tones: &[Self; 7], height: f32) -> Self {
        let above = tones.partition_point(|tone| tone.height < height);
        if above == 0 {
            return tones[0];
        }
        let Some(b) = tones.get(above) else {
            return tones[tones.len() - 1];
        };
        let a = tones[above - 1];
        a.towards(b, (height - a.height) / (b.height - a.height))
    }

    /// `t` of the way from this to `b`.
    fn towards(&self, b: &Self, t: f32) -> Self {
        // Light spans hundreds of times from night to day, so it goes over by its logarithm.
        let color = |a: Color, b: Color| -> Color {
            std::array::from_fn(|i| {
                const NONE: f32 = 0.002;
                ((a[i] + NONE).ln() * (1.0 - t) + (b[i] + NONE).ln() * t).exp() - NONE
            })
        };
        Self {
            height: mix(self.height, b.height, t),
            sun: color(self.sun, b.sun),
            top: color(self.top, b.top),
            middle: color(self.middle, b.middle),
            low: color(self.low, b.low),
            fog: color(self.fog, b.fog),
            glow: color(self.glow, b.glow),
            ambient: color(self.ambient, b.ambient),
            haze: mix(self.haze, b.haze, t),
            exposure: mix(self.exposure, b.exposure, t),
        }
    }

    /// The same under clouds: greyer, with no sun and less light.
    fn covered(self, clouds: f32) -> Self {
        let covered = smooth(0.45, 0.95, clouds);
        let grey = luminance(self.low) * 0.45 + luminance(self.middle) * 0.55;
        let towards = |color: Color, tint: Color, light: f32, part: f32| -> Color {
            // A third of the hour's own hue is left.
            let own = 1.0 / luminance(color).max(1e-4);
            std::array::from_fn(|i| {
                let hue = mix(tint[i], (color[i] * own).min(2.0), 0.33);
                mix(color[i], grey * hue * light, part * covered)
            })
        };
        Self {
            sun: scaled(self.sun, 1.0 - 0.94 * covered),
            top: towards(self.top, [0.92, 0.98, 1.10], 0.62, 0.92),
            middle: towards(self.middle, [0.94, 0.99, 1.07], 0.85, 0.92),
            low: towards(self.low, [0.98, 1.0, 1.02], 1.05, 0.88),
            fog: towards(self.fog, [0.95, 1.0, 1.06], 0.95, 0.88),
            glow: scaled(self.glow, 1.0 - 0.94 * covered),
            ambient: towards(self.ambient, [0.94, 1.0, 1.10], 1.05, 0.80),
            haze: self.haze + 0.35 * covered,
            ..self
        }
    }
}

impl Light {
    #[must_use]
    pub fn new(sky: &Sky, weather: Weather, sights: &Sights) -> Self {
        let height = sky.sun.height as f32;
        let clear = Tone::at(height, sky.sun.hour as f32);
        let tone = clear.covered(weather.clouds);

        let sun = sky.sun.direction();
        let moon = sky.moon.direction();
        let full = 0.5 - 0.5 * (sky.phase as f32 * std::f32::consts::TAU).cos();
        let dark = smooth(-4.0, -11.0, height);
        let by_sun = smooth(-1.8, 1.2, height);
        let by_moon = dark * smooth(-0.5, 9.0, sky.moon.height as f32) * full.powf(1.4);
        let by_stars = dark * STARLIGHT * (1.0 - by_moon);
        // The lights share one direction, which goes over from one to the other.
        let stars = towards(-105.0, 27.0);
        const NONE: f32 = 0.001;
        let sum = std::array::from_fn(|i| {
            sun[i] * by_sun + moon[i] * by_moon + stars[i] * (by_stars + NONE)
        });
        let key = unit(sum);
        // Where they shine against each other the direction turns around, and nothing shines.
        let agree = length(sum) / (by_sun + by_moon + by_stars + NONE);
        let shaded = 1.0 - 0.9 * smooth(0.45, 0.95, weather.clouds);
        let key_color = std::array::from_fn(|i| {
            (tone.sun[i] * by_sun + MOONLIGHT[i] * (by_moon * 1.05 + by_stars) * shaded) * agree
        });
        // A moonless night is darker, though not so much that nothing is seen.
        let ambient = scaled(tone.ambient, 1.0 - 0.25 * dark * (1.0 - by_moon));
        let cloud = std::array::from_fn(|i| {
            tone.sun[i] * by_sun * 0.32 + key_color[i] * dark * 0.05 + tone.low[i] * 0.6
        });
        let stars_shown = smooth(-6.0, -14.0, height) * (1.0 - 0.45 * by_moon);
        let moon_age = if sky.moon.height > -2.0 && height < 12.0 {
            sky.phase as f32
        } else {
            -1.0
        };

        Self([
            with(sun, sky.stars as f32),
            with(key, 0.0),
            with(key_color, 0.0),
            with(tone.top, 0.0),
            with(tone.middle, 0.0),
            with(tone.low, 0.0),
            with(tone.fog, tone.haze * (1.0 + 4.0 * weather.fog)),
            with(tone.glow, 0.0),
            with(ambient, 0.0),
            with(cloud, weather.clouds),
            with(clear.sun, smooth(-3.0, 0.5, height)),
            with(moon, moon_age),
            [
                stars_shown,
                smooth(-11.0, -18.0, height) * (1.0 - 0.8 * by_moon),
                sights.aurora,
                sights.shooting_star,
            ],
            [tone.exposure, weather.snow, weather.rain, weather.lying],
            [sights.drift, sights.birds, sights.trail, sights.tent],
        ])
    }
}

fn with([x, y, z]: Color, w: f32) -> [f32; 4] {
    [x, y, z, w]
}

fn scaled(color: Color, by: f32) -> Color {
    color.map(|part| part * by)
}

fn luminance([red, green, blue]: Color) -> f32 {
    red * 0.21 + green * 0.72 + blue * 0.07
}

fn unit(v: Color) -> Color {
    scaled(v, 1.0 / length(v).max(1e-6))
}

fn length(v: Color) -> f32 {
    v.iter().map(|part| part * part).sum::<f32>().sqrt()
}

fn mix(a: f32, b: f32, part: f32) -> f32 {
    a + (b - a) * part
}

/// From 0 at `from` to 1 at `to`, which may be the smaller one.
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chance::{sights, weather};
    use crate::sky::{Place, over};

    #[test]
    fn the_light_of_a_week_changes_without_jumps() {
        let place = Place {
            latitude: 52.5,
            longitude: 13.4,
        };
        let at = |minute: i64| {
            let moment = 1_798_000_000 + minute * 60;
            let sky = over(place, moment);
            let weather = weather(moment, &sky);
            Light::new(&sky, weather, &sights(moment, place, &sky, weather.clouds))
        };
        // The direction of the light, its colour and the sky.
        const SMOOTH: std::ops::Range<usize> = 1..9;
        let mut before = at(0);
        for minute in 1..7 * 1440 {
            let light = at(minute);
            assert!(light.0.as_flattened().iter().all(|part| part.is_finite()));
            for row in SMOOTH {
                let step: f32 = (0..3)
                    .map(|i| (light.0[row][i] - before.0[row][i]).abs())
                    .sum();
                // The sun loses about a tenth of its light a minute as it sets. While nothing shines the direction may turn: no shadow shows it.
                let brightness: f32 = light.0[2].iter().sum();
                let turns = row == 1 && brightness < 0.06;
                assert!(
                    turns || step < 0.3,
                    "minute {minute}, row {row}: {step} {brightness}"
                );
            }
            before = light;
        }
    }

    #[test]
    fn it_goes_through_json_unchanged() {
        let sky = over(
            Place {
                latitude: 1.0,
                longitude: 2.0,
            },
            1_798_000_000,
        );
        let light = Light::new(&sky, Weather::default(), &Sights::default());
        let json = serde_json::to_string(&light).unwrap();
        assert_eq!(serde_json::from_str::<Light>(&json).unwrap(), light);
    }
}
