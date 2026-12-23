//! Where the dock's window goes on a monitor, and where things are inside it.

use domain::magnify::Metrics;
use platform::RectPx;
use platform::monitor::Monitor;

use super::style::{self, Proportions};

/// Everything about placement that changes with the monitor, its scale or the item count.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    /// Physical pixels per DIP.
    pub(crate) scale: f32,
    pub(crate) metrics: Metrics,
    /// The background's corner radius, in DIPs.
    radius: f32,
    /// The monitor the dock is on, in pixels.
    pub(crate) monitor: RectPx,
    /// The window on the screen, in pixels.
    pub(crate) window: RectPx,
    /// The dock's resting centre, in client pixels.
    pub(crate) center_x: f32,
    /// The background's top and bottom, in client pixels, whole numbers so its edges are sharp.
    pub(crate) background_top: f32,
    pub(crate) background_bottom: f32,
    /// The line icons stand on, in client pixels.
    pub(crate) baseline: f32,
    /// The running dot's width and the height of its centre, in client pixels.
    pub(crate) dot: f32,
    pub(crate) dot_center: f32,
    /// The strip along the bottom of the monitor kept free of maximized windows, in pixels.
    pub(crate) reserve: i32,
    /// Half the widest the row of icons gets while magnified, in pixels.
    pub(crate) column_half: f32,
    /// The top of the room the row grows into, in client pixels; the window may reach
    /// higher for the hidden tray icons.
    pub(crate) row_top: f32,
    /// The notification area's left and right edges, in client pixels; equal when there is
    /// none.
    pub(crate) panel_left: f32,
    pub(crate) panel_right: f32,
    /// The area's top, in client pixels; it stands on the same line as the background.
    pub(crate) panel_top: f32,
    /// The area's corner radius, in DIPs.
    panel_radius: f32,
}

impl Geometry {
    /// The dock with `count` icons, a notification area `panel` DIPs wide (0 for none) and
    /// room `overflow` DIPs tall above the area for the hidden icons. Labels fit above either.
    ///
    /// The window spans the monitor's width, so the row in the middle and the notification
    /// area at the right end are one window; its hit region keeps the rest of the strip
    /// clickable. The row is fitted between the notification area and its mirror image on the
    /// left, so it stays centred.
    pub(crate) fn new(
        monitor: &Monitor,
        count: usize,
        dock: &Proportions,
        panel: f32,
        overflow: f32,
    ) -> Self {
        let scale = monitor.scale();
        let width_dip = monitor.bounds.width() as f32 / scale;
        let reserved = if panel > 0.0 {
            2.0 * (panel + style::SIDE_MARGIN + style::PANEL_GAP)
        } else {
            0.0
        };
        let dock = dock.fitted(count, (width_dip - reserved).max(0.0));
        let metrics = dock.metrics;
        let padding = dock.vertical_padding;

        let background = metrics.icon + 2.0 * padding;
        let below = dock.bottom_margin;
        let grown = (metrics.max_icon() - metrics.icon - padding).max(0.0) + style::TOP_ROOM;
        let above = grown.max(overflow) + style::TIP_ROOM;
        // Short of the monitor's top: Explorer takes a window that covers all of it for a
        // full-screen program, and the dock would make way for itself.
        let tallest = monitor.bounds.height() - (style::TOP_ROOM * scale).ceil() as i32;
        let height = (((background + below + above) * scale).ceil() as i32).min(tallest);
        let width = monitor.bounds.width();
        let window = RectPx {
            left: monitor.bounds.left,
            top: monitor.bounds.bottom - height,
            right: monitor.bounds.right,
            bottom: monitor.bounds.bottom,
        };
        let panel_right = width as f32 - (style::SIDE_MARGIN * scale).round();
        let panel_left = (panel_right - (panel * scale).round()).max(0.0);
        let background_bottom = (height as f32 - below * scale).round();
        let background_top = (background_bottom - background * scale).round();
        let panel_height = style::panel_height(background);
        Self {
            scale,
            metrics,
            radius: dock.radius,
            monitor: monitor.bounds,
            window,
            center_x: width as f32 / 2.0,
            background_top,
            background_bottom,
            baseline: background_bottom - (padding * scale).round(),
            dot: (dock.dot * scale).round().max(2.0),
            dot_center: background_bottom - padding * scale / 2.0,
            reserve: ((background + below) * scale).ceil() as i32,
            column_half: (metrics.max_half_width(count) * scale).ceil() + 2.0,
            row_top: (height as f32 - (background + below + grown) * scale).floor(),
            panel_left,
            panel_right,
            panel_top: (background_bottom - panel_height * scale).round(),
            panel_radius: dock.radius * panel_height / background,
        }
    }

    /// The edge of an icon image: the tallest the icon is ever shown, so it is never scaled up.
    pub(crate) fn icon_pixels(&self) -> u32 {
        (self.metrics.max_icon() * self.scale).ceil() as u32
    }

    /// A position in client pixels as a position along the dock in DIPs.
    pub(crate) fn to_dock(&self, x: i32) -> f32 {
        (x as f32 - self.center_x) / self.scale
    }

    /// A position along the dock in DIPs as client pixels.
    pub(crate) fn to_client(&self, x: f32) -> f32 {
        self.center_x + x * self.scale
    }

    pub(crate) fn radius(&self) -> f32 {
        (self.radius * self.scale).round()
    }

    pub(crate) fn panel_radius(&self) -> f32 {
        (self.panel_radius * self.scale).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(width: i32, height: i32, dpi: u32) -> Monitor {
        let bounds = RectPx {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        Monitor {
            id: "test".into(),
            primary: true,
            bounds,
            work: bounds,
            dpi,
        }
    }

    #[test]
    fn sits_centred_on_the_bottom_edge() {
        let geometry = Geometry::new(
            &monitor(1920, 1080, 96),
            6,
            &Proportions::sized(48, true),
            0.0,
            0.0,
        );
        assert_eq!(geometry.window.bottom, 1080);
        assert_eq!(geometry.window.left + geometry.window.right, 1920);
        assert!(geometry.reserve < geometry.window.height());
    }

    #[test]
    fn the_tallest_icon_fits_in_the_window() {
        for dpi in [96, 120, 144, 192] {
            let geometry = Geometry::new(
                &monitor(2560, 1440, dpi),
                10,
                &Proportions::sized(48, true),
                0.0,
                0.0,
            );
            let tallest = geometry.metrics.max_icon() * geometry.scale;
            assert!(geometry.baseline - tallest >= 0.0, "dpi {dpi}");
            assert!(geometry.background_bottom < geometry.window.height() as f32);
        }
    }

    #[test]
    fn the_window_never_covers_the_monitor() {
        for dpi in [96, 120, 144, 192] {
            let monitor = monitor(1920, 1080, dpi);
            let whole = monitor.bounds.height() as f32 / monitor.scale();
            let geometry = Geometry::new(&monitor, 7, &Proportions::sized(42, true), 0.0, whole);
            assert!(geometry.window.top > 0, "dpi {dpi}");
            assert!(geometry.window.top < 20, "dpi {dpi}");
            assert_eq!(geometry.window.bottom, 1080);
        }
    }

    #[test]
    fn the_window_never_leaves_the_monitor() {
        let geometry = Geometry::new(
            &monitor(800, 600, 96),
            60,
            &Proportions::sized(48, true),
            0.0,
            0.0,
        );
        assert!(geometry.window.left >= 0 && geometry.window.right <= 800);
    }

    #[test]
    fn the_running_dot_sits_below_the_icons_inside_the_background() {
        for dpi in [96, 120, 144, 192] {
            let geometry = Geometry::new(
                &monitor(1920, 1080, dpi),
                6,
                &Proportions::sized(48, true),
                0.0,
                0.0,
            );
            let half = geometry.dot / 2.0;
            assert!(geometry.dot_center - half >= geometry.baseline, "dpi {dpi}");
            assert!(
                geometry.dot_center + half <= geometry.background_bottom,
                "dpi {dpi}"
            );
        }
    }

    #[test]
    fn the_row_stays_clear_of_the_notification_area() {
        let dock = Proportions::sized(48, true);
        let geometry = Geometry::new(&monitor(1280, 720, 96), 12, &dock, 300.0, 0.0);
        assert!(geometry.metrics.icon < 48.0, "the row had to shrink");
        let row_right = geometry.to_client(geometry.metrics.rest_width(12) / 2.0);
        assert!(
            row_right < geometry.panel_left,
            "{row_right} {}",
            geometry.panel_left
        );
        assert!(geometry.panel_right <= geometry.window.width() as f32);
        assert_eq!(geometry.center_x, 640.0);
    }

    #[test]
    fn the_window_has_room_for_the_hidden_icons() {
        let dock = Proportions::sized(48, false);
        let without = Geometry::new(&monitor(1920, 1080, 96), 6, &dock, 300.0, 0.0);
        let with = Geometry::new(&monitor(1920, 1080, 96), 6, &dock, 300.0, 200.0);
        assert!(with.window.height() > without.window.height());
        assert!(with.background_top >= 200.0);
        assert_eq!(with.reserve, without.reserve);
        // The room the row grows into stays as tall: the rest takes no clicks.
        let grown = |g: &Geometry| g.window.height() as f32 - g.row_top;
        assert_eq!(grown(&with), grown(&without));
        assert!(with.row_top > 0.0);
    }

    #[test]
    fn the_notification_area_stands_on_the_dock_s_line_and_is_never_taller() {
        for size in [32, 48, 69, 96] {
            let dock = Proportions::sized(size, true);
            let geometry = Geometry::new(&monitor(1920, 1200, 120), 6, &dock, 300.0, 0.0);
            assert!(geometry.panel_top >= geometry.background_top, "{size}");
            assert!(geometry.panel_top < geometry.background_bottom, "{size}");
            assert!(geometry.panel_radius() <= geometry.radius(), "{size}");
        }
    }

    #[test]
    fn an_empty_dock_keeps_its_background() {
        let dock = Proportions::sized(48, true);
        let geometry = Geometry::new(&monitor(1920, 1080, 96), 0, &dock, 0.0, 0.0);
        assert!(geometry.window.width() > 0);
        let mut layout = domain::magnify::Layout::default();
        let hover = domain::magnify::Hover {
            pointer: 0.0,
            amount: 1.0,
        };
        domain::magnify::layout(
            &geometry.metrics,
            std::iter::empty(),
            Some(hover),
            &mut layout,
        );
        assert!(layout.slots.is_empty());
        assert!(layout.right > layout.left);
    }

    #[test]
    fn dock_and_client_coordinates_round_trip() {
        let geometry = Geometry::new(
            &monitor(1920, 1080, 144),
            6,
            &Proportions::sized(48, true),
            0.0,
            0.0,
        );
        let x = 123;
        assert!((geometry.to_client(geometry.to_dock(x)) - x as f32).abs() < 1e-3);
    }

    #[test]
    fn without_magnification_only_a_label_has_room_above_the_background() {
        let still = Proportions::sized(48, false);
        let geometry = Geometry::new(&monitor(1920, 1080, 96), 6, &still, 0.0, 0.0);
        let room = geometry.background_top - style::TOP_ROOM - style::TIP_ROOM;
        assert!(room.abs() < 1.0, "room above: {room}");
    }

    #[test]
    fn a_monitor_left_of_the_primary_is_handled() {
        let mut m = monitor(1920, 1080, 96);
        m.bounds.left = -1920;
        m.bounds.right = 0;
        let geometry = Geometry::new(&m, 4, &Proportions::sized(48, true), 0.0, 0.0);
        assert_eq!(geometry.window.left + geometry.window.right, -1920);
    }
}
