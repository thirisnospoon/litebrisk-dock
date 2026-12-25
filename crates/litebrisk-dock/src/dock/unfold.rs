//! How the panels above the dock open, close and turn into one another, as pure motion.

use std::time::Duration;

use domain::spring::Spring;
use platform::RectPx;
use platform::compose::{RectF, Transform};

use super::style;

/// How much smaller a panel is when it begins to open.
const SHRINK: f32 = 0.07;

/// A panel over the dock: closed, open or in between, and on its way from one place and size
/// to another.
#[derive(Debug, Clone, Copy)]
pub(super) struct Unfold {
    opening: Spring,
    /// From 0 at `from` to 1 at `to`.
    turning: Spring,
    from: Place,
    to: Option<Place>,
    /// What it shows changed altogether, so it fades in on the way.
    fades: bool,
}

/// In pixels. The lower edge is not part of it: that one never moves on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Place {
    left: f32,
    width: f32,
    height: f32,
}

/// What of a panel to show now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Look {
    pub(super) rect: RectF,
    /// From 0, invisible, to 1.
    pub(super) open: f32,
    /// How opaque its content is.
    pub(super) content: f32,
}

impl Default for Unfold {
    fn default() -> Self {
        Self {
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            turning: Spring::new(1.0, style::TURN_SETTLE),
            from: Place::default(),
            to: None,
            fades: false,
        }
    }
}

impl Unfold {
    pub(super) fn open(&mut self) {
        self.opening.retime(style::OPEN_SETTLE);
        self.opening.set_target(1.0);
    }

    pub(super) fn close(&mut self) {
        self.opening.retime(style::CLOSE_SETTLE);
        self.opening.set_target(0.0);
    }

    /// The next way to another place shows other content.
    pub(super) fn change(&mut self) {
        self.fades = true;
    }

    pub(super) fn step(&mut self, dt: Duration) {
        self.opening.step(dt);
        self.turning.step(dt);
    }

    pub(super) fn is_settled(&self) -> bool {
        self.opening.is_settled() && self.turning.is_settled()
    }

    /// Closed, and nothing of it shows any more.
    pub(super) fn is_gone(&self) -> bool {
        self.opening.target() == 0.0 && self.opening.is_settled()
    }

    /// Where it belongs now. An open one goes there from where it is, any other is there.
    pub(super) fn aim(&mut self, rect: RectF) {
        let to = Place {
            left: rect.left,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        };
        if self.to == Some(to) {
            return;
        }
        let shows = self.opening.target() > 0.0 && self.opening.value() > 0.0;
        if shows && self.to.is_some() {
            self.from = self.place();
            self.turning = Spring::new(0.0, style::TURN_SETTLE);
            self.turning.set_target(1.0);
        } else {
            self.turning = Spring::new(1.0, style::TURN_SETTLE);
        }
        self.to = Some(to);
    }

    /// The pixels it takes until it stops, the end of its way included: the window has to let it
    /// show there. None once it is gone. `bottom` is its lower edge.
    pub(super) fn cover(&self, bottom: f32, scale: f32) -> Option<RectPx> {
        let to = self.to.filter(|_| !self.is_gone())?;
        let from = if self.turning.is_settled() {
            to
        } else {
            self.from
        };
        let below = if self.opening.is_settled() {
            0.0
        } else {
            (style::RISE * scale).ceil()
        };
        Some(RectPx {
            left: from.left.min(to.left) as i32,
            top: (bottom - from.height.max(to.height)) as i32,
            right: (from.left + from.width).max(to.left + to.width) as i32,
            bottom: (bottom + below) as i32,
        })
    }

    fn place(&self) -> Place {
        let to = self.to.unwrap_or_default();
        let at = self.turning.value();
        let between = |from: f32, to: f32| (from + (to - from) * at).round();
        Place {
            left: between(self.from.left, to.left),
            width: between(self.from.width, to.width),
            height: between(self.from.height, to.height),
        }
    }

    /// `bottom` is its lower edge.
    pub(super) fn look(&mut self, bottom: f32) -> Look {
        let place = self.place();
        let settled = self.turning.is_settled();
        let content = if self.fades && !settled {
            self.turning.value()
        } else {
            1.0
        };
        self.fades &= !settled;
        Look {
            rect: RectF {
                left: place.left,
                top: bottom - place.height,
                right: place.left + place.width,
                bottom,
            },
            open: self.opening.value().clamp(0.0, 1.0),
            content: content.clamp(0.0, 1.0),
        }
    }
}

/// Where a panel that belongs in `rect` is while it is `open` from 0 to 1: it grows from the
/// middle of its lower edge and rises. `scale` is the monitor's.
pub(super) fn transform(rect: RectF, open: f32, scale: f32) -> Transform {
    let left = 1.0 - open;
    let size = 1.0 - SHRINK * left;
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    Transform {
        scale_x: size,
        scale_y: size,
        x: rect.left + width * (1.0 - size) / 2.0,
        y: rect.top + height * (1.0 - size) + style::RISE * scale * left,
    }
}

/// How opaque it is then: it is there before it stops.
pub(super) fn opacity(open: f32) -> f32 {
    (open * 1.4).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_covers_both_ends_of_its_way_until_it_stops() {
        let small = RectF {
            left: 50.0,
            top: 60.0,
            right: 90.0,
            bottom: 100.0,
        };
        let large = RectF {
            left: 20.0,
            top: 10.0,
            right: 90.0,
            bottom: 100.0,
        };
        let covered = |unfold: &Unfold| {
            let cover = unfold.cover(100.0, 1.0).unwrap();
            (cover.left, cover.top, cover.right, cover.bottom)
        };
        let settle = |unfold: &mut Unfold| {
            while !unfold.is_settled() {
                unfold.step(FRAME);
            }
        };
        let mut unfold = Unfold::default();
        assert_eq!(unfold.cover(100.0, 1.0), None);
        unfold.aim(large);
        unfold.open();
        assert_eq!(covered(&unfold), (20, 10, 90, 112));
        settle(&mut unfold);
        assert_eq!(covered(&unfold), (20, 10, 90, 100));
        unfold.aim(small);
        assert_eq!(covered(&unfold), (20, 10, 90, 100));
        settle(&mut unfold);
        assert_eq!(covered(&unfold), (50, 60, 90, 100));
        unfold.close();
        assert_eq!(covered(&unfold), (50, 60, 90, 112));
        settle(&mut unfold);
        assert_eq!(unfold.cover(100.0, 1.0), None);
    }

    const FRAME: Duration = Duration::from_millis(16);

    fn rect(left: f32, width: f32, height: f32) -> RectF {
        RectF {
            left,
            top: 500.0 - height,
            right: left + width,
            bottom: 500.0,
        }
    }

    fn opened(at: RectF) -> Unfold {
        let mut panel = Unfold::default();
        panel.aim(at);
        panel.open();
        settle(&mut panel);
        panel
    }

    fn settle(panel: &mut Unfold) {
        for _ in 0..200 {
            panel.step(FRAME);
        }
        assert!(panel.is_settled());
    }

    #[test]
    fn a_closed_panel_opens_where_it_belongs() {
        let mut panel = Unfold::default();
        panel.aim(rect(10.0, 100.0, 50.0));
        panel.aim(rect(40.0, 300.0, 200.0));
        panel.open();
        panel.step(FRAME);
        let look = panel.look(500.0);
        assert_eq!(look.rect, rect(40.0, 300.0, 200.0));
        assert!(look.open > 0.0 && look.open < 1.0 && look.content == 1.0);
    }

    #[test]
    fn an_open_panel_grows_from_its_lower_edge() {
        let mut panel = opened(rect(40.0, 200.0, 100.0));
        panel.aim(rect(20.0, 260.0, 300.0));
        assert_eq!(panel.look(500.0).rect, rect(40.0, 200.0, 100.0));
        for _ in 0..4 {
            panel.step(FRAME);
        }
        let halfway = panel.look(500.0).rect;
        assert!(halfway.top < 400.0 && halfway.top > 200.0 && halfway.bottom == 500.0);
        settle(&mut panel);
        assert_eq!(panel.look(500.0).rect, rect(20.0, 260.0, 300.0));
    }

    #[test]
    fn only_other_content_fades_in() {
        let mut panel = opened(rect(0.0, 200.0, 100.0));
        panel.aim(rect(0.0, 200.0, 140.0));
        assert_eq!(panel.look(500.0).content, 1.0);
        settle(&mut panel);
        panel.change();
        panel.aim(rect(0.0, 200.0, 300.0));
        assert_eq!(panel.look(500.0).content, 0.0);
        settle(&mut panel);
        assert_eq!(panel.look(500.0).content, 1.0);
        panel.aim(rect(0.0, 200.0, 100.0));
        assert_eq!(panel.look(500.0).content, 1.0, "once");
    }

    #[test]
    fn an_open_panel_is_exactly_in_place() {
        let at = rect(40.0, 200.0, 100.0);
        assert_eq!(
            transform(at, 1.0, 1.5),
            Transform::translate(at.left, at.top)
        );
        let begun = transform(at, 0.0, 1.0);
        assert!(begun.x > at.left && begun.y > at.top && begun.scale_x < 1.0);
        assert_eq!((opacity(0.0), opacity(1.0)), (0.0, 1.0));
    }
}
