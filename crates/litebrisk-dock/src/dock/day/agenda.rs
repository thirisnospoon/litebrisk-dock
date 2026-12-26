//! The thread that owns the calendars and the weather, and the one that fetches them. Both
//! start with the panel's first opening and sleep while it is closed; nothing is fetched then
//! (ADR 0021).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use calendar::{Calendar, Civil, Date, Here, Occurrence};
use platform::clock;
use platform::http::{self, HttpError, Request};
use platform::notices::{self, Notice};
use platform::secrets::{self, Secret};
use platform::window::Waker;
use store::settings::Town;
use weather::{Forecast, Place};

use crate::product;

const CALENDAR_FRESH: Duration = Duration::from_secs(15 * 60);
const FORECAST_FRESH: Duration = Duration::from_secs(30 * 60);
/// An older forecast is not shown.
const FORECAST_USABLE: Duration = Duration::from_secs(3 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const MOST_CALENDAR: u64 = 8 * 1024 * 1024;
const MOST_ANSWER: u64 = 256 * 1024;
pub(super) const MOST_CALENDARS: usize = 8;
/// The days a page of the calendar shows.
pub(super) const SHOWN_DAYS: i32 = 42;
/// How far back events are kept.
const KEPT_DAYS: i32 = 366;

pub(super) enum Job {
    Open {
        listener: Listener,
        town: Option<Town>,
        /// The first day shown.
        from: Date,
    },
    Show(Date),
    /// Tries an address and saves it when a calendar comes back.
    Add(String),
    /// Removes the calendar with this secret's name.
    Remove(String),
    Find(String),
    Town(Option<Town>),
    /// Reads the notifications.
    Notices,
    /// Takes these out of the list.
    Dismiss(Vec<u32>),
    Fetched(Fetched),
}

/// Who hears the answers: the panel's window.
pub(super) struct Listener {
    pub(super) done: Sender<Done>,
    pub(super) waker: Waker,
    /// Set once the window closes.
    pub(super) closed: Arc<AtomicBool>,
}

pub(super) enum Done {
    Calendars(Vec<Known>),
    Events {
        from: Date,
        events: Vec<Planned>,
    },
    Forecast(Option<Forecast>),
    /// The name of the calendar added, or what is wrong with it.
    Added(Result<String, String>),
    Found(Result<Vec<Place>, String>),
    /// `None` when Windows does not let them be read.
    Notices(Option<Vec<Notice>>),
    /// For the log. Never an address.
    Problem(String),
}

/// A calendar the user added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Known {
    /// Its secret's name.
    pub(super) id: String,
    pub(super) name: String,
    pub(super) problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Planned {
    /// Which of the calendars it is in.
    pub(super) calendar: usize,
    pub(super) what: Occurrence,
}

enum Fetch {
    Calendar { id: String, address: String },
    New(String),
    Forecast(Town),
    Find(String),
}

pub(super) enum Fetched {
    Calendar(String, Result<Calendar, Failure>),
    New(String, Result<Calendar, Failure>),
    Forecast(Town, Result<Forecast, Failure>),
    Find(Result<Vec<Place>, Failure>),
}

pub(super) enum Failure {
    /// The panel closed first.
    Cancelled,
    Said(String),
}

/// Starts both threads.
pub(super) fn start() -> std::io::Result<Sender<Job>> {
    let (jobs, inbox) = mpsc::channel::<Job>();
    let (fetches, wanted) = mpsc::channel::<(Fetch, Arc<AtomicBool>)>();
    let answers = jobs.clone();
    thread::Builder::new().name("fetch".into()).spawn(move || {
        for (fetch, closed) in wanted {
            if answers.send(Job::Fetched(run(fetch, &closed))).is_err() {
                break;
            }
        }
    })?;
    thread::Builder::new()
        .name("agenda".into())
        .spawn(move || Agenda::new(fetches).run(&inbox))?;
    Ok(jobs)
}

struct Feed {
    secret: Secret,
    calendar: Option<Calendar>,
    fetched: Option<Instant>,
    asked: bool,
    problem: Option<String>,
}

struct Agenda {
    fetches: Sender<(Fetch, Arc<AtomicBool>)>,
    listener: Option<Listener>,
    feeds: Vec<Feed>,
    town: Option<Town>,
    forecast: Option<(Forecast, Instant)>,
    forecast_asked: bool,
    from: Date,
}

impl Agenda {
    fn new(fetches: Sender<(Fetch, Arc<AtomicBool>)>) -> Self {
        Self {
            fetches,
            listener: None,
            feeds: Vec::new(),
            town: None,
            forecast: None,
            forecast_asked: false,
            from: today(),
        }
    }

    fn run(mut self, inbox: &Receiver<Job>) {
        for job in inbox {
            match job {
                Job::Open {
                    listener,
                    town,
                    from,
                } => {
                    self.listener = Some(listener);
                    self.from = from;
                    self.read_secrets();
                    self.set_town(town);
                    self.tell_calendars();
                    self.tell_events();
                    self.refresh();
                }
                Job::Show(from) => {
                    self.from = from;
                    self.tell_events();
                }
                Job::Add(text) => match self.address(&text) {
                    Ok(address) => self.fetch(Fetch::New(address)),
                    Err(problem) => self.tell(Done::Added(Err(problem))),
                },
                Job::Remove(id) => self.remove(&id),
                Job::Find(name) => self.fetch(Fetch::Find(name)),
                Job::Town(town) => {
                    self.set_town(town);
                    self.refresh();
                }
                Job::Notices => self.tell_notices(),
                Job::Dismiss(ids) => {
                    // One that is gone already is no problem.
                    for id in ids {
                        let _ = notices::dismiss(id);
                    }
                    self.tell_notices();
                }
                Job::Fetched(fetched) => self.received(fetched),
            }
        }
    }

    fn tell(&self, done: Done) {
        if let Some(listener) = &self.listener {
            // Nobody listens once the window is closed.
            let _ = listener.done.send(done);
            listener.waker.wake();
        }
    }

    fn tell_notices(&self) {
        let notices = notices::all().unwrap_or_else(|error| {
            self.tell(Done::Problem(error.to_string()));
            None
        });
        self.tell(Done::Notices(notices));
    }

    fn tell_calendars(&self) {
        let known = self.feeds.iter().map(|feed| Known {
            id: feed.secret.name.clone(),
            name: feed.secret.label.clone(),
            problem: feed.problem.clone(),
        });
        self.tell(Done::Calendars(known.collect()));
    }

    fn tell_events(&self) {
        let to = self.from.plus(SHOWN_DAYS);
        let mut events: Vec<Planned> = self
            .feeds
            .iter()
            .enumerate()
            .filter_map(|(index, feed)| Some((index, feed.calendar.as_ref()?)))
            .flat_map(|(index, calendar)| {
                let found = calendar.occurrences(self.from, to, &ThisPc);
                found.into_iter().map(move |what| Planned {
                    calendar: index,
                    what,
                })
            })
            .collect();
        events.sort_by_key(|event| (event.what.start, !event.what.all_day));
        self.tell(Done::Events {
            from: self.from,
            events,
        });
    }

    /// Credential Manager decides which calendars there are: the user may delete one there.
    fn read_secrets(&mut self) {
        let secrets = match secrets::all(product::CALENDARS) {
            Ok(secrets) => secrets,
            Err(error) => return self.tell(Done::Problem(error.to_string())),
        };
        let mut before = std::mem::take(&mut self.feeds);
        self.feeds = secrets
            .into_iter()
            .take(MOST_CALENDARS)
            .map(|secret| {
                let same = before.iter().position(|feed| feed.secret == secret);
                match same {
                    Some(at) => before.swap_remove(at),
                    None => Feed {
                        secret,
                        calendar: None,
                        fetched: None,
                        asked: false,
                        problem: None,
                    },
                }
            })
            .collect();
    }

    fn set_town(&mut self, town: Option<Town>) {
        if self.town != town {
            self.town = town;
            self.forecast = None;
            self.forecast_asked = false;
        }
        let usable = self
            .forecast
            .as_ref()
            .filter(|(_, at)| at.elapsed() < FORECAST_USABLE);
        self.tell(Done::Forecast(usable.map(|(forecast, _)| forecast.clone())));
    }

    /// Asks for what is old, while the panel is open.
    fn refresh(&mut self) {
        let old = |at: Option<Instant>, fresh| at.is_none_or(|at| at.elapsed() >= fresh);
        let mut wanted = Vec::new();
        for feed in &mut self.feeds {
            if !feed.asked && old(feed.fetched, CALENDAR_FRESH) {
                feed.asked = true;
                wanted.push(Fetch::Calendar {
                    id: feed.secret.name.clone(),
                    address: feed.secret.value.clone(),
                });
            }
        }
        if let Some(town) = &self.town
            && !self.forecast_asked
            && old(self.forecast.as_ref().map(|(_, at)| *at), FORECAST_FRESH)
        {
            self.forecast_asked = true;
            wanted.push(Fetch::Forecast(town.clone()));
        }
        for fetch in wanted {
            self.fetch(fetch);
        }
    }

    fn fetch(&self, fetch: Fetch) {
        if let Some(listener) = &self.listener {
            // The thread ends only with this one.
            let _ = self.fetches.send((fetch, Arc::clone(&listener.closed)));
        }
    }

    fn is_open(&self) -> bool {
        self.listener
            .as_ref()
            .is_some_and(|listener| !listener.closed.load(Ordering::Relaxed))
    }

    fn received(&mut self, fetched: Fetched) {
        match fetched {
            Fetched::Calendar(id, result) => {
                let Some(feed) = self.feeds.iter_mut().find(|feed| feed.secret.name == id) else {
                    return;
                };
                feed.asked = false;
                match result {
                    Ok(calendar) => {
                        feed.calendar = Some(calendar);
                        feed.fetched = Some(Instant::now());
                        feed.problem = None;
                    }
                    Err(Failure::Cancelled) => return self.ask_again(),
                    Err(Failure::Said(problem)) => {
                        feed.problem = Some(problem.clone());
                        self.tell(Done::Problem(format!("a calendar: {problem}")));
                    }
                }
                self.tell_calendars();
                self.tell_events();
            }
            Fetched::New(address, Ok(calendar)) => self.add(address, calendar),
            Fetched::New(_, Err(Failure::Said(problem))) => self.tell(Done::Added(Err(problem))),
            Fetched::Forecast(town, result) => {
                if self.town.as_ref() != Some(&town) {
                    return;
                }
                self.forecast_asked = false;
                match result {
                    Ok(forecast) => {
                        self.tell(Done::Forecast(Some(forecast.clone())));
                        self.forecast = Some((forecast, Instant::now()));
                    }
                    Err(Failure::Cancelled) => self.ask_again(),
                    Err(Failure::Said(problem)) => {
                        self.tell(Done::Problem(format!("the weather: {problem}")));
                    }
                }
            }
            Fetched::Find(Ok(places)) => self.tell(Done::Found(Ok(places))),
            Fetched::Find(Err(Failure::Said(problem))) => self.tell(Done::Found(Err(problem))),
            Fetched::New(_, Err(Failure::Cancelled)) | Fetched::Find(Err(Failure::Cancelled)) => {}
        }
    }

    /// The panel was closed and opened while something was under way.
    fn ask_again(&mut self) {
        if self.is_open() {
            self.refresh();
        }
    }

    /// The address in a text the user copied.
    fn address(&self, text: &str) -> Result<String, String> {
        let address = as_https(text)
            .ok_or("What is copied is not a calendar's address. Copy the one that begins with https:// first")?;
        if self.feeds.iter().any(|feed| feed.secret.value == address) {
            return Err("This calendar is here already".into());
        }
        if self.feeds.len() >= MOST_CALENDARS {
            return Err(format!("{MOST_CALENDARS} calendars at most"));
        }
        Ok(address)
    }

    fn add(&mut self, address: String, calendar: Calendar) {
        // Pressed twice, it comes twice.
        if self.feeds.iter().any(|feed| feed.secret.value == address) {
            return;
        }
        let host = http::split_url(&address).map_or("Calendar", |(host, _)| host);
        let label = calendar.name.clone().unwrap_or_else(|| host.to_owned());
        let taken = |number: &usize| {
            let name = secret_name(*number);
            self.feeds.iter().any(|feed| feed.secret.name == name)
        };
        let Some(number) = (1..=MOST_CALENDARS).find(|number| !taken(number)) else {
            return;
        };
        let secret = Secret {
            name: secret_name(number),
            label: label.clone(),
            value: address,
        };
        if let Err(error) = secrets::save(&secret) {
            return self.tell(Done::Added(Err(error.to_string())));
        }
        let feed = Feed {
            secret,
            calendar: Some(calendar),
            fetched: Some(Instant::now()),
            asked: false,
            problem: None,
        };
        // In the order the next start reads them.
        let at = self
            .feeds
            .partition_point(|other| other.secret.name < feed.secret.name);
        self.feeds.insert(at, feed);
        self.tell_calendars();
        self.tell_events();
        self.tell(Done::Added(Ok(label)));
    }

    fn remove(&mut self, id: &str) {
        if let Err(error) = secrets::delete(id) {
            return self.tell(Done::Problem(error.to_string()));
        }
        self.feeds.retain(|feed| feed.secret.name != id);
        self.tell_calendars();
        self.tell_events();
    }
}

fn secret_name(number: usize) -> String {
    format!("{}{number}", product::CALENDARS)
}

/// `webcal` is how some sites write the address of a calendar.
fn as_https(text: &str) -> Option<String> {
    let text = text.trim();
    let address = match text.split_once("://") {
        Some((scheme, rest))
            if ["https", "webcal"]
                .iter()
                .any(|s| scheme.eq_ignore_ascii_case(s)) =>
        {
            format!("https://{rest}")
        }
        _ => return None,
    };
    (address.len() <= secrets::MOST && http::split_url(&address).is_some()).then_some(address)
}

/// The clock here, as Windows keeps it.
struct ThisPc;

impl Here for ThisPc {
    fn moment(&self, at: Civil) -> i64 {
        clock::moment_of(at.as_utc()).unwrap_or(at.as_utc())
    }

    fn clock(&self, moment: i64) -> Civil {
        Civil::from_utc(clock::local_of(moment).unwrap_or(moment))
    }
}

pub(super) fn today() -> Date {
    let (year, month, day) = clock::today();
    Date::new(year, month, day).unwrap_or(Civil::from_utc(0).date)
}

fn get(url: &str, accept: &str, max_bytes: u64, closed: &AtomicBool) -> Result<Vec<u8>, Failure> {
    if closed.load(Ordering::Relaxed) {
        return Err(Failure::Cancelled);
    }
    let wanted = Request {
        url,
        agent: product::NAME,
        accept,
        max_bytes,
        timeout: TIMEOUT,
    };
    http::get(&wanted, closed, |_| ()).map_err(|error| match error {
        HttpError::Cancelled => Failure::Cancelled,
        HttpError::Io(_) => Failure::Said("no connection".into()),
        HttpError::Status(403 | 404 | 410) => Failure::Said("the address no longer works".into()),
        other => Failure::Said(other.to_string()),
    })
}

fn not_understood() -> Failure {
    Failure::Said("the answer was not understood".into())
}

/// Asks for the weather of `town` and waits for the answer.
fn fetch_forecast(town: &Town, fahrenheit: bool, closed: &AtomicBool) -> Result<Forecast, Failure> {
    let url = weather::forecast_url(town.latitude, town.longitude, fahrenheit);
    let answer = get(&url, "application/json", MOST_ANSWER, closed)?;
    weather::forecast(&answer).ok_or_else(not_understood)
}

/// The weather of `town` for others than the calendar, or why there is none.
pub(in crate::dock) fn ask_forecast(town: &Town, fahrenheit: bool) -> Result<Forecast, String> {
    fetch_forecast(town, fahrenheit, &AtomicBool::new(false)).map_err(|failure| match failure {
        Failure::Said(why) => why,
        Failure::Cancelled => "cancelled".into(),
    })
}

fn run(fetch: Fetch, closed: &AtomicBool) -> Fetched {
    let read = |address: &str| {
        let bytes = get(address, "text/calendar, */*", MOST_CALENDAR, closed)?;
        let since = today().plus(-KEPT_DAYS);
        calendar::parse(&String::from_utf8_lossy(&bytes), since)
            .ok_or_else(|| Failure::Said("no calendar at this address".into()))
    };
    match fetch {
        Fetch::Calendar { id, address } => {
            let result = read(&address);
            Fetched::Calendar(id, result)
        }
        Fetch::New(address) => {
            let result = read(&address);
            Fetched::New(address, result)
        }
        Fetch::Forecast(town) => {
            let result = fetch_forecast(&town, clock::region().fahrenheit, closed);
            Fetched::Forecast(town, result)
        }
        Fetch::Find(name) => {
            let url = weather::search_url(&name, &clock::region().language);
            Fetched::Find(
                get(&url, "application/json", MOST_ANSWER, closed)
                    .and_then(|answer| weather::places(&answer).ok_or_else(not_understood)),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_calendars_are_taken() {
        let google = "https://calendar.google.com/calendar/ical/a%40b/private-1/basic.ics";
        assert_eq!(as_https(&format!(" {google}\r\n")).as_deref(), Some(google));
        assert_eq!(
            as_https("webcal://p01-caldav.icloud.com/published/2/x").as_deref(),
            Some("https://p01-caldav.icloud.com/published/2/x")
        );
        for text in [
            "",
            "hello",
            "http://a.b/c.ics",
            "file:///C:/a.ics",
            "https://a b/c",
        ] {
            assert_eq!(as_https(text), None, "{text}");
        }
        assert_eq!(as_https(&format!("https://a.b/{}", "c".repeat(5000))), None);
    }

    #[test]
    fn nothing_is_fetched_once_the_panel_is_closed() {
        let closed = AtomicBool::new(true);
        let fetched = run(Fetch::Find("Berlin".into()), &closed);
        assert!(matches!(fetched, Fetched::Find(Err(Failure::Cancelled))));
    }

    #[test]
    #[ignore = "uses the network"]
    fn the_services_answer() {
        let open = AtomicBool::new(false);
        let Fetched::Find(Ok(places)) = run(Fetch::Find("Berlin".into()), &open) else {
            panic!("no towns");
        };
        let town = Town {
            name: places[0].name.clone(),
            latitude: places[0].latitude,
            longitude: places[0].longitude,
        };
        let Fetched::Forecast(_, Ok(forecast)) = run(Fetch::Forecast(town), &open) else {
            panic!("no forecast");
        };
        assert!(forecast.days.len() >= 5);
        let holidays = "https://calendar.google.com/calendar/ical/en.german%23holiday%40group.v.calendar.google.com/public/basic.ics";
        let Fetched::New(_, Ok(calendar)) = run(Fetch::New(holidays.into()), &open) else {
            panic!("no calendar");
        };
        let from = today();
        let found = calendar.occurrences(from, from.plus(200), &ThisPc);
        assert!(calendar.name.is_some() && found.iter().all(|day| day.all_day));
        assert!(!found.is_empty());
    }
}
