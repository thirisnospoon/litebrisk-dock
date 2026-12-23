use windows::Win32::Foundation::{POINT, RECT};

/// A point in physical pixels on the virtual screen or in a window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PointPx {
    pub x: i32,
    pub y: i32,
}

/// A rectangle in physical pixels; `right` and `bottom` are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectPx {
    #[must_use]
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    #[must_use]
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    #[must_use]
    pub fn center(&self) -> PointPx {
        PointPx {
            x: self.left + self.width() / 2,
            y: self.top + self.height() / 2,
        }
    }

    #[must_use]
    pub fn contains(&self, point: PointPx) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }
}

impl From<RECT> for RectPx {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

impl From<RectPx> for RECT {
    fn from(r: RectPx) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

impl From<POINT> for PointPx {
    fn from(p: POINT) -> Self {
        Self { x: p.x, y: p.y }
    }
}
