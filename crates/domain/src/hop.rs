//! The hop of an icon whose app wants attention: up and down, then once more, lower.

use std::time::Duration;

const FIRST: f32 = 0.38;
const SECOND: f32 = 0.26;
/// The second hop's height next to the first, as gravity makes it for its length.
const REBOUND: f32 = (SECOND / FIRST) * (SECOND / FIRST);

/// How high the icon is `elapsed` after the hop began, from 0 to 1; `None` once it is over.
#[must_use]
pub fn height(elapsed: Duration) -> Option<f32> {
    let t = elapsed.as_secs_f32();
    let arc = |u: f32| 4.0 * u * (1.0 - u);
    if t < FIRST {
        Some(arc(t / FIRST))
    } else if t < FIRST + SECOND {
        Some(REBOUND * arc((t - FIRST) / SECOND))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> Option<f32> {
        height(Duration::from_millis(millis))
    }

    #[test]
    fn it_starts_on_the_ground_and_ends() {
        assert_eq!(at(0), Some(0.0));
        assert_eq!(at(640), None);
        assert_eq!(at(60_000), None);
    }

    #[test]
    fn it_never_jumps_and_the_second_hop_is_lower() {
        let heights: Vec<f32> = (0..640).map_while(at).collect();
        assert!(heights.len() > 630);
        assert!(heights.iter().all(|h| (0.0..=1.0).contains(h)));
        assert!(heights.windows(2).all(|w| (w[1] - w[0]).abs() < 0.02));
        let highest = |part: &[f32]| part.iter().copied().fold(0.0, f32::max);
        assert!(highest(&heights[..380]) > 0.99);
        let second = highest(&heights[381..]);
        assert!(second > 0.4 && second < 0.5, "{second}");
    }
}
