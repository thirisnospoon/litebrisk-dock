//! Pictures made pixel by pixel: the launchpad's icon in the dock and its softened backdrop.

use platform::shell::Pixels;

/// The dock's item that opens the launchpad: nine white squares on a plate that
/// goes from blue to violet.
pub(crate) fn icon(size: u32) -> Pixels {
    let edge = size as f32;
    // Room around the plate, as program icons have.
    let margin = edge * 0.04;
    let plate = edge - 2.0 * margin;
    let square = edge * 0.14;
    let gap = edge * 0.06;
    let first = (edge - 3.0 * square - 2.0 * gap) / 2.0;
    let mut data = Vec::with_capacity(size as usize * size as usize * 4);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let cover = coverage(px, py, margin, margin, plate, edge * 0.22);
            let across = ((px + py - 2.0 * margin) / (2.0 * plate)).clamp(0.0, 1.0);
            let mut color = [255.0, mix(141.0, 77.0, across), mix(91.0, 138.0, across)];
            let cell = |p: f32| {
                let at = ((p - first) / (square + gap)).floor().clamp(0.0, 2.0);
                first + at * (square + gap)
            };
            let dot = coverage(px, py, cell(px), cell(py), square, square * 0.32);
            for channel in &mut color {
                *channel = mix(*channel, 255.0, dot);
            }
            data.extend(color.map(|channel| (channel * cover).round() as u8));
            data.push((cover * 255.0).round() as u8);
        }
    }
    Pixels {
        width: size,
        height: size,
        data,
    }
}

/// How much of the pixel at (`x`, `y`) a rounded square covers.
fn coverage(x: f32, y: f32, left: f32, top: f32, edge: f32, radius: f32) -> f32 {
    let half = edge / 2.0;
    let dx = (x - left - half).abs() - (half - radius);
    let dy = (y - top - half).abs() - (half - radius);
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}

fn mix(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount
}

/// A picture cut to the circle that fits it.
pub(super) fn round(mut pixels: Pixels) -> Pixels {
    let (width, height) = (pixels.width as f32, pixels.height as f32);
    let edge = width.min(height);
    let (left, top) = ((width - edge) / 2.0, (height - edge) / 2.0);
    for (at, pixel) in pixels.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at as u32 % pixels.width, at as u32 / pixels.width);
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let cover = coverage(x, y, left, top, edge, edge / 2.0);
        for channel in pixel {
            *channel = (f32::from(*channel) * cover).round() as u8;
        }
    }
    pixels
}

/// The wallpaper blurred and darkened, so names read over it.
pub(super) fn soften(mut pixels: Pixels) -> Pixels {
    /// What is left of the picture's light.
    const LIGHT: u32 = 42;
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    if width == 0 || height == 0 || pixels.data.len() != width * height * 4 {
        return pixels;
    }
    let radius = width.max(height) / 28 + 1;
    // Three box blurs come close to a Gaussian one.
    for _ in 0..3 {
        for row in 0..height {
            blur_line(&mut pixels.data, row * width, 1, width, radius);
        }
        for column in 0..width {
            blur_line(&mut pixels.data, column, width, height, radius);
        }
    }
    for pixel in pixels.data.as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            *channel = (u32::from(*channel) * LIGHT / 100) as u8;
        }
    }
    pixels
}

/// Averages each of `count` pixels, `stride` apart from pixel `start` on, with `radius`
/// neighbours on both sides; the ends are repeated outwards.
fn blur_line(data: &mut [u8], start: usize, stride: usize, count: usize, radius: usize) {
    let line: Vec<[u8; 4]> = (0..count)
        .map(|i| {
            let at = (start + i * stride) * 4;
            [data[at], data[at + 1], data[at + 2], data[at + 3]]
        })
        .collect();
    let last = count - 1;
    let window = (2 * radius + 1) as u32;
    let mut sum = [0u32; 4];
    for offset in 0..=2 * radius {
        let pixel = line[offset.saturating_sub(radius).min(last)];
        for (total, channel) in sum.iter_mut().zip(pixel) {
            *total += u32::from(channel);
        }
    }
    for i in 0..count {
        let at = (start + i * stride) * 4;
        for (channel, total) in data[at..at + 4].iter_mut().zip(sum) {
            *channel = (total / window) as u8;
        }
        let enters = line[(i + radius + 1).min(last)];
        let leaves = line[i.saturating_sub(radius)];
        for ((total, enters), leaves) in sum.iter_mut().zip(enters).zip(leaves) {
            *total = *total + u32::from(enters) - u32::from(leaves);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_premultiplied_with_clear_corners() {
        for size in [32, 90, 256] {
            let icon = icon(size);
            assert_eq!(icon.data.len(), (size * size * 4) as usize);
            assert_eq!(icon.data[3], 0, "the corner is clear");
            let pixels = icon.data.as_chunks::<4>().0;
            assert!(pixels.iter().all(|p| p[..3].iter().all(|c| *c <= p[3])));
            let middle = pixels[(size / 2 * size + size / 2) as usize];
            assert!(
                middle.iter().all(|channel| *channel > 200),
                "a white square in the middle"
            );
        }
    }

    #[test]
    fn a_plain_picture_only_gets_darker() {
        let plain = Pixels {
            width: 40,
            height: 25,
            data: [100, 150, 200, 255].repeat(1000),
        };
        let soft = soften(plain);
        assert!(
            soft.data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [42, 63, 84, 255])
        );
    }

    #[test]
    fn a_sharp_edge_becomes_smooth() {
        let data = (0..64 * 4)
            .flat_map(|i| {
                if i % 64 < 32 {
                    [0, 0, 0, 255]
                } else {
                    [255; 4]
                }
            })
            .collect();
        let soft = soften(Pixels {
            width: 64,
            height: 4,
            data,
        });
        let row: Vec<u8> = (0..64).map(|x| soft.data[x * 4]).collect();
        assert!(row.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 30));
        assert!(row[0] < 5 && row[63] > 95);
    }

    #[test]
    fn an_empty_picture_is_left_alone() {
        let empty = Pixels {
            width: 0,
            height: 0,
            data: Vec::new(),
        };
        assert_eq!(soften(empty.clone()), empty);
    }
}
