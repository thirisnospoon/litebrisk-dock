//! A window that comes forward over the ones in front of it (ADR 0027).

use std::time::{Duration, Instant};

use domain::genie::Rect;
use domain::turning;
use platform::apps::{self, WindowId};
use platform::compose::{Compositor, Layer, Transform};
use platform::live_layer::LiveLayer;
use platform::thumbnail::Thumbnail;
use platform::window::WindowRef;
use platform::{RectPx, input};

const WAY: Duration = Duration::from_millis(180);
/// How long the pictures stay for a window that is slow to come forward.
const PATIENCE: Duration = Duration::from_millis(400);
/// More windows in the way than this and the one behind simply comes forward.
const MOST_ABOVE: usize = 6;

/// The windows in front stay as pictures while the one behind grows over them. The window
/// itself is in front from the start, under the pictures, and takes the keys.
pub(super) struct Turn {
    window: WindowId,
    root: Layer,
    group: Layer,
    /// Those that were in front, the lowest first, then the window, then what is always on top.
    /// Kept for as long as they show.
    _others: Vec<LiveLayer>,
    picture: LiveLayer,
    place: Rect,
    covered: f32,
    gone: Duration,
    /// Since the window was asked to come forward, which is once the pictures are on the screen.
    asked: Option<Instant>,
}

impl Turn {
    /// `None` when the window simply comes forward: it is hardly covered, fills the screen as a
    /// game does, or has no picture.
    pub(super) fn new(
        compositor: &Compositor,
        on: WindowRef,
        window: WindowId,
        origin: (i32, i32),
        monitors: &[RectPx],
    ) -> platform::Result<Option<Self>> {
        let Some(bounds) = apps::bounds(window) else {
            return Ok(None);
        };
        let above = apps::above(window, bounds);
        let place = on_overlay(bounds, origin);
        let hiding: Vec<Rect> = above
            .iter()
            .filter(|other| !other.topmost)
            .map(|other| on_overlay(other.bounds, origin))
            .collect();
        let covered = turning::covered(place, &hiding);
        if !turning::is_worth_showing(covered)
            || above.len() > MOST_ABOVE
            || monitors.contains(&bounds)
        {
            return Ok(None);
        }
        let group = compositor.create_layer()?;
        let live = |of: WindowId, bounds: RectPx| -> platform::Result<Option<LiveLayer>> {
            let Some(size) = Thumbnail::new(on, of)?.size() else {
                return Ok(None);
            };
            let layer = LiveLayer::new(compositor, on, of, size)?;
            let place = on_overlay(bounds, origin);
            layer
                .layer()
                .set_transform(Transform::translate(place.left, place.top))?;
            group.add(layer.layer())?;
            Ok(Some(layer))
        };
        let mut others = Vec::new();
        for other in above.iter().rev().filter(|other| !other.topmost) {
            others.extend(live(other.window, other.bounds)?);
        }
        let Some(picture) = live(window, bounds)? else {
            return Ok(None);
        };
        for other in above.iter().rev().filter(|other| other.topmost) {
            others.extend(live(other.window, other.bounds)?);
        }
        compositor.root().add(&group)?;
        let turn = Self {
            window,
            root: compositor.root().clone(),
            group,
            _others: others,
            picture,
            place,
            covered,
            gone: Duration::ZERO,
            asked: None,
        };
        turn.show()?;
        Ok(Some(turn))
    }

    pub(super) fn window(&self) -> WindowId {
        self.window
    }

    /// The first step comes when the pictures are on the screen.
    pub(super) fn advance(&mut self, step: Duration) {
        if step.is_zero() {
            return;
        }
        self.bring();
        self.gone = (self.gone + step).min(WAY);
    }

    /// Has the window itself come forward, once.
    pub(super) fn bring(&mut self) {
        if self.asked.is_none() {
            self.asked = Some(Instant::now());
            bring_forward(self.window);
        }
    }

    pub(super) fn is_over(&self) -> bool {
        let late = self.asked.is_some_and(|asked| asked.elapsed() > PATIENCE);
        self.gone == WAY && (late || apps::foreground() == Some(self.window))
    }

    pub(super) fn show(&self) -> platform::Result<()> {
        let progress = self.gone.as_secs_f32() / WAY.as_secs_f32();
        let look = turning::look(progress, self.covered);
        let layer = self.picture.layer();
        let inset = (1.0 - look.scale) / 2.0;
        layer.set_opacity(look.opacity)?;
        layer.set_transform(Transform {
            scale_x: look.scale,
            scale_y: look.scale,
            x: self.place.left + (self.place.right - self.place.left) * inset,
            y: self.place.top + (self.place.bottom - self.place.top) * inset,
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Fails only with the device, and the tree goes with that.
        let _ = self.root.remove(&self.group);
    }
}

/// Brings `window` forward when the click or key that asked for it is a moment ago.
pub(super) fn bring_forward(window: WindowId) {
    // Having sent input, this process may set the window in front.
    input::send_no_key();
    apps::activate(window);
}

fn on_overlay(rect: RectPx, (left, top): (i32, i32)) -> Rect {
    Rect {
        left: (rect.left - left) as f32,
        top: (rect.top - top) as f32,
        right: (rect.right - left) as f32,
        bottom: (rect.bottom - top) as f32,
    }
}
