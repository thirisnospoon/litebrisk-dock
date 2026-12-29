//! The thread that has the right picture on the desktop. It works when something happens: the
//! minute the dock's clock changes in, an answer of the drawing process, a setting. It never waits
//! for the network or the drawing, which have threads of their own.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, PipeReader, PipeWriter, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use platform::desktop_fade::Cover;
use platform::load::Counters;
use platform::minimizing::is_motion_wanted;
use platform::monitor::Monitor;
use platform::process::{Child, Job};
use platform::shell::Apartment;
use platform::wallpaper::Desktop;
use platform::window::Waker;
use platform::{clock, fullscreen, power};
use scenery::chance::Weather;
use scenery::sky::Place;
use store::settings::{Landscape, Town};
use weather::Forecast;

use super::draw::WALLPAPER;
use super::forecasts::{Forecasts, Step};
use super::plan::{AHEAD, TURN, plan, scene_of, weather_of};
use super::preview;
use super::timing::{Retry, Silence};
use crate::dock::day;
use crate::wallpaper::WallpaperOwner;

/// The next pictures are drawn when the ones there last for less than this, in seconds.
const EARLY: i64 = 12 * 60;
/// A picture may be shown this much before its moment: the clock ticks once a minute.
const SOON: i64 = 30;
/// One older than this is of another light, after the PC has slept.
const STALE: i64 = 20 * 60;
/// The processors are in use for more than this: drawing waits, for [`MOST_WAIT`] at most.
const BUSY: f32 = 0.6;
const MOST_WAIT: Duration = Duration::from_secs(30 * 60);
/// The picture on the desktop is out of date by more than this, in seconds: the PC has slept, or a
/// film has filled the screen. The next one is drawn as if the user waited for it.
const LATE: i64 = 2 * 60;
/// How long one picture turns into the next, and how long when the user waits for it.
const FADE: Duration = Duration::from_secs(4);
const FADE_FIRST: Duration = Duration::from_millis(900);
const REMOVE_TRIES: u32 = 20;
const REMOVE_AGAIN: Duration = Duration::from_millis(50);
/// The network takes a moment after the PC has slept.
const ASK_AGAIN: Duration = Duration::from_secs(10);

/// What the user has chosen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wanted {
    pub(crate) landscape: Landscape,
    pub(crate) town: Option<Town>,
    /// Whether to ask for the town's weather.
    pub(crate) weather: bool,
}

/// What the dock hears.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// The first picture is being drawn, this many percent of it so far.
    Preparing(u32),
    Shown,
    /// There is no picture. The next try comes by itself.
    Failed,
    /// The user has another wallpaper now; this one is off.
    OtherChosen,
    /// Windows changes the wallpaper by itself; this one stays off.
    ChangesByItself,
    /// For the log.
    Note(&'static str),
    Problem(String),
}

enum Order {
    /// `None` gives the user's wallpaper back. With `true` the user waits for the first
    /// picture.
    Want(Option<Wanted>, bool),
    Look,
    /// The drawing process of this number has finished a picture, or ended.
    Drawn(u32, i64),
    Progress(u32, u32),
    Ended(u32),
    Forecast(Town, Result<Forecast, String>),
    Quit,
}

/// The dock's hold on the thread. Once dropped, the wallpaper is not changed any more.
pub(crate) struct Keeper {
    orders: Sender<Order>,
    news: Receiver<News>,
    gate: Gate,
}

/// Whether the wallpaper may be changed. Held while it is.
type Gate = Arc<Mutex<bool>>;

impl Keeper {
    pub(crate) fn start(owner: WallpaperOwner, waker: Waker) -> std::io::Result<Self> {
        let (orders, inbox) = mpsc::channel();
        let (tell, news) = mpsc::channel();
        let gate = Arc::new(Mutex::new(true));
        let work = Work {
            owner,
            orders: orders.clone(),
            tell,
            waker,
            gate: Arc::clone(&gate),
            wanted: None,
            size: (0, 0),
            ready: BTreeSet::new(),
            until: 0,
            shown: None,
            painting: None,
            paintings: 0,
            weather: None,
            forecasts: Forecasts::default(),
            load: None,
            waiting: None,
            retry: Retry::default(),
            eager: false,
        };
        thread::Builder::new()
            .name("wallpaper".into())
            .spawn(move || work.run(&inbox))?;
        Ok(Self { orders, news, gate })
    }

    /// Changes what is wanted. The first picture comes with the next minute, or `now`.
    pub(crate) fn want(&self, wanted: Option<Wanted>, now: bool) {
        self.send(Order::Want(wanted, now));
    }

    /// To be called once a minute, and when the wallpaper may be seen again.
    pub(crate) fn look(&self) {
        self.send(Order::Look);
    }

    pub(crate) fn news(&self) -> Option<News> {
        self.news.try_recv().ok()
    }

    fn send(&self, order: Order) {
        // The thread ends only with this one.
        let _ = self.orders.send(order);
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        *lock(&self.gate) = false;
        self.send(Order::Quit);
    }
}

fn lock(gate: &Gate) -> MutexGuard<'_, bool> {
    gate.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Work {
    owner: WallpaperOwner,
    orders: Sender<Order>,
    tell: Sender<News>,
    waker: Waker,
    gate: Gate,
    wanted: Option<Wanted>,
    /// Of the pictures. It only grows, so that the shape is not computed anew each time a
    /// monitor comes or goes.
    size: (u32, u32),
    /// The moments of the pictures that are drawn and not shown yet.
    ready: BTreeSet<i64>,
    /// Up to when pictures are drawn or being drawn.
    until: i64,
    /// The moment of the one on the desktop.
    shown: Option<i64>,
    painting: Option<Painting>,
    paintings: u32,
    /// The weather in the last picture planned.
    weather: Option<Weather>,
    forecasts: Forecasts,
    load: Option<Counters>,
    /// Since when drawing waits for a busy PC.
    waiting: Option<Instant>,
    retry: Retry,
    /// The user waits for the first picture.
    eager: bool,
}

/// A drawing process at work.
struct Painting {
    number: u32,
    /// Pictures still to come.
    left: usize,
    silence: Silence,
    /// Dropping it ends the process.
    _job: Job,
}

impl Work {
    fn run(mut self, inbox: &Receiver<Order>) {
        let _apartment = match Apartment::enter() {
            Ok(apartment) => apartment,
            Err(error) => return self.tell(News::Problem(error.to_string())),
        };
        for order in inbox {
            match order {
                Order::Want(wanted, now) => {
                    self.eager = now;
                    self.want(wanted);
                    if now {
                        self.show_preview();
                        self.go_on();
                    }
                }
                Order::Progress(number, percent) => {
                    let ours = self.painting.as_ref().is_some_and(|p| p.number == number);
                    if ours && self.shown.is_none() {
                        self.tell(News::Preparing(percent));
                    }
                }
                Order::Look => self.go_on(),
                Order::Drawn(number, moment) => {
                    if let Some(painting) = self.painting.as_mut().filter(|p| p.number == number) {
                        painting.silence = Silence::new(Instant::now());
                        painting.left = painting.left.saturating_sub(1);
                        self.ready.insert(moment);
                        self.show_due();
                    }
                }
                Order::Ended(number) => {
                    if let Some(ended) = self.painting.take_if(|p| p.number == number) {
                        if ended.left > 0 {
                            self.give_up("the drawing process ended early");
                        } else {
                            self.retry = Retry::default();
                        }
                    }
                }
                Order::Forecast(town, answer) => self.received(&town, answer),
                Order::Quit => break,
            }
        }
    }

    fn tell(&self, news: News) {
        if self.tell.send(news).is_ok() {
            self.waker.wake();
        }
    }

    fn want(&mut self, wanted: Option<Wanted>) {
        if wanted.is_some() && self.wanted == wanted {
            return;
        }
        self.painting = None;
        self.ready.clear();
        self.until = 0;
        self.retry = Retry::default();
        self.waiting = None;
        self.forecasts
            .set_town(wanted.as_ref().and_then(|wanted| wanted.town.as_ref()));
        self.forecasts.chosen(Instant::now());
        self.weather = None;
        self.shown = None;
        self.wanted = wanted;
        if self.wanted.is_none() {
            return self.give_back();
        }
        match self.begin() {
            Ok(None) => {
                self.tidy();
                self.tell(News::Preparing(0));
            }
            Ok(Some(no)) => {
                self.wanted = None;
                self.tell(no);
            }
            Err(error) => self.give_up(&error),
        }
    }

    /// Records the user's wallpaper, or says why this one stays off.
    fn begin(&self) -> Result<Option<News>, String> {
        let desktop = Desktop::open().map_err(|error| error.to_string())?;
        // Pictures of the dock's from its last run count as pictures.
        if desktop.changes_by_itself().map_err(|e| e.to_string())? {
            return Ok(Some(News::ChangesByItself));
        }
        Ok((!self.owner.record(&desktop)?).then_some(News::OtherChosen))
    }

    fn give_back(&mut self) {
        let gate = lock(&self.gate);
        if !*gate {
            return;
        }
        let cover = self.owner.has_recorded().then(|| self.cover()).flatten();
        let back = self.owner.restore();
        drop(cover);
        drop(gate);
        match back {
            Ok(true) => self.tell(News::Note("wallpaper restored")),
            Ok(false) => {}
            Err(error) => self.tell(News::Problem(error)),
        }
        self.remove_folder();
    }

    /// Everything in it can be drawn again, and it is large.
    fn remove_folder(&self) {
        // A process that has just been ended holds its files for a moment.
        for tries in (0..REMOVE_TRIES).rev() {
            match fs::remove_dir_all(self.owner.folder()) {
                Err(error) if error.kind() == ErrorKind::NotFound => return,
                Err(error) if tries == 0 => {
                    self.tell(News::Problem(format!("its folder stays: {}", error.kind())));
                }
                Err(_) => thread::sleep(REMOVE_AGAIN),
                Ok(()) => return,
            }
        }
    }

    /// Logs what went wrong and tries again later.
    fn give_up(&mut self, why: &str) {
        self.painting = None;
        self.until = self.ready.last().copied().unwrap_or(0);
        self.retry.failed(Instant::now());
        self.tell(News::Problem(why.to_owned()));
        if self.shown.is_none() {
            self.tell(News::Failed);
        }
    }

    fn go_on(&mut self) {
        if self.wanted.is_none() || (!self.eager && is_away()) {
            return;
        }
        self.show_due();
        // The PC has slept for so long that nothing it draws is for now. One that is only slow, as
        // with a new shape, finishes.
        self.painting.take_if(|_| now() - self.until > STALE);
        if let Some(painting) = &mut self.painting {
            if painting.silence.is_too_long(Instant::now()) {
                self.give_up("the drawing process hangs");
            }
            return;
        }
        if self.wanted.is_none() || self.until - now() >= EARLY {
            self.load = None;
            return;
        }
        if !self.retry.is_due(Instant::now()) || (!self.is_behind(0) && self.is_busy()) {
            return;
        }
        if !self.ask_forecast() {
            self.paint();
        }
    }

    /// Shows the landscape out of focus while its shape is computed, which takes seconds.
    fn show_preview(&self) {
        let Some(landscape) = self.wanted.as_ref().map(|wanted| wanted.landscape) else {
            return;
        };
        let folder = self.owner.folder();
        if self.shown.is_some() || folder.join(scene_of(landscape).shape_file()).exists() {
            return;
        }
        // Named as a picture of a moment long ago, so that it goes as one.
        let moment = landscape as i64;
        let gate = lock(&self.gate);
        if !*gate {
            return;
        }
        let shown = preview::write(landscape, &folder.join(format!("{moment}.png")))
            .and_then(|()| self.show(moment));
        drop(gate);
        if let Err(error) = shown {
            self.tell(News::Problem(format!("the preview: {error}")));
        }
    }

    /// Whether the last picture drawn should have been followed by another this many seconds ago.
    fn is_behind(&self, seconds: i64) -> bool {
        self.shown.is_some() && now() - self.until >= seconds
    }

    /// Whether the PC works on something else, for a while at most.
    fn is_busy(&mut self) -> bool {
        let Ok(counters) = Counters::read() else {
            return false;
        };
        let Some(before) = self.load.replace(counters) else {
            // Known in a minute, which only the first picture does not have.
            return self.shown.is_some();
        };
        let busy = counters.since(&before).is_ok_and(|load| load.cpu > BUSY);
        if !busy {
            self.waiting = None;
            return false;
        }
        self.waiting.get_or_insert_with(Instant::now).elapsed() < MOST_WAIT
    }

    /// Asks for the weather when it is wanted and not fresh. Returns whether an answer comes.
    fn ask_forecast(&mut self) -> bool {
        let wanted = self.wanted.as_ref().filter(|wanted| wanted.weather);
        let Some(town) = wanted.and_then(|wanted| wanted.town.clone()) else {
            return false;
        };
        match self.forecasts.step(Instant::now()) {
            Step::Draw => return false,
            Step::Wait => return true,
            Step::Ask => {}
        }
        let (orders, asked) = (self.orders.clone(), town.clone());
        let tries = if self.eager { 1 } else { 2 };
        let started = thread::Builder::new()
            .name("forecast".into())
            .spawn(move || {
                let mut answer = day::ask_forecast(&asked, false);
                for _ in 1..tries {
                    if answer.is_err() {
                        thread::sleep(ASK_AGAIN);
                        answer = day::ask_forecast(&asked, false);
                    }
                }
                // Nobody listens once the dock has left.
                let _ = orders.send(Order::Forecast(asked, answer));
            });
        if started.is_err() {
            self.forecasts.received(&town, None, Instant::now());
        }
        started.is_ok()
    }

    fn received(&mut self, town: &Town, answer: Result<Forecast, String>) {
        let weather = answer.as_ref().ok().map(weather_of);
        if !self.forecasts.received(town, weather, Instant::now()) {
            return;
        }
        if let Err(error) = answer {
            self.tell(News::Problem(format!("the weather: {error}")));
        }
        let waited = self.wanted.as_ref().is_some_and(|wanted| wanted.weather);
        if waited && self.painting.is_none() && self.until - now() < EARLY {
            self.paint();
        }
    }

    /// Has the pictures after the last one drawn.
    fn paint(&mut self) {
        let Some(wanted) = &self.wanted else {
            return;
        };
        match Monitor::all() {
            Ok(monitors) => {
                let sizes = monitors.iter().map(|monitor| {
                    let bounds = monitor.bounds;
                    (
                        bounds.width().unsigned_abs(),
                        bounds.height().unsigned_abs(),
                    )
                });
                self.size = sizes.fold(self.size, larger);
            }
            Err(error) => return self.give_up(&error.to_string()),
        }
        let now = now();
        let town = wanted.town.as_ref().map(|town| Place {
            latitude: town.latitude,
            longitude: town.longitude,
        });
        let region = clock::region_middle().map(|(latitude, longitude)| Place {
            latitude,
            longitude,
        });
        let place = Place::here(town, region, clock::zone_minutes());
        let forecast = self
            .forecasts
            .usable(Instant::now())
            .filter(|_| wanted.weather);
        // After a gap the first picture is for this moment, and the weather before it is forgotten.
        let before = self.weather.filter(|_| ((now - self.until) as f32) < TURN);
        // Without the weather that is wanted, only until it is asked for again.
        let ahead = if wanted.weather && wanted.town.is_some() && forecast.is_none() {
            0
        } else {
            AHEAD
        };
        let plan = plan(place, self.until.max(now), now + ahead, before, forecast);
        let job = scenery::Job {
            scene: scene_of(wanted.landscape),
            width: self.size.0,
            height: self.size.1,
            eager: self.eager || self.is_behind(LATE),
            pictures: plan.pictures,
        };
        match self.start(&job) {
            Ok(()) => {
                self.eager = false;
                self.until = plan.until;
                self.weather = Some(plan.weather);
            }
            Err(error) => self.give_up(&error),
        }
    }

    fn start(&mut self, work: &scenery::Job) -> Result<(), String> {
        let failed = |error: platform::Error| error.to_string();
        let job = Job::new().map_err(failed)?;
        let (_, input, output) =
            Child::spawn_self_piped(&job, &[WALLPAPER], !work.eager).map_err(failed)?;
        self.paintings += 1;
        let number = self.paintings;
        let (line, orders) = (work.to_line(), self.orders.clone());
        thread::Builder::new()
            .name("wallpaper pictures".into())
            .spawn(move || pass_on(number, &line, input, output, &orders))
            .map_err(|error| error.to_string())?;
        self.painting = Some(Painting {
            number,
            left: work.pictures.len(),
            silence: Silence::new(Instant::now()),
            _job: job,
        });
        Ok(())
    }

    /// Shows the last picture whose moment has come.
    fn show_due(&mut self) {
        let now = now();
        let Some(due) = self.ready.range(..=now + SOON).next_back().copied() else {
            return;
        };
        self.ready = self.ready.split_off(&(due + 1));
        if now - due > STALE {
            return self.tidy();
        }
        let gate = lock(&self.gate);
        if !*gate {
            return;
        }
        let shown = self.show(due);
        drop(gate);
        match shown {
            Ok(true) => {
                if self.shown.replace(due).is_none() {
                    self.tell(News::Shown);
                }
                self.tidy();
            }
            Ok(false) => {
                self.wanted = None;
                self.painting = None;
                self.ready.clear();
                self.remove_folder();
                self.tell(News::OtherChosen);
            }
            Err(error) => {
                // Explorer may be busy; tried again in a minute.
                self.ready.insert(due);
                self.tell(News::Problem(error));
            }
        }
    }

    /// Returns `false` when the user has chosen another wallpaper.
    fn show(&self, moment: i64) -> Result<bool, String> {
        let desktop = Desktop::open().map_err(|error| error.to_string())?;
        if !self.owner.record(&desktop)? {
            return Ok(false);
        }
        let picture = self.owner.folder().join(format!("{moment}.png"));
        let _cover = self.cover();
        desktop
            .fill(&picture.to_string_lossy())
            .map_err(|error| error.to_string())?;
        Ok(true)
    }

    /// What is on the desktop now, to fade once the next picture is beneath it.
    fn cover(&self) -> Option<Cover> {
        let fade = if self.shown.is_some() {
            FADE
        } else {
            FADE_FIRST
        };
        if !is_motion_wanted() {
            return None;
        }
        // Without one the picture changes in one step, which is no reason to stop.
        Cover::over_wallpaper(fade).ok()
    }

    /// Deletes the pictures that are neither on the desktop nor to come.
    fn tidy(&self) {
        let Ok(files) = fs::read_dir(self.owner.folder()) else {
            return;
        };
        let shown = Desktop::open().and_then(|desktop| desktop.shown());
        let Ok(shown) = shown else {
            return;
        };
        let names: Vec<PathBuf> = shown.pictures.iter().map(|(_, path)| path.into()).collect();
        for path in files.flatten().map(|file| file.path()) {
            let moment = path
                .file_stem()
                .and_then(|name| name.to_str()?.parse::<i64>().ok());
            // The shape has a name, and what is being written now is not a picture yet.
            let Some(moment) = moment.filter(|moment| !self.ready.contains(moment)) else {
                continue;
            };
            let on_desktop = names
                .iter()
                .any(|name| name.file_name() == path.file_name());
            let unfinished =
                path.extension().is_some_and(|kind| kind == "tmp") && self.painting.is_some();
            if !on_desktop && !unfinished && self.shown != Some(moment) {
                // Tried again after the next picture.
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Gives the drawing process its line and passes on what it says until it ends.
fn pass_on(
    number: u32,
    line: &str,
    mut input: PipeWriter,
    output: PipeReader,
    orders: &Sender<Order>,
) {
    // When this fails the process is ending, which is heard below.
    let _ = writeln!(input, "{line}");
    drop(input);
    let said = BufReader::new(output)
        .lines()
        .map_while(Result::ok)
        .map_while(|line| match line.strip_suffix('%') {
            Some(percent) => Some(Order::Progress(number, percent.parse().ok()?)),
            None => Some(Order::Drawn(number, line.parse().ok()?)),
        });
    for order in said {
        // Nobody listens once the dock has left.
        let _ = orders.send(order);
    }
    let _ = orders.send(Order::Ended(number));
}

/// A size that has the pixels of the larger one.
fn larger(a: (u32, u32), b: (u32, u32)) -> (u32, u32) {
    let pixels = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    if pixels(b) > pixels(a) { b } else { a }
}

/// Whether nobody would see the wallpaper, or the charge is being saved.
fn is_away() -> bool {
    power::battery().is_some_and(|battery| battery.saver)
        || fullscreen::is_exclusive()
        || Monitor::all().is_ok_and(|monitors| {
            monitors
                .iter()
                .any(|monitor| fullscreen::covers(monitor.bounds, false))
        })
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs() as i64)
}
