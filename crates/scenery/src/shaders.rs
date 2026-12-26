//! The compiled shaders, packed by the build script.

use crate::Scene;

/// Packed with `platform::compression::Method::Small`.
pub const PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shaders.bin"));

include!(concat!(env!("OUT_DIR"), "/sizes.rs"));

/// The steps of drawing. Counted as in `build.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// The height map, from the grids of [`terrain`](crate::terrain).
    Heights,
    /// What every point of the picture shows.
    Shape,
    /// The light on it.
    Light,
}

/// How many bytes [`PACKED`] unpacks to.
#[must_use]
pub fn size() -> usize {
    SIZES.iter().sum()
}

/// The code of a pass in what was unpacked.
#[must_use]
pub fn code(unpacked: &[u8], scene: Scene, pass: Pass) -> &[u8] {
    let index = scene.index() * 3 + pass as usize;
    let start: usize = SIZES[..index].iter().sum();
    &unpacked[start..start + SIZES[index]]
}
