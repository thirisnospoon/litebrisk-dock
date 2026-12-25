//! The launchpad's window: what it shows, and what each event does.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use domain::calc;
use domain::clock::FrameClock;
use domain::launchpad::rank;
use domain::spring::Spring;
use platform::PointPx;
use platform::apps::{self, WindowId};
use platform::clipboard;
use platform::compose::{Compositor, Layer, RectF, Transform};
use platform::monitor::Monitor;
use platform::shell::{self, Pixels};
use platform::window::{Button, Event, Handler, WindowRef};
use store::Log;

use super::board::{Board, Cell, CellId, Kit};
use super::corners::{Corner, Corners};
use super::drag::Drag;
use super::folder::Open;
use super::grid::{Grid, page_after_drag};
use super::icons::{Key, file_id};
use super::library::{IconSizes, Known, Library};
use super::look;
use super::menu::Menu;
use super::pages;
use super::parts::{Dots, Field, FieldLook, Line, message};
use super::wheel::Wheel;
use super::worker::{Done, FoundFile, Job, Worker};
use super::{Opening, Request};
use crate::dock::draw::rounded;
use crate::dock::style;

const VK_BACK: u16 = 0x08;
pub(super) const VK_TAB: u16 = 0x09;
pub(super) const VK_RETURN: u16 = 0x0D;
pub(super) const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
pub(super) const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
pub(super) const VK_DOWN: u16 = 0x28;
const VK_APPS: u16 = 0x5D;
const VK_F2: u16 = 0x71;

/// The dragged icon has rested beside another.
pub(super) const REST_TIMER: usize = 1;
/// The dragged icon has rested at the side of the screen.
pub(super) const TURN_TIMER: usize = 2;

/// The longest a frame may spend drawing what is new. While something moves it has to be ready
/// for the next refresh, 6 ms away on a 165 Hz display.
const MOVING_WORK: Duration = Duration::from_millis(2);
/// Handing what was drawn to the compositor takes about half as long again.
const STILL_WORK: Duration = Duration::from_millis(5);
const FIRST_WORK: Duration = Duration::from_millis(200);
/// A step longer than this is a missed refresh even at 60 Hz.
const LATE: Duration = Duration::from_millis(25);

/// A shorter query would find a file for nearly every letter.
const SHORTEST_FOR_FILES: usize = 2;
/// Names are any length; longer ones do not fit a tile anyway.
const MOST_LABEL: usize = 128;

/// What is under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Tile(usize),
    /// Between the tiles.
    Strip,
    Dot(usize),
    Search,
    Corner(Corner),
    FolderName,
    BesideFolder,
}

/// The left button is down.
struct Press {
    at: PointPx,
    on: On,
    /// It has moved far enough to be a drag.
    moved: bool,
}

pub(super) struct View {
    pub(super) log: Rc<Log>,
    path: Option<PathBuf>,
    cache: Option<PathBuf>,
    /// The cache on disk has been read; before that nothing is asked of the shell that may be
    /// in it, and it is not written.
    cache_read: bool,
    monitor: Monitor,
    previous: Option<WindowId>,
    clicked: Instant,
    worker: Option<Worker>,
    pub(super) library: Library,
    pub(super) kit: Kit,
    /// The screen without the dock's strip.
    pub(super) screen: RectF,

    solid: Layer,
    picture: Layer,
    picture_shown: Spring,
    /// Everything but the backdrop.
    content: Layer,
    /// The grid with its search and dots, dimmed behind an open folder.
    behind: Layer,
    note: Layer,
    folder_slot: Layer,
    /// Holds the icon being dragged or a menu, above all.
    pub(super) lifted: Layer,

    pub(super) main: Board,
    /// The place in the order of each tile of the grid; empty while it shows a search.
    pub(super) places: Vec<Option<usize>>,
    dots: Dots,
    search: Field,
    query: Line,
    /// What the query comes to when it is a sum.
    sum: Option<String>,
    answer: Layer,
    /// The files last found, and whether a search for them is under way.
    files: Vec<FoundFile>,
    seeking: bool,
    pub(super) corners: Corners,
    /// The page shown before a search.
    page_before: usize,
    pub(super) folder: Option<Open>,

    pub(super) opening: Spring,
    closing: bool,
    /// The shell could not list the programs.
    failed: bool,
    press: Option<Press>,
    pub(super) menu: Option<Menu>,
    pub(super) drag: Option<Drag>,
    pointer: Option<PointPx>,
    wheel: Wheel,
    requests: Vec<Request>,
    clock: FrameClock,
    /// Results wait with the shell threads for a frame with time for them.
    backlog: bool,
    pub(super) dirty: bool,
    /// No frame has been made yet.
    first: bool,
    /// The device is gone; the window closes and the next opening starts anew.
    lost: bool,
    /// Frames made while something moved, those shown late, and the longest work for one.
    frames: u32,
    late: u32,
    longest: Duration,
    /// Icons asked for that did not come.
    without_icon: u32,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        opening: Opening,
        library: Library,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let monitor = opening.monitor;
        let kit = Kit::new(Compositor::new(window)?, monitor.scale())?;
        let (width, height) = (
            monitor.bounds.width() as f32,
            monitor.bounds.height() as f32,
        );
        let screen = RectF {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height - opening.bottom as f32,
        };
        let side = (width * look::SIDE_SHARE)
            .max(kit.px(look::SIDE_LEAST))
            .round();
        let area = RectF {
            left: side,
            top: kit.px(look::GRID_TOP),
            right: width - side,
            bottom: screen.bottom - kit.px(look::GRID_BOTTOM),
        };
        let cell = (kit.px(look::CELL.0), kit.px(look::CELL.1));
        let main = Board::new(&kit, Grid::fitted(area, cell, look::MOST, width))?;
        let dots = Dots::new(
            &kit,
            (width / 2.0, screen.bottom - kit.px(look::GRID_BOTTOM) / 2.0),
        )?;
        let search = Field::new(
            &kit,
            FieldLook {
                size: look::FIELD,
                font: (look::FIELD_TEXT, 400),
                search: true,
                hint: "Search programs, files, settings",
            },
        )?;
        let layer = || kit.compositor.create_layer();
        let view = Self {
            worker: Worker::spawn(window.waker())
                .inspect_err(|error| log.error(format_args!("launchpad: {error}")))
                .ok(),
            solid: layer()?,
            picture: layer()?,
            picture_shown: Spring::new(0.0, look::OPEN_SETTLE),
            content: layer()?,
            behind: layer()?,
            note: layer()?,
            folder_slot: layer()?,
            lifted: layer()?,
            log,
            path: opening.path,
            cache_read: opening.cache.is_none(),
            cache: opening.cache,
            previous: opening.previous,
            clicked: opening.clicked,
            monitor,
            library,
            screen,
            main,
            places: Vec::new(),
            dots,
            search,
            query: Line::default(),
            sum: None,
            answer: layer()?,
            files: Vec::new(),
            seeking: false,
            corners: Corners::new(&kit, screen)?,
            page_before: 0,
            folder: None,
            opening: Spring::new(0.0, look::OPEN_SETTLE),
            closing: false,
            failed: false,
            press: None,
            menu: None,
            drag: None,
            pointer: None,
            wheel: Wheel::default(),
            requests: Vec::new(),
            clock: FrameClock::default(),
            backlog: false,
            dirty: true,
            first: true,
            lost: false,
            frames: 0,
            late: 0,
            longest: Duration::ZERO,
            without_icon: 0,
            kit,
        };
        view.assemble(width, height)?;
        Ok(view)
    }

    fn assemble(&self, width: f32, height: f32) -> platform::Result<()> {
        // One small square stretched over the screen costs no memory. A little past the edges,
        // where stretching would fade it out.
        let edge = 16.0;
        self.solid.set_image(Some(&rounded(
            &self.kit.compositor,
            edge,
            edge,
            0.0,
            look::BACKDROP,
        )?))?;
        self.solid
            .set_transform(cover((edge, edge), (width, height)))?;
        self.picture.set_opacity(0.0)?;
        let root = self.kit.compositor.root();
        for layer in [&self.solid, &self.picture, &self.content] {
            root.add(layer)?;
        }
        for layer in [&self.behind, &self.folder_slot, &self.lifted] {
            self.content.add(layer)?;
        }
        for layer in [
            &self.main.view,
            &self.dots.layer,
            &self.search.layer,
            &self.note,
            &self.answer,
            &self.corners.layer,
        ] {
            self.behind.add(layer)?;
        }
        let field = self.field_rect();
        self.search
            .layer
            .set_transform(Transform::translate(field.left, field.top))
    }

    /// Shows the window with what is known, and asks for the rest.
    pub(super) fn start(&mut self, window: WindowRef, dock: WindowRef) {
        if let Some(worker) = &self.worker {
            if self.library.order.is_none() {
                match &self.path {
                    Some(path) => worker.submit(Job::Order(path.clone())),
                    None => self
                        .library
                        .set_order(domain::launchpad::Order::default(), false),
                }
            }
            if let Some(path) = &self.cache {
                worker.submit(Job::Cache(path.clone()));
            }
            // Before the programs, which take longest.
            worker.submit(Job::Backdrop(self.monitor.id.clone()));
            worker.submit(Job::Programs);
            worker.submit(Job::Account(self.kit.px(look::CORNER) as u32));
        } else {
            self.failed = true;
        }
        if let Some(pixels) = self.library.backdrop.take() {
            self.picture_shown = Spring::new(1.0, look::OPEN_SETTLE);
            self.show_backdrop(pixels);
        }
        self.show_account();
        let sizes = self.sizes();
        self.library.icons.retain(|(_, size), _| sizes.has(*size));
        self.draw_search();
        self.refresh(None);
        self.opening.set_target(1.0);
        if let Err(error) = window.set_bounds(self.monitor.bounds) {
            self.warn(&error);
        }
        self.frame(window);
        // Showing the window takes a while; motion begins with the next frame.
        self.clock.reset();
        window.set_visible(true);
        if !window.activate() {
            self.log
                .warn(format_args!("the launchpad could not take the focus"));
        }
        // Coming to the front put it above the dock.
        if let Err(error) = window.place_behind(dock) {
            self.warn(&error);
        }
        self.log.info(format_args!(
            "launchpad opened in {} ms",
            self.clicked.elapsed().as_millis()
        ));
    }

    /// Starts closing. `refocus` gives the focus back to the window that had it.
    pub(super) fn close(&mut self, window: WindowRef, refocus: bool) {
        if self.closing {
            return;
        }
        self.close_menu();
        self.cancel_drag(window);
        self.keep_name();
        self.closing = true;
        self.press = None;
        self.opening = Spring::new(self.opening.value(), look::CLOSE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
        if refocus
            && let Some(previous) = self.previous
            && apps::is_user_window(previous)
        {
            apps::activate(previous);
        }
        self.log.info(format_args!(
            "launchpad closed after {} moving frames, {} late, the longest work {:.1} ms",
            self.frames,
            self.late,
            self.longest.as_secs_f32() * 1000.0
        ));
        if self.without_icon > 0 {
            self.log.warn(format_args!(
                "launchpad: {} icons could not be loaded",
                self.without_icon
            ));
        }
    }

    /// Before the window goes: gives the focus to the window that had it, or to the desktop
    /// when that is gone or on another one, unless a program has taken it already.
    pub(super) fn pass_focus(&self, window: WindowRef) {
        if apps::foreground() != window.id() {
            return;
        }
        match self.previous {
            Some(previous) if apps::is_user_window(previous) => apps::activate(previous),
            _ => apps::focus_desktop(),
        }
    }

    pub(super) fn is_closed(&self) -> bool {
        self.lost || (self.closing && self.opening.is_settled() && !self.dirty)
    }

    /// Ends the window's use of the library: what is new goes to the cache on disk, and only
    /// the first page's icons stay in memory.
    pub(super) fn take_library(&mut self) -> Library {
        if self.library.news && self.cache_read && self.cache.is_some() {
            self.requests
                .push(Request::SaveCache(self.library.to_cache()));
            self.library.news = false;
        }
        let first: HashSet<&Key> = self.main.first_page().collect();
        self.library.keep_icons(&first);
        std::mem::take(&mut self.library)
    }

    pub(super) fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub(super) fn warn(&self, error: &platform::Error) {
        self.log.warn(format_args!("launchpad: {error}"));
    }

    /// Logs a failed drawing step; a lost device ends the window.
    pub(super) fn check(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.warn(&error);
            if error.is_device_lost() || self.kit.compositor.is_lost() {
                self.lost = true;
            }
        }
    }

    pub(super) fn sizes(&self) -> IconSizes {
        self.kit.icon_sizes()
    }

    /// Makes one frame if anything changed.
    pub(super) fn frame(&mut self, _: WindowRef) -> bool {
        let settled = self.opening.is_settled()
            && self.picture_shown.is_settled()
            && self.main.is_settled()
            && self.menu.as_ref().is_none_or(Menu::is_settled)
            && self
                .folder
                .as_ref()
                .is_none_or(|open| open.opening.is_settled() && open.board.is_settled());
        if self.lost || (!self.dirty && !self.backlog && settled) {
            self.clock.reset();
            return false;
        }
        let began = Instant::now();
        let still = self.is_still();
        // The first frame is made before the window shows, so it is no part of the motion.
        let timed = !still && !self.first;
        let dt = self.time_step(timed);
        let until = began
            + match (self.first, still) {
                (true, _) => FIRST_WORK,
                (false, true) => STILL_WORK,
                (false, false) => MOVING_WORK,
            };
        self.first = false;
        self.dirty = false;
        if std::mem::take(&mut self.backlog) {
            self.receive(until);
        }
        self.opening.step(dt);
        self.picture_shown.step(dt);
        if let Some(open) = &mut self.folder {
            open.opening.step(dt);
            if open.is_closing() && open.opening.is_settled() {
                self.folder = None;
                let cleared = self.folder_slot.clear();
                self.check(cleared);
            }
        }
        if let Some(menu) = &mut self.menu {
            let shown = menu.step(dt, self.kit.scale);
            self.check(shown);
        }
        self.show_known(until);
        let drawn = self.draw(dt, until, still);
        self.check(drawn);
        self.request_icons();
        if timed {
            self.longest = self.longest.max(began.elapsed());
        }
        true
    }

    /// Whether nothing on the screen moves, so a longer frame is not seen.
    fn is_still(&self) -> bool {
        self.opening.is_settled()
            && self.press.is_none()
            && !self.main.is_moving()
            && self
                .folder
                .as_ref()
                .is_none_or(|open| open.opening.is_settled() && !open.board.is_moving())
    }

    /// The time from the last frame shown to the one made now; counts the late ones when
    /// `counted`.
    fn time_step(&mut self, counted: bool) -> Duration {
        let (next, period) = match self.kit.compositor.next_frame() {
            Ok(frame) => frame,
            Err(error) => {
                self.check(Err(error));
                return Duration::ZERO;
            }
        };
        let step = self.clock.step(next, period);
        if counted {
            self.frames += 1;
            self.late += u32::from(step > LATE);
        }
        // After a stall motion goes on from where it was rather than jump ahead.
        step.min(LATE)
    }

    fn draw(&mut self, dt: Duration, until: Instant, still: bool) -> platform::Result<()> {
        self.main.frame(&self.kit, dt, until, still)?;
        let mut dimmed = 0.0;
        if let Some(open) = &mut self.folder {
            open.board.frame(&self.kit, dt, until, still)?;
            open.place()?;
            dimmed = open.opening.value();
        }
        self.behind
            .set_opacity(1.0 - (1.0 - look::BEHIND) * dimmed)?;
        if let Some(drag) = &self.drag {
            drag.place(&self.kit)?;
        }
        let open = self.opening.value();
        let scale = 1.0 + look::OPEN_SCALE * (1.0 - open);
        let middle = (self.screen.right / 2.0, self.screen.bottom / 2.0);
        self.content.set_transform(Transform {
            scale_x: scale,
            scale_y: scale,
            x: middle.0 * (1.0 - scale),
            y: middle.1 * (1.0 - scale),
        })?;
        self.kit.compositor.root().set_opacity(open)?;
        self.picture.set_opacity(self.picture_shown.value())?;
        self.kit.compositor.commit()
    }

    fn show_backdrop(&mut self, pixels: Pixels) {
        let size = (pixels.width as f32, pixels.height as f32);
        let whole = (
            self.monitor.bounds.width() as f32,
            self.monitor.bounds.height() as f32,
        );
        let shown = self
            .kit
            .compositor
            .image_from_pixels(&pixels, pixels.width, pixels.height)
            .and_then(|image| self.picture.set_image(Some(&image)))
            .and_then(|()| self.picture.set_transform(cover(size, whole)));
        self.check(shown);
        self.library.backdrop = Some(pixels);
        self.picture_shown.set_target(1.0);
        self.dirty = true;
    }

    /// Takes in what the shell threads found, until `until`; the rest waits for the next frame.
    fn receive(&mut self, until: Instant) {
        loop {
            if Instant::now() >= until {
                self.backlog = true;
                break;
            }
            let Some(done) = self.worker.as_ref().and_then(Worker::next) else {
                break;
            };
            match done {
                Done::Order {
                    order,
                    writable,
                    problem,
                } => {
                    if let Some(problem) = problem {
                        self.log.warn(format_args!("launchpad: {problem}"));
                    }
                    self.library.set_order(order, writable);
                    self.refresh(None);
                }
                Done::Cache(cache) => {
                    self.cache_read = true;
                    match cache {
                        Ok(Some(cache)) => {
                            let empty = !self.library.is_ready();
                            self.library.add_cache(cache, self.sizes());
                            if empty {
                                self.refresh(None);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.log.warn(format_args!("launchpad: {error}")),
                    }
                }
                Done::Programs(Ok(programs)) => {
                    // A drag goes on over the tiles it began on; the list shows after it.
                    if self.library.set_programs(programs) && self.drag.is_none() {
                        self.refresh(None);
                    }
                }
                Done::Programs(Err(error)) => {
                    self.warn(&error);
                    self.failed = true;
                    self.refresh(None);
                }
                Done::Backdrop(Ok(Some(pixels))) => {
                    if self.library.backdrop.as_ref() != Some(&pixels) {
                        self.show_backdrop(pixels);
                    }
                }
                Done::Backdrop(Ok(None)) => {
                    self.library.backdrop = None;
                    self.picture_shown.set_target(0.0);
                    self.dirty = true;
                }
                Done::Backdrop(Err(error)) => self.warn(&error),
                Done::Account(Ok(account)) => {
                    if self.library.account.as_ref() != Some(&account) {
                        self.library.account = Some(account);
                        self.show_account();
                    }
                }
                Done::Account(Err(error)) => self.warn(&error),
                Done::Files { query, found } => {
                    self.seeking = false;
                    if query == self.wanted_files() {
                        self.files = found;
                        // Behind what is shown already, so the choice stays where it is.
                        let chosen = self.main.selected();
                        self.refresh(None);
                        self.main.select(chosen.or(Some(0)));
                    } else {
                        self.seek_files();
                    }
                }
                Done::NoIcons(error) => {
                    self.log.error(format_args!("launchpad icons: {error}"));
                }
                Done::Icon(key, pixels) => {
                    self.without_icon += u32::from(pixels.is_none());
                    if let Some(known) = self.library.icons.get_mut(&key)
                        && pixels.as_ref().is_none_or(|new| *new == known.pixels)
                    {
                        // The one shown stays when there is no other.
                        if pixels.is_some() {
                            known.at = SystemTime::now();
                            self.library.news = true;
                        }
                        self.kit.icons.unchanged(&key);
                        continue;
                    }
                    let received =
                        self.kit
                            .icons
                            .receive(&self.kit.compositor, &key, pixels.as_ref());
                    self.check(received);
                    if let Some(pixels) = pixels {
                        self.library.news = true;
                        let at = SystemTime::now();
                        self.library.icons.insert(key.clone(), Known { pixels, at });
                    }
                    self.show_icon(&key);
                }
            }
        }
        self.request_icons();
    }

    /// Puts an icon that has come on the tiles that show it.
    fn show_icon(&mut self, key: &Key) {
        let Some(image) = self.kit.icons.image(key).cloned() else {
            return;
        };
        let mut shown = self.main.set_icon(key, &image);
        if let Some(open) = &mut self.folder {
            shown = shown.and(open.board.set_icon(key, &image));
        }
        if let Some(drag) = &self.drag {
            shown = shown.and(drag.visual.set_icon(key, &image));
        }
        self.check(shown);
    }

    /// The icons that matter now, in the order they do.
    fn wanted(&self) -> impl Iterator<Item = &Key> + Clone {
        let inside = self.folder.as_ref().map(|open| open.board.wanted());
        inside.into_iter().flatten().chain(self.main.wanted())
    }

    /// Shows the icons known from earlier openings, until `until`.
    fn show_known(&mut self, until: Instant) {
        let known: Vec<Key> = self
            .wanted()
            .filter(|key| !self.kit.icons.is_known(key) && self.library.icons.contains_key(key))
            .cloned()
            .collect();
        for key in known {
            if Instant::now() >= until {
                self.dirty = true;
                return;
            }
            let Some(known) = self.library.icons.get(&key) else {
                continue;
            };
            let kept =
                self.kit
                    .icons
                    .keep(&self.kit.compositor, &key, &known.pixels, known.is_old());
            self.check(kept);
            self.show_icon(&key);
        }
    }

    fn request_icons(&mut self) {
        let Some(worker) = self
            .worker
            .as_ref()
            .filter(|_| !self.closing && self.cache_read)
        else {
            return;
        };
        // Those known are only waiting for a frame with time to draw them.
        let missing: Vec<Key> = self
            .wanted()
            .filter(|key| self.kit.icons.is_known(key) || !self.library.icons.contains_key(key))
            .cloned()
            .collect();
        for key in self.kit.icons.ask(missing.iter()) {
            worker.load(key);
        }
        self.kit.icons.trim(missing.iter());
    }

    /// Shows the order, or what the search finds. `hidden` is the place in the order of the
    /// entry being dragged.
    pub(super) fn refresh(&mut self, hidden: Option<usize>) {
        let sizes = self.sizes();
        let (cells, places) = if !self.library.is_ready() {
            (Vec::new(), Vec::new())
        } else if self.query.is_empty() {
            // A folder open over the grid is what the tile is dragged in.
            let dragging = self.drag.is_some() && self.open_folder().is_none();
            self.library
                .cells(sizes, self.main.grid.per_page(), dragging)
        } else {
            (self.found(sizes), Vec::new())
        };
        let note = if !cells.is_empty() || self.sum.is_some() {
            None
        } else if self.seeking {
            Some("Looking through your files")
        } else if self.library.is_ready() {
            Some("Nothing found")
        } else if self.failed {
            Some("The list of programs could not be read. Press Esc to close.")
        } else {
            Some("Loading programs")
        };
        self.places = places;
        let hidden = hidden.and_then(|at| self.tile_of(at));
        let shown = self
            .main
            .set(cells, hidden)
            .and_then(|()| self.show_note(note));
        self.check(shown);
        if !self.query.is_empty() {
            // Enter opens the best answer.
            self.main.select(Some(0));
        }
        self.show_dots();
    }

    /// What the search finds: programs, then pages of Windows' settings, then files.
    fn found(&self, sizes: IconSizes) -> Vec<Cell> {
        let mut cells = self.library.found(self.query.text(), sizes);
        cells.extend(pages::find(self.query.text()).into_iter().map(|page| Cell {
            id: CellId::Page(page.address),
            label: page.name.into(),
            icons: vec![(pages::SETTINGS_APP.into(), sizes.full)],
        }));
        // Those of the query before stay while they still answer, until the new ones come.
        let query = self.wanted_files();
        cells.extend(
            self.files
                .iter()
                .filter(|file| rank(&file.name.to_lowercase(), &query).is_some())
                .map(|file| Cell {
                    id: CellId::File(file.path.clone()),
                    label: file.name.chars().take(MOST_LABEL).collect(),
                    icons: vec![(file_id(&file.path), sizes.full)],
                }),
        );
        cells
    }

    /// The query for files; empty when it is too short for them.
    fn wanted_files(&self) -> String {
        let query = self.query.text().trim().to_lowercase();
        if query.chars().count() < SHORTEST_FOR_FILES {
            String::new()
        } else {
            query
        }
    }

    /// Looks for files, one search at a time: the next begins when the last has answered.
    fn seek_files(&mut self) {
        let query = self.wanted_files();
        if query.is_empty() {
            self.files.clear();
        } else if !self.seeking
            && let Some(worker) = &self.worker
        {
            worker.submit(Job::Files(query));
            self.seeking = true;
        }
    }

    fn show_answer(&self) -> platform::Result<()> {
        let Some(sum) = &self.sum else {
            return self.answer.set_image(None);
        };
        let image = message(&self.kit, &format!("= {sum}    Enter copies it"))?;
        self.answer.set_transform(Transform::translate(
            ((self.screen.right - image.width() as f32) / 2.0).round(),
            self.kit.px(look::ANSWER_TOP),
        ))?;
        self.answer.set_image(Some(&image))
    }

    fn copy_sum(&mut self, window: WindowRef, sum: &str) {
        match clipboard::set_text(window, sum) {
            Ok(()) => self.close(window, true),
            Err(error) => self.warn(&error),
        }
    }

    /// The tile of the entry at `place` in the order.
    pub(super) fn tile_of(&self, place: usize) -> Option<usize> {
        self.places.iter().position(|at| *at == Some(place))
    }

    fn show_note(&self, text: Option<&str>) -> platform::Result<()> {
        let Some(text) = text else {
            return self.note.set_image(None);
        };
        let image = message(&self.kit, text)?;
        self.note.set_transform(Transform::translate(
            ((self.screen.right - image.width() as f32) / 2.0).round(),
            ((self.screen.bottom - image.height() as f32) / 2.0).round(),
        ))?;
        self.note.set_image(Some(&image))
    }

    pub(super) fn show_dots(&mut self) {
        let shown = self
            .dots
            .show(&self.kit, self.main.page(), self.main.pages());
        self.check(shown);
        let shown = match &mut self.folder {
            Some(open) => open.show_page(&self.kit),
            None => Ok(()),
        };
        self.check(shown);
        self.dirty = true;
    }

    fn draw_search(&mut self) {
        let drawn = self
            .search
            .draw(&self.kit, &self.query, !self.query.is_empty());
        self.check(drawn);
        self.dirty = true;
    }

    fn field_rect(&self) -> RectF {
        let left = ((self.screen.right - self.kit.px(look::FIELD.0)) / 2.0).round();
        self.search
            .rect(&self.kit, left, self.kit.px(look::FIELD_TOP))
    }

    /// The open folder; not one that is closing.
    pub(super) fn open_folder(&self) -> Option<&Open> {
        self.folder.as_ref().filter(|open| !open.is_closing())
    }

    /// The board that takes the input, and its left top corner on the screen.
    pub(super) fn board(&mut self) -> (&mut Board, (f32, f32)) {
        match &mut self.folder {
            Some(open) if !open.is_closing() => {
                let corner = (open.rect.left, open.rect.top);
                (&mut open.board, corner)
            }
            _ => (&mut self.main, (0.0, 0.0)),
        }
    }

    pub(super) fn go_to(&mut self, page: usize) {
        self.board().0.go_to(page);
        self.show_dots();
    }

    /// Turns `by` pages.
    pub(super) fn turn(&mut self, by: i32) {
        let page = self.board().0.page();
        self.go_to(page.saturating_add_signed(by as isize));
    }

    fn target(&self, point: PointPx) -> On {
        let (x, y) = (point.x as f32, point.y as f32);
        let scale = self.kit.scale;
        if let Some(open) = self.open_folder() {
            return if !holds(open.rect, x, y) {
                On::BesideFolder
            } else if holds(open.title_rect(&self.kit), x, y) {
                On::FolderName
            } else if let Some(dot) = open.dot_at(&self.kit, x, y) {
                On::Dot(dot)
            } else {
                open.board
                    .tile_at(x - open.rect.left, y - open.rect.top, scale)
                    .map_or(On::Strip, On::Tile)
            };
        }
        if holds(self.field_rect(), x, y) {
            On::Search
        } else if let Some(corner) = self.corners.at(x, y) {
            On::Corner(corner)
        } else if let Some(dot) = self.dots.at(&self.kit, x, y) {
            On::Dot(dot)
        } else {
            self.main.tile_at(x, y, scale).map_or(On::Strip, On::Tile)
        }
    }

    fn pointer_moved(&mut self, window: WindowRef, point: PointPx) {
        // Windows also says the pointer moved when only what is under it did.
        if self.pointer.replace(point) == Some(point) {
            return;
        }
        if self.drag.is_some() {
            self.move_drag(window, point);
            return;
        }
        let threshold = style::DRAG_THRESHOLD * self.kit.scale;
        let Some(press) = &mut self.press else {
            let on = self.target(point);
            let shown = self.corners.show(match on {
                On::Corner(corner) => Some(corner),
                _ => None,
            });
            self.check(shown);
            self.dirty = true;
            let over = match on {
                On::Tile(index) => Some(index),
                _ => None,
            };
            // The best answer stays chosen while the pointer is elsewhere.
            if over.is_some() || self.query.is_empty() {
                self.board().0.select(over);
            }
            return;
        };
        let (dx, dy) = ((point.x - press.at.x) as f32, (point.y - press.at.y) as f32);
        if !press.moved && dx.hypot(dy) < threshold {
            return;
        }
        press.moved = true;
        let (at, on) = (press.at, press.on);
        match on {
            On::Tile(index) if self.query.is_empty() => {
                self.keep_name();
                self.start_drag(index, at);
                self.move_drag(window, point);
            }
            On::Tile(_) | On::Strip => self.board().0.drag_strip(dx),
            On::Dot(_) | On::Search | On::Corner(_) | On::FolderName | On::BesideFolder => {}
        }
    }

    fn released(&mut self, window: WindowRef, point: PointPx) {
        self.board().0.press(None);
        let Some(press) = self.press.take() else {
            return;
        };
        if self.drag.is_some() {
            self.drop_drag(window);
            return;
        }
        if press.moved {
            if matches!(press.on, On::Tile(_) | On::Strip) {
                let dragged = (point.x - press.at.x) as f32;
                let board = self.board().0;
                let page = page_after_drag(board.page(), board.pages(), dragged, board.grid.page);
                self.go_to(page);
            }
            return;
        }
        match press.on {
            On::Tile(index) => self.open_tile(window, index),
            On::Dot(page) => self.go_to(page),
            On::FolderName => self.edit_name(),
            On::BesideFolder => self.close_folder(),
            On::Strip if self.open_folder().is_some() => self.keep_name(),
            On::Strip => self.close(window, true),
            On::Corner(corner) => self.open_corner(window, corner),
            On::Search => {}
        }
    }

    /// Closes with something for the dock to do that brings up a window or ends this one.
    pub(super) fn leave(&mut self, window: WindowRef, request: Request) {
        self.requests.push(request);
        self.close(window, false);
    }

    /// Opens a page of Windows' settings.
    pub(super) fn open_page(&mut self, window: WindowRef, address: &str) {
        self.leave(window, Request::Launch(address.into()));
    }

    /// Opens a program, a file, a page or a folder.
    fn open_tile(&mut self, window: WindowRef, index: usize) {
        let Some(id) = self.board().0.cell(index).map(|cell| cell.id.clone()) else {
            return;
        };
        match id {
            CellId::App(id) => self.leave(window, Request::Launch(shell::program_item(&id))),
            CellId::File(path) => self.leave(window, Request::Launch(path)),
            CellId::Page(address) => self.leave(window, Request::Launch(address.into())),
            CellId::Folder(_) => self.show_folder(index),
            CellId::Blank(_) => {}
        }
    }

    fn show_folder(&mut self, tile: usize) {
        let Some(&Some(place)) = self.places.get(tile) else {
            return;
        };
        let Some(name) = self
            .library
            .order
            .as_ref()
            .and_then(|order| order.folder(place))
            .map(|folder| folder.name.clone())
        else {
            return;
        };
        let (cells, _) = self.library.folder_cells(place, self.sizes());
        let (x, y) = self.main.middle(tile);
        let from = (x, y - self.kit.px(look::ICON_RISE));
        let opened =
            Open::new(&self.kit, place, &name, cells, from, self.screen).and_then(|open| {
                self.folder_slot.clear()?;
                self.folder_slot.add(&open.layer)?;
                Ok(open)
            });
        match opened {
            Ok(open) => {
                self.main.select(None);
                self.folder = Some(open);
                self.dirty = true;
            }
            Err(error) => self.check(Err(error)),
        }
    }

    pub(super) fn close_folder(&mut self) {
        self.keep_name();
        if let Some(open) = &mut self.folder {
            open.opening.set_target(0.0);
            self.dirty = true;
        }
    }

    fn edit_name(&mut self) {
        self.change_name(|open| open.editing = true);
    }

    fn change_name(&mut self, change: impl FnOnce(&mut Open)) {
        let drawn = match self.folder.as_mut().filter(|open| !open.is_closing()) {
            Some(open) => {
                change(open);
                open.draw_name(&self.kit)
            }
            None => return,
        };
        self.check(drawn);
        self.dirty = true;
    }

    /// Ends the editing of a folder's name and keeps it.
    fn keep_name(&mut self) {
        let Some(open) = self.open_folder().filter(|open| open.editing) else {
            return;
        };
        let (index, name) = (open.index, open.name.text().to_owned());
        let Some(order) = &mut self.library.order else {
            return;
        };
        let before = order.clone();
        order.rename(index, &name);
        let kept = order
            .folder(index)
            .map(|folder| folder.name.clone())
            .unwrap_or_default();
        self.change_name(|open| {
            open.editing = false;
            open.name = Line::new(&kept);
        });
        self.save_if_changed(&before);
        self.refresh(None);
    }

    /// Ends the editing and brings the old name back.
    fn drop_name(&mut self) {
        let old = self.open_folder().and_then(|open| {
            let order = self.library.order.as_ref()?;
            Some(order.folder(open.index)?.name.clone())
        });
        self.change_name(|open| {
            open.editing = false;
            open.name = Line::new(old.as_deref().unwrap_or_default());
        });
    }

    pub(super) fn save_if_changed(&mut self, before: &domain::launchpad::Order) {
        if let Some(order) = &self.library.order
            && order != before
            && self.library.writable
        {
            self.requests.push(Request::Save(order.clone()));
        }
    }

    fn typed(&mut self, c: char) {
        if self.open_folder().is_some_and(|open| open.editing) {
            self.change_name(|open| {
                open.name.push(c);
            });
            return;
        }
        let searching = !self.query.is_empty();
        if !searching {
            self.page_before = self.main.page();
        }
        if self.query.push(c) {
            self.close_folder();
            self.search_changed();
        }
    }

    fn erased(&mut self) {
        if self.open_folder().is_some_and(|open| open.editing) {
            self.change_name(|open| {
                open.name.pop();
            });
        } else if self.query.pop() {
            self.search_changed();
        }
    }

    fn search_changed(&mut self) {
        self.sum = calc::answer(self.query.text());
        let shown = self.show_answer();
        self.check(shown);
        self.seek_files();
        self.draw_search();
        self.refresh(None);
        if self.query.is_empty() {
            self.main.jump_to(self.page_before);
        } else {
            self.main.jump_to(0);
        }
        self.show_dots();
    }

    fn key(&mut self, window: WindowRef, key: u16) {
        if self.drag.is_some() {
            if key == VK_ESCAPE {
                self.cancel_drag(window);
            }
            return;
        }
        let editing = self.open_folder().is_some_and(|open| open.editing);
        match key {
            VK_ESCAPE if editing => self.drop_name(),
            VK_ESCAPE if self.open_folder().is_some() => self.close_folder(),
            VK_ESCAPE if !self.query.is_empty() => {
                self.query.clear();
                self.search_changed();
            }
            VK_ESCAPE => self.close(window, true),
            VK_BACK => self.erased(),
            VK_RETURN if editing => self.keep_name(),
            _ if editing => {}
            VK_TAB if self.open_folder().is_none() => self.open_corner_menu(Corner::Power, true),
            VK_RETURN => {
                if let Some(sum) = self.sum.clone() {
                    self.copy_sum(window, &sum);
                } else if let Some(index) = self.board().0.selected() {
                    self.open_tile(window, index);
                }
            }
            VK_F2 => self.edit_name(),
            VK_APPS => {
                let (board, corner) = self.board();
                if let Some(index) = board.selected() {
                    let (x, y) = board.middle(index);
                    self.open_menu(index, (corner.0 + x, corner.1 + y), true);
                }
            }
            VK_LEFT => self.step(-1, 0),
            VK_RIGHT => self.step(1, 0),
            VK_UP => self.step(0, -1),
            VK_DOWN => self.step(0, 1),
            VK_PRIOR => self.turn(-1),
            VK_NEXT => self.turn(1),
            VK_HOME => self.go_to(0),
            VK_END => self.go_to(usize::MAX),
            _ => {}
        }
    }

    /// Moves the choice with an arrow key; the first press chooses the page's first tile.
    fn step(&mut self, across: i32, down: i32) {
        let board = self.board().0;
        if board.len() == 0 {
            return;
        }
        let page = board.page();
        let next = match board.selected() {
            Some(from) if board.grid.page_of(from) == page => board.step(from, across, down),
            _ => page * board.grid.per_page(),
        };
        board.select(Some(next));
        let page = board.grid.page_of(next);
        self.go_to(page);
    }
}

impl Handler for View {
    fn event(&mut self, window: WindowRef, event: Event) {
        if self.closing || self.menu_event(window, &event) {
            return;
        }
        match event {
            Event::PointerMove(point) => self.pointer_moved(window, point),
            Event::PointerLeave => {
                self.pointer = None;
                if self.query.is_empty() {
                    self.board().0.select(None);
                }
            }
            Event::ButtonDown(Button::Left, point) => {
                let on = self.target(point);
                if let On::Tile(index) = on {
                    self.board().0.press(Some(index));
                }
                self.press = Some(Press {
                    at: point,
                    on,
                    moved: false,
                });
                window.capture();
                self.dirty = true;
            }
            Event::ButtonUp(Button::Left, point) => {
                self.released(window, point);
                window.release_capture();
                self.dirty = true;
            }
            Event::ButtonUp(Button::Right, point) if self.press.is_none() => {
                if let On::Tile(index) = self.target(point) {
                    self.open_menu(index, (point.x as f32, point.y as f32), false);
                }
            }
            Event::CaptureLost => {
                if self.press.take().is_some() {
                    self.cancel_drag(window);
                    let board = self.board().0;
                    board.press(None);
                    board.go_to(board.page());
                }
            }
            Event::Wheel(delta) => {
                let pages = self.wheel.turn(delta, Instant::now());
                if pages != 0 && self.press.is_none() {
                    self.turn(pages);
                }
            }
            Event::Key(key) => self.key(window, key),
            Event::Text(c) if self.drag.is_none() => self.typed(c),
            Event::Timer(REST_TIMER) => self.make_room(window),
            Event::Timer(TURN_TIMER) => self.turn_for_drag(window),
            Event::Wake => self.backlog = true,
            Event::Deactivated => self.close(window, false),
            // Everything is laid out for the screen it opened on.
            Event::DisplayChanged | Event::CloseRequested | Event::SessionEnding => {
                self.close(window, true);
            }
            _ => {}
        }
    }
}

/// Stretches a picture of `size` over `whole`, cutting what does not fit, a little past the
/// edges.
fn cover(size: (f32, f32), whole: (f32, f32)) -> Transform {
    let scale = (whole.0 / size.0).max(whole.1 / size.1) * 1.03;
    Transform {
        scale_x: scale,
        scale_y: scale,
        x: (whole.0 - size.0 * scale) / 2.0,
        y: (whole.1 - size.1 * scale) / 2.0,
    }
}

pub(super) fn holds(rect: RectF, x: f32, y: f32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}
