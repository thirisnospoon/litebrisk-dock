//! Windows that go into their icons as they are minimized and come out of them again
//! (ADR 0022).

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::clock::FrameClock;
use domain::genie::{Rect, Style};
use platform::apps::{self, WindowId};
use platform::compose::{Compositor, Layer, RectF, Transform, Trapezoid};
use platform::live_layer::LiveLayer;
use platform::monitor::Monitor;
use platform::opening::Concealed;
use platform::thumbnail::Thumbnail;
use platform::window::{Event, Handler, Options, Window, WindowRef};
use platform::{RectPx, minimizing, screen};
use store::Log;

use super::turning::{self, Turn};
use crate::product;

/// How far a slice goes on under the next one, in pixels on the screen: their edges are soft,
/// and what is behind the window would show between them.
const UNDERLAP: f32 = 1.5;
/// How many windows are on their way at once; more just go.
const MOST: usize = 4;
/// The frames a picture that has come out is shown before it is copied: the copy is of what the
/// screen shows.
const FRAMES_TO_COPY: u32 = 3;
/// How long the copy stays over a window that is back, which lays itself out and draws anew.
const SETTLE: Duration = Duration::from_millis(140);
/// How long it waits for one that does not come back.
const PATIENCE: Duration = Duration::from_millis(500);
/// How long the copy takes to fade.
const FADE: Duration = Duration::from_millis(90);
/// How many places of minimized windows are kept.
const MOST_PLACES: usize = 256;

/// What a dock wants to happen to a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motion {
    /// It was minimized, and was seen there before, if known.
    Minimized(WindowId, Option<RectPx>),
    /// The same, with all others to show the desktop: that is to happen at once.
    PutAway(WindowId, Option<RectPx>),
    /// Minimize it.
    Minimize(WindowId),
    /// Bring it back and to the front.
    Restore(WindowId),
}

impl Motion {
    pub(super) fn window(self) -> WindowId {
        match self {
            Self::Minimized(window, _)
            | Self::PutAway(window, _)
            | Self::Minimize(window)
            | Self::Restore(window) => window,
        }
    }
}

pub(super) struct Genie {
    /// Over all monitors and under the dock. Exists only while a window is on its way: a
    /// graphics device of its own costs several megabytes.
    overlay: Option<Window<Overlay>>,
    /// Where minimized windows were seen.
    places: HashMap<WindowId, RectPx>,
    log: Rc<Log>,
}

impl Genie {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            overlay: None,
            places: HashMap::new(),
            log,
        }
    }

    /// Where a window about to move is, or comes back to.
    pub(super) fn place_of(&self, motion: Motion) -> Option<RectPx> {
        self.known_place(motion)
            .or_else(|| minimizing::place_to_restore(motion.window(), (0, 0)))
    }

    /// Carries `motion` out, animated between the window's place and `icon` when it can be.
    pub(super) fn start(
        &mut self,
        motion: Motion,
        style: Style,
        icon: Option<RectPx>,
        dock: WindowRef,
    ) {
        let window = motion.window();
        if let Some(icon) = icon
            && !matches!(motion, Motion::PutAway(..))
            && minimizing::is_motion_wanted()
            && self.fly(motion, style, icon, dock)
        {
            return;
        }
        match motion {
            Motion::Minimized(_, from) | Motion::PutAway(_, from) => {
                if let Some(place) = from {
                    self.remember(window, place);
                }
            }
            Motion::Minimize(_) => apps::minimize(window),
            Motion::Restore(_) => apps::activate(window),
        }
    }

    fn fly(&mut self, motion: Motion, style: Style, icon: RectPx, dock: WindowRef) -> bool {
        if let Motion::Minimized(window, _) = motion
            && self.is_minimizing(window)
        {
            // The dock did that itself.
            return true;
        }
        if self.overlay.is_none() {
            self.overlay = self.make_overlay();
        }
        let known = self.known_place(motion);
        let begun = self.overlay.as_ref().and_then(|overlay| {
            overlay.with(|overlay, on| overlay.begin(on, dock, motion, known, style, icon))
        });
        match begun {
            Some(Ok(Some(place))) => {
                if !matches!(motion, Motion::Restore(_)) {
                    self.remember(motion.window(), place);
                }
                true
            }
            Some(Err(error)) => {
                self.fail(&error);
                false
            }
            Some(Ok(None)) | None => false,
        }
    }

    /// Brings a window that is not minimized to the front, over a picture of what was there.
    pub(super) fn turn(&mut self, window: WindowId, dock: WindowRef) {
        if minimizing::is_motion_wanted() {
            if self.overlay.is_none() {
                self.overlay = self.make_overlay();
            }
            let begun = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.with(|overlay, on| overlay.turn(on, dock, window)));
            match begun {
                Some(Ok(true)) => return,
                Some(Err(error)) => self.fail(&error),
                Some(Ok(false)) | None => {}
            }
        }
        turning::bring_forward(window);
    }

    /// Grows a new window out of `icon`. It shows without that when the picture cannot be made.
    pub(super) fn open(&mut self, window: Concealed, style: Style, icon: RectPx, dock: WindowRef) {
        if self.overlay.is_none() {
            self.overlay = self.make_overlay();
        }
        let begun = self.overlay.as_ref().and_then(|overlay| {
            overlay.with(|overlay, on| overlay.open(on, dock, window, style, icon))
        });
        if let Some(Err(error)) = begun {
            self.fail(&error);
        }
    }

    fn remember(&mut self, window: WindowId, place: RectPx) {
        self.places.retain(|&window, _| apps::is_minimized(window));
        if self.places.len() < MOST_PLACES {
            self.places.insert(window, place);
        }
    }

    fn known_place(&self, motion: Motion) -> Option<RectPx> {
        match motion {
            Motion::Minimize(window) => apps::bounds(window),
            Motion::Minimized(_, from) | Motion::PutAway(_, from) => from,
            Motion::Restore(window) => self.places.get(&window).copied(),
        }
    }

    fn is_minimizing(&self, window: WindowId) -> bool {
        let with = |overlay: &Window<Overlay>| {
            overlay.with(|overlay, _| {
                let mut flights = overlay.flights.iter();
                flights.any(|flight| flight.window == window && flight.way == Way::In)
            })
        };
        self.overlay.as_ref().and_then(with).unwrap_or(false)
    }

    fn make_overlay(&self) -> Option<Window<Overlay>> {
        let options = Options {
            class: product::GENIE_CLASS,
            title: "",
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        Window::create(options, |window| {
            Ok(Overlay {
                compositor: Compositor::new(window)?,
                flights: Vec::new(),
                turn: None,
                origin: (0, 0),
                pace: Pace::default(),
                clock: FrameClock::default(),
            })
        })
        .inspect_err(|error| self.log.error(format_args!("minimize animation: {error}")))
        .ok()
    }

    /// Makes one frame while a window is on its way. Returns whether it drew.
    pub(super) fn frame(&mut self) -> bool {
        let Some(overlay) = &self.overlay else {
            return false;
        };
        match overlay.with(Overlay::frame) {
            Some(Ok(drew)) => {
                if overlay.with(|overlay, _| overlay.is_idle()).unwrap_or(true) {
                    let pace = overlay.with(|overlay, _| overlay.pace).unwrap_or_default();
                    if pace.frames > 0 {
                        self.log.info(format_args!(
                            "window animation: {} frames, {} late, the longest work {:.1} ms",
                            pace.frames,
                            pace.late,
                            pace.longest.as_secs_f32() * 1000.0
                        ));
                    }
                    self.overlay = None;
                    platform::memory::give_back_freed();
                }
                drew
            }
            Some(Err(error)) => {
                self.fail(&error);
                false
            }
            None => false,
        }
    }

    /// Ends the animation without leaving a window behind. The next one makes the overlay
    /// anew, as after a lost device.
    fn fail(&mut self, error: &platform::Error) {
        self.log.warn(format_args!("minimize animation: {error}"));
        if let Some(overlay) = self.overlay.take() {
            overlay.with(|overlay, _| overlay.finish());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Into the icon.
    In,
    Out,
}

/// A window on its way.
struct Flight {
    window: WindowId,
    way: Way,
    picture: Picture,
    place: RectPx,
    icon: RectPx,
    gone: Duration,
    /// A new window, hidden until its picture has grown.
    concealed: Option<Concealed>,
    /// Minimize the window once its picture is over it.
    minimize: bool,
    /// The frames since a window that comes out has been in its place.
    arrived: u32,
    /// Since the window itself was asked to come back.
    landing: Option<Landing>,
}

/// A window coming back under a copy of its picture. The live one would show how the window
/// lays itself out.
struct Landing {
    asked: Instant,
    /// When it was first seen to be back.
    back: Option<Instant>,
    /// `None` when the screen could not be copied: the live picture stays instead.
    copy: Option<Copy>,
}

/// A still picture, taken off the screen when dropped.
struct Copy {
    root: Layer,
    layer: Layer,
}

impl Drop for Copy {
    fn drop(&mut self) {
        // Fails only with the device, and the tree goes with that.
        let _ = self.root.remove(&self.layer);
    }
}

/// How evenly the frames came.
#[derive(Debug, Clone, Copy, Default)]
struct Pace {
    frames: u32,
    late: u32,
    longest: Duration,
}

struct Overlay {
    compositor: Compositor,
    flights: Vec<Flight>,
    turn: Option<Turn>,
    /// The window's corner on the screen.
    origin: (i32, i32),
    clock: FrameClock,
    pace: Pace,
}

impl Handler for Overlay {
    fn event(&mut self, _: WindowRef, _: Event) {}
}

impl Overlay {
    /// Returns where the window is or comes back to; `None` when it has no picture or too many
    /// are on their way.
    fn begin(
        &mut self,
        on: WindowRef,
        dock: WindowRef,
        motion: Motion,
        known: Option<RectPx>,
        style: Style,
        icon: RectPx,
    ) -> platform::Result<Option<RectPx>> {
        let window = motion.window();
        let way = if matches!(motion, Motion::Restore(_)) {
            Way::Out
        } else {
            Way::In
        };
        // Turned back on its way, it goes on from where it is.
        let before = self
            .flights
            .iter()
            .position(|flight| flight.window == window)
            .map(|at| self.flights.remove(at));
        if self.flights.len() >= MOST {
            return Ok(None);
        }
        let gone = before.as_ref().map_or(Duration::ZERO, |flight| {
            if flight.way == way {
                flight.gone
            } else {
                flight.picture.way().saturating_sub(flight.gone)
            }
        });
        let picture = match before {
            Some(flight) => flight.picture,
            None => {
                let Some(size) = Thumbnail::new(on, window)?.size() else {
                    return Ok(None);
                };
                Picture::new(&self.compositor, on, window, size, style)?
            }
        };
        let place = known.or_else(|| minimizing::place_to_restore(window, picture.size));
        let Some(place) = place else {
            return Ok(None);
        };
        let flight = Flight {
            concealed: None,
            window,
            way,
            picture,
            place,
            icon,
            gone,
            minimize: matches!(motion, Motion::Minimize(_)),
            arrived: 0,
            landing: None,
        };
        self.add(on, dock, flight)?;
        Ok(Some(place))
    }

    /// Does nothing when the window has no picture or too many are on their way.
    fn open(
        &mut self,
        on: WindowRef,
        dock: WindowRef,
        concealed: Concealed,
        style: Style,
        icon: RectPx,
    ) -> platform::Result<()> {
        let window = concealed.window();
        let size = Thumbnail::new(on, window)?.size();
        let (Some(size), Some(place)) = (size, apps::bounds(window)) else {
            return Ok(());
        };
        if self.flights.len() >= MOST {
            return Ok(());
        }
        let flight = Flight {
            window,
            way: Way::Out,
            picture: Picture::new(&self.compositor, on, window, size, style)?,
            place,
            icon,
            gone: Duration::ZERO,
            concealed: Some(concealed),
            minimize: false,
            arrived: 0,
            landing: None,
        };
        self.add(on, dock, flight)
    }

    fn add(&mut self, on: WindowRef, dock: WindowRef, flight: Flight) -> platform::Result<()> {
        self.prepare(on, dock)?;
        self.flights.push(flight);
        self.show()?;
        on.set_visible(true);
        Ok(())
    }

    /// Covers all monitors when the first window is about to move.
    fn prepare(&mut self, on: WindowRef, dock: WindowRef) -> platform::Result<()> {
        if self.is_idle() {
            let bounds = all_monitors()?;
            self.origin = (bounds.left, bounds.top);
            on.set_bounds(bounds)?;
            on.place_behind(dock)?;
            self.clock.reset();
        }
        Ok(())
    }

    /// False when the window should simply come forward.
    fn turn(&mut self, on: WindowRef, dock: WindowRef, window: WindowId) -> platform::Result<bool> {
        if self
            .turn
            .as_ref()
            .is_some_and(|turn| turn.window() == window)
        {
            return Ok(true);
        }
        // The one before is in front by now, or not wanted there any more.
        self.turn = None;
        self.prepare(on, dock)?;
        let monitors: Vec<RectPx> = Monitor::all()?.iter().map(|one| one.bounds).collect();
        self.turn = Turn::new(&self.compositor, on, window, self.origin, &monitors)?;
        self.compositor.commit()?;
        if self.turn.is_some() {
            on.set_visible(true);
        }
        Ok(self.turn.is_some())
    }

    fn is_idle(&self) -> bool {
        self.flights.is_empty() && self.turn.is_none()
    }

    fn frame(&mut self, on: WindowRef) -> platform::Result<bool> {
        if self.is_idle() {
            return Ok(false);
        }
        let (next, period) = self.compositor.next_frame()?;
        let began = Instant::now();
        let step = self.clock.step(next, period);
        self.pace.frames += 1;
        self.pace.late += u32::from(step > period * 3 / 2);
        for flight in &mut self.flights {
            flight.follow(&self.compositor, on)?;
            flight.advance(step);
            if flight.arrived == FRAMES_TO_COPY && flight.landing.is_none() {
                let copy = copy(&self.compositor, flight.place, self.origin);
                // Over the window before it comes back.
                self.compositor.commit()?;
                flight.land(copy.ok());
            }
        }
        if let Some(turn) = &mut self.turn {
            turn.advance(step);
        }
        self.turn.take_if(|turn| turn.is_over());
        self.flights.retain(|flight| !flight.is_over());
        if self.is_idle() {
            on.set_visible(false);
            return Ok(false);
        }
        self.show()?;
        self.pace.longest = self.pace.longest.max(began.elapsed());
        Ok(true)
    }

    fn show(&self) -> platform::Result<()> {
        self.flights
            .iter()
            .try_for_each(|flight| flight.show(self.origin))?;
        self.turn.as_ref().map_or(Ok(()), Turn::show)?;
        self.compositor.commit()
    }

    /// Leaves every window where it was going.
    fn finish(&mut self) {
        if let Some(mut turn) = self.turn.take() {
            turn.bring();
        }
        for flight in self.flights.drain(..) {
            match flight.way {
                Way::In if flight.minimize => apps::minimize(flight.window),
                Way::Out if flight.landing.is_none() && flight.concealed.is_none() => {
                    apps::activate(flight.window);
                }
                Way::In | Way::Out => {}
            }
        }
    }
}

/// A window's live picture, taken off the screen when dropped.
struct Picture {
    root: Layer,
    group: Layer,
    /// From the top down, each over the one before it.
    slices: Vec<LiveLayer>,
    size: (u32, u32),
    style: Style,
}

impl Picture {
    fn new(
        compositor: &Compositor,
        on: WindowRef,
        of: WindowId,
        size: (u32, u32),
        style: Style,
    ) -> platform::Result<Self> {
        let group = compositor.create_layer()?;
        let slices = (0..style.slices())
            .map(|_| {
                let slice = LiveLayer::new(compositor, on, of, size)?;
                group.add(slice.layer())?;
                Ok(slice)
            })
            .collect::<platform::Result<_>>()?;
        compositor.root().add(&group)?;
        Ok(Self {
            root: compositor.root().clone(),
            group,
            slices,
            size,
            style,
        })
    }

    /// How long the window is on its way.
    fn way(&self) -> Duration {
        Duration::from_millis(match self.style {
            Style::Pour => 480,
            Style::Shrink => 380,
        })
    }

    fn show(&self, place: Rect, icon: Rect, progress: f32) -> platform::Result<()> {
        self.group.set_opacity(self.style.opacity(progress))?;
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let under = UNDERLAP * height / (place.bottom - place.top).max(1.0);
        let lines = self.style.lines(place, icon, progress);
        for (slice, edges) in self.slices.iter().zip(lines.windows(2)) {
            let layer = slice.layer();
            let (upper, lower) = (edges[0], edges[1]);
            let from = RectF {
                left: 0.0,
                top: upper.part * height,
                right: width,
                bottom: lower.part * height,
            };
            if from.bottom - from.top < 0.01 {
                layer.set_opacity(0.0)?;
                continue;
            }
            layer.set_opacity(1.0)?;
            layer.set_clip(Some(RectF {
                bottom: (from.bottom + under).min(height),
                ..from
            }))?;
            layer.bend(
                from,
                Trapezoid {
                    top: upper.y,
                    bottom: lower.y,
                    upper: (upper.left, upper.right),
                    lower: (lower.left, lower.right),
                },
            )?;
        }
        Ok(())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // Fails only with the device, and the tree goes with that.
        let _ = self.root.remove(&self.group);
    }
}

/// Puts a copy of what the screen shows at `place` over it.
fn copy(compositor: &Compositor, place: RectPx, origin: (i32, i32)) -> platform::Result<Copy> {
    let pixels = screen::copy(place)?;
    let layer = compositor.create_layer()?;
    let image = compositor.image_from_pixels(&pixels, pixels.width, pixels.height)?;
    layer.set_image(Some(&image))?;
    layer.set_transform(Transform::translate(
        (place.left - origin.0) as f32,
        (place.top - origin.1) as f32,
    ))?;
    compositor.root().add(&layer)?;
    Ok(Copy {
        root: compositor.root().clone(),
        layer,
    })
}

impl Flight {
    /// A program often sizes its new window once more after it shows.
    fn follow(&mut self, compositor: &Compositor, on: WindowRef) -> platform::Result<()> {
        if self.concealed.is_none() {
            return Ok(());
        }
        let Some(place) = apps::bounds(self.window).filter(|&place| place != self.place) else {
            return Ok(());
        };
        self.place = place;
        if let Some(size) = Thumbnail::new(on, self.window)?.size()
            && size != self.picture.size
        {
            self.picture = Picture::new(compositor, on, self.window, size, self.picture.style)?;
        }
        Ok(())
    }

    fn advance(&mut self, step: Duration) {
        if self.minimize && !step.is_zero() {
            self.minimize = false;
            apps::minimize(self.window);
        }
        self.gone = (self.gone + step).min(self.picture.way());
        if self.way == Way::Out && self.gone == self.picture.way() {
            self.arrived += 1;
        }
        if let Some(landing) = &mut self.landing
            && landing.back.is_none()
            && !apps::is_minimized(self.window)
        {
            landing.back = Some(Instant::now());
        }
    }

    /// Has the window itself come back, under `copy`.
    fn land(&mut self, copy: Option<Copy>) {
        self.landing = Some(Landing {
            asked: Instant::now(),
            back: None,
            copy,
        });
        match self.concealed.take() {
            Some(concealed) => drop(concealed),
            None => apps::activate(self.window),
        }
    }

    fn is_over(&self) -> bool {
        if self.concealed.as_ref().is_some_and(|one| !one.is_fit()) {
            return true;
        }
        match self.way {
            Way::In => self.gone == self.picture.way(),
            Way::Out => self
                .landing
                .as_ref()
                .is_some_and(|landing| landing.fade() == 1.0),
        }
    }

    fn show(&self, (left, top): (i32, i32)) -> platform::Result<()> {
        if let Some(landing) = &self.landing {
            let shown = 1.0 - landing.fade();
            if let Some(copy) = &landing.copy {
                self.picture.group.set_opacity(0.0)?;
                return copy.layer.set_opacity(shown);
            }
            return self.picture.group.set_opacity(shown);
        }
        let part = self.gone.as_secs_f32() / self.picture.way().as_secs_f32();
        let progress = match self.way {
            Way::In => part,
            Way::Out => 1.0 - part,
        };
        let on_window = |rect: RectPx| Rect {
            left: (rect.left - left) as f32,
            top: (rect.top - top) as f32,
            right: (rect.right - left) as f32,
            bottom: (rect.bottom - top) as f32,
        };
        self.picture
            .show(on_window(self.place), on_window(self.icon), progress)
    }
}

impl Landing {
    /// How far the copy has faded, from 0 to 1.
    fn fade(&self) -> f32 {
        let begins = self
            .back
            .map_or(self.asked + PATIENCE, |back| back + SETTLE);
        let faded = Instant::now().saturating_duration_since(begins);
        (faded.as_secs_f32() / FADE.as_secs_f32()).min(1.0)
    }
}

/// The smallest rectangle around all monitors.
pub(super) fn all_monitors() -> platform::Result<RectPx> {
    let mut all = Monitor::all()?.into_iter().map(|monitor| monitor.bounds);
    let first = all.next().unwrap_or_default();
    Ok(all.fold(first, |all, one| RectPx {
        left: all.left.min(one.left),
        top: all.top.min(one.top),
        right: all.right.max(one.right),
        bottom: all.bottom.max(one.bottom),
    }))
}

#[cfg(test)]
mod tests {
    use platform::event_loop;
    use platform::opening::ShowWatch;

    use super::*;

    struct Ears(Option<ShowWatch>, Vec<WindowId>);

    impl Handler for Ears {
        fn event(&mut self, _: WindowRef, event: Event) {
            if let (Event::WindowShown, Some(watch)) = (event, &self.0) {
                self.1.extend(watch.take());
            }
        }
    }

    /// Starts the program in `PROGRAM`, grows its window from the bottom of the screen, and
    /// writes what the screen shows to the folder in `SHOTS`.
    #[test]
    #[ignore = "starts a program and shows its window for some seconds"]
    fn open_a_program() {
        let folder = std::path::PathBuf::from(std::env::var_os("SHOTS").unwrap());
        let program = std::env::var_os("PROGRAM").unwrap();
        let mut genie = Genie::new(Rc::new(Log::open(&folder, "test")));
        let options = Options {
            class: product::DOCK_CLASS,
            title: "",
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        let ears = Window::create(options, |window| {
            Ok(Ears(Some(ShowWatch::new(window)?), Vec::new()))
        })
        .unwrap();
        let screen = Monitor::primary().unwrap().bounds;
        let middle = i32::midpoint(screen.left, screen.right);
        let icon = RectPx {
            left: middle - 24,
            top: screen.bottom - 60,
            right: middle + 24,
            bottom: screen.bottom - 12,
        };
        let mut child = std::process::Command::new(program).spawn().unwrap();
        let began = Instant::now();
        let mut shown = None;
        let mut opened = Vec::new();
        let mut shots = Vec::new();
        while began.elapsed() < Duration::from_secs(4) {
            event_loop::pump();
            for window in ears.with(|ears, _| std::mem::take(&mut ears.1)).unwrap() {
                let (owner, _) = apps::owner(window).unwrap();
                let hid = Concealed::new(window);
                opened.push(window);
                println!(
                    "{:?} {:?} {:?} hidden: {}",
                    began.elapsed(),
                    owner.exe,
                    apps::bounds(window),
                    hid.is_some()
                );
                if let Some(hid) = hid {
                    genie.open(hid, Style::Shrink, icon, ears.as_ref());
                    shown = Some(Instant::now());
                }
            }
            genie.frame();
            if shown.is_none_or(|shown| shown.elapsed() < Duration::from_millis(1000)) {
                let since = shown.map_or(0, |shown| shown.elapsed().as_millis() + 1);
                if since > 0 || shots.is_empty() {
                    shots.push((since, screen::copy(screen).unwrap()));
                }
            }
            event_loop::wait_for_frame(Duration::from_millis(20));
        }
        for window in opened {
            apps::request_close(window).unwrap();
        }
        // A Store app's starter has ended by itself.
        let _ = child.kill();
        child.wait().unwrap();
        for (at, shot) in shots {
            let name = folder.join(format!("{at:04}_{}x{}.raw", shot.width, shot.height));
            std::fs::write(name, shot.data).unwrap();
        }
    }

    /// Starts the program in `PROGRAM` twice, turns back to the first window, and writes what the
    /// screen shows to the folder in `SHOTS`.
    #[test]
    #[ignore = "starts a program twice and shows its windows for some seconds"]
    fn turn_to_a_window() {
        let folder = std::path::PathBuf::from(std::env::var_os("SHOTS").unwrap());
        let program = std::env::var_os("PROGRAM").unwrap();
        let mut genie = Genie::new(Rc::new(Log::open(&folder, "test")));
        let options = Options {
            class: product::DOCK_CLASS,
            title: "",
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        let dock = Window::create(options, |_| Ok(Ears(None, Vec::new()))).unwrap();
        let mut children = Vec::new();
        let mut windows = Vec::new();
        for _ in 0..2 {
            children.push(std::process::Command::new(&program).spawn().unwrap());
            std::thread::sleep(Duration::from_millis(900));
            windows.push(apps::foreground().unwrap());
        }
        assert_ne!(windows[0], windows[1]);
        let place = apps::bounds(windows[0]).unwrap();
        let began = Instant::now();
        genie.turn(windows[0], dock.as_ref());
        println!("begun in {:?}", began.elapsed());
        let mut front = None;
        let mut shots = Vec::new();
        while began.elapsed() < Duration::from_millis(700) {
            event_loop::pump();
            genie.frame();
            if front.is_none() && apps::foreground() == Some(windows[0]) {
                front = Some(began.elapsed());
            }
            shots.push((began.elapsed().as_millis(), screen::copy(place).unwrap()));
            event_loop::wait_for_frame(Duration::from_millis(20));
        }
        println!("in front after {front:?}");
        for child in &mut children {
            let _ = child.kill();
            child.wait().unwrap();
        }
        for (at, shot) in shots {
            let name = folder.join(format!("{at:04}_{}x{}.raw", shot.width, shot.height));
            std::fs::write(name, shot.data).unwrap();
        }
        assert!(front.is_some());
    }
}
