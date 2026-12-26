//! The file a landscape's shape is kept in: a header, then packed blocks, each after its length.
//! The first block is the height map the shadows are looked up in, the others are the picture
//! from the top, [`ROWS`] rows each.

use std::io::{self, Read, Write};

use crate::Scene;
use crate::shaders::SHAPES;

/// Bytes of one point (`POINT_SIZE` in the shaders).
pub const POINT: usize = 16;
/// Rows of the picture that are worked on at a time: what the graphics card holds of it.
pub const ROWS: u32 = 64;
/// Points on a side of the height map for the shadows.
pub const SHADOWS: u32 = 2048;
/// Points on a side of the height map the shape is made with.
pub const HEIGHTS: u32 = 4096;
/// Changes with the format of the file.
const VERSION: u32 = 2;
const HEADER: usize = 28;
const MAGIC: [u8; 4] = *b"LBSH";
/// Points looked at in a whole picture: four per pixel on a common screen, fewer on a large one.
const POINTS: u32 = 9_300_000;
/// Wider or higher pictures are drawn at this and made larger by Windows.
const LONGEST: u32 = 5120;

/// What a shape is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub scene: Scene,
    pub width: u32,
    pub height: u32,
}

impl Header {
    /// For a screen of `width` by `height` pixels.
    #[must_use]
    pub fn new(scene: Scene, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(64), height.max(64));
        let scale = (f64::from(LONGEST) / f64::from(width.max(height))).min(1.0);
        let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(64);
        Self {
            scene,
            width: side(width),
            height: side(height),
        }
    }

    /// Points per pixel.
    #[must_use]
    pub fn samples(&self) -> u32 {
        (POINTS / (self.width * self.height)).clamp(1, 4)
    }

    /// The first row of each strip, and how many rows it has.
    pub fn strips(&self) -> impl Iterator<Item = (u32, u32)> + use<> {
        let height = self.height;
        (0..height)
            .step_by(ROWS as usize)
            .map(move |first| (first, ROWS.min(height - first)))
    }

    /// Bytes of a full strip.
    #[must_use]
    pub fn strip(&self) -> usize {
        (self.width * ROWS * self.samples()) as usize * POINT
    }

    fn bytes(&self) -> [u8; HEADER] {
        let mut bytes = [0; HEADER];
        bytes[..4].copy_from_slice(&MAGIC);
        let numbers = [
            VERSION,
            SHAPES[self.scene.index()],
            self.scene.index() as u32,
            self.width,
            self.height,
            self.samples(),
        ];
        for (into, number) in bytes[4..].as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
            *into = number.to_le_bytes();
        }
        bytes
    }

    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        to.write_all(&self.bytes())
    }

    /// Whether what `from` begins with is a shape for this.
    pub fn matches(&self, from: &mut impl Read) -> io::Result<bool> {
        let mut bytes = [0; HEADER];
        from.read_exact(&mut bytes)?;
        Ok(bytes == self.bytes())
    }
}

pub fn write_block(to: &mut impl Write, packed: &[u8]) -> io::Result<()> {
    to.write_all(&(packed.len() as u32).to_le_bytes())?;
    to.write_all(packed)
}

/// The next block, at most `most` bytes: packed bytes are never much more than unpacked ones.
pub fn read_block(from: &mut impl Read, most: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > most {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut packed = vec![0; length];
    from.read_exact(&mut packed)?;
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_is_good_only_for_what_it_was_made_for() {
        let made = Header::new(Scene::Coast, 1920, 1200);
        let mut file = Vec::new();
        made.write(&mut file).unwrap();
        assert!(made.matches(&mut &file[..]).unwrap());
        for other in [
            Header::new(Scene::Volcano, 1920, 1200),
            Header::new(Scene::Coast, 1920, 1080),
        ] {
            assert!(!other.matches(&mut &file[..]).unwrap());
        }
        assert!(made.matches(&mut &file[..20]).is_err());
    }

    #[test]
    fn strips_cover_the_picture() {
        let header = Header::new(Scene::Mountains, 1920, 1080);
        assert_eq!(header.samples(), 4);
        assert_eq!(header.strips().map(|(_, rows)| rows).sum::<u32>(), 1080);
        assert_eq!(header.strips().last(), Some((1024, 56)));
    }

    #[test]
    fn a_very_large_screen_gets_a_smaller_picture() {
        let header = Header::new(Scene::Mountains, 7680, 4320);
        assert_eq!((header.width, header.height), (5120, 2880));
        assert_eq!(header.samples(), 1);
    }

    #[test]
    fn blocks_come_back_and_a_damaged_length_does_not_fill_the_memory() {
        let mut file = Vec::new();
        write_block(&mut file, b"abc").unwrap();
        assert_eq!(read_block(&mut &file[..], 10).unwrap(), b"abc");
        assert!(read_block(&mut &file[..], 2).is_err());
        assert!(read_block(&mut &file[..5], 10).is_err());
    }
}
