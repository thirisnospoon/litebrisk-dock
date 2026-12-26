//! Mountains, islands and hills as grids of heights: ridges of noise, then rain that runs down
//! them, digs and leaves behind what it carried. That is what gives them gullies and fans.
//!
//! Finer relief and the ground between them are made by `heights.hlsl`.

use crate::Scene;

/// Points on a side of a finished grid.
pub const SIDE: usize = 2048;
/// Rain falls on coarse grids first, each twice as fine as the last.
const LEVELS: [Level; 3] = [
    Level::new(45_000, 140),
    Level::new(200_000, 120),
    Level::new(900_000, 90),
];
/// Heights are in this many of a cell while it rains, which the numbers below are tuned for.
const UNIT: f32 = 0.004;

#[derive(Debug, Clone, Copy)]
struct Level {
    drops: usize,
    /// How many cells a drop runs at most.
    life: usize,
}

impl Level {
    const fn new(drops: usize, life: usize) -> Self {
        Self { drops, life }
    }
}

/// A square of ground.
#[derive(Debug)]
pub struct Grid {
    /// The near left corner across and along, and the length of a side.
    pub place: [f32; 3],
    /// Row by row away from the eye.
    pub heights: Vec<f32>,
    /// How far each point lies below its surroundings, near, wider and widest, from -1 to 1 as
    /// signed bytes; the fourth is unused.
    pub hollows: Vec<[i8; 4]>,
}

/// How many grids a landscape has.
#[must_use]
pub fn count(scene: Scene) -> usize {
    squares(scene).len()
}

/// The grid at `index`. Takes some seconds.
#[must_use]
pub fn grid(scene: Scene, index: usize) -> Grid {
    let square = &squares(scene)[index];
    let heights = eroded(square, index);
    let hollows = hollows(&heights, square.size / SIDE as f32);
    Grid {
        place: [square.x, square.z, square.size],
        heights,
        hollows,
    }
}

#[derive(Debug, Clone, Copy)]
struct Square {
    x: f32,
    z: f32,
    size: f32,
    /// How much rain falls, 1 for the usual.
    rain: f32,
    land: Land,
}

#[derive(Debug, Clone, Copy)]
enum Land {
    Peaks(&'static [Peak]),
    /// Flat tops over steep walls, with what fell off them at the foot.
    Mesas(&'static [Peak]),
    /// Pillars of rock with woods on top.
    Towers(&'static [Peak]),
    /// Mountains that stand in water, with walls at their feet.
    Bluffs(&'static [Peak]),
    /// The end of a glacier: a wall over the water, and behind it the ice that comes down.
    Ice,
    Bergs(&'static [Peak]),
    /// A volcano: steeper towards the top, where a crater is.
    Cone(&'static Peak),
    /// The slope at the left edge of the mountains, close to the eye.
    Slope,
}

#[derive(Debug, Clone, Copy)]
struct Peak {
    x: f32,
    z: f32,
    height: f32,
    radius: f32,
    seed: u32,
    /// Where its arms run, in radians.
    turn: f32,
    /// Leaner towards the top, with its ridges standing out less near the summit.
    lean: bool,
}

const fn peak(x: f32, z: f32, height: f32, radius: f32, seed: u32, turn: f32) -> Peak {
    Peak {
        x,
        z,
        height,
        radius,
        seed,
        turn,
        lean: false,
    }
}

const fn square(x: f32, z: f32, size: f32, rain: f32, land: Land) -> Square {
    Square {
        x,
        z,
        size,
        rain,
        land,
    }
}

const SUMMIT: Peak = Peak {
    lean: true,
    ..peak(0.35, 14.5, 7.1, 8.3, 11, 0.9)
};

const MOUNTAINS: [Square; 3] = [
    square(
        -12.0,
        5.0,
        22.0,
        1.0,
        Land::Peaks(&[
            SUMMIT,
            peak(-2.0, 8.9, 1.5, 2.3, 23, 0.2),
            peak(-0.5, 10.0, 2.0, 2.4, 37, 1.9),
            peak(-8.4, 14.5, 2.5, 3.2, 41, 0.5),
            peak(5.2, 10.6, 1.1, 2.4, 47, 2.5),
        ]),
    ),
    square(
        -52.0,
        22.0,
        104.0,
        1.0,
        Land::Peaks(&[
            peak(-25.5, 32.0, 5.4, 10.0, 3, 0.1),
            peak(-15.5, 30.0, 4.6, 7.5, 5, 1.0),
            peak(21.0, 31.0, 4.9, 7.5, 7, 2.0),
            peak(28.5, 33.0, 4.6, 7.5, 9, 0.4),
            peak(15.8, 34.0, 3.7, 5.2, 13, 3.0),
            peak(-38.0, 42.0, 7.4, 14.0, 15, 1.2),
            peak(39.0, 46.0, 6.8, 14.0, 17, 2.2),
            peak(8.0, 58.0, 6.0, 16.0, 19, 0.7),
            peak(-12.0, 60.0, 6.6, 17.0, 21, 1.7),
        ]),
    ),
    square(-6.2, 0.9, 9.0, 0.7, Land::Slope),
];

const VOLCANO: [Square; 3] = [
    square(
        -11.5,
        4.5,
        26.0,
        0.8,
        Land::Cone(&peak(1.5, 17.0, 6.6, 11.0, 403, 0.6)),
    ),
    square(
        -52.0,
        26.0,
        104.0,
        1.0,
        Land::Peaks(&[
            peak(-27.0, 40.0, 4.4, 14.0, 409, 0.3),
            peak(-14.0, 52.0, 4.0, 13.0, 411, 1.3),
            peak(29.0, 42.0, 4.6, 14.0, 413, 2.1),
            peak(44.0, 56.0, 6.6, 17.0, 417, 0.9),
            peak(-46.0, 60.0, 7.0, 18.0, 419, 1.8),
        ]),
    ),
    square(
        -7.0,
        1.2,
        10.0,
        0.7,
        Land::Peaks(&[
            peak(-4.3, 4.6, 1.25, 2.3, 421, 0.5),
            peak(3.9, 5.4, 0.55, 1.7, 423, 1.9),
        ]),
    ),
];

const COAST: [Square; 3] = [
    square(
        -7.0,
        6.0,
        20.0,
        1.0,
        Land::Peaks(&[
            peak(4.6, 15.5, 4.3, 5.6, 103, 0.4),
            peak(7.6, 12.6, 2.3, 3.3, 107, 1.4),
            peak(1.4, 12.2, 1.1, 1.5, 109, 2.4),
            peak(-0.3, 13.4, 0.75, 0.9, 113, 0.9),
            peak(-4.4, 17.5, 1.5, 1.7, 127, 0.1),
        ]),
    ),
    square(
        -46.0,
        24.0,
        92.0,
        1.0,
        Land::Peaks(&[
            peak(-24.0, 38.0, 4.6, 12.0, 131, 0.3),
            peak(-34.0, 46.0, 7.0, 15.0, 137, 1.3),
            peak(-11.0, 52.0, 2.6, 9.0, 139, 2.3),
            peak(30.0, 44.0, 5.6, 13.0, 149, 0.8),
        ]),
    ),
    square(
        -6.4,
        1.4,
        8.0,
        0.7,
        Land::Peaks(&[
            peak(-3.5, 4.3, 1.05, 1.9, 151, 0.3),
            peak(-2.0, 5.5, 0.42, 0.75, 157, 1.2),
            peak(-1.2, 4.4, 0.20, 0.42, 163, 2.2),
        ]),
    ),
];

const CANYON: [Square; 3] = [
    square(
        -11.0,
        6.0,
        22.0,
        0.55,
        Land::Mesas(&[
            peak(-4.6, 13.5, 4.6, 3.5, 203, 0.4),
            peak(3.1, 17.0, 5.2, 3.6, 207, 1.1),
            peak(7.6, 13.2, 3.2, 2.5, 211, 2.0),
            peak(-0.7, 20.0, 3.6, 2.0, 213, 0.2),
        ]),
    ),
    square(
        -50.0,
        26.0,
        100.0,
        0.55,
        Land::Mesas(&[
            peak(-26.0, 42.0, 6.2, 15.0, 217, 0.5),
            peak(12.0, 52.0, 5.6, 14.0, 219, 1.5),
            peak(33.0, 44.0, 6.6, 13.0, 223, 2.5),
            peak(-7.0, 62.0, 6.4, 13.0, 227, 0.9),
        ]),
    ),
    square(
        -7.0,
        1.4,
        9.0,
        0.55,
        Land::Peaks(&[
            peak(-4.6, 4.8, 1.25, 2.6, 229, 0.4),
            peak(1.7, 8.0, 0.35, 1.5, 233, 1.4),
        ]),
    ),
];

const FOREST: [Square; 3] = [
    square(
        -14.0,
        6.0,
        28.0,
        0.8,
        Land::Peaks(&[
            peak(-7.5, 14.0, 2.7, 7.0, 303, 0.4),
            peak(8.5, 16.0, 3.3, 8.0, 307, 1.2),
            peak(1.0, 23.0, 3.5, 9.0, 311, 2.1),
        ]),
    ),
    square(
        -56.0,
        24.0,
        112.0,
        1.0,
        Land::Peaks(&[
            peak(-26.0, 40.0, 5.6, 17.0, 313, 0.2),
            peak(24.0, 44.0, 6.4, 18.0, 317, 1.3),
            peak(-4.0, 58.0, 8.4, 20.0, 331, 2.4),
            peak(-44.0, 62.0, 8.8, 20.0, 337, 0.7),
            peak(42.0, 66.0, 8.6, 22.0, 347, 1.7),
        ]),
    ),
    square(
        -8.0,
        1.0,
        16.0,
        0.6,
        Land::Peaks(&[
            peak(-4.2, 4.9, 1.0, 3.7, 349, 0.4),
            peak(4.0, 7.2, 0.7, 3.4, 353, 1.6),
        ]),
    ),
];

const PILLARS: [Square; 3] = [
    square(
        -13.0,
        8.0,
        26.0,
        0.35,
        Land::Towers(&[
            peak(-6.3, 12.6, 4.7, 1.15, 503, 0.0),
            peak(-4.4, 14.6, 5.6, 0.95, 509, 0.0),
            peak(-8.6, 15.5, 5.4, 1.30, 521, 0.0),
            peak(-2.2, 18.6, 4.8, 0.90, 523, 0.0),
            peak(0.4, 22.5, 5.9, 1.25, 541, 0.0),
            peak(2.9, 15.4, 5.2, 1.05, 547, 0.0),
            peak(4.5, 13.4, 4.2, 0.80, 557, 0.0),
            peak(5.3, 17.2, 6.3, 1.25, 563, 0.0),
            peak(8.4, 14.8, 4.9, 1.45, 569, 0.0),
            peak(10.2, 20.5, 5.8, 1.40, 571, 0.0),
            peak(-10.4, 22.5, 6.4, 1.60, 577, 0.0),
            peak(-5.2, 25.0, 6.0, 1.20, 587, 0.0),
            peak(-11.3, 17.8, 4.6, 1.05, 673, 0.0),
            peak(11.4, 16.0, 5.7, 1.00, 677, 0.0),
        ]),
    ),
    square(
        -50.0,
        27.0,
        100.0,
        0.35,
        Land::Towers(&[
            peak(-19.5, 33.0, 6.6, 2.4, 593, 0.0),
            peak(-13.0, 38.0, 7.4, 2.2, 599, 0.0),
            peak(-7.0, 35.0, 5.9, 1.8, 601, 0.0),
            peak(-2.0, 44.0, 7.6, 2.3, 607, 0.0),
            peak(4.5, 37.0, 6.4, 1.9, 613, 0.0),
            peak(10.5, 42.0, 8.0, 2.5, 617, 0.0),
            peak(16.5, 34.0, 7.0, 2.2, 619, 0.0),
            peak(23.0, 43.0, 7.6, 3.0, 631, 0.0),
            peak(-26.0, 48.0, 8.2, 3.6, 641, 0.0),
            peak(33.0, 52.0, 8.4, 4.0, 643, 0.0),
            peak(3.0, 60.0, 8.6, 4.2, 647, 0.0),
            peak(-14.0, 62.0, 8.8, 4.4, 653, 0.0),
        ]),
    ),
    square(
        -7.0,
        2.0,
        12.0,
        0.35,
        Land::Towers(&[
            peak(-3.6, 7.2, 3.05, 1.15, 659, 0.0),
            peak(3.9, 8.6, 2.5, 0.90, 661, 0.0),
        ]),
    ),
];

const FJORD: [Square; 3] = [
    square(
        -14.0,
        6.0,
        28.0,
        1.0,
        Land::Bluffs(&[
            peak(-9.2, 15.5, 5.6, 6.2, 701, 0.4),
            peak(-8.0, 25.5, 5.0, 5.4, 709, 1.7),
            peak(9.6, 18.0, 6.2, 6.8, 719, 1.1),
            peak(7.6, 28.0, 4.8, 5.2, 727, 2.6),
        ]),
    ),
    square(
        -56.0,
        30.0,
        112.0,
        1.0,
        Land::Bluffs(&[
            peak(-15.0, 42.0, 7.2, 12.5, 733, 0.2),
            peak(16.5, 45.0, 7.6, 13.0, 739, 1.4),
            peak(-2.0, 66.0, 7.4, 15.0, 743, 2.3),
            peak(-38.0, 56.0, 8.4, 18.0, 751, 0.8),
            peak(40.0, 60.0, 8.2, 19.0, 757, 1.9),
        ]),
    ),
    square(
        -7.4,
        1.6,
        9.0,
        0.7,
        Land::Peaks(&[
            peak(-4.2, 4.6, 1.25, 2.1, 761, 0.3),
            peak(-2.5, 5.9, 0.40, 0.80, 769, 1.2),
        ]),
    ),
];

const GLACIER: [Square; 3] = [
    square(-26.0, 11.0, 52.0, 0.35, Land::Ice),
    square(
        -60.0,
        21.0,
        120.0,
        1.0,
        Land::Peaks(&[
            peak(-24.0, 36.0, 7.0, 13.5, 809, 0.4),
            peak(27.0, 40.0, 7.6, 15.0, 811, 1.3),
            peak(-7.0, 62.0, 8.6, 17.0, 821, 2.2),
            peak(13.0, 70.0, 8.8, 17.0, 823, 0.8),
            peak(-46.0, 62.0, 8.8, 21.0, 827, 1.7),
            peak(48.0, 66.0, 8.6, 21.0, 829, 2.8),
        ]),
    ),
    square(
        -8.5,
        3.0,
        17.0,
        0.25,
        Land::Bergs(&[
            peak(-3.4, 7.8, 1.45, 1.35, 839, 2.7),
            peak(3.3, 10.6, 1.75, 1.60, 853, 0.6),
            peak(-0.6, 12.4, 0.75, 0.95, 857, 1.9),
            peak(5.7, 13.0, 0.95, 1.10, 859, 3.4),
            peak(-6.6, 12.8, 1.05, 1.30, 863, 0.2),
            peak(1.3, 6.5, 0.34, 0.48, 877, 1.1),
        ]),
    ),
];

const BASALT: [Square; 3] = [
    square(
        -14.0,
        8.0,
        28.0,
        0.5,
        Land::Bluffs(&[
            peak(-9.0, 15.5, 4.6, 5.6, 907, 0.5),
            peak(3.1, 17.0, 3.6, 0.95, 911, 1.1),
            peak(4.6, 18.4, 2.5, 0.70, 919, 0.2),
            peak(5.9, 17.4, 1.3, 0.55, 929, 2.2),
        ]),
    ),
    square(
        -46.0,
        26.0,
        92.0,
        1.0,
        Land::Bluffs(&[
            peak(-27.0, 40.0, 5.4, 13.0, 937, 0.3),
            peak(31.0, 52.0, 4.6, 14.0, 941, 1.4),
            peak(-38.0, 56.0, 6.8, 17.0, 947, 2.0),
        ]),
    ),
    square(
        -6.6,
        1.4,
        12.0,
        0.4,
        Land::Peaks(&[
            peak(-4.0, 5.4, 2.3, 2.6, 953, 0.4),
            peak(-1.9, 6.4, 0.65, 1.0, 967, 1.4),
            peak(1.5, 7.3, 0.35, 0.60, 971, 2.4),
            peak(3.0, 4.2, 0.55, 1.7, 977, 0.9),
            peak(0.4, 2.9, 0.26, 1.1, 983, 2.0),
            peak(4.3, 6.1, 0.95, 1.4, 991, 1.5),
        ]),
    ),
];

fn squares(scene: Scene) -> &'static [Square] {
    match scene {
        Scene::Mountains => &MOUNTAINS,
        Scene::Volcano => &VOLCANO,
        Scene::Coast => &COAST,
        Scene::Canyon => &CANYON,
        Scene::Forest => &FOREST,
        Scene::Pillars => &PILLARS,
        Scene::Fjord => &FJORD,
        Scene::Glacier => &GLACIER,
        Scene::Basalt => &BASALT,
    }
}

impl Land {
    fn height(self, x: f32, z: f32) -> f32 {
        let highest = |peaks: &[Peak], height: fn(&Peak, f32, f32) -> f32| {
            peaks
                .iter()
                .map(|peak| height(peak, x, z))
                .fold(0.0, f32::max)
        };
        match self {
            Self::Peaks(peaks) => {
                let height = highest(peaks, Peak::height);
                if height > 0.0 {
                    (height + 0.02 * fbm(x * 1.3, z * 1.3, 5, 5)).max(0.0)
                } else {
                    0.0
                }
            }
            Self::Mesas(peaks) => highest(peaks, Peak::mesa),
            Self::Towers(peaks) => highest(peaks, Peak::tower),
            Self::Bluffs(peaks) => highest(peaks, Peak::bluff),
            Self::Bergs(peaks) => highest(peaks, Peak::berg),
            Self::Cone(peak) => peak.cone(x, z),
            Self::Ice => {
                let front = 15.6 + 1.5 * (x * 0.24 + 0.6).sin() + 2.2 * fbm(x * 0.30, 4.0, 5, 801);
                let off = z - front - 0.5 * (ridges(x * 1.1, z * 1.1, 5, 803) - 0.42);
                if off <= 0.0 {
                    return 0.0;
                }
                let rough = ridges(x * 0.55, z * 0.55, 8, 805) - 0.42;
                let wall = 1.05 * smooth(0.0, 0.16, off) + 0.10 * off.min(20.0);
                (wall + 0.5 * rough * smooth(0.0, 1.5, off)) * (1.0 - smooth(20.0, 38.0, off))
            }
            Self::Slope => {
                let length = 1.22 - 0.52 * (x + 3.1) + 0.30 * fbm(x * 0.9, z * 0.9 + 3.0, 3, 61);
                let off = z - 3.55 + 0.35 * (x * 0.9).sin();
                let steep = if off > 0.0 { 0.75 } else { 0.42 };
                let base = (length * (-off * off * steep).exp()).max(0.0);
                let ridge = ridges(x * 0.95 + 5.0, z * 0.95, 9, 71) - 0.38;
                (base + ridge * 0.62 * smooth(0.0, 0.5, base)).max(0.0)
                    + 0.004 * fbm(x * 3.0, z * 3.0, 5, 83)
            }
        }
    }
}

impl Peak {
    /// Where a point is from the middle, 1 at the foot, on a base that is bent out of round.
    fn base(&self, x: f32, z: f32, bend: f32) -> Option<(f32, f32)> {
        let (u, v) = ((x - self.x) / self.radius, (z - self.z) / self.radius);
        if u * u + v * v > 2.0 {
            return None;
        }
        let fade = smooth(0.0, 0.25, u.hypot(v));
        let a = fbm(u * 1.9 + 7.0, v * 1.9, 4, self.seed) * bend * fade;
        let b = fbm(u * 1.9 - 3.0, v * 1.9 + 5.0, 4, self.seed + 50) * bend * fade;
        Some((u + a, v + b))
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        let Some((u, v)) = self.base(x, z, 0.26) else {
            return 0.0;
        };
        // A few arms run down from the summit.
        let away = u.hypot(v);
        let around = v.atan2(u) + self.turn;
        let wave = |count: f32, start: f32, bend: f32| {
            0.5 + 0.5 * (around * count + start + (away * bend).sin() * 0.55).cos()
        };
        let (arms, lesser) = (wave(3.0, 0.0, 3.0), wave(7.0, 2.0, 5.0));
        let foot = away * (1.13 - 0.20 * arms * arms - 0.09 * lesser * smooth(0.15, 0.5, away));
        let up = 1.0 - foot;
        if up <= 0.0 {
            return 0.0;
        }
        let (body, seed, calm, relief) = if self.lean {
            (0.42 * up + 0.58 * up.powf(2.1), 390, 0.42, 0.36)
        } else {
            (0.5 * up + 0.5 * up * up, 90, 0.22, 0.46)
        };
        let (across, along) = (x * 2.3 / self.radius, z * 2.3 / self.radius);
        let ridge = ridges(across + 3.0, along, 9, self.seed + seed) - 0.42;
        let shown = smooth(0.0, calm, away) * smooth(0.0, 0.35, up);
        let ridge = ridge * relief * shown * (0.35 + 0.65 * up.min(0.6) / 0.6);
        self.height * (body + ridge).max(0.0)
    }

    fn tower(&self, x: f32, z: f32) -> f32 {
        let Some((u, v)) = self.base(x, z, 0.55) else {
            return 0.0;
        };
        let (across, along) = (x * 3.6 / self.radius, z * 3.6 / self.radius);
        let cut = ridges(across, along, 6, self.seed + 90) - 0.42;
        let up = 1.0 - u.hypot(v) + 0.42 * cut;
        if up <= 0.0 {
            return 0.0;
        }
        let wall = 0.58 * smooth(0.0, 0.14, up)
            + 0.22 * smooth(0.18, 0.30, up)
            + 0.14 * smooth(0.36, 0.48, up)
            + 0.06 * up;
        self.height * wall
    }

    fn bluff(&self, x: f32, z: f32) -> f32 {
        let height = self.height(x, z) / self.height;
        let wall = 0.30 * smooth(0.0, 0.13, height) + 0.70 * height;
        self.height * wall
    }

    /// A block that has turned over: flat faces, the highest on one side.
    fn berg(&self, x: f32, z: f32) -> f32 {
        let Some((u, v)) = self.base(x, z, 0.50) else {
            return 0.0;
        };
        let up = 1.0 - u.hypot(v);
        if up <= 0.0 {
            return 0.0;
        }
        let (sin, cos) = self.turn.sin_cos();
        let (across, along) = (u * cos + v * sin, v * cos - u * sin);
        let slope = 0.42 + 0.55 * across;
        let other = 0.95 - 1.5 * across + 0.35 * along;
        let rough = ridges(
            x * 1.6 / self.radius,
            z * 1.6 / self.radius,
            6,
            self.seed + 90,
        ) - 0.42;
        let top = slope.min(other).max(0.10) + 0.22 * rough;
        self.height * smooth(0.0, 0.13, up) * top.max(0.06)
    }

    fn cone(&self, x: f32, z: f32) -> f32 {
        let Some((u, v)) = self.base(x, z, 0.10) else {
            return 0.0;
        };
        let away = u.hypot(v);
        let up = 1.0 - away;
        if up <= 0.0 {
            return 0.0;
        }
        // Rain and slides have cut the sides from the rim to the foot.
        let around = v.atan2(u) + 0.10 * fbm(x * 0.8, z * 0.8, 3, self.seed + 7);
        let (sin, cos) = around.sin_cos();
        let cuts = ridges(cos * 3.6 + 5.0, sin * 3.6 + away * 0.9, 6, self.seed + 90) - 0.42;
        let rough = ridges(x * 0.9 + 3.0, z * 0.9, 8, self.seed + 40) - 0.42;
        let shown = smooth(0.05, 0.22, away) * smooth(0.0, 0.3, up);
        let side = 0.36 * up + 0.64 * up.powf(2.7) + (0.15 * cuts + 0.07 * rough) * shown;
        // The rim is uneven, and lowest towards the eye.
        let rim = 0.055 + 0.012 * fbm(cos * 2.0, sin * 2.0, 3, self.seed + 3);
        let gap = 0.045 * smooth(0.55, 0.98, -sin);
        let top = 0.36 * (1.0 - rim) + 0.64 * (1.0 - rim).powf(2.7) - gap;
        let hole = top - 0.11 * smooth(rim, rim * 0.35, away);
        self.height * if away < rim { hole } else { side.min(top) }
    }

    fn mesa(&self, x: f32, z: f32) -> f32 {
        let Some((u, v)) = self.base(x, z, 0.75) else {
            return 0.0;
        };
        let away = u.hypot(v);
        let (across, along) = (x * 4.0 / self.radius, z * 4.0 / self.radius);
        // Gullies cut the walls into pillars.
        let cut = ridges(across, along, 6, self.seed + 90) - 0.42;
        let up = 1.0 - away + 0.24 * cut;
        if up <= 0.0 {
            return 0.0;
        }
        let rubble = 0.30 * smooth(0.0, 0.50, up).powf(1.4);
        let wall = 0.34 * smooth(0.40, 0.50, up)
            + 0.10 * smooth(0.50, 0.60, up)
            + 0.26 * smooth(0.60, 0.665, up);
        self.height * (rubble + wall)
    }
}

fn eroded(square: &Square, index: usize) -> Vec<f32> {
    let mut side = SIDE >> (LEVELS.len() - 1);
    let mut chance = Chance(88_172_645_463_325_252 + index as u64 * 977);
    let at = |i: usize, side: usize| {
        let cell = square.size / side as f32;
        ((i % side) as f32 * cell, (i / side) as f32 * cell, cell)
    };
    let mut heights: Vec<f32> = (0..side * side)
        .map(|i| {
            let (x, z, cell) = at(i, side);
            let (x, z) = (square.x + x + cell * 0.5, square.z + z + cell * 0.5);
            square.land.height(x, z) / cell * UNIT
        })
        .collect();
    for (level, rain) in LEVELS.iter().enumerate() {
        if level > 0 {
            heights = finer(&heights, side);
            side *= 2;
            for (i, height) in heights.iter_mut().enumerate() {
                let (x, z, cell) = at(i, side);
                let on_land = (*height * cell / UNIT * 1.5).min(1.0);
                let seed = 199 + level as u32;
                *height += 0.6 * UNIT * noise(x / cell / 5.0, z / cell / 5.0, seed) * on_land;
            }
        }
        let drops = (rain.drops as f32 * square.rain) as usize;
        rain_on(&mut heights, side, drops, rain.life, &mut chance);
        crumble(&mut heights, side);
    }
    let cell = square.size / side as f32;
    for height in &mut heights {
        *height *= cell / UNIT;
    }
    heights
}

/// Drops that fall by chance, run down, take ground where they are fast and leave it where they
/// slow down.
fn rain_on(heights: &mut [f32], side: usize, drops: usize, life: usize, chance: &mut Chance) {
    const REACH: i32 = 2;
    /// How much of the way a drop goes is where it went before.
    const KEEP: f32 = 0.06;
    let mut brush = Vec::new();
    for y in -REACH..=REACH {
        for x in -REACH..=REACH {
            let weight = REACH as f32 + 0.5 - (x as f32).hypot(y as f32);
            if weight > 0.0 {
                brush.push(((x + y * side as i32) as isize, weight));
            }
        }
    }
    let whole: f32 = brush.iter().map(|(_, weight)| weight).sum();
    let (first, last) = ((REACH + 1) as f32, (side as i32 - REACH - 2) as f32);
    let inside = |v: f32| v >= first && v < last;

    for _ in 0..drops {
        let mut x = first + chance.next() * (last - first);
        let mut y = first + chance.next() * (last - first);
        if heights[y as usize * side + x as usize] < 0.02 {
            continue;
        }
        let (mut dx, mut dy) = (0.0f32, 0.0f32);
        let (mut speed, mut water, mut carried) = (1.0f32, 1.0f32, 0.0f32);
        for _ in 0..life {
            let here = Spot::at(x, y, side);
            let old = here.read(heights);
            let (slope_x, slope_y) = here.slope(heights, side);
            dx = dx * KEEP - slope_x * (1.0 - KEEP);
            dy = dy * KEEP - slope_y * (1.0 - KEEP);
            let length = dx.hypot(dy);
            if length < 1e-9 {
                break;
            }
            dx /= length;
            dy /= length;
            x += dx;
            y += dy;
            if !inside(x) || !inside(y) {
                break;
            }
            let rise = Spot::at(x, y, side).read(heights) - old;
            let most = (-rise).max(0.0002) * speed * water * 4.0;
            if rise > 0.0 || carried > most {
                let left = if rise > 0.0 {
                    rise.min(carried)
                } else {
                    (carried - most) * 0.25
                };
                carried -= left;
                for (cell, share) in here.0 {
                    heights[cell] += left * share;
                }
            } else {
                let taken = ((most - carried) * 0.22).min(-rise);
                for &(offset, weight) in &brush {
                    let height = &mut heights[here.0[0].0.wrapping_add_signed(offset)];
                    let taken = (taken * weight / whole).min(height.max(0.0));
                    *height -= taken;
                    carried += taken;
                }
            }
            speed = (speed * speed - rise * 9.0).max(0.0).sqrt().min(4.0);
            water *= 0.985;
        }
    }
}

/// The four points of a grid around a place, with their shares in it.
struct Spot([(usize, f32); 4]);

impl Spot {
    fn at(x: f32, y: f32, side: usize) -> Self {
        let (column, row) = (x as usize, y as usize);
        let (u, v) = (x - column as f32, y - row as f32);
        let cell = row * side + column;
        Self([
            (cell, (1.0 - u) * (1.0 - v)),
            (cell + 1, u * (1.0 - v)),
            (cell + side, (1.0 - u) * v),
            (cell + side + 1, u * v),
        ])
    }

    fn read(&self, heights: &[f32]) -> f32 {
        self.0
            .iter()
            .map(|&(cell, share)| heights[cell] * share)
            .sum()
    }

    fn slope(&self, heights: &[f32], side: usize) -> (f32, f32) {
        let cell = self.0[0].0;
        let [a, b, c, d] = [cell, cell + 1, cell + side, cell + side + 1].map(|at| heights[at]);
        let (u, v) = (self.0[1].1 + self.0[3].1, self.0[2].1 + self.0[3].1);
        (
            (b - a) * (1.0 - v) + (d - c) * v,
            (c - a) * (1.0 - u) + (d - b) * u,
        )
    }
}

/// What is steeper than ground can stand slides down a little.
fn crumble(heights: &mut [f32], side: usize) {
    const STEEPEST: f32 = UNIT * 2.1;
    for _ in 0..2 {
        let before = heights.to_vec();
        for y in 1..side - 1 {
            for x in 1..side - 1 {
                let cell = y * side + x;
                let slides = |others: [usize; 4], steepest: f32| -> f32 {
                    others
                        .iter()
                        .map(|&other| {
                            let step = before[other] - before[cell];
                            (step - step.clamp(-steepest, steepest)) * 0.11
                        })
                        .sum()
                };
                heights[cell] += slides([cell - 1, cell + 1, cell - side, cell + side], STEEPEST)
                    + slides(
                        [
                            cell - side - 1,
                            cell - side + 1,
                            cell + side - 1,
                            cell + side + 1,
                        ],
                        STEEPEST * std::f32::consts::SQRT_2,
                    );
            }
        }
    }
}

/// The same ground on a grid twice as fine; heights count in cells, so they double.
fn finer(heights: &[f32], side: usize) -> Vec<f32> {
    let place = |i: usize| ((i as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, side as f32 - 1.001);
    (0..side * side * 4)
        .map(|i| 2.0 * Spot::at(place(i % (side * 2)), place(i / (side * 2)), side).read(heights))
        .collect()
}

fn hollows(heights: &[f32], cell: f32) -> Vec<[i8; 4]> {
    let mut hollows = vec![[0i8; 4]; heights.len()];
    for (part, radius) in [3usize, 12, 48].into_iter().enumerate() {
        let around = blurred(heights, radius);
        for ((hollow, around), height) in hollows.iter_mut().zip(around).zip(heights) {
            let depth = (around - height) / (radius as f32 * cell);
            hollow[part] = (depth.clamp(-1.0, 1.0) * 127.0).round() as i8;
        }
    }
    hollows
}

/// Averaged over a square of `radius` around, twice.
fn blurred(heights: &[f32], radius: usize) -> Vec<f32> {
    let mut from = heights.to_vec();
    let mut to = vec![0.0; from.len()];
    for down in [false, true, false, true] {
        for line in 0..SIDE {
            let at = |k: usize| {
                if down {
                    k * SIDE + line
                } else {
                    line * SIDE + k
                }
            };
            let mut sum = from[at(0)] * (radius as f32 + 1.0);
            sum += (0..radius).map(|k| from[at(k)]).sum::<f32>();
            for k in 0..SIDE {
                sum += from[at((k + radius).min(SIDE - 1))];
                sum -= from[at(k.saturating_sub(radius + 1))];
                to[at(k)] = sum / (2 * radius + 1) as f32;
            }
        }
        std::mem::swap(&mut from, &mut to);
    }
    from
}

/// Numbers from 0 to 1 that look random and are the same every time.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / 16_777_216.0
    }
}

pub(crate) fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ h >> 15
}

/// Smooth noise from -1 to 1.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (left, near) = (x.floor(), y.floor());
    let (u, v) = (x - left, y - near);
    let corner = |a: i32, b: i32| {
        let turn = hash(left as i32 + a, near as i32 + b, seed) as f32 / 4_294_967_296.0;
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        cos * (u - a as f32) + sin * (v - b as f32)
    };
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (s, t) = (ease(u), ease(v));
    mix(
        mix(corner(0, 0), corner(1, 0), s),
        mix(corner(0, 1), corner(1, 1), s),
        t,
    ) * 1.5
}

/// Turned between octaves, so that the grid of the noise does not show.
fn next_octave(x: f32, y: f32, finer: f32) -> (f32, f32) {
    ((x * 0.8 - y * 0.6) * finer, (x * 0.6 + y * 0.8) * finer)
}

fn fbm(mut x: f32, mut y: f32, octaves: u32, seed: u32) -> f32 {
    let (mut part, mut sum) = (0.5, 0.0);
    for octave in 0..octaves {
        sum += part * noise(x, y, seed + octave);
        (x, y) = next_octave(x, y, 2.03);
        part *= 0.5;
    }
    sum
}

fn ridges(mut x: f32, mut y: f32, octaves: u32, seed: u32) -> f32 {
    let (mut part, mut sum, mut weight) = (0.5, 0.0, 1.0f32);
    for octave in 0..octaves {
        let ridge = (1.0 - noise(x, y, seed + octave).abs() * 1.5).max(0.0);
        let ridge = ridge * ridge;
        sum += part * ridge * weight;
        weight = (ridge * 1.7).clamp(0.0, 1.0);
        (x, y) = next_octave(x, y, 2.05);
        part *= 0.5;
    }
    sum
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_digs_and_keeps_most_of_the_ground() {
        let side = 64;
        let cone = |i: usize| {
            let (x, y) = ((i % side) as f32 - 32.0, (i / side) as f32 - 32.0);
            (28.0 - x.hypot(y)).max(0.0) * UNIT * 8.0
        };
        let before: Vec<f32> = (0..side * side).map(cone).collect();
        let mut after = before.clone();
        rain_on(&mut after, side, 2000, 60, &mut Chance(7));
        crumble(&mut after, side);
        let (was, is): (f32, f32) = (before.iter().sum(), after.iter().sum());
        assert!(is < was && is > was * 0.7, "{was} {is}");
        assert!(after.iter().all(|height| height.is_finite()));
        assert!(after != before);
    }

    #[test]
    fn a_finer_grid_shows_the_same_ground() {
        let flat = finer(&[3.0; 64], 8);
        assert_eq!(flat.len(), 256);
        assert!(flat.iter().all(|height| (height - 6.0).abs() < 1e-5));
    }

    #[test]
    fn the_main_summit_stands_over_its_foot() {
        assert!(SUMMIT.height(SUMMIT.x, SUMMIT.z) > 5.0);
        assert!(SUMMIT.height(SUMMIT.x + 20.0, SUMMIT.z).abs() < f32::EPSILON);
    }
}
