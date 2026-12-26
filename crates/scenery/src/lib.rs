//! The landscapes of the living wallpaper (ADR 0033): their shapes, the light of a moment and
//! the shaders that put one on the other. No I/O and no Windows: the app gives the shaders to
//! the graphics card.

pub mod chance;
pub mod light;
pub mod shaders;
pub mod shape;
pub mod sky;
pub mod terrain;

use serde::{Deserialize, Serialize};

/// What the picture shows. Counted as in `shaders/common.hlsli`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    #[default]
    Mountains,
    Volcano,
    Coast,
    Canyon,
    Forest,
    Pillars,
    Fjord,
    Glacier,
    Basalt,
}

impl Scene {
    pub const ALL: [Self; 9] = [
        Self::Mountains,
        Self::Volcano,
        Self::Coast,
        Self::Canyon,
        Self::Forest,
        Self::Pillars,
        Self::Fjord,
        Self::Glacier,
        Self::Basalt,
    ];

    fn index(self) -> usize {
        self as usize
    }

    /// The name of the file its shape is kept in.
    #[must_use]
    pub fn shape_file(self) -> &'static str {
        match self {
            Self::Mountains => "shape-mountains",
            Self::Volcano => "shape-volcano",
            Self::Coast => "shape-coast",
            Self::Canyon => "shape-canyon",
            Self::Forest => "shape-forest",
            Self::Pillars => "shape-pillars",
            Self::Fjord => "shape-fjord",
            Self::Glacier => "shape-glacier",
            Self::Basalt => "shape-basalt",
        }
    }
}

/// What the drawing process is asked for: one line of JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub scene: Scene,
    pub width: u32,
    pub height: u32,
    /// Someone waits for the first picture.
    pub eager: bool,
    pub pictures: Vec<Picture>,
}

impl Job {
    /// Longer lines were not written by the dock.
    const LONGEST_LINE: usize = 64 * 1024;

    #[must_use]
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("numbers and names always become JSON")
    }

    #[must_use]
    pub fn from_line(line: &str) -> Option<Self> {
        (line.len() <= Self::LONGEST_LINE)
            .then(|| serde_json::from_str(line).ok())
            .flatten()
    }
}

/// One picture to draw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// The moment it is for, in seconds since 1970. Its file is named after it.
    pub moment: i64,
    pub light: light::Light,
}
