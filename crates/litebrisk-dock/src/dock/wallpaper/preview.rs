//! What stands on the desktop until the first picture of a landscape is drawn: its small picture
//! from the settings, large and out of focus.

use std::fs;
use std::path::Path;

use platform::pictures::{self, Png};
use platform::shell::Pixels;
use store::settings::Landscape;

/// The landscapes side by side, in the order of [`Landscape::ALL`].
pub(crate) const LANDSCAPES: &[u8] = include_bytes!("../../../../../assets/landscapes.jpg");

/// Windows enlarges it to the screen, which out of focus shows nothing.
const SIZE: (u32, u32) = (640, 400);

/// Writes the picture of `landscape` to `path`.
pub(super) fn write(landscape: Landscape, path: &Path) -> Result<(), String> {
    let all = pictures::read_bytes(LANDSCAPES).map_err(|error| error.to_string())?;
    let index = Landscape::ALL.iter().position(|&one| one == landscape);
    let rows = enlarged(&all, index.unwrap_or(0), Landscape::ALL.len());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| error.kind().to_string())?;
    }
    let failed = |error: platform::Error| error.to_string();
    let mut png = Png::create(&path.to_string_lossy(), SIZE).map_err(failed)?;
    png.write(&rows).map_err(failed)?;
    png.finish().map_err(failed)
}

/// The part at `index` of `count` that stand side by side, in [`SIZE`].
fn enlarged(all: &Pixels, index: usize, count: usize) -> Vec<u8> {
    let (width, height) = (all.width as usize / count, all.height as usize);
    let across = weights(SIZE.0 as usize, width);
    let down = weights(SIZE.1 as usize, height);
    let mut rows = Vec::with_capacity(across.len() * down.len() * 4);
    for (tops, by_row) in &down {
        for (lefts, by_column) in &across {
            let mut sum = [0.0; 4];
            for (y, a) in tops.iter().zip(by_row) {
                for (x, b) in lefts.iter().zip(by_column) {
                    let at = (y * all.width as usize + index * width + x) * 4;
                    for (sum, part) in sum.iter_mut().zip(&all.data[at..at + 4]) {
                        *sum += a * b * f32::from(*part);
                    }
                }
            }
            rows.extend(sum.map(|part| part.round() as u8));
        }
    }
    rows
}

/// For each of `large` points the four of `small` it is mixed from, and their shares: a cubic
/// that is smooth everywhere.
fn weights(large: usize, small: usize) -> Vec<([usize; 4], [f32; 4])> {
    (0..large)
        .map(|i| {
            let at = (i as f32 + 0.5) * small as f32 / large as f32 - 0.5;
            let t = at - at.floor();
            let from = at.floor() as isize - 1;
            let points = [0, 1, 2, 3].map(|k| (from + k).clamp(0, small as isize - 1) as usize);
            let left = 1.0 - t;
            let shares = [
                left * left * left,
                3.0 * t * t * t - 6.0 * t * t + 4.0,
                3.0 * left * left * left - 6.0 * left * left + 4.0,
                t * t * t,
            ];
            (points, shares.map(|share| share / 6.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_only_the_colours_of_its_part() {
        let data = (0..2 * 6).flat_map(|i| if i % 6 < 3 { [10; 4] } else { [200; 4] });
        let all = Pixels {
            width: 6,
            height: 2,
            data: data.collect(),
        };
        let size = (SIZE.0 * SIZE.1 * 4) as usize;
        assert_eq!(enlarged(&all, 0, 2), vec![10; size]);
        assert_eq!(enlarged(&all, 1, 2), vec![200; size]);
    }
}
