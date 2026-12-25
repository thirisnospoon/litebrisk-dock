//! Pictures over the menus of other programs, with round corners and a soft opening (ADR 0024).

use std::rc::Rc;
use std::time::Duration;

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::apps::WindowId;
use platform::compose::{Color, Compositor, Layer, Paint, RectF, Transform};
use platform::live_layer::LiveLayer;
use platform::monitor::Monitor;
use platform::thumbnail::Thumbnail;
use platform::window::{Event, Handler, Options, Window, WindowRef, pointer};
use platform::{PointPx, RectPx, menus, minimizing};
use store::Log;

use super::genie::all_monitors;
use crate::product;

const RADIUS: f32 = 10.0;
/// Over light menus and dark ones.
const BORDER: Color = Color::rgba(128, 128, 128, 0.30);
/// The line Windows draws around a menu. It has square corners, so it is cut off.
const OWN_BORDER: f32 = 1.0;
/// Text behind a menu must not get in the way of the menu's own.
const OPACITY: f32 = 0.95;
const SETTLE: Duration = Duration::from_millis(260);
/// How much smaller a menu is when it begins to open.
const SHRINK: f32 = 0.05;
/// How often an open menu is looked at once it is there.
const LOOK: Duration = Duration::from_millis(250);
const LOOK_TIMER: usize = 1;

pub(super) struct SystemMenus {
    /// Over all monitors. Exists only while a menu is open: a graphics device of its own costs
    /// several megabytes.
    overlay: Option<Window<Overlay>>,
    log: Rc<Log>,
}

impl SystemMenus {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self { overlay: None, log }
    }

    /// Takes over the hidden menus in `opened` and makes a frame. `None` leaves all menus as
    /// Windows shows them. Returns whether it drew.
    pub(super) fn frame(&mut self, opened: Option<Vec<WindowId>>) -> bool {
        let Some(opened) = opened else {
            self.overlay = None;
            return false;
        };
        if self.overlay.is_none() {
            if opened.is_empty() {
                return false;
            }
            self.overlay = make_overlay()
                .inspect_err(|error| self.log.warn(format_args!("system menus: {error}")))
                .ok();
        }
        let Some(overlay) = &self.overlay else {
            opened.into_iter().for_each(menus::show);
            return false;
        };
        let state = overlay.with(|overlay, on| {
            for menu in opened {
                if let Err(error) = overlay.open(on, menu) {
                    menus::show(menu);
                    self.log.warn(format_args!("system menus: {error}"));
                }
            }
            overlay.frame()
        });
        match state {
            Some(Ok(State::Moving)) => true,
            Some(Ok(State::Still)) => false,
            Some(Ok(State::Empty)) | None => {
                self.overlay = None;
                platform::memory::give_back_freed();
                false
            }
            Some(Err(error)) => {
                self.log.warn(format_args!("system menus: {error}"));
                self.overlay = None;
                false
            }
        }
    }
}

fn make_overlay() -> platform::Result<Window<Overlay>> {
    let options = Options {
        class: product::MENUS_CLASS,
        title: "",
        topmost: true,
        tool: true,
        no_activate: true,
        composited: true,
        click_through: true,
    };
    Window::create(options, |window| {
        let bounds = all_monitors()?;
        window.set_bounds(bounds)?;
        window.set_timer(LOOK_TIMER, LOOK);
        Ok(Overlay {
            compositor: Compositor::new(window)?,
            pictures: Vec::new(),
            origin: (bounds.left, bounds.top),
            clock: FrameClock::default(),
        })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Moving,
    Still,
    /// No menu is open any more.
    Empty,
}

struct Overlay {
    compositor: Compositor,
    /// The menus open, a submenu after the menu it belongs to.
    pictures: Vec<Picture>,
    /// The window's corner on the screen.
    origin: (i32, i32),
    clock: FrameClock,
}

impl Handler for Overlay {
    /// The timer only wakes the loop, which makes a frame.
    fn event(&mut self, _: WindowRef, _: Event) {}
}

impl Overlay {
    fn open(&mut self, on: WindowRef, menu: WindowId) -> platform::Result<()> {
        let Some(place) = menus::place(menu) else {
            return Ok(());
        };
        self.pictures.retain(|picture| picture.menu != menu);
        let from = pointer().map_or((0.0, 0.0), |pointer| nearest(place, pointer));
        let mut opening = Spring::new(0.0, SETTLE);
        if minimizing::is_motion_wanted() {
            opening.set_target(1.0);
        } else {
            opening = Spring::new(1.0, SETTLE);
        }
        let picture = Picture::new(&self.compositor, on, menu, place, from, opening)?;
        picture.show(self.origin)?;
        self.pictures.push(picture);
        self.compositor.commit()?;
        // The menu is topmost too, and newer.
        on.set_bounds(all_monitors()?)?;
        on.set_visible(true);
        Ok(())
    }

    fn frame(&mut self) -> platform::Result<State> {
        let mut changed = false;
        for picture in &mut self.pictures {
            let Some(place) = menus::place(picture.menu) else {
                picture.closed = true;
                continue;
            };
            menus::hide(picture.menu);
            if place != picture.place {
                picture.resize(&self.compositor, place)?;
                changed = true;
            }
        }
        let before = self.pictures.len();
        self.pictures.retain(|picture| !picture.closed);
        if self.pictures.is_empty() {
            return Ok(State::Empty);
        }
        changed |= self.pictures.len() != before;
        let moving = self.pictures.iter().any(|one| !one.opening.is_settled());
        if moving {
            let (next, period) = self.compositor.next_frame()?;
            let step = self.clock.step(next, period);
            for picture in &mut self.pictures {
                picture.opening.step(step);
            }
        } else {
            self.clock.reset();
        }
        if moving || changed {
            for picture in &self.pictures {
                picture.show(self.origin)?;
            }
            self.compositor.commit()?;
        }
        Ok(if moving { State::Moving } else { State::Still })
    }
}

/// A menu's live picture. Taken off the screen when dropped, and the menu is itself again if it is
/// still open.
struct Picture {
    menu: WindowId,
    place: RectPx,
    /// The point it opens from, in parts of its size.
    from: (f32, f32),
    opening: Spring,
    closed: bool,
    root: Layer,
    group: Layer,
    /// Cuts the picture to its round shape.
    shape: Layer,
    border: Layer,
    /// In `shape` for as long as this lives.
    _live: LiveLayer,
}

impl Picture {
    fn new(
        compositor: &Compositor,
        on: WindowRef,
        menu: WindowId,
        place: RectPx,
        from: (f32, f32),
        opening: Spring,
    ) -> platform::Result<Self> {
        let size = Thumbnail::new(on, menu)?.size();
        let size = size.unwrap_or((place.width() as u32, place.height() as u32));
        let group = compositor.create_layer()?;
        let live = LiveLayer::new(compositor, on, menu, size)?;
        let border = compositor.create_layer()?;
        let shape = compositor.create_layer()?;
        shape.add(live.layer())?;
        group.add(&shape)?;
        group.add(&border)?;
        dress(compositor, &shape, &border, place)?;
        compositor.root().add(&group)?;
        Ok(Self {
            menu,
            place,
            from,
            opening,
            closed: false,
            root: compositor.root().clone(),
            group,
            shape,
            border,
            _live: live,
        })
    }

    fn resize(&mut self, compositor: &Compositor, place: RectPx) -> platform::Result<()> {
        self.place = place;
        dress(compositor, &self.shape, &self.border, place)
    }

    fn show(&self, origin: (i32, i32)) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        self.group.set_opacity(OPACITY * open)?;
        self.group
            .set_transform(transform(self.place, origin, self.from, open))
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // Fails only with the device, and the tree goes with that.
        let _ = self.root.remove(&self.group);
        if menus::place(self.menu).is_some() {
            menus::show(self.menu);
        }
    }
}

/// Rounds the picture's corners and draws its border, for a menu at `place`.
fn dress(
    compositor: &Compositor,
    shape: &Layer,
    border: &Layer,
    place: RectPx,
) -> platform::Result<()> {
    let corner = PointPx {
        x: place.left,
        y: place.top,
    };
    let scale = Monitor::all()?
        .iter()
        .find(|monitor| monitor.bounds.contains(corner))
        .map_or(1.0, Monitor::scale);
    let radius = RADIUS * scale;
    let (width, height) = (place.width().max(1), place.height().max(1));
    let inside = |by: f32| RectF {
        left: by,
        top: by,
        right: width as f32 - by,
        bottom: height as f32 - by,
    };
    let own = (OWN_BORDER * scale).round();
    compositor.clip_round(shape, inside(own), radius)?;
    let mut drawn = Ok(());
    let image = compositor.create_image(width as u32, height as u32, |canvas| {
        drawn =
            canvas.stroke_round_rect(inside(own + 0.5), radius - 0.5, 1.0, Paint::Solid(BORDER));
    })?;
    drawn?;
    border.set_image(Some(&image))
}

/// The point of `place` nearest to `pointer`, in parts of its size: a menu opens from there, and a
/// submenu from the entry it belongs to.
fn nearest(place: RectPx, pointer: PointPx) -> (f32, f32) {
    let part =
        |at: i32, from: i32, size: i32| ((at - from) as f32 / size.max(1) as f32).clamp(0.0, 1.0);
    (
        part(pointer.x, place.left, place.width()),
        part(pointer.y, place.top, place.height()),
    )
}

/// Where the picture of a menu at `place` is while it is `open` from 0 to 1: it grows around the
/// point `from`, which stays where it is.
fn transform(place: RectPx, origin: (i32, i32), from: (f32, f32), open: f32) -> Transform {
    let less = SHRINK * (1.0 - open);
    Transform {
        scale_x: 1.0 - less,
        scale_y: 1.0 - less,
        x: (place.left - origin.0) as f32 + place.width() as f32 * less * from.0,
        y: (place.top - origin.1) as f32 + place.height() as f32 * less * from.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: RectPx = RectPx {
        left: 100,
        top: 200,
        right: 300,
        bottom: 600,
    };

    #[test]
    fn a_menu_opens_from_the_point_nearest_to_the_pointer() {
        assert_eq!(nearest(PLACE, PointPx { x: 90, y: 190 }), (0.0, 0.0));
        assert_eq!(nearest(PLACE, PointPx { x: 310, y: 400 }), (1.0, 0.5));
    }

    #[test]
    fn that_point_stays_in_place_and_an_open_menu_is_exactly_there() {
        let begun = transform(PLACE, (0, 0), (1.0, 0.5), 0.0);
        assert!((begun.x + 200.0 * begun.scale_x - 300.0).abs() < 0.01);
        assert!((begun.y + 200.0 * begun.scale_y - 400.0).abs() < 0.01);
        let open = transform(PLACE, (-1920, 0), (1.0, 0.5), 1.0);
        assert_eq!(open, Transform::translate(2020.0, 200.0));
    }
}
