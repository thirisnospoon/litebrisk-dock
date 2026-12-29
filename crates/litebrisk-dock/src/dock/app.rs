//! The dock's behaviour: what each event changes, and how a frame is made from that.

mod app_volume;
mod area;
mod arrivals;
mod attention;
mod bin;
mod carry;
mod changeover;
mod cover;
mod drops;
mod keys;
mod launches;
mod lending;
mod levels;
mod load;
mod looking;
mod marks;
mod menu;
mod menus;
mod minimizing;
mod options;
mod places;
mod previews;
mod side;
mod status;
mod switching;
mod tip;
mod updates;
mod wallpaper;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use domain::apps::{self as arrangement, AppKey};
use domain::clock::FrameClock;
use domain::magnify::{Hover, Layout};
use domain::recent::Recent;
use domain::row::Row as IconRow;
use domain::spring::Spring;
use platform::appbar::{AppBar, AppBarNotice};
use platform::apps::{self, WindowId, WindowWatch};
use platform::bluetooth::{BluetoothNotice, ConnectionWatch};
use platform::captions::CaptionWatch;
use platform::compose::RectF;
use platform::drop_files::FileDrops;
use platform::fullscreen::FrontWatch;
use platform::menus::MenuWatch;
use platform::minimizing::MinimizeWatch;
use platform::monitor::Monitor;
use platform::recent_files::OpenedBy;
use platform::recycle_bin;
use platform::shell::Pixels;
use platform::show_desktop::ShownDesktop;
use platform::taken_keys::TakenKeys;
use platform::taskband::Marks;
use platform::taskbar::{self, ShowWatch};
use platform::text::Fonts;
use platform::window::{Button, Event, Handler, HitRegion, WindowRef};
use platform::{PointPx, RectPx, event_loop, system};
use store::cache::{Cache, CachedIcon};
use store::{DataDir, Log, Pin, Place, Settings};

use super::day::Click;
use super::genie::Motion;
use super::geometry::Geometry;
pub(crate) use drops::APPS_FOLDER;
use side::Untold;
pub(crate) use side::{Common, News};

use super::launchpad::{self, Opening, Request};
use super::scene::{Marked, Presence, Scene, Tiling};
use super::settings;
use super::style::{self, Proportions};
use super::unfold::Unfold;
use super::worker::{Done, Job, Opener, Running, Worker};
use crate::EXIT_BY_USER;
use crate::dock::menu::{self as menu_rows, Command, Row};
use crate::minimizing::AnimationOwner;
use crate::taskbar::TaskbarOwner;
use app_volume::AppVolume;
use area::{
    CLOCK_TIMER, COVER_TIMER, GATHER_TIMER, LANGUAGE_TIMER, Notifications, PANEL_TIMER,
    SHELL_TIMER, TRAY_TIMER,
};
use attention::Attention;
use bin::Bin;
use carry::{Badge, Carry, Flight};
use changeover::{ARRIVE_TIMER, Changeover};
use drops::{HOLD_TIMER, Held};
use keys::Keyed;
use launches::{LAUNCH_TIMER, Launches};
use lending::LENDING_TIMER;
use levels::{FLYOUT_TIMER, Levels};
use load::{BUSY_TIMER, LOAD_TIMER};
use looking::Looking;
use menu::Menu;
use options::Autostart;
use places::{PLACES_TIMER, WindowPlaces};
use previews::{PREVIEW_TIMER, Previews};
use switching::SWITCH_TIMER;
use tip::{TIP_TIMER, Tip};
use updates::{UPDATE_TIMER, Updates};
use wallpaper::LivingWallpaper;

/// The name of the item that opens the launchpad; no shell item is called that.
const LAUNCHPAD: &str = "launchpad";

/// How long after the start the launchpad's programs are gathered: the session's own start
/// comes first.
const GATHER_AFTER: Duration = Duration::from_secs(2);

/// How often and for how long the dock looks for Explorer's taskbar when there is none, at
/// sign-in or while Explorer restarts (ADR 0004).
const SHELL_RETRY: Duration = Duration::from_millis(25);
const SHELL_WAIT: Duration = Duration::from_secs(60);
/// How long the first picture waits for what it shows. Past this, what is still missing
/// comes in later.
const FIRST_LOOK: Duration = Duration::from_millis(80);

/// A frame at 60 Hz, for when the compositor does not say how long one lasts.
const FRAME: Duration = Duration::from_micros(16_667);

/// Why an item is on the dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Launchpad,
    /// A pinned app, by its place in the pins.
    Pin(usize),
    /// A running app that is not pinned.
    Running,
    RecycleBin,
}

/// One icon on the dock.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    /// The shell name its icon comes from and that launches it.
    name: String,
    kind: Kind,
    key: AppKey,
    /// Its windows on this virtual desktop, front to back.
    windows: Vec<WindowId>,
    /// Those on other desktops, of a pinned app.
    elsewhere: Vec<WindowId>,
}

impl Item {
    fn running(&self) -> bool {
        !self.windows.is_empty()
    }

    fn presence(&self) -> Presence {
        match (self.windows.is_empty(), self.elsewhere.is_empty()) {
            (false, _) => Presence::Here,
            (true, false) => Presence::Elsewhere,
            (true, true) => Presence::Closed,
        }
    }
}

pub(crate) struct Dock {
    log: Rc<Log>,
    /// `None` without a data folder: the dock then runs but leaves the taskbar alone, because
    /// it could not record what to restore.
    taskbar: Option<TaskbarOwner>,
    /// Likewise for Windows' own minimize animation. The main dock's.
    animation: Option<AnimationOwner>,
    minimizing: Option<MinimizeWatch>,
    /// The main dock's.
    wallpaper: LivingWallpaper,
    /// While Windows' animation is off for minimizing. Goes before that is given back.
    captions: Option<CaptionWatch>,
    menu_watch: Option<MenuWatch>,
    bluetooth: Option<ConnectionWatch>,
    /// Heard since the card's keeper last asked.
    connections: Vec<BluetoothNotice>,
    /// Windows to animate.
    motions: Vec<Motion>,
    /// A window to bring forward softly.
    turned: Option<WindowId>,
    launches: Launches,
    /// Where pins are saved; `None` without a data folder.
    settings_path: Option<PathBuf>,
    /// Likewise for the launchpad's order.
    launchpad_path: Option<PathBuf>,
    launchpad_cache: Option<PathBuf>,
    /// Likewise for the icons the dock starts with.
    icon_cache: Option<PathBuf>,
    /// Icons asked for and not here yet, and whether a pin's is other than in the cache.
    icons_awaited: usize,
    icons_changed: bool,
    /// The monitor of a dock besides the main one; `None` for the main dock.
    side: Option<String>,
    /// The other monitors have to be looked at again.
    sides_stale: bool,
    untold: Untold,
    /// The launchpad's item was clicked or the Windows key pressed, then.
    launchpad_click: Option<Instant>,
    launchpad_open: bool,
    /// It is time to get the launchpad's backdrop ready.
    backdrop_due: bool,
    /// A program fills the monitor and the dock is hidden; and what Explorer said of it.
    covered: bool,
    told_covered: bool,
    /// Tells when the window in front becomes full screen.
    front: Option<FrontWatch>,
    /// What the corner of the screen put away.
    shown_desktop: ShownDesktop,
    /// Takes Alt+Tab and the dock's shortcuts from Windows.
    taken_keys: Option<TakenKeys>,
    /// What programs put on the buttons of their windows.
    marks: HashMap<WindowId, Marks>,
    /// They were asked to put it on again.
    marks_asked: bool,
    /// Files may be dropped on the icons.
    drops: Option<FileDrops>,
    /// What a drag from another program rests on.
    held: Option<Held>,
    /// Set while the dock itself has the keyboard.
    keyed: Option<Keyed>,
    /// Turns to another keyboard layout not made yet; `true` for the next one.
    layout_turns: Vec<bool>,
    levels: Levels,
    app_volume: AppVolume,
    window_places: WindowPlaces,
    looking: Looking,
    /// The clock was clicked.
    clock_click: Option<Click>,
    /// The switcher's pictures are due.
    switch_due: bool,
    /// The windows here, the last used first.
    recent: Recent<WindowId>,
    settings: Settings,
    /// What names the app of each pin, in the order of the pins; unknown until the shell
    /// thread has read them.
    pin_keys: Vec<AppKey>,
    /// Bumped whenever the pins change; older identities are dropped.
    pin_generation: u64,
    /// The windows from the last listing, front to back.
    running: Vec<Running>,
    items: Vec<Item>,
    /// How the items looked when they were last shown.
    shown: Vec<(String, Presence)>,
    /// A listing is on the shell thread; `stale` asks for another when it returns, so a burst
    /// of window events costs at most two.
    listing: bool,
    bin: Bin,
    stale: bool,
    /// Whether icons grow under the pointer on the monitor the dock is on.
    magnification: bool,
    /// Icons by item name: present once requested, `Some` once loaded.
    icons: HashMap<String, Option<Pixels>>,
    /// Bumped whenever the dock's icons are requested at a new size; older results are
    /// dropped.
    generation: u64,
    /// Likewise for tray icons, whose size follows only the monitor's scale.
    tray_generation: u64,
    /// The size in pixels the dock's icons were last asked for.
    icons_at: u32,
    /// The height of the strip kept along the bottom edge, in pixels. It follows the dock's
    /// size, except while a setting is being dragged: the edge then stays put, so maximized
    /// windows are not moved on every step.
    reserved: i32,
    geometry: Geometry,
    scene: Option<Scene>,
    appbar: Option<AppBar>,
    watch: Option<ShowWatch>,
    windows: Option<WindowWatch>,
    worker: Option<Worker>,

    /// The pointer along the dock in DIPs while it is over the window; the last position
    /// after it left, so magnification shrinks where it was.
    pointer: Option<f32>,
    last_pointer: f32,
    /// The pointer is over the window, whether or not anything follows it.
    inside: bool,
    hover: Spring,
    /// The notification area's left edge in client pixels, moving to the layout's.
    panel_edge: Spring,
    /// The item the button went down on, and where.
    pressed: Option<(usize, PointPx)>,
    /// The icons' places while one is carried past them.
    row: IconRow,
    /// The icon being carried, and the one on its way after it was let go.
    carry: Option<Carry>,
    flight: Option<Flight>,
    badge: Badge,
    layout: Layout,
    /// Where the panels above the dock showed in the last frame.
    covers: [Option<RectPx>; 4],
    /// Of the frames made while something moves.
    clock: FrameClock,
    dirty: bool,
    /// The whole window takes the pointer (while magnified), not just the resting background.
    expanded: bool,
    notifications: Notifications,
    menu: Menu,
    tip: Tip,
    previews: Previews,
    attention: Attention,
    /// The id of the monitor the dock is on.
    monitor: String,
    /// The taskbar window of the Explorer the dock is connected to
    /// (`platform::taskbar::instance`).
    explorer: Option<isize>,
    /// When to stop looking for a taskbar, while `SHELL_TIMER` runs.
    shell_deadline: Option<Instant>,
    autostart: Autostart,
    /// The data folder was named by the environment, which the next session may not have.
    overridden: bool,
    changeover: Changeover,
    updates: Updates,
}

impl Dock {
    pub(crate) fn new(
        window: WindowRef,
        data: Option<DataDir>,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let settings = match &data {
            Some(data) => settings::load(&data.settings_path(), &log),
            None => settings::defaults(&log),
        };
        let monitor = choose(Monitor::all()?, settings.monitor.as_deref());
        let look = settings.look(&monitor.id);
        log.info(format_args!("monitors: {}", describe_monitors(&monitor)));
        Self::on(window, monitor, look, settings, data, None, log)
    }

    /// A dock on `monitor`; `side` when another one is the main dock.
    fn on(
        window: WindowRef,
        monitor: Monitor,
        look: store::Look,
        settings: Settings,
        data: Option<DataDir>,
        side: Option<String>,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let updates = data.as_ref().map(DataDir::updates);
        let overridden = data.as_ref().is_some_and(DataDir::is_overridden);
        let proportions = Proportions::new(&look).with_last_apart(settings.recycle_bin);
        let mut items = pinned_items(&settings);
        items.extend(bin_item(&settings));
        let mut notifications = Notifications::new(match Fonts::new() {
            Ok(fonts) => Some(fonts),
            Err(error) => {
                log.warn(format_args!("{error}"));
                None
            }
        });
        notifications.absent = side.is_some();
        let (panel, overflow) = notifications.lay_out(monitor.scale(), settings.battery_percent);
        let geometry = Geometry::new(&monitor, items.len(), &proportions, panel, overflow);
        let panel_left = geometry.panel_left;
        let worker = match Worker::spawn(window.waker()) {
            Ok(worker) => Some(worker),
            Err(error) => {
                log.error(format_args!("shell thread not started: {error}"));
                None
            }
        };
        Ok(Self {
            settings_path: data.as_ref().map(DataDir::settings_path),
            launchpad_path: data.as_ref().map(DataDir::launchpad_path),
            launchpad_cache: data.as_ref().map(DataDir::launchpad_cache_path),
            icon_cache: data.as_ref().map(DataDir::icon_cache_path),
            icons_awaited: 0,
            icons_changed: false,
            sides_stale: side.is_none(),
            side,
            untold: Untold::default(),
            launchpad_click: None,
            launchpad_open: false,
            backdrop_due: false,
            covered: false,
            told_covered: false,
            front: None,
            shown_desktop: ShownDesktop::default(),
            taken_keys: None,
            marks: HashMap::new(),
            marks_asked: false,
            drops: None,
            held: None,
            keyed: None,
            layout_turns: Vec::new(),
            levels: Levels::default(),
            app_volume: AppVolume::default(),
            window_places: WindowPlaces::default(),
            looking: Looking::default(),
            clock_click: None,
            switch_due: false,
            recent: Recent::default(),
            animation: data
                .as_ref()
                .map(|data| AnimationOwner::new(data.animation_journal())),
            minimizing: None,
            wallpaper: LivingWallpaper::new(data.as_ref()),
            captions: None,
            menu_watch: None,
            bluetooth: None,
            connections: Vec::new(),
            motions: Vec::new(),
            turned: None,
            launches: Launches::default(),
            taskbar: data.map(|data| TaskbarOwner::new(data.journal())),
            icons: HashMap::new(),
            row: IconRow::new(items.len(), style::ROW_SETTLE),
            carry: None,
            flight: None,
            badge: Badge::default(),
            pin_keys: vec![AppKey::default(); settings.pins.len()],
            pin_generation: 0,
            running: Vec::new(),
            shown: looks(&items),
            items,
            listing: false,
            stale: false,
            settings,
            magnification: look.magnification,
            generation: 0,
            tray_generation: 0,
            icons_at: 0,
            reserved: geometry.reserve,
            geometry,
            scene: None,
            appbar: None,
            watch: None,
            windows: None,
            worker,
            pointer: None,
            last_pointer: 0.0,
            inside: false,
            hover: Spring::new(0.0, style::HOVER_SETTLE),
            panel_edge: Spring::new(panel_left, style::PANEL_SETTLE),
            pressed: None,
            layout: Layout::default(),
            covers: [None; 4],
            clock: FrameClock::default(),
            dirty: true,
            expanded: false,
            notifications,
            menu: Menu::default(),
            tip: Tip::default(),
            previews: Previews::default(),
            attention: Attention::default(),
            monitor: monitor.id,
            explorer: None,
            bin: Bin::default(),
            shell_deadline: None,
            autostart: Autostart::default(),
            overridden,
            changeover: Changeover::default(),
            updates: Updates::new(updates),
            log,
        })
    }

    /// Shows the dock, then takes the bottom edge and the taskbar's place.
    ///
    /// The first frame comes before anything that waits on Explorer: reserving the edge makes
    /// Explorer move every maximized window and takes tens of milliseconds. The dock is
    /// topmost, so it is on top of the taskbar until the taskbar is hidden a moment later.
    ///
    /// With a dock to replace, `beside`, it stays hidden until the tray icons are here too.
    pub(crate) fn start(&mut self, window: WindowRef, beside: bool) {
        let began = Instant::now();
        self.read_area(window);
        // First what decides how many icons there are.
        self.identify_pins();
        self.request_windows();
        self.relayout(window);
        self.show_cached_icons();
        self.watch_status(window);
        self.watch_load(window);
        self.watch_bin(window);
        // Drawn while the answers are on their way.
        self.frame(window);
        self.await_first_look(window, began + FIRST_LOOK);
        self.frame(window);
        self.start_covered();
        if beside {
            if !self.replace_other(window) {
                return;
            }
        } else {
            window.set_visible(!self.covered);
        }
        self.log.info(format_args!(
            "{} after {} ms, {}",
            if beside { "ready" } else { "shown" },
            began.elapsed().as_millis(),
            if self.knows_first_look() {
                "complete"
            } else {
                "with parts still to come"
            }
        ));
        if !self.join_shell(window) {
            self.wait_for_shell(window);
        }
        self.watch_windows(window);
        self.watch_minimizing(window);
        self.look_for_cover(window);
        self.watch_switching(window);
        self.give_flyout_back();
        self.give_windows_back();
        self.watch_levels(window);
        self.watch_menus(window);
        self.watch_bluetooth(window);
        self.accept_files(window);
        self.request_titles();
        self.update_clock(window);
        self.update_language(window);
        window.set_timer(GATHER_TIMER, GATHER_AFTER);
        self.watch_updates(window);
        self.log.info(format_args!(
            "dock started with {} pins",
            self.settings.pins.len()
        ));
    }

    fn watch_windows(&mut self, window: WindowRef) {
        self.windows = match WindowWatch::new(window) {
            Ok(watch) => Some(watch),
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                None
            }
        };
    }

    /// Takes in what decides how the dock looks, so that it does not change its shape right
    /// after it shows: the icons and the open windows.
    fn await_first_look(&mut self, window: WindowRef, deadline: Instant) {
        while !self.knows_first_look() {
            let left = deadline.saturating_duration_since(Instant::now());
            let done = self
                .worker
                .as_ref()
                .and_then(|worker| worker.next_within(left));
            let Some(done) = done else {
                return;
            };
            self.handle(window, done);
        }
    }

    fn knows_first_look(&self) -> bool {
        !self.listing && self.icons.values().all(Option::is_some)
    }

    /// Makes one frame if anything changed. Returns whether it drew, so the loop knows to
    /// wait for the compositor before the next one.
    pub(crate) fn frame(&mut self, window: WindowRef) -> bool {
        if self.covered || (!self.dirty && self.is_settled()) {
            return false;
        }
        let step = self.time_step();
        if !step.is_zero() {
            self.hover.step(step);
            self.panel_edge.step(step);
            self.notifications.opening.step(step);
            self.notifications.switches.step(step);
            self.menu.opening.step(step);
            self.tip.opening.step(step);
            self.previews.opening.step(step);
            self.step_carry(window, step);
            self.step_hops(window, step);
        }
        if let Some(pointer) = self.pointer {
            self.last_pointer = pointer;
        }
        let hover = Hover {
            pointer: self.last_pointer,
            amount: self.hover.value(),
        };
        self.row
            .layout(&self.geometry.metrics, Some(hover), &mut self.layout);

        if self.scene.is_none() {
            self.build_scene(window);
        }
        self.refresh_menu();
        let placed = self
            .place_previews()
            .and_then(|()| self.place_overflow())
            .and_then(|()| self.place_menu());
        if let Err(error) = placed {
            self.log.warn(format_args!("{error}"));
        }
        let covers = self.covers();
        if self.covers != covers {
            self.covers = covers;
            self.apply_hit_region(window);
        }
        if let Some(scene) = &self.scene {
            let drawn = scene
                .apply(
                    &self.geometry,
                    &self.layout,
                    Marked {
                        pressed: self.pressed.map(|(index, _)| index),
                        carried: self.carried(),
                        landing: self.landing(),
                    },
                    &self.lifts(),
                    self.panel_edge.value(),
                )
                .and_then(|()| self.place_carried())
                .and_then(|()| self.place_tip())
                .and_then(|()| scene.commit());
            if let Err(error) = drawn {
                self.log.warn(format_args!("{error}"));
                if error.is_device_lost() || scene.is_lost() {
                    // Rebuilt on the next frame, which is requested by staying dirty.
                    self.scene = None;
                    return true;
                }
            }
        }

        self.dirty = false;
        if self.is_settled() {
            self.clock.reset();
        }
        if self.hover.is_settled()
            && self.hover.value() == 0.0
            && self.pointer.is_none()
            && self.expanded
        {
            self.set_expanded(window, false);
        }
        true
    }

    /// The time from the last frame shown to the one made now. Zero for the first one of a motion.
    fn time_step(&mut self) -> Duration {
        let Some(Ok((next, period))) = self.scene.as_ref().map(Scene::next_frame) else {
            // Without the compositor's word, motion still comes to its end.
            return FRAME;
        };
        // After a frame that took long motion goes on from where it was rather than jump ahead.
        self.clock.step(next, period).min(2 * period.max(FRAME / 2))
    }

    /// Whether nothing moves.
    fn is_settled(&self) -> bool {
        self.hover.is_settled()
            && self.panel_edge.is_settled()
            && self.notifications.opening.is_settled()
            && self.notifications.switches.is_settled()
            && self.menu.opening.is_settled()
            && self.tip.opening.is_settled()
            && self.previews.opening.is_settled()
            && self.attention.is_settled()
            && self.carry_settled()
    }

    /// The monitor the dock goes on and how it looks there. `None` when that is not known, or
    /// for a dock whose monitor is gone, which closes soon.
    fn place(&self) -> Option<(Monitor, store::Look)> {
        let monitors = match Monitor::all() {
            Ok(monitors) => monitors,
            Err(error) => {
                self.log.error(format_args!("{error}"));
                return None;
            }
        };
        let monitor = match &self.side {
            Some(id) => monitors.into_iter().find(|monitor| monitor.id == *id)?,
            None => choose(monitors, self.settings.monitor.as_deref()),
        };
        let look = self.settings.look(&monitor.id);
        Some((monitor, look))
    }

    fn build_scene(&mut self, window: WindowRef) {
        let built = Scene::new(window, &self.geometry).and_then(|mut scene| {
            scene.set_items(&tilings(&self.items, &self.icons, &self.attention))?;
            Ok(scene)
        });
        match built {
            Ok(scene) => {
                self.scene = Some(scene);
                self.show_marks();
                self.show_panel();
                self.draw_menu();
                self.show_carried();
                self.restore_tip();
                self.draw_previews(window);
            }
            Err(error) => self.log.error(format_args!("{error}")),
        }
    }

    /// Recomputes placement for the monitor the dock belongs on now, which changes when
    /// monitors come and go; rebuilds the scene and reloads icons when sizes changed.
    fn relayout(&mut self, window: WindowRef) {
        let Some((monitor, look)) = self.place() else {
            return;
        };
        let proportions = Proportions::new(&look).with_last_apart(self.settings.recycle_bin);
        let height = monitor.bounds.height() as f32 / monitor.scale();
        self.notifications.page.fit(height);
        let (panel, overflow) = self
            .notifications
            .lay_out(monitor.scale(), self.settings.battery_percent);
        let overflow = overflow
            .max(self.menu_room(monitor.scale()))
            .max(self.previews_room(monitor.scale()))
            .max(self.carry_room(monitor.bounds.height(), monitor.scale()));
        let geometry = Geometry::new(&monitor, self.items.len(), &proportions, panel, overflow);
        let rescaled = geometry.scale != self.geometry.scale;
        let resized = rescaled
            || geometry.icon_pixels() != self.geometry.icon_pixels()
            || geometry.radius() != self.geometry.radius()
            || geometry.background_bottom - geometry.background_top
                != self.geometry.background_bottom - self.geometry.background_top;
        // A new count of tray icons or a wider clock moves the edge; a new monitor or scale
        // puts it in place at once.
        if resized || geometry.window != self.geometry.window {
            self.panel_edge = Spring::new(geometry.panel_left, style::PANEL_SETTLE);
        } else {
            self.panel_edge.set_target(geometry.panel_left);
        }
        self.geometry = geometry;
        if self.monitor != monitor.id {
            self.monitor = monitor.id;
            self.sides_stale = true;
        }
        if !look.magnification {
            self.hover.set_target(0.0);
        }
        self.magnification = look.magnification;
        match window.set_bounds(self.geometry.window) {
            Ok(()) => {
                if let Some(appbar) = &self.appbar {
                    appbar.moved();
                }
            }
            Err(error) => self.log.error(format_args!("{error}")),
        }
        if let Some(host) = &self.notifications.host {
            host.set_bounds(self.edge());
        }
        self.apply_hit_region(window);
        if rescaled || self.generation == 0 {
            // Everything is drawn again for the new scale.
            self.scene = None;
            self.request_icons();
        } else {
            if resized
                && let Some(scene) = &mut self.scene
                && let Err(error) = scene.reshape(&self.geometry)
            {
                self.log.warn(format_args!("{error}"));
                self.scene = None;
            }
            // While a setting is dragged the icons are scaled; they are drawn at the new size
            // once it is let go.
            if self.notifications.slider.is_none() {
                self.reload_icons();
            }
            self.show_panel();
        }
        self.dirty = true;
    }

    /// Hides the taskbar, then takes the edge. In that order: while the taskbar is not
    /// auto-hidden Explorer keeps its strip, and an edge taken then sits above it. Explorer
    /// tells appbars only that the state changed, not that the strip is free, so the edge is
    /// taken again on every change too.
    fn hide_taskbar(&mut self) {
        if let Some(taskbar) = &mut self.taskbar {
            taskbar.hide(&self.log);
        }
        self.reserve_edge();
    }

    /// Takes the edge at the height the dock needs now.
    fn reserve_edge(&mut self) {
        self.reserved = self.geometry.reserve;
        self.take_edge();
    }

    /// Takes the edge again at the height last reserved.
    fn take_edge(&self) {
        if self.changeover.is_arriving() {
            // The dock before still has it, and Explorer would put this strip above that one.
            return;
        }
        if let Some(appbar) = &self.appbar {
            appbar.reserve_bottom(self.geometry.monitor, self.reserved);
        }
    }

    /// Connects to Explorer when it has a taskbar the dock is not connected to yet. Returns
    /// whether the dock is connected.
    ///
    /// The window that receives tray icons waits for this too: at sign-in the dock may run
    /// first, and a `Shell_TrayWnd` from before Explorer's own could make Explorer take the
    /// shell for already running.
    fn join_shell(&mut self, window: WindowRef) -> bool {
        let Some(current) = taskbar::instance() else {
            return false;
        };
        if self.explorer != Some(current) || self.appbar.is_none() {
            self.explorer = Some(current);
            if let Some(host) = &self.notifications.host {
                host.claim_anew();
            }
            self.connect_shell(window);
            self.hide_taskbar();
            if self.notifications.host.is_none() && !self.is_side() {
                self.start_tray(window);
            }
        }
        self.appbar.is_some()
    }

    /// Looks for the taskbar again and again for a while. `TaskbarCreated` alone is not
    /// enough: it may come before Explorer has the shell window it is recognized by.
    fn wait_for_shell(&mut self, window: WindowRef) {
        self.shell_deadline = Some(Instant::now() + SHELL_WAIT);
        window.set_timer(SHELL_TIMER, SHELL_RETRY);
    }

    fn look_for_shell(&mut self, window: WindowRef) {
        let expired = self
            .shell_deadline
            .is_none_or(|deadline| Instant::now() >= deadline);
        if self.join_shell(window) || expired {
            self.shell_deadline = None;
            window.kill_timer(SHELL_TIMER);
        }
    }

    /// Registers the appbar and the taskbar watch with the current Explorer. Called again after
    /// Explorer restarts, which forgets both.
    fn connect_shell(&mut self, window: WindowRef) {
        self.appbar = None;
        self.appbar = match AppBar::register(window) {
            Ok(appbar) => Some(appbar),
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                None
            }
        };
        self.watch = None;
        self.watch = match ShowWatch::new(window) {
            Ok(watch) => watch,
            Err(error) => {
                self.log.warn(format_args!("{error}"));
                None
            }
        };
    }

    /// Forgets every icon and asks for them again, at the current scale.
    fn request_icons(&mut self) {
        self.generation += 1;
        self.icons_awaited = 0;
        self.bin.forget_request();
        self.tray_generation += 1;
        self.icons.clear();
        self.notifications.pixels.clear();
        self.icons_at = self.geometry.icon_pixels();
        self.request_missing_icons();
        self.request_tray_icons();
    }

    /// Asks for the dock's icons at the current size when they were drawn at another. The
    /// ones shown stay, scaled, until the new ones come.
    fn reload_icons(&mut self) {
        let size = self.geometry.icon_pixels();
        if size == self.icons_at {
            return;
        }
        self.icons_at = size;
        self.generation += 1;
        self.icons_awaited = 0;
        self.bin.forget_request();
        self.set_icon(LAUNCHPAD, launchpad::picture::icon(size));
        let Some(worker) = &self.worker else {
            return;
        };
        for item in &self.items {
            if item.kind == Kind::Launchpad {
                continue;
            }
            self.icons.entry(item.name.clone()).or_insert(None);
            self.icons_awaited += 1;
            worker.submit(Job::Icon {
                generation: self.generation,
                name: item.name.clone(),
                size,
            });
        }
    }

    /// Asks for the icons of items that have none yet, and forgets those of items gone.
    fn request_missing_icons(&mut self) {
        self.icons
            .retain(|name, _| self.items.iter().any(|item| &item.name == name));
        if !self.icons.contains_key(LAUNCHPAD) {
            self.icons.insert(LAUNCHPAD.into(), None);
            self.set_icon(
                LAUNCHPAD,
                launchpad::picture::icon(self.geometry.icon_pixels()),
            );
        }
        let Some(worker) = &self.worker else {
            return;
        };
        let size = self.geometry.icon_pixels();
        for item in &self.items {
            if !self.icons.contains_key(&item.name) {
                self.icons.insert(item.name.clone(), None);
                self.icons_awaited += 1;
                worker.submit(Job::Icon {
                    generation: self.generation,
                    name: item.name.clone(),
                    size,
                });
            }
        }
    }

    /// The names of the items the dock starts with, but the launchpad's, whose icon is its own.
    fn first_icons(&self) -> impl Iterator<Item = &str> {
        let pins = self.settings.pins.iter().map(|pin| pin.0.as_str());
        pins.chain(self.settings.recycle_bin.then_some(recycle_bin::ITEM))
    }

    /// The place after the last program among `count` items.
    fn programs_end(&self, count: usize) -> usize {
        count - usize::from(self.settings.recycle_bin && count > 0)
    }

    /// Shows the pins' icons as last seen until the shell has given them, which takes seconds
    /// right after sign-in.
    fn show_cached_icons(&mut self) {
        let cache = match self.icon_cache.as_deref().map(Cache::load) {
            Some(Ok(Some(cache))) => cache,
            Some(Err(error)) => return self.log.warn(format_args!("{error}")),
            Some(Ok(None)) | None => return,
        };
        let size = self.geometry.icon_pixels();
        for icon in cache.icons.into_iter().filter(|icon| icon.size == size) {
            let pixels = Pixels {
                width: icon.width,
                height: icon.height,
                data: icon.data,
            };
            self.set_icon(&icon.id, pixels);
        }
        self.icons_changed = false;
    }

    /// Keeps the pins' icons for the next start, once all have come and one is new.
    fn cache_icons(&mut self) {
        if self.icons_awaited > 0 || !std::mem::take(&mut self.icons_changed) {
            return;
        }
        let (Some(worker), Some(path)) = (&self.worker, &self.icon_cache) else {
            return;
        };
        let icons = self.first_icons().filter_map(|name| {
            let pixels = self.icons.get(name)?.as_ref()?;
            Some(CachedIcon {
                id: name.to_owned(),
                size: self.icons_at,
                at: SystemTime::now(),
                width: pixels.width,
                height: pixels.height,
                data: pixels.data.clone(),
            })
        });
        worker.submit(Job::SaveCache {
            cache: Cache {
                programs: Vec::new(),
                icons: icons.collect(),
            },
            path: path.clone(),
        });
    }

    fn identify_pins(&mut self) {
        self.pin_generation += 1;
        if let Some(worker) = &self.worker {
            worker.submit(Job::Identify {
                generation: self.pin_generation,
                names: self.settings.pins.iter().map(|pin| pin.0.clone()).collect(),
            });
        }
    }

    fn request_windows(&mut self) {
        if self.listing {
            self.stale = true;
            return;
        }
        if let Some(worker) = &self.worker {
            self.listing = true;
            worker.submit(Job::Windows);
        }
    }

    /// Saves the settings and has the other docks take them over.
    fn save_settings(&mut self) {
        self.untold.common = true;
        self.write_settings();
    }

    fn write_settings(&self) {
        if let (Some(worker), Some(path)) = (&self.worker, &self.settings_path) {
            worker.submit(Job::Save {
                settings: self.settings.clone(),
                path: path.clone(),
            });
        }
    }

    /// Sorts the last listing onto the pins and the running apps, and updates what is shown
    /// when that changed.
    fn rearrange(&mut self, window: WindowRef) {
        // The items stay as they are while one is carried; letting it go comes back here.
        if self.carry.is_some() {
            return;
        }
        let on = |elsewhere: bool| -> Vec<(WindowId, AppKey)> {
            self.running
                .iter()
                .filter(|running| running.elsewhere == elsewhere)
                .map(|running| (running.window, running.key.clone()))
                .collect()
        };
        let windows = on(false);
        let elsewhere = arrangement::arrange(&self.pin_keys, &on(true), &[]).pinned;
        let mut pins = 0;
        let mut previous: Vec<(AppKey, usize)> = Vec::new();
        for item in &self.items {
            match item.kind {
                Kind::Launchpad | Kind::RecycleBin => {}
                Kind::Pin(_) => pins += 1,
                Kind::Running => previous.push((item.key.clone(), pins)),
            }
        }
        let known = arrangement::with_absent(&previous, &known_places(&self.settings));
        let arranged = arrangement::arrange(&self.pin_keys, &windows, &known);

        let mut items = pinned_items(&self.settings);
        for (item, ((key, windows), elsewhere)) in items
            .iter_mut()
            .filter(|item| matches!(item.kind, Kind::Pin(_)))
            .zip(
                self.pin_keys
                    .iter()
                    .cloned()
                    .zip(arranged.pinned)
                    .zip(elsewhere),
            )
        {
            item.elsewhere = elsewhere;
            item.key = key;
            item.windows = windows;
        }
        // From the last, so the places of the earlier ones hold.
        for other in arranged.others.into_iter().rev() {
            // An app with nothing to show or open it by is left out (ADR 0005).
            let name = self
                .running
                .iter()
                .find(|running| running.key == other.key)
                .and_then(|running| running.name.clone());
            if let Some(name) = name {
                // The launchpad comes before the pins.
                items.insert(
                    1 + other.after,
                    Item {
                        name,
                        kind: Kind::Running,
                        key: other.key,
                        windows: other.windows,
                        elsewhere: Vec::new(),
                    },
                );
            }
        }

        items.extend(bin_item(&self.settings));

        let changed = looks(&items) != self.shown;
        let recount = items.len() != self.shown.len();
        self.items = items;
        if !changed {
            self.refresh_previews(window);
            return;
        }
        self.pressed = None;
        if self.row.len() != self.items.len() {
            self.row = IconRow::new(self.items.len(), style::ROW_SETTLE);
        }
        self.end_flight(window);
        self.forget_item_tip(window);
        self.request_missing_icons();
        self.request_titles();
        if recount {
            self.relayout(window);
        }
        self.show_items();
        self.refresh_previews(window);
    }

    /// Shows the items as they are now.
    fn show_items(&mut self) {
        self.shown = looks(&self.items);
        if let Some(scene) = &mut self.scene
            && let Err(error) = scene.set_items(&tilings(&self.items, &self.icons, &self.attention))
        {
            self.log.warn(format_args!("{error}"));
            self.scene = None;
        }
        self.show_marks();
        self.dirty = true;
    }

    fn receive(&mut self, window: WindowRef) {
        while let Some(done) = self.worker.as_ref().and_then(Worker::next) {
            self.handle(window, done);
        }
    }

    fn handle(&mut self, window: WindowRef, done: Done) {
        match done {
            Done::Icon {
                generation,
                name,
                result,
            } => {
                if generation != self.generation {
                    return;
                }
                self.icons_awaited = self.icons_awaited.saturating_sub(1);
                self.bin_icon_answered(&name);
                match result {
                    Ok(pixels) => self.set_icon(&name, pixels),
                    Err(error) => self.log.warn(format_args!("icon: {error}")),
                }
                self.cache_icons();
            }
            Done::Title { name, result } => self.title_answered(window, &name, result),
            Done::Identify { generation, keys } => {
                if generation == self.pin_generation && keys.len() == self.pin_keys.len() {
                    self.pin_keys = keys;
                    self.rearrange(window);
                }
            }
            Done::Windows(running) => {
                self.listing = false;
                self.running = running;
                self.note_places(window);
                self.note_windows();
                self.rearrange(window);
                self.prune_attention();
                self.show_marks();
                self.ask_marks();
                if std::mem::take(&mut self.stale) {
                    self.request_windows();
                }
            }
            Done::TrayIcon {
                generation,
                key,
                image,
                result,
            } => {
                let current = self
                    .notifications
                    .pixels
                    .get_mut(&key)
                    .filter(|(drawn, _)| {
                        generation == self.tray_generation && Arc::ptr_eq(drawn, &image)
                    });
                match (current, result) {
                    (Some((_, slot)), Ok(pixels)) => {
                        *slot = Some(pixels);
                        self.show_panel();
                    }
                    (Some(_), Err(error)) => self.log.warn(format_args!("tray icon: {error}")),
                    (None, _) => {}
                }
            }
            Done::Autostart { turn, result } => self.autostart_answered(turn, result),
            Done::Sound(result) => self.sound_answered(window, result),
            Done::Level(result) => self.level_set(result),
            Done::Load(result) => self.load_answered(window, result),
            Done::Busy(result) => self.busy_answered(window, result),
            Done::TurnApp { name, result } => self.app_volume_answered(window, name, result),
            Done::Mixer(result) => self.mixer_answered(window, result),
            Done::Network(result) => self.network_answered(window, result),
            Done::PowerMode {
                plugged_in,
                set,
                result,
                brightness,
            } => self.power_mode_answered(window, plugged_in, set, result, brightness),
            Done::Offers { name, recent, list } => {
                self.offers_answered(window, &name, recent, list);
            }
            Done::Launch { result: Err(error) } => self.log.warn(format_args!("{error}")),
            Done::Save { result: Err(error) } => self.log.warn(format_args!("{error}")),
            Done::Launch { result: Ok(()) } | Done::Save { result: Ok(()) } => {}
        }
    }

    fn set_icon(&mut self, name: &str, pixels: Pixels) {
        let first = self.first_icons().any(|first| first == name);
        // An item that went away meanwhile has no entry, and its icon is not kept.
        let Some(slot) = self.icons.get_mut(name) else {
            return;
        };
        if slot.as_ref() == Some(&pixels) {
            return;
        }
        self.icons_changed |= first;
        if let Some(scene) = &mut self.scene {
            for (index, item) in self.items.iter().enumerate() {
                if item.name == name
                    && let Err(error) = scene.set_icon(index, &pixels)
                {
                    self.log.warn(format_args!("{error}"));
                }
            }
        }
        *slot = Some(pixels);
        self.dirty = true;
    }

    /// Opens the item: launches it when it is not running, brings its window forward when it
    /// is, minimizes the window when it is already in front, and with several windows in front
    /// steps to the one used longest ago, so repeated clicks go through all of them.
    ///
    /// Windows on other virtual desktops do not count, as on the taskbar: the user may have
    /// switched since the last listing, and bringing one forward would switch back.
    fn open(&mut self, window: WindowRef, index: usize) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item.kind == Kind::Launchpad {
            self.click_launchpad();
            return;
        }
        let windows: Vec<WindowId> = item
            .windows
            .iter()
            .copied()
            .filter(|&window| apps::is_here(window))
            .collect();
        let Some(&front) = windows.first() else {
            let name = item.name.clone();
            self.launch(window, name);
            return;
        };
        let foreground = apps::foreground();
        match windows.last() {
            Some(&last) if foreground.is_some_and(|f| windows.contains(&f)) => {
                if windows.len() == 1 {
                    self.minimize(last);
                } else {
                    self.bring(last);
                }
            }
            _ => self.bring(front),
        }
    }

    fn launch(&mut self, window: WindowRef, name: String) {
        self.expect_window(window, &name);
        self.submit(Job::Launch {
            name,
            elevated: false,
        });
    }

    fn submit(&self, job: Job) {
        if let Some(worker) = &self.worker {
            worker.submit(job);
        }
    }

    /// Starts the item again, for another window, as a middle click on the taskbar does.
    fn open_another(&mut self, window: WindowRef, index: Option<usize>) {
        if let Some(item) = index.and_then(|index| self.items.get(index))
            && matches!(item.kind, Kind::Pin(_) | Kind::Running)
        {
            let name = item.name.clone();
            self.launch(window, name);
        }
    }

    /// The monitor to get the launchpad's backdrop ready for, once after the start.
    pub(crate) fn take_backdrop_due(&mut self) -> Option<String> {
        std::mem::take(&mut self.backdrop_due).then(|| self.monitor.clone())
    }

    /// Has the launchpad opened, or closed when it is open.
    fn click_launchpad(&mut self) {
        self.launchpad_click = Some(Instant::now());
    }

    /// Where to open the launchpad, once after its item was clicked.
    pub(crate) fn take_launchpad_click(&mut self) -> Option<Spot> {
        let clicked = self.launchpad_click.take()?;
        let (monitor, _) = self.place()?;
        Some(Spot {
            monitor,
            bottom: self.geometry.reserve,
            clicked,
        })
    }

    /// What the launchpad needs to open at a spot of any of the docks.
    pub(crate) fn opening(&self, spot: Spot) -> Opening {
        Opening {
            monitor: spot.monitor,
            bottom: spot.bottom,
            path: self.launchpad_path.clone(),
            cache: self.launchpad_cache.clone(),
            previous: apps::foreground(),
            clicked: spot.clicked,
        }
    }

    /// Has the launchpad's first opening prepared, when there was none yet.
    fn gather_programs(&self) {
        let (Some(worker), Some(cache)) = (&self.worker, &self.launchpad_cache) else {
            return;
        };
        let jobs = worker.sender();
        let started = launchpad::gather(
            cache.clone(),
            self.launchpad_path.clone(),
            self.geometry.scale,
            move |cache, path| {
                // A dock that is exiting no longer needs it.
                let _ = jobs.send(Job::SaveCache { cache, path });
            },
        );
        if let Err(error) = started {
            self.log
                .warn(format_args!("programs not gathered: {error}"));
        }
    }

    /// Does what the launchpad asked for.
    pub(crate) fn serve_launchpad(
        &mut self,
        window: WindowRef,
        open: bool,
        requests: Vec<Request>,
    ) {
        self.note_launchpad(window, open);
        for request in &requests {
            if let Request::Launch(name) = request {
                self.expect_window(window, name);
            }
        }
        let Some(worker) = &self.worker else {
            return;
        };
        for request in requests {
            match request {
                Request::Launch(name) => worker.submit(Job::Launch {
                    name,
                    elevated: false,
                }),
                Request::Reveal(path) => worker.submit(Job::Reveal { path }),
                Request::End(how) => worker.submit(Job::End(how)),
                Request::SaveCache(cache) => {
                    if let Some(path) = &self.launchpad_cache {
                        worker.submit(Job::SaveCache {
                            cache,
                            path: path.clone(),
                        });
                    }
                }
                Request::Save(order) => {
                    if let Some(path) = &self.launchpad_path {
                        worker.submit(Job::SaveOrder {
                            order,
                            path: path.clone(),
                        });
                    }
                }
            }
        }
    }

    /// Pins a running app where it is.
    fn keep(&mut self, window: WindowRef, index: usize) {
        if self.settings.pins.len() >= store::settings::MAX_PINS {
            self.log.warn(format_args!("pin limit reached"));
            return;
        }
        if let Some(item) = self.items.get_mut(index)
            && item.kind == Kind::Running
        {
            item.kind = Kind::Pin(0);
            self.save_row();
            self.rearrange(window);
        }
    }

    /// Unpins an app; one that runs stays where it is until it closes.
    fn remove(&mut self, window: WindowRef, index: usize) {
        let Some(item) = self.items.get_mut(index) else {
            return;
        };
        if matches!(item.kind, Kind::Pin(_)) {
            if item.running() {
                item.kind = Kind::Running;
            } else {
                self.items.remove(index);
            }
            self.save_row();
            self.rearrange(window);
        }
    }

    /// Makes the pins those among the items, in their order, remembers the places of the other
    /// apps, and saves both when that changed them.
    fn save_row(&mut self) {
        let mut pins = Vec::new();
        let mut keys = Vec::new();
        let mut others = Vec::new();
        for item in &mut self.items {
            match &mut item.kind {
                Kind::Pin(place) => {
                    *place = pins.len();
                    pins.push(Pin(item.name.clone()));
                    keys.push(item.key.clone());
                }
                Kind::Running => others.push((item.key.clone(), pins.len())),
                Kind::Launchpad | Kind::RecycleBin => {}
            }
        }
        let absent: Vec<_> = known_places(&self.settings)
            .into_iter()
            .filter(|(key, _)| !keys.iter().any(|pin: &AppKey| pin.same_app(key)))
            .map(|(key, after)| {
                let after = arrangement::moved_place(after, &self.settings.pins, &pins);
                (key, after)
            })
            .collect();
        let places: Vec<Place> = arrangement::with_absent(&others, &absent)
            .into_iter()
            .take(store::settings::MAX_PLACES)
            .map(|(key, after)| Place {
                app_id: key.app_id().map(str::to_owned),
                exe: key.exe().map(str::to_owned),
                after,
            })
            .collect();
        let repinned = pins != self.settings.pins;
        if !repinned && places == self.settings.places {
            return;
        }
        self.settings.places = places;
        if repinned {
            self.settings.pins = pins;
            self.pin_keys = keys;
            self.pin_generation += 1;
            // What names the pins' apps may still be on its way, for the pins as they were.
            if self.pin_keys.iter().any(|key| !key.is_known()) {
                self.identify_pins();
            }
        }
        self.save_settings();
    }

    fn set_expanded(&mut self, window: WindowRef, expanded: bool) {
        self.expanded = expanded;
        self.apply_hit_region(window);
    }

    /// At rest only the background takes the pointer, so the space above it stays usable;
    /// while magnified the whole window does, so growing icons can be pointed at.
    fn apply_hit_region(&self, window: WindowRef) {
        if self.is_carrying() {
            if let Err(error) = window.set_hit_region(HitRegion::Full) {
                self.log.warn(format_args!("{error}"));
            }
            return;
        }
        let geometry = &self.geometry;
        // A pixel of margin keeps the backgrounds' antialiased edges inside the region; the
        // transparent corners it takes in are too small to matter for clicks.
        let row = if self.expanded {
            RectPx {
                left: geometry.to_client(0.0) as i32 - geometry.column_half as i32,
                top: geometry.row_top as i32,
                right: geometry.to_client(0.0) as i32 + geometry.column_half as i32,
                bottom: geometry.window.height(),
            }
        } else {
            let half = geometry.metrics.rest_width(self.items.len()) / 2.0;
            RectPx {
                left: geometry.to_client(-half).floor() as i32 - 1,
                top: geometry.background_top as i32 - 1,
                right: geometry.to_client(half).ceil() as i32 + 1,
                bottom: geometry.background_bottom as i32 + 1,
            }
        };
        let panel = RectPx {
            left: geometry.panel_left.floor() as i32 - 1,
            top: geometry.panel_top as i32 - 1,
            right: geometry.panel_right.ceil() as i32 + 1,
            bottom: geometry.background_bottom as i32 + 1,
        };
        let has_panel = geometry.panel_right > geometry.panel_left;
        let mut rects = vec![row];
        rects.extend(has_panel.then_some(panel));
        let corner = self.corner();
        rects.extend(has_panel.then_some(RectPx {
            left: corner.left as i32,
            top: corner.top as i32,
            right: corner.right as i32,
            bottom: corner.bottom as i32,
        }));
        rects.extend(self.covers().into_iter().flatten());
        rects.extend(self.hop_regions());
        let shown = rects.as_slice();
        if let Err(error) = window.set_hit_region(HitRegion::Rects(shown)) {
            self.log.warn(format_args!("{error}"));
        }
    }

    /// Where the panels above the dock show, also while they open and close.
    fn covers(&self) -> [Option<RectPx>; 4] {
        let scale = self.geometry.scale;
        let cover = |panel: &Unfold, rect: RectF| panel.cover(rect.bottom, scale);
        [
            cover(&self.notifications.opening, self.overflow_rect()),
            cover(&self.menu.opening, self.menu_rect()),
            cover(&self.previews.opening, self.previews_rect()),
            self.tip_region(),
        ]
    }

    /// The item under a client point in the current frame.
    fn item_at(&self, point: PointPx) -> Option<usize> {
        let x = self.geometry.to_dock(point.x);
        let gap = self.geometry.metrics.gap;
        self.layout.slots.iter().position(|slot| {
            let top = self.geometry.baseline - slot.size * self.geometry.scale;
            (x - slot.center).abs() <= (slot.size + gap) / 2.0
                && point.y as f32 >= top
                && point.y as f32 <= self.geometry.background_bottom
        })
    }

    /// The menu of the item under a client point, or of the dock.
    fn show_menu(&mut self, window: WindowRef, at: PointPx) {
        self.show_item_menu(window, self.item_at(at), at.x as f32);
    }

    /// The menu of the item at `index`, or of the dock at `beside`, in client pixels.
    fn show_item_menu(&mut self, window: WindowRef, index: Option<usize>, beside: f32) {
        let mut rows = Vec::new();
        if let Some(item) = index.and_then(|index| self.items.get(index)) {
            let name = item.name.clone();
            let titled = |windows: &[WindowId]| -> Vec<(WindowId, String)> {
                windows
                    .iter()
                    .map(|&window| (window, apps::title(window)))
                    .collect()
            };
            let (listed, close) = menu_rows::window_rows(&titled(&item.windows));
            let listed_none = listed.is_empty();
            rows = listed;
            if matches!(item.kind, Kind::Pin(_) | Kind::Running) {
                let start = item_rows(item);
                rows.extend(start.into_iter().enumerate().map(|(at, row)| Row {
                    separated: at == 0 && !listed_none,
                    ..row
                }));
            }
            let pin = match item.kind {
                Kind::Launchpad => {
                    if let Some(system) = system::system_folder() {
                        rows = menu_rows::system_rows(&system);
                        rows.push(Row {
                            separated: true,
                            ..menu_rows::exit_row()
                        });
                    }
                    None
                }
                Kind::RecycleBin => {
                    rows = bin::menu(name);
                    None
                }
                Kind::Pin(_) => Some(Row::new(Command::Remove(name), "Remove from dock")),
                Kind::Running => Some(Row::new(Command::Keep(name), "Keep in dock")),
            };
            rows.extend(pin.map(|row| Row {
                separated: !rows.is_empty(),
                ..row
            }));
            rows.extend(close);
            rows.extend(menu_rows::elsewhere_rows(&titled(&item.elsewhere)));
        }
        // An app's menu is about the app: the dock's own is under the launchpad and beside the
        // icons.
        if rows.is_empty() {
            rows.push(menu_rows::exit_row());
        }
        let geometry = &self.geometry;
        let (center, top) = match index.and_then(|index| self.layout.slots.get(index)) {
            // Clear of the icon as large as it is now.
            Some(slot) => (
                geometry.to_client(slot.center),
                (geometry.baseline - slot.size * geometry.scale).min(geometry.background_top),
            ),
            None => (beside, geometry.background_top),
        };
        let asked = index
            .and_then(|index| self.items.get(index))
            .filter(|item| matches!(item.kind, Kind::Pin(_) | Kind::Running))
            .map(|item| (item.name.clone(), opened_by(item), item.key.clone()));
        self.open_menu(window, rows, center, top);
        if let Some((name, by, key)) = asked {
            self.ask_offers(name, by, key);
        }
    }

    /// Gives the taskbar back and ends the loop. A dock besides the main one leaves that to it.
    pub(crate) fn exit(&mut self) {
        if self.is_side() {
            self.untold.exit = true;
            return;
        }
        self.close(true);
    }

    /// Ends the loop with the session. When the next session starts with the dock, the taskbar
    /// stays hidden, with the user's own state in the journal, so it does not flash there.
    fn end_session(&mut self, window: WindowRef) {
        let restore = !self.starts_next_session(window);
        self.close(restore);
    }

    fn close(&mut self, restore_taskbar: bool) {
        // Leave the shell first: restoring the taskbar makes Explorer show it and move the
        // appbars, and none of that may hide it again or take the edge back. With the watch,
        // the appbar and the owner gone, the events still queued find nothing to act on.
        self.notifications.host = None;
        self.watch = None;
        self.windows = None;
        self.appbar = None;
        self.minimizing = None;
        self.captions = None;
        self.menu_watch = None;
        self.bluetooth = None;
        if let Some(animation) = self.animation.take()
            && restore_taskbar
        {
            animation.restore(&self.log);
        }
        self.wallpaper.leave(restore_taskbar, &self.log);
        if let Some(mut taskbar) = self.taskbar.take() {
            if restore_taskbar {
                taskbar.restore(&self.log);
            } else {
                self.log
                    .info(format_args!("taskbar left hidden for the next session"));
            }
        }
        self.log.info(format_args!("dock exited"));
        event_loop::quit(i32::from(EXIT_BY_USER));
    }
}

impl Handler for Dock {
    fn event(&mut self, window: WindowRef, event: Event) {
        if self.changeover.has_yielded() {
            return self.respond_yielded(window, event);
        }
        let over = match event {
            Event::PointerMove(point) => Some(self.item_at(point)),
            Event::PointerLeave => Some(None),
            _ => None,
        };
        let pressed = matches!(event, Event::ButtonDown(..));
        self.respond(window, event);
        if let Some(over) = over {
            self.tip.over = over.filter(|_| !self.on_open_previews());
            self.forget_app_volume();
            self.update_tip(window);
            self.update_previews(window, self.attended());
        } else if pressed {
            self.dismiss_tip(window);
            self.update_previews(window, None);
        }
    }
}

impl Dock {
    fn respond(&mut self, window: WindowRef, event: Event) {
        match event {
            _ if self.menu_event(window, &event) => {}
            _ if self.previews_event(window, &event) => {}
            _ if self.carry_event(window, &event) => {}
            _ if self.keys_event(window, &event) => {}
            // Entering the dock reads the windows again, in case a window event was missed
            // (ADR 0005).
            Event::PointerMove(_) if !self.inside => {
                // A program that fills the screen may have been missed too.
                self.update_cover(window);
                if self.covered {
                    return;
                }
                self.inside = true;
                self.request_windows();
                self.respond(window, event);
            }
            // Without magnification nothing follows the pointer: the row stays still and the
            // resting hit region is the whole dock.
            _ if self.area_event(window, &event) => {}
            Event::PointerMove(_) if !self.magnification => {}
            Event::PointerMove(point) => {
                if !self.expanded {
                    self.set_expanded(window, true);
                }
                self.pointer = Some(self.geometry.to_dock(point.x));
                self.hover.set_target(1.0);
                self.dirty = true;
            }
            Event::PointerLeave => {
                self.inside = false;
                self.pointer = None;
                self.pressed = None;
                self.hover.set_target(0.0);
                self.dirty = true;
            }
            Event::ButtonDown(Button::Left, point) => {
                self.pressed = self.item_at(point).map(|index| (index, point));
                // The icon may be dragged off the window between two moves.
                if self.pressed.is_some_and(|(index, _)| self.can_carry(index)) {
                    window.capture();
                }
                self.dirty = true;
            }
            Event::ButtonUp(Button::Left, point) => {
                window.release_capture();
                if let Some((index, _)) = self.pressed.take()
                    && self.item_at(point) == Some(index)
                {
                    self.open(window, index);
                }
                self.dirty = true;
            }
            Event::ButtonUp(Button::Right, point) => self.show_menu(window, point),
            Event::MiddleClick(point) => self.open_another(window, self.item_at(point)),
            Event::ButtonDown(Button::Right, _) => {}
            Event::DpiChanged | Event::DisplayChanged => {
                self.monitors_changed(window);
                self.relayout(window);
                self.sides_stale = !self.is_side();
                let screen = self.geometry.monitor;
                self.log.info(format_args!(
                    "display changed: {}x{} at {}%",
                    screen.right - screen.left,
                    screen.bottom - screen.top,
                    self.geometry.scale * 100.0
                ));
                self.reserve_edge();
                self.look_for_cover(window);
            }
            Event::WorkAreaChanged => {}
            // The notification area sends this message too, as may any program; only a new
            // taskbar window means Explorer restarted.
            Event::TaskbarCreated => {
                if self.join_shell(window) {
                    self.claim_tray();
                } else {
                    self.wait_for_shell(window);
                }
            }
            Event::Timer(SHELL_TIMER) => self.look_for_shell(window),
            // The taskbars are the main dock's to hide.
            Event::AppBar(AppBarNotice::StateChanged) if self.is_side() => self.reserve_edge(),
            Event::TaskbarShown | Event::AppBar(AppBarNotice::StateChanged) => {
                let visible = taskbar::is_visible();
                let began = Instant::now();
                self.hide_taskbar();
                if visible {
                    self.log.info(format_args!(
                        "the taskbar was shown again and hidden in {:.1} ms",
                        began.elapsed().as_secs_f32() * 1000.0
                    ));
                }
                self.claim_tray();
            }
            Event::AppBar(AppBarNotice::PositionChanged) => self.take_edge(),
            Event::AppBar(AppBarNotice::FullScreen(full)) => {
                self.told_covered = full;
                self.look_for_cover(window);
            }
            Event::FrontResized => self.look_for_cover(window),
            Event::Minimized => self.note_minimized(),
            Event::Timer(COVER_TIMER) => {
                window.kill_timer(COVER_TIMER);
                self.update_cover(window);
            }
            Event::AppBar(AppBarNotice::WindowArrange) => {}
            Event::Wake => {
                self.receive(window);
                self.poll_updates(window);
                self.poll_wallpaper();
                self.poll_status();
                self.poll_tray(window);
                self.poll_marks(window);
            }
            Event::FilesDragged => self.files_dragged(window),
            Event::WindowFlashed(flashed) => self.window_flashed(window, flashed),
            Event::WindowsChanged => {
                self.look_for_cover(window);
                self.attend_foreground();
                self.request_windows();
                // A program that closed without removing its tray icon leaves it behind.
                if let Some(host) = &self.notifications.host {
                    host.recheck();
                }
                self.claim_tray();
                self.poll_tray(window);
                // Each window may have its own layout; the one in front may have changed.
                self.update_language(window);
            }
            Event::Timer(CLOCK_TIMER) => {
                self.update_clock(window);
                self.note_places(window);
                self.update_when_idle(window);
                self.wallpaper.look();
            }
            Event::ClockChanged => self.update_clock(window),
            Event::PowerChanged => {
                self.update_battery(window);
                self.wallpaper.look();
            }
            Event::RecycleBinChanged => self.update_bin_icon(),
            Event::Wheel(turn) if self.tip.over.is_some() => self.turn_app_volume(window, turn),
            Event::Wheel(turn) => self.turn_volume(window, turn),
            Event::Timer(PREVIEW_TIMER) => self.preview_due(window),
            Event::Timer(TIP_TIMER) => self.tip_due(window),
            Event::Timer(TRAY_TIMER) => self.show_tray_icons(window),
            Event::Timer(PANEL_TIMER) => self.focus_panel(window),
            Event::Timer(LENDING_TIMER) => self.lending_due(window),
            Event::VolumeKey(key) => self.press_volume(key),
            Event::KeyboardUsed(key) => self.key_used(window, key),
            Event::Timer(LANGUAGE_TIMER) => self.update_language(window),
            Event::Timer(GATHER_TIMER) => {
                window.kill_timer(GATHER_TIMER);
                self.gather_programs();
                self.backdrop_due = true;
                self.resume_wallpaper(window);
            }
            Event::Timer(SWITCH_TIMER) => self.switch_is_due(window),
            Event::Timer(ARRIVE_TIMER) => self.arrive(window),
            Event::Timer(UPDATE_TIMER) => self.update_timer_due(window),
            Event::Asked(what) => self.asked(window, what),
            Event::Bluetooth(notice) => self.note_bluetooth(notice),
            // The menu waits to be taken, or one has closed; the loop looks after each event.
            Event::MenuOpened => {}
            Event::Brightness(percent) => self.brightness_changed(window, percent),
            Event::FlyoutHidden => self.show_brightness(),
            Event::WindowShown => self.window_shown(window),
            Event::Timer(PLACES_TIMER) => self.places_due(window),
            Event::Timer(LOAD_TIMER) => self.load_due(),
            Event::Timer(BUSY_TIMER) => self.ask_busy_again(window),
            Event::Timer(HOLD_TIMER) => self.hold_due(window),
            Event::Timer(LAUNCH_TIMER) => self.stop_expecting(window),
            Event::Timer(FLYOUT_TIMER) => self.flyout_due(window),
            Event::Timer(_) => {}
            // Handled by the notification area above; nothing else asks for them.
            Event::Activated { .. }
            | Event::Deactivated
            | Event::Key(_)
            | Event::Text(_)
            | Event::CaptureLost => {}
            // Asked now, so the answer is there when the end is decided.
            Event::SessionEnding | Event::SessionEnd { ending: true } if self.is_side() => {}
            Event::SessionEnding => self.ask_autostart(None),
            Event::SessionEnd { ending: true } => self.end_session(window),
            Event::CloseRequested => self.exit(),
            Event::SessionEnd { ending: false } => {}
        }
    }
}

/// The launchpad's item, then the pins, not yet known to be running.
fn pinned_items(settings: &Settings) -> Vec<Item> {
    let item = |name: &str, kind| Item {
        name: name.into(),
        kind,
        key: AppKey::default(),
        windows: Vec::new(),
        elsewhere: Vec::new(),
    };
    let pins = settings.pins.iter().enumerate();
    std::iter::once(item(LAUNCHPAD, Kind::Launchpad))
        .chain(pins.map(|(index, pin)| item(&pin.0, Kind::Pin(index))))
        .collect()
}

/// Where the user last left the apps that are not pinned.
fn known_places(settings: &Settings) -> Vec<(AppKey, usize)> {
    let places = settings.places.iter();
    places
        .map(|place| {
            let key = AppKey::new(place.app_id.as_deref(), place.exe.as_deref());
            (key, place.after)
        })
        .collect()
}

/// The recycle bin's item, when the user has it on the dock. It comes last.
fn bin_item(settings: &Settings) -> Option<Item> {
    settings.recycle_bin.then(|| Item {
        name: recycle_bin::ITEM.into(),
        kind: Kind::RecycleBin,
        key: AppKey::default(),
        windows: Vec::new(),
        elsewhere: Vec::new(),
    })
}

/// What the menu of an app offers for starting it.
fn item_rows(item: &Item) -> Vec<Row> {
    let mut rows = Vec::new();
    if item.running() {
        rows.push(Row::new(Command::Open(item.name.clone()), "New window"));
    }
    // Windows refuses to run apps from the Store as administrator, and keeps their folder shut.
    // Explorer always runs as the user.
    let program = item.key.exe().filter(|exe| {
        !item.key.app_id().is_some_and(|id| id.contains('!'))
            && !exe.contains(r"\windowsapps\")
            && !exe.ends_with(r"\explorer.exe")
    });
    if let Some(program) = program {
        rows.push(Row::new(
            Command::OpenElevated(item.name.clone()),
            "Run as administrator",
        ));
        rows.push(Row::new(
            Command::Reveal(program.to_owned()),
            "Show in folder",
        ));
    }
    if is_explorer(item) {
        let places = menu_rows::place_rows(&system::drives());
        let below = !rows.is_empty();
        rows.extend(places.into_iter().enumerate().map(|(at, row)| Row {
            separated: row.separated || (at == 0 && below),
            ..row
        }));
    }
    rows
}

fn is_explorer(item: &Item) -> bool {
    let explorer = AppKey::new(Some("Microsoft.Windows.Explorer"), None);
    let exe = item.key.exe();
    item.key.same_app(&explorer) || exe.is_some_and(|exe| exe.ends_with(r"\explorer.exe"))
}

/// Whose recent files the menu of an item shows.
fn opened_by(item: &Item) -> Option<OpenedBy> {
    if is_explorer(item) {
        return Some(OpenedBy::Explorer);
    }
    Some(match drops::opener(item)? {
        Opener::Program(exe) => OpenedBy::Program(exe),
        Opener::StoreApp(id) => OpenedBy::App(id),
    })
}

/// What a change of the items has to be shown for.
fn looks(items: &[Item]) -> Vec<(String, Presence)> {
    items
        .iter()
        .map(|item| (item.name.clone(), item.presence()))
        .collect()
}

fn tilings<'a>(
    items: &[Item],
    icons: &'a HashMap<String, Option<Pixels>>,
    attention: &Attention,
) -> Vec<Tiling<'a>> {
    items
        .iter()
        .map(|item| Tiling {
            icon: icons.get(&item.name).and_then(Option::as_ref),
            presence: item.presence(),
            attention: attention.wanted_by(item),
        })
        .collect()
}

/// Where the launchpad opens, and since when it is wanted.
pub(crate) struct Spot {
    monitor: Monitor,
    /// What the dock there takes of its bottom edge, in pixels.
    bottom: i32,
    clicked: Instant,
}

/// The ids of the connected monitors for the log, so a user can find the one to name in
/// `settings.json`. They name hardware, nothing about the user.
fn describe_monitors(chosen: &Monitor) -> String {
    match Monitor::all() {
        Ok(monitors) => monitors
            .iter()
            .map(|m| {
                let mut line = m.id.clone();
                if m.primary {
                    line.push_str(" (primary)");
                }
                if m.id == chosen.id {
                    line.push_str(" (dock)");
                }
                line
            })
            .collect::<Vec<_>>()
            .join(", "),
        Err(error) => error.to_string(),
    }
}

/// The monitor the user chose when it is connected, else the primary one. `monitors` is
/// never empty, as `Monitor::all` promises.
fn choose(monitors: Vec<Monitor>, wanted: Option<&str>) -> Monitor {
    let index = wanted
        .and_then(|id| monitors.iter().position(|m| m.id.eq_ignore_ascii_case(id)))
        .or_else(|| monitors.iter().position(|m| m.primary))
        .unwrap_or(0);
    monitors
        .into_iter()
        .nth(index)
        .expect("Monitor::all returns at least one monitor")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(id: &str, primary: bool) -> Monitor {
        let bounds = RectPx {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        Monitor {
            id: id.into(),
            primary,
            bounds,
            work: bounds,
            dpi: 96,
        }
    }

    fn monitors() -> Vec<Monitor> {
        vec![monitor("main", true), monitor("side", false)]
    }

    #[test]
    fn the_chosen_monitor_is_used_when_connected() {
        assert_eq!(choose(monitors(), Some("SIDE")).id, "side");
    }

    #[test]
    fn the_primary_monitor_is_used_otherwise() {
        assert_eq!(choose(monitors(), None).id, "main");
        assert_eq!(choose(monitors(), Some("unplugged")).id, "main");
    }
}
