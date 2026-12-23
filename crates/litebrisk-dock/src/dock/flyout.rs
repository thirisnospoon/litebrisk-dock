//! Whether one of Windows' panels that the dock opened (quick settings, notifications) is
//! still open, so a second click on its button closes it instead of opening it again.
//!
//! Windows does not say. The panel closes itself when the user clicks outside it, the
//! button included, and the dock's own click would then open it again. What the dock does
//! see is its own activation, and the two panels differ in how they use it:
//!
//! - A panel that takes the activation from the dock right after it opens: a later click on
//!   the dock activates it again, and when no program's window was in front as that click
//!   began, the panel was in front and closes because of it.
//! - A panel that opens without taking it leaves the dock active while it is open. Anything
//!   else the user turns to takes the activation from the dock. Quick settings open so; the
//!   dock then gives them the activation, so this case is the fallback for when it could
//!   not.

use std::time::{Duration, Instant};

use super::panel::Part;

/// How long after its button is clicked a panel may take the activation and still be known
/// as that panel; Windows opens them in well under a second.
const PANEL_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub(crate) struct PanelWatch(Option<Opened>);

#[derive(Debug, Clone, Copy)]
struct Opened {
    part: Part,
    at: Instant,
    /// The panel took the activation from the dock.
    active: bool,
}

impl PanelWatch {
    /// The panel of `part`'s button was asked to open.
    pub(crate) fn opened(&mut self, part: Part, now: Instant) {
        self.0 = Some(Opened {
            part,
            at: now,
            active: false,
        });
    }

    /// The dock stopped being the active window: the panel just opened took it, or the user
    /// turned elsewhere and the panel is closed.
    pub(crate) fn deactivated(&mut self, now: Instant) {
        self.0 = self
            .0
            .filter(|o| !o.active && now.saturating_duration_since(o.at) <= PANEL_WAIT)
            .map(|o| Opened { active: true, ..o });
    }

    /// The dock became the active window. After a click that began with no program's window
    /// in front, a panel that had the activation is closing because of that click.
    pub(crate) fn activated(&mut self, clicked: bool, no_program_in_front: bool) {
        self.0 = self
            .0
            .filter(|o| o.active && clicked && no_program_in_front)
            .map(|o| Opened { active: false, ..o });
    }

    /// A button of the notification area went down: `part` for a left click on a panel's
    /// button, `None` for any other. True when the click closes `part`'s panel, which then
    /// is not opened again. Any click there closes an open panel.
    pub(crate) fn pressed(&mut self, part: Option<Part>) -> bool {
        self.0
            .take()
            .is_some_and(|o| !o.active && Some(o.part) == part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(part: Part) -> (PanelWatch, Instant) {
        let now = Instant::now();
        let mut watch = PanelWatch::default();
        watch.opened(part, now);
        (watch, now)
    }

    #[test]
    fn a_second_click_closes_a_panel_that_left_the_dock_active() {
        let (mut watch, _) = opened(Part::QuickSettings);
        assert!(watch.pressed(Some(Part::QuickSettings)));
        assert!(
            !watch.pressed(Some(Part::QuickSettings)),
            "the third click opens it"
        );
    }

    #[test]
    fn a_second_click_closes_a_panel_that_took_the_activation() {
        let (mut watch, now) = opened(Part::Clock);
        watch.deactivated(now + Duration::from_millis(30));
        watch.activated(true, true);
        assert!(watch.pressed(Some(Part::Clock)));
    }

    #[test]
    fn a_panel_closed_by_turning_elsewhere_is_opened_again() {
        // Quick settings, then a click on another window.
        let (mut watch, now) = opened(Part::QuickSettings);
        watch.deactivated(now + Duration::from_secs(10));
        watch.activated(true, false);
        assert!(!watch.pressed(Some(Part::QuickSettings)));

        // Notifications, then a click on another window, then on the clock.
        let (mut watch, now) = opened(Part::Clock);
        watch.deactivated(now + Duration::from_millis(30));
        watch.activated(true, false);
        assert!(!watch.pressed(Some(Part::Clock)));
    }

    #[test]
    fn a_panel_that_lost_the_activation_again_is_closed() {
        let (mut watch, now) = opened(Part::Clock);
        watch.deactivated(now + Duration::from_millis(30));
        watch.deactivated(now + Duration::from_millis(60));
        watch.activated(true, true);
        assert!(!watch.pressed(Some(Part::Clock)));
    }

    #[test]
    fn activation_without_a_click_forgets_the_panel() {
        let (mut watch, now) = opened(Part::Clock);
        watch.deactivated(now + Duration::from_millis(30));
        watch.activated(false, true);
        assert!(!watch.pressed(Some(Part::Clock)));
    }

    #[test]
    fn another_button_opens_its_own_panel() {
        let (mut watch, _) = opened(Part::QuickSettings);
        assert!(!watch.pressed(Some(Part::Clock)));
        let (mut watch, _) = opened(Part::QuickSettings);
        assert!(!watch.pressed(None));
        assert!(
            !watch.pressed(Some(Part::QuickSettings)),
            "the panel closed on that click"
        );
    }
}
