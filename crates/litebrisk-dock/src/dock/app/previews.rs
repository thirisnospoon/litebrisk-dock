//! The pictures of a running app's windows, shown while the pointer rests on its icon. A click
//! on one brings that window to the front, and its button closes it.

use std::time::Duration;

use platform::PointPx;
use platform::appbar::AppBarNotice;
use platform::apps::{self, WindowId};
use platform::compose::RectF;
use platform::text::Text;
use platform::thumbnail::Thumbnail;
use platform::window::{Button, Event, WindowRef};

use super::Dock;
use crate::dock::previews::{self, Card, Hit};
use crate::dock::scene::{Area, PreviewsLook};
use crate::dock::style;
use crate::dock::unfold::Unfold;

pub(super) const PREVIEW_TIMER: usize = 8;
/// How long the pointer rests on an icon before its windows show. Between two icons, while
/// they show, there is no wait.
const OPEN_DELAY: Duration = Duration::from_millis(500);
/// How long they stay after the pointer has left both the icon and them, so it can cross the
/// gap between.
const CLOSE_DELAY: Duration = Duration::from_millis(250);
/// The most windows shown; the menu names more.
const MAX_WINDOWS: usize = 12;

struct Shot {
    window: WindowId,
    title: String,
}

pub(super) struct Previews {
    /// The name of the item whose windows show.
    item: Option<String>,
    shots: Vec<Shot>,
    cards: Vec<Card>,
    pub(super) opening: Unfold,
    /// In DIPs.
    size: (f32, f32),
    /// The middle of the icon, in client pixels.
    center: f32,
    /// The bottom edge, in pixels above the window's: the window can grow at its top.
    above: f32,
    /// The pointer is on them, on a card or between.
    inside: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    /// What `PREVIEW_TIMER` is set for.
    waiting: Option<Wait>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Wait {
    /// To show the windows of this item.
    Open(String),
    Close,
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            item: None,
            shots: Vec::new(),
            cards: Vec::new(),
            opening: Unfold::default(),
            size: (0.0, 0.0),
            center: 0.0,
            above: 0.0,
            inside: false,
            hover: None,
            pressed: None,
            waiting: None,
        }
    }
}

impl Dock {
    /// Whether the pointer is on the previews.
    pub(super) fn on_open_previews(&self) -> bool {
        self.previews.inside
    }

    pub(super) fn previews_open(&self) -> bool {
        self.previews.item.is_some()
    }

    /// Follows the pointer: shows the windows of the running app it rests on, and hides them
    /// once it is elsewhere. `over` is the item under it, `None` where the label was dismissed.
    pub(super) fn update_previews(&mut self, window: WindowRef, over: Option<usize>) {
        if self.previews.inside {
            return self.preview_wait(window, None);
        }
        let running = over
            .and_then(|index| self.items.get(index))
            .filter(|item| item.running())
            .map(|item| item.name.clone());
        match running {
            Some(name) if self.previews.item.as_ref() == Some(&name) => {
                self.preview_wait(window, None);
            }
            Some(name) if self.previews_open() => self.open_previews(window, &name),
            Some(name) => self.preview_wait(window, Some(Wait::Open(name))),
            None if self.previews_open() => self.preview_wait(window, Some(Wait::Close)),
            None => self.preview_wait(window, None),
        }
    }

    fn preview_wait(&mut self, window: WindowRef, wait: Option<Wait>) {
        if self.previews.waiting == wait {
            return;
        }
        match &wait {
            Some(Wait::Open(_)) => window.set_timer(PREVIEW_TIMER, OPEN_DELAY),
            Some(Wait::Close) => window.set_timer(PREVIEW_TIMER, CLOSE_DELAY),
            None => window.kill_timer(PREVIEW_TIMER),
        }
        self.previews.waiting = wait;
    }

    pub(super) fn preview_due(&mut self, window: WindowRef) {
        window.kill_timer(PREVIEW_TIMER);
        match self.previews.waiting.take() {
            Some(Wait::Open(name)) if !self.menu_is_open() && !self.is_carrying() => {
                self.open_previews(window, &name);
            }
            Some(Wait::Close) => {
                self.close_previews(window);
                self.update_tip(window);
            }
            Some(Wait::Open(_)) | None => {}
        }
    }

    pub(super) fn open_previews(&mut self, window: WindowRef, name: &str) {
        self.preview_wait(window, None);
        let Some(index) = self.items.iter().position(|item| item.name == name) else {
            return self.close_previews(window);
        };
        let Some(slot) = self.layout.slots.get(index) else {
            return self.close_previews(window);
        };
        let geometry = &self.geometry;
        let scale = geometry.scale;
        let center = geometry.to_client(slot.center);
        // Clear of the icon at its largest, which it is under the pointer.
        let icon_top = geometry.baseline - geometry.metrics.max_icon() * scale;
        let top = icon_top.min(geometry.background_top) - (style::OVERFLOW_GAP * scale).round();
        let above = geometry.window.height() as f32 - top;

        let mut windows = self.items[index].windows.clone();
        // The front one comes first in the list; cards keep their places instead.
        windows.sort_unstable();
        windows.truncate(MAX_WINDOWS);
        if windows.is_empty() {
            return self.close_previews(window);
        }
        let sizes: Vec<(f32, f32)> = windows
            .iter()
            .map(|&id| {
                // A window that has just closed has none; the next listing takes it away.
                let size = Thumbnail::new(window, id).ok().and_then(|shot| shot.size());
                size.map_or((0.0, 0.0), |(w, h)| (w as f32 / scale, h as f32 / scale))
            })
            .collect();
        let shots: Vec<Shot> = windows
            .into_iter()
            .map(|id| Shot {
                window: id,
                title: apps::title(id),
            })
            .collect();
        let room = geometry.window.width() as f32 / scale - 2.0 * style::SIDE_MARGIN;
        let (cards, size) = previews::arrange(&sizes, room);
        let before = std::mem::take(&mut self.previews);
        self.previews = Previews {
            item: Some(name.to_owned()),
            shots,
            cards,
            opening: before.opening,
            inside: before.inside,
            size,
            center,
            above,
            ..Previews::default()
        };
        if before.item.as_deref() != Some(name) {
            self.previews.opening.change();
        }
        self.previews.opening.open();
        // The cards carry the names.
        self.update_tip(window);
        self.relayout(window);
        self.draw_previews(window);
    }

    pub(super) fn close_previews(&mut self, window: WindowRef) {
        self.preview_wait(window, None);
        if self.previews.item.take().is_none() {
            return;
        }
        self.previews.pressed = None;
        self.previews.opening.close();
        self.previews.hover = None;
        self.show_preview_highlight();
        if std::mem::take(&mut self.previews.inside) {
            // The pointer is over what was there; if it is still over the dock, its next move
            // tells.
            self.inside = false;
            self.pointer = None;
            self.hover.set_target(0.0);
        }
        self.apply_hit_region(window);
        self.dirty = true;
    }

    /// Follows a drag from another program, which Windows does not report as the pointer.
    /// `Some` while it is on the previews, with the window of the picture under it.
    pub(super) fn drag_on_previews(
        &mut self,
        window: WindowRef,
        point: PointPx,
    ) -> Option<Option<WindowId>> {
        if !self.previews_open() {
            return None;
        }
        let inside = self.on_previews(point);
        let on = self.preview_hit(point).filter(|_| inside);
        let shot = on.and_then(|(Hit::Card(index) | Hit::Close(index))| {
            Some((index, self.previews.shots.get(index)?.window))
        });
        // The button that closes a window does nothing for a drag.
        let hover = shot.map(|(index, _)| Hit::Card(index));
        if hover != self.previews.hover {
            self.previews.hover = hover;
            self.show_preview_highlight();
        }
        let over = self.item_at(point).and_then(|index| self.items.get(index));
        match over.filter(|_| !inside).map(|item| item.name.as_str()) {
            Some(name) if self.previews.item.as_deref() != Some(name) => {
                self.close_previews(window);
            }
            None if !inside => self.preview_wait(window, Some(Wait::Close)),
            _ => self.preview_wait(window, None),
        }
        inside.then(|| shot.map(|(_, target)| target))
    }

    /// The drag may come back over the gap between the dock and them.
    pub(super) fn drag_left_previews(&mut self, window: WindowRef) {
        if self.previews_open() {
            if self.previews.hover.take().is_some() {
                self.show_preview_highlight();
            }
            self.preview_wait(window, Some(Wait::Close));
        }
    }

    /// The app's windows may be others than those shown.
    pub(super) fn refresh_previews(&mut self, window: WindowRef) {
        let Some(name) = self.previews.item.clone() else {
            return;
        };
        let windows = self
            .items
            .iter()
            .find(|item| item.name == name)
            .map(|item| item.windows.as_slice())
            .unwrap_or_default();
        let same = windows.len().min(MAX_WINDOWS) == self.previews.shots.len()
            && self
                .previews
                .shots
                .iter()
                .all(|shot| windows.contains(&shot.window));
        if !same {
            let center = self.previews.center;
            self.open_previews(window, &name);
            // Under the pointer the cards stay where they were as far as they can.
            self.previews.center = center;
            self.dirty = true;
        }
    }

    /// The room the previews need above the dock's background, in DIPs.
    pub(super) fn previews_room(&self, scale: f32) -> f32 {
        if self.previews_open() {
            let raised = self.previews.above - self.geometry.reserve as f32;
            self.previews.size.1 + raised.max(0.0) / scale
        } else {
            0.0
        }
    }

    pub(super) fn previews_rect(&self) -> RectF {
        let scale = self.geometry.scale;
        let width = (self.previews.size.0 * scale).round();
        let margin = (style::SIDE_MARGIN * scale).round();
        let last = (self.geometry.window.width() as f32 - margin - width).max(margin);
        let left = (self.previews.center - width / 2.0)
            .clamp(margin, last)
            .round();
        let bottom = (self.geometry.window.height() as f32 - self.previews.above).round();
        RectF {
            left,
            top: bottom - (self.previews.size.1 * scale).round(),
            right: left + width,
            bottom,
        }
    }

    /// Draws the cards into the scene.
    pub(super) fn draw_previews(&mut self, window: WindowRef) {
        if !self.previews_open() {
            return;
        }
        let scale = self.geometry.scale;
        let titles: Vec<Option<Text>> = self
            .previews
            .cards
            .iter()
            .zip(&self.previews.shots)
            .map(|(card, shot)| {
                self.notifications
                    .label(&shot.title, card.title_width() * scale, scale)
            })
            .collect();
        let close = self.notifications.glyph(style::CLOSE_GLYPH, scale);
        let name = self.previews.item.as_ref();
        let icon = name.and_then(|name| self.icons.get(name)?.as_ref());
        let windows: Vec<WindowId> = self.previews.shots.iter().map(|shot| shot.window).collect();
        if let Some(scene) = &mut self.scene {
            let look = PreviewsLook {
                cards: &self.previews.cards,
                windows: &windows,
                titles: &titles,
                icon,
                close: close.as_ref(),
            };
            match scene.set_previews(window, &look, scale) {
                Ok(None) => {}
                Ok(Some(error)) | Err(error) => self.log.warn(format_args!("previews: {error}")),
            }
        }
        self.show_preview_highlight();
    }

    fn show_preview_highlight(&mut self) {
        let scale = self.geometry.scale;
        let hit = self.previews.pressed.or(self.previews.hover);
        let on = hit.map(|(Hit::Card(index) | Hit::Close(index))| index);
        let card = on.and_then(|index| self.previews.cards.get(index));
        let rect = card.map(|card| scaled(&card.rect, scale));
        let closing = matches!(hit, Some(Hit::Close(_)));
        let pressed = self.previews.pressed.is_some() && !closing;
        if let Some(scene) = &self.scene
            && let Err(error) = scene
                .set_highlight(Area::Previews, rect, pressed, scale)
                .and_then(|()| scene.show_close(on, closing))
        {
            self.log.warn(format_args!("{error}"));
        }
        self.dirty = true;
    }

    /// Moves the previews for this frame, and drops the pictures once they have closed.
    pub(super) fn place_previews(&mut self) -> platform::Result<()> {
        let rect = self.previews_rect();
        self.previews.opening.aim(rect);
        let look = self.previews.opening.look(rect.bottom);
        if self.previews.opening.is_gone() && !self.previews.shots.is_empty() {
            self.previews.shots.clear();
            if let Some(scene) = &mut self.scene {
                scene.clear_previews()?;
            }
        }
        let scene = self.scene.as_ref();
        scene.map_or(Ok(()), |scene| {
            scene.place_previews(&look, rect, self.geometry.scale)
        })
    }

    /// Handles an event over the previews. False when the rest of the dock should see it.
    pub(super) fn previews_event(&mut self, window: WindowRef, event: &Event) -> bool {
        if !self.previews_open() {
            return false;
        }
        match *event {
            Event::PointerMove(point) => {
                let inside = self.on_previews(point);
                self.previews.inside = inside;
                if inside {
                    self.set_hover(window, None);
                }
                let hover = self.preview_hit(point);
                if hover != self.previews.hover {
                    self.previews.hover = hover;
                    self.show_preview_highlight();
                }
                inside
            }
            Event::PointerLeave => {
                self.previews.inside = false;
                self.previews.pressed = None;
                if self.previews.hover.take().is_some() {
                    self.show_preview_highlight();
                }
                false
            }
            Event::ButtonDown(button, point) if self.on_previews(point) => {
                if button == Button::Left {
                    self.previews.pressed = self.preview_hit(point);
                    self.show_preview_highlight();
                }
                true
            }
            // The click belongs to something else.
            Event::ButtonDown(..) => {
                self.close_previews(window);
                false
            }
            Event::ButtonUp(_, point) if self.on_previews(point) => {
                let pressed = self.previews.pressed.take();
                self.show_preview_highlight();
                if let Some(hit) = pressed.filter(|_| pressed == self.preview_hit(point)) {
                    self.use_preview(window, hit);
                }
                true
            }
            Event::DpiChanged
            | Event::DisplayChanged
            | Event::AppBar(AppBarNotice::FullScreen(true)) => {
                self.close_previews(window);
                false
            }
            _ => false,
        }
    }

    fn use_preview(&mut self, window: WindowRef, hit: Hit) {
        let (Hit::Card(index) | Hit::Close(index)) = hit;
        let Some(shot) = self.previews.shots.get(index) else {
            return;
        };
        let target = shot.window;
        match hit {
            Hit::Card(_) => {
                self.bring(target);
                self.close_previews(window);
            }
            // The card goes when the window does: it may ask the user to save first.
            Hit::Close(_) => self.close_windows(&[target]),
        }
    }

    /// Asks windows to close, as their own close buttons do.
    pub(super) fn close_windows(&self, windows: &[WindowId]) {
        for &window in windows {
            if let Err(error) = apps::request_close(window) {
                self.log.warn(format_args!("{error}"));
            }
        }
    }

    fn on_previews(&self, point: PointPx) -> bool {
        let rect = self.previews_rect();
        let (x, y) = (point.x as f32, point.y as f32);
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }

    fn preview_hit(&self, point: PointPx) -> Option<Hit> {
        let rect = self.previews_rect();
        let scale = self.geometry.scale;
        let (x, y) = (point.x as f32 - rect.left, point.y as f32 - rect.top);
        previews::hit(&self.previews.cards, x / scale, y / scale)
    }
}

fn scaled(rect: &RectF, scale: f32) -> RectF {
    RectF {
        left: (rect.left * scale).round(),
        top: (rect.top * scale).round(),
        right: (rect.right * scale).round(),
        bottom: (rect.bottom * scale).round(),
    }
}
