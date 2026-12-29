//! The label that names what the pointer is on: an app of the row at once, a part of the
//! notification area after a moment.

use std::collections::HashMap;
use std::time::Duration;

use domain::spring::Spring;
use platform::RectPx;
use platform::text::Text;
use platform::window::WindowRef;

use super::area::Hit;
use super::{Dock, Kind, LAUNCHPAD, marks};
use crate::dock::panel::Part;
use crate::dock::style;
use crate::dock::worker::Job;

pub(super) const TIP_TIMER: usize = 7;
/// How long the pointer rests on a part of the notification area before its label shows.
const TIP_DELAY: Duration = Duration::from_millis(450);
/// The most lines of a tray icon's label; programs write up to 127 characters.
const MAX_LINES: usize = 5;

/// What a label is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    /// An item of the row, by its index.
    Item(usize),
    Area(Hit),
}

pub(super) struct Tip {
    /// The apps' names by item name; `None` while on their way or unknown.
    titles: HashMap<String, Option<String>>,
    /// The item under the pointer.
    pub(super) over: Option<usize>,
    /// What the label shows, or showed while it fades.
    about: Option<About>,
    open: bool,
    /// What it will show when `TIP_TIMER` is due.
    waiting: Option<About>,
    /// Pressed since the pointer came to it: its label stays away until the pointer has been
    /// elsewhere.
    dismissed: Option<About>,
    pub(super) opening: Spring,
    /// In pixels, once drawn.
    size: (f32, f32),
}

impl Default for Tip {
    fn default() -> Self {
        Self {
            titles: HashMap::new(),
            over: None,
            about: None,
            open: false,
            waiting: None,
            dismissed: None,
            opening: Spring::new(0.0, style::LABEL_SETTLE),
            size: (0.0, 0.0),
        }
    }
}

impl Dock {
    /// Asks for the names of items that have none yet, and forgets those of items gone.
    pub(super) fn request_titles(&mut self) {
        self.tip
            .titles
            .retain(|name, _| self.items.iter().any(|item| &item.name == name));
        let Some(worker) = &self.worker else {
            return;
        };
        for item in &self.items {
            if item.kind != Kind::Launchpad && !self.tip.titles.contains_key(&item.name) {
                self.tip.titles.insert(item.name.clone(), None);
                worker.submit(Job::Title {
                    name: item.name.clone(),
                });
            }
        }
    }

    pub(super) fn title_answered(
        &mut self,
        window: WindowRef,
        name: &str,
        result: platform::Result<String>,
    ) {
        match result {
            Ok(title) => {
                if let Some(slot) = self.tip.titles.get_mut(name) {
                    *slot = Some(title);
                    self.refresh_tip(window);
                    self.update_tip(window);
                }
            }
            Err(error) => self.log.warn(format_args!("an app's name: {error}")),
        }
    }

    /// What the pointer is on, unless something else has the user's attention.
    fn tip_wanted(&self) -> Option<About> {
        if self.menu_is_open() || self.is_carrying() || self.is_dragging() {
            return None;
        }
        match self.notifications.hover {
            // The hidden icons cover the place above the slots.
            Some(Hit::Slot(_)) if self.notifications_open() => None,
            Some(hit @ (Hit::Slot(_) | Hit::Cell(_) | Hit::Corner)) => Some(About::Area(hit)),
            Some(_) => None,
            // The previews name the windows.
            None if self.previews_open() => None,
            None => self.tip.over.map(About::Item),
        }
    }

    /// Shows the label of the hovered part of the notification area without the wait.
    pub(super) fn show_tip_now(&mut self, window: WindowRef) {
        if let Some(about @ About::Area(_)) = self.tip_wanted() {
            self.tip.dismissed = None;
            self.show_tip(window, about);
        }
    }

    /// Follows the pointer: shows, changes or hides the label.
    pub(super) fn update_tip(&mut self, window: WindowRef) {
        let wanted = self.tip_wanted();
        if self.tip.dismissed != wanted {
            self.tip.dismissed = None;
        }
        let wanted = wanted.filter(|about| self.tip.dismissed != Some(*about));
        if self.tip.open && self.tip.about == wanted {
            return;
        }
        match wanted {
            // From one label to the next there is no wait.
            Some(about @ About::Area(_)) if !self.tip.open => {
                if self.tip.waiting != Some(about) {
                    self.tip.waiting = Some(about);
                    window.set_timer(TIP_TIMER, TIP_DELAY);
                }
            }
            Some(about) => self.show_tip(window, about),
            None => self.hide_tip(window),
        }
    }

    /// Hides the label of what was pressed until the pointer has been elsewhere.
    pub(super) fn dismiss_tip(&mut self, window: WindowRef) {
        self.tip.dismissed = self.tip_wanted();
        self.hide_tip(window);
    }

    /// The item under the pointer, unless it was pressed there or something else has the
    /// user's attention.
    pub(super) fn attended(&self) -> Option<usize> {
        let over = self.tip.over?;
        let busy = self.menu_is_open()
            || self.is_carrying()
            || self.is_dragging()
            || self.notifications.hover.is_some();
        (!busy && self.tip.dismissed != Some(About::Item(over))).then_some(over)
    }

    /// The pointer has rested long enough.
    pub(super) fn tip_due(&mut self, window: WindowRef) {
        window.kill_timer(TIP_TIMER);
        if let Some(about) = self.tip.waiting.take()
            && self.tip_wanted() == Some(about)
        {
            self.show_tip(window, about);
            self.expect_load_menu();
        }
    }

    fn show_tip(&mut self, window: WindowRef, about: About) {
        self.stop_waiting(window);
        if self.draw_tip(about) {
            self.tip.about = Some(about);
            self.tip.open = true;
            self.tip.opening.set_target(1.0);
            self.apply_hit_region(window);
            self.dirty = true;
        } else {
            self.hide_tip(window);
        }
    }

    fn hide_tip(&mut self, window: WindowRef) {
        self.stop_waiting(window);
        if self.tip.open {
            self.tip.open = false;
            self.tip.opening.set_target(0.0);
            self.apply_hit_region(window);
            self.dirty = true;
        }
    }

    fn stop_waiting(&mut self, window: WindowRef) {
        if self.tip.waiting.take().is_some() {
            window.kill_timer(TIP_TIMER);
        }
    }

    /// Draws the open label again, as after what it says or the scale changed.
    pub(super) fn refresh_tip(&mut self, window: WindowRef) {
        if let Some(about) = self.tip.about.filter(|_| self.tip.open) {
            self.show_tip(window, about);
        }
    }

    /// The items changed places: what the label was about may be gone.
    pub(super) fn forget_item_tip(&mut self, window: WindowRef) {
        self.tip.over = None;
        if matches!(self.tip.about, Some(About::Item(_))) {
            self.hide_tip(window);
        }
    }

    /// Draws the open label into a scene that does not have it yet.
    pub(super) fn restore_tip(&mut self) {
        if let Some(about) = self.tip.about.filter(|_| self.tip.open) {
            self.draw_tip(about);
        }
    }

    /// Draws the label about something. False when there is nothing to say about it.
    fn draw_tip(&mut self, about: About) -> bool {
        let scale = self.geometry.scale;
        let lines: Vec<Text> = self
            .tip_lines(about)
            .iter()
            .filter_map(|line| {
                self.notifications
                    .label(line, style::TIP_WIDTH * scale, scale)
            })
            .collect();
        let Some(scene) = &mut self.scene else {
            return false;
        };
        if lines.is_empty() {
            return false;
        }
        match scene.set_tip(&lines, scale) {
            Ok(size) => {
                self.tip.size = size;
                true
            }
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                false
            }
        }
    }

    fn tip_lines(&self, about: About) -> Vec<String> {
        match about {
            About::Item(index) => self
                .items
                .get(index)
                .and_then(|item| {
                    if item.name == LAUNCHPAD {
                        Some("Launchpad".to_owned())
                    } else {
                        self.tip.titles.get(&item.name).cloned().flatten()
                    }
                })
                .into_iter()
                .chain(
                    self.items
                        .get(index)
                        .and_then(|item| self.marks_of(item).progress)
                        .map(marks::describe),
                )
                .chain(
                    self.items
                        .get(index)
                        .and_then(|item| self.app_volume_line(&item.name)),
                )
                .collect(),
            About::Area(Hit::Corner) => vec!["Show desktop".to_owned()],
            About::Area(hit) if self.part_at(hit) == Some(Part::Load) => {
                self.notifications.load.describe()
            }
            About::Area(hit) => {
                let text = match self.part_at(hit) {
                    Some(Part::Arrow) => "Show hidden icons".to_owned(),
                    Some(Part::Language) => self.language_name().unwrap_or_default(),
                    Some(Part::Network) => {
                        let status = &self.notifications.status;
                        status.describe_network().unwrap_or_default()
                    }
                    Some(Part::Sound) => {
                        let status = &self.notifications.status;
                        status.describe_sound().unwrap_or_default()
                    }
                    Some(Part::Update) => self.describe_update().unwrap_or_default(),
                    Some(Part::QuickSettings) => "Quick settings".to_owned(),
                    Some(Part::Battery) => self.describe_battery().unwrap_or_default(),
                    Some(Part::Clock) => platform::clock::long_date(),
                    Some(Part::Tray(_) | Part::Load) | None => {
                        self.tray_tip(hit).unwrap_or_default().to_owned()
                    }
                };
                text.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .take(MAX_LINES)
                    .map(str::to_owned)
                    .collect()
            }
        }
    }

    /// The label's bottom middle, in client pixels.
    fn tip_anchor(&self, about: About) -> Option<(f32, f32)> {
        let geometry = &self.geometry;
        let gap = (style::OVERFLOW_GAP * geometry.scale).round();
        match about {
            About::Item(index) => {
                let slot = self.layout.slots.get(index)?;
                let top = geometry.baseline - slot.size * geometry.scale;
                let top = top.min(geometry.background_top);
                Some((geometry.to_client(slot.center), top - gap))
            }
            About::Area(hit) => {
                let rect = self.hit_rect(hit)?;
                let top = match hit {
                    Hit::Slot(_) | Hit::Corner => geometry.panel_top,
                    // Above all of the hidden icons, so it covers none of them.
                    Hit::Cell(_) => self.overflow_rect().top,
                    _ => rect.top,
                };
                Some(((rect.left + rect.right) / 2.0, top - gap))
            }
        }
    }

    /// The label's top-left corner, kept inside the window.
    fn tip_corner(&self) -> Option<(f32, f32)> {
        let (x, bottom) = self.tip_anchor(self.tip.about?)?;
        let (width, height) = self.tip.size;
        let margin = (style::SIDE_MARGIN * self.geometry.scale).round();
        let last = (self.geometry.window.width() as f32 - margin - width).max(margin);
        let left = (x - width / 2.0).clamp(margin, last).round();
        Some((left, (bottom - height).max(0.0).round()))
    }

    pub(super) fn place_tip(&self) -> platform::Result<()> {
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        // What a fading label was about may be gone, and its place with it.
        let ((left, top), open) = match self.tip_corner() {
            Some(corner) => (corner, self.tip.opening.value()),
            None => ((0.0, 0.0), 0.0),
        };
        scene.place_tip(left, top, open, self.geometry.scale)
    }

    /// The part of the window the label may be in, while it is open. An app's label moves with
    /// its icon, so that is all the room the row can take, and as high as an icon can lift it.
    pub(super) fn tip_region(&self) -> Option<RectPx> {
        let fading = !self.tip.open && self.tip.opening.value() > 0.0;
        let about = self.tip.about.filter(|_| self.tip.open || fading)?;
        let (left, top) = self.tip_corner()?;
        let (width, height) = self.tip.size;
        Some(match about {
            About::Item(_) if !fading => {
                let geometry = &self.geometry;
                let gap = (style::OVERFLOW_GAP * geometry.scale) as i32;
                RectPx {
                    left: left.min(geometry.center_x - geometry.column_half) as i32,
                    top: (geometry.row_top as i32 - gap - height as i32).max(0),
                    right: (left + width).max(geometry.center_x + geometry.column_half) as i32,
                    bottom: geometry.background_top as i32,
                }
            }
            _ => RectPx {
                left: left as i32,
                top: top as i32,
                right: (left + width) as i32,
                bottom: (top + height) as i32,
            },
        })
    }
}
