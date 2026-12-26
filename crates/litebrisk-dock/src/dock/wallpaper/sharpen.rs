//! Gives edges back the contrast that averaging the points of a pixel takes from them, as cameras
//! do.

/// How much of a pixel's difference from its four neighbours is added to it.
const STRENGTH: i32 = 26;
const WHOLE: i32 = 100;
/// The most that is added, or a dark ridge gets a bright line around it; and the part of a
/// pixel's own light that may be, or a star gets a dark one.
const MOST: i32 = 16;
const PART: i32 = 8;

/// Sharpens a picture that comes and goes in strips.
#[derive(Debug)]
pub(super) struct Sharpen {
    /// Bytes in a row, four to a pixel.
    row: usize,
    /// The rows that wait for the one below them, with the one above them.
    held: Vec<u8>,
    done: Vec<u8>,
    begun: bool,
}

impl Sharpen {
    pub(super) fn new(width: u32) -> Self {
        Self {
            row: width as usize * 4,
            held: Vec::new(),
            done: Vec::new(),
            begun: false,
        }
    }

    /// Takes the next rows, whole ones, and returns those that are done.
    pub(super) fn push(&mut self, rows: &[u8]) -> &[u8] {
        self.done.clear();
        if !self.begun && !rows.is_empty() {
            self.begun = true;
            self.held.extend_from_slice(&rows[..self.row]);
        }
        self.held.extend_from_slice(rows);
        let count = self.held.len() / self.row;
        for middle in 1..count.saturating_sub(1) {
            self.sharpen(middle);
        }
        self.held.drain(..count.saturating_sub(2) * self.row);
        &self.done
    }

    /// The last row.
    pub(super) fn finish(&mut self) -> &[u8] {
        let last = self
            .held
            .split_off(self.held.len().saturating_sub(self.row));
        self.held.extend_from_slice(&last);
        self.push(&last)
    }

    fn sharpen(&mut self, middle: usize) {
        let at = |row: usize| &self.held[row * self.row..(row + 1) * self.row];
        let (above, own, below) = (at(middle - 1), at(middle), at(middle + 1));
        let end = self.row - 4;
        for x in (0..self.row).step_by(4) {
            let around = luminance(&above[x..])
                + luminance(&below[x..])
                + luminance(&own[x.saturating_sub(4)..])
                + luminance(&own[(x + 4).min(end)..]);
            let light = luminance(&own[x..]);
            let more = (light * 4 - around) * STRENGTH / (WHOLE * 256);
            let most = (light / (256 * PART)).min(MOST);
            let more = more.clamp(-most, most);
            let [b, g, r] = [0, 1, 2].map(|i| (i32::from(own[x + i]) + more).clamp(0, 255) as u8);
            self.done.extend_from_slice(&[b, g, r, own[x + 3]]);
        }
    }
}

/// In 256ths.
fn luminance(pixel: &[u8]) -> i32 {
    i32::from(pixel[0]) * 18 + i32::from(pixel[1]) * 184 + i32::from(pixel[2]) * 54
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize) -> Vec<u8> {
        (0..height * width)
            .flat_map(|i| {
                let bright = if (i % width) < width / 2 { 60 } else { 160 };
                [bright, bright, (i / width) as u8, 255]
            })
            .collect()
    }

    fn whole(all: &[u8], width: usize, strips: &[usize]) -> Vec<u8> {
        let mut sharpen = Sharpen::new(width as u32);
        let mut out = Vec::new();
        let mut from = 0;
        for rows in strips {
            let to = from + rows * width * 4;
            out.extend_from_slice(sharpen.push(&all[from..to]));
            from = to;
        }
        out.extend_from_slice(sharpen.finish());
        out
    }

    #[test]
    fn the_strips_do_not_show() {
        let all = picture(8, 7);
        let at_once = whole(&all, 8, &[7]);
        assert_eq!(at_once.len(), all.len());
        assert_eq!(whole(&all, 8, &[1, 3, 1, 2]), at_once);
        assert_eq!(whole(&all[..32], 8, &[1]).len(), 32);
    }

    #[test]
    fn an_edge_gets_more_contrast_and_even_ground_stays() {
        let out = whole(&picture(8, 5), 8, &[5]);
        let row = &out[2 * 32..3 * 32];
        assert_eq!(row[0], 60);
        assert!(row[3 * 4] < 60 && row[4 * 4] > 160);
        assert_eq!(row[7 * 4], 160);
    }
}
