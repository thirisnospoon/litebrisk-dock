//! The card that shows a Bluetooth device has connected or left (ADR 0025). Its window exists only
//! while it is open.

mod look_up;
mod picture;
mod view;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use domain::arrival::Way;
use domain::devices::{Charges, Kind};
use platform::bluetooth::{BluetoothNotice, Device};
use platform::monitor::Monitor;
use platform::window::{Options, Waker, Window};
use store::Log;

use crate::product;
use look_up::{look_for, wait_gone};
use view::View;

/// A device that was gone for less only lost its connection for a moment.
const BLINK: Duration = Duration::from_millis(1200);
/// A mouse or a keyboard that was gone for less only slept.
const NAP: Duration = Duration::from_secs(30 * 60);
/// How many devices are looked up at once, and how many cards wait for the one that shows.
const MOST_AT_ONCE: usize = 4;
/// How many devices are kept in mind.
const MOST_KEPT: usize = 64;

/// What the thread that looks a device up found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum News {
    Arrived(u64, Device),
    Left(u64, Device),
    Battery(u64, u8),
    Charges(u64, Charges),
    /// It has nothing more to say.
    Done(u64, Way),
}

/// A card to show.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Card {
    address: u64,
    way: Way,
    device: Device,
}

pub(super) struct Arrivals {
    window: Option<Window<View>>,
    news: (Sender<News>, Receiver<News>),
    /// The devices being looked up.
    busy: Vec<(u64, Way)>,
    waiting: VecDeque<Card>,
    /// Those that began to connect. A failed attempt ends like a connection does.
    trying: HashSet<u64>,
    /// Those that left, and when.
    gone: HashMap<u64, Instant>,
    log: Rc<Log>,
}

impl Arrivals {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            window: None,
            news: channel(),
            busy: Vec::new(),
            waiting: VecDeque::new(),
            trying: HashSet::new(),
            gone: HashMap::new(),
            log,
        }
    }

    /// Looks devices that connected up; `waker` is that of the window whose loop calls
    /// [`Arrivals::frame`].
    pub(super) fn hear(&mut self, notices: Vec<BluetoothNotice>, waker: &Waker) {
        for notice in notices {
            let (address, way) = match notice {
                BluetoothNotice::Connected(address) => (address, Way::Arrives),
                BluetoothNotice::Disconnected(address) => (address, Way::Leaves),
                BluetoothNotice::AdapterCame | BluetoothNotice::AdapterLeaves => continue,
            };
            match way {
                Way::Arrives => {
                    if self.trying.len() < MOST_KEPT {
                        self.trying.insert(address);
                    }
                }
                Way::Leaves => {
                    if !self.left(address) {
                        continue;
                    }
                }
            }
            if self.busy.contains(&(address, way)) || self.busy.len() >= MOST_AT_ONCE {
                continue;
            }
            let look_up = match way {
                Way::Arrives => look_for,
                Way::Leaves => wait_gone,
            };
            match look_up(address, self.news.0.clone(), waker.clone()) {
                Ok(()) => self.busy.push((address, way)),
                Err(error) => self.log.warn(format_args!("bluetooth: {error}")),
            }
        }
    }

    /// Notes that a connection ended. Returns false if there was none, only an attempt.
    fn left(&mut self, address: u64) -> bool {
        if self.trying.remove(&address) {
            return false;
        }
        // Its next connection is a new one, whatever is still being found out.
        self.busy.retain(|&one| one != (address, Way::Arrives));
        if self.gone.len() < MOST_KEPT || self.gone.contains_key(&address) {
            self.gone.insert(address, Instant::now());
        }
        true
    }

    /// Shows what was found on `monitor`, or nothing while that is `None`, and makes one frame if
    /// anything changed. Returns whether it drew.
    pub(super) fn frame(&mut self, monitor: Option<Monitor>) -> bool {
        while let Ok(news) = self.news.1.try_recv() {
            self.note(news, monitor.is_some());
        }
        if self.window.is_none()
            && let Some(monitor) = monitor
            && let Some(card) = self.waiting.pop_front()
        {
            self.open(&card, monitor);
        }
        let state = self
            .window
            .as_ref()
            .and_then(|window| window.with(|view, _| (view.frame(), view.is_closed())));
        let Some((drew, closed)) = state else {
            return false;
        };
        if closed {
            self.window = None;
            platform::memory::give_back_freed();
            // The next one may be waiting.
            return !self.waiting.is_empty();
        }
        drew
    }

    fn note(&mut self, news: News, shows: bool) {
        let (address, change) = match news {
            News::Arrived(address, device) => {
                self.trying.remove(&address);
                let away = self.gone.remove(&address).map(|left| left.elapsed());
                if shows && is_news(device.kind, away) {
                    self.queue(address, Way::Arrives, device);
                }
                return;
            }
            News::Left(address, device) => {
                if shows && !device.kind.sleeps_often() {
                    self.queue(address, Way::Leaves, device);
                }
                return;
            }
            News::Done(address, way) => {
                self.busy.retain(|&one| one != (address, way));
                return;
            }
            News::Battery(address, percent) => (address, Change::Battery(percent)),
            News::Charges(address, charges) => (address, Change::Charges(charges)),
        };
        if let Change::Battery(percent) = change
            && let Some(card) = self.waiting.iter_mut().find(|card| card.address == address)
        {
            card.device.battery = Some(percent);
        }
        if let Some(window) = &self.window {
            window.with(|view, window| view.change(window, address, change));
        }
    }

    /// Has a card shown after the one there is now. One about the same device is out of date.
    fn queue(&mut self, address: u64, way: Way, device: Device) {
        self.waiting.retain(|card| card.address != address);
        if let Some(window) = &self.window {
            window.with(|view, window| {
                if view.is_for(address) {
                    view.close(window);
                }
            });
        }
        if self.waiting.len() < MOST_AT_ONCE {
            self.waiting.push_back(Card {
                address,
                way,
                device,
            });
        }
    }

    fn open(&mut self, card: &Card, monitor: Monitor) {
        let options = Options {
            class: product::ARRIVAL_CLASS,
            title: product::TITLE,
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        let log = Rc::clone(&self.log);
        match Window::create(options, |window| View::new(window, card, monitor, log)) {
            Ok(window) => {
                window.with(View::start);
                self.window = Some(window);
            }
            Err(error) => self.log.warn(format_args!("bluetooth: {error}")),
        }
    }
}

/// Something about the device on the card that became known later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Battery(u8),
    Charges(Charges),
}

/// Whether a device that connected is worth a card, `away` since it left, if it was seen leaving.
fn is_news(kind: Kind, away: Option<Duration>) -> bool {
    let least = if kind.sleeps_often() { NAP } else { BLINK };
    away.is_none_or(|away| away >= least)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows both cards and writes what the screen shows to the folder in `SHOTS`.
    #[test]
    #[ignore = "opens a window for some seconds"]
    fn show_the_cards() {
        use platform::event_loop;
        use platform::{RectPx, screen};
        let folder = std::path::PathBuf::from(std::env::var_os("SHOTS").unwrap());
        let log = Rc::new(Log::open(&folder.join("card.log"), "test"));
        let mut arrivals = Arrivals::new(log);
        let monitor = Monitor::primary().unwrap();
        let middle = monitor.bounds;
        let (x, y) = (
            i32::midpoint(middle.left, middle.right),
            i32::midpoint(middle.top, middle.bottom),
        );
        let half = (160.0 * monitor.scale()) as i32;
        let tall = (184.0 * monitor.scale()) as i32;
        let place = RectPx {
            left: x - half,
            top: y - tall,
            right: x + half,
            bottom: y + tall,
        };
        let device = |name: &str, kind, product, battery| Device {
            name: name.into(),
            kind,
            product,
            connected: true,
            battery,
        };
        let cards = [
            device("AirPods", Kind::Headphones, Some((76, 0x200F)), None),
            device("AirPods Pro", Kind::Headphones, Some((76, 0x2014)), None),
            device("Wireless Mouse", Kind::Mouse, None, Some(85)),
            device("AirPods", Kind::Headphones, Some((76, 0x200F)), None),
            device("Speaker", Kind::Speaker, None, None),
        ];
        for (number, card) in cards.into_iter().enumerate() {
            let address = number as u64;
            let news = if number < 3 {
                News::Arrived(address, card)
            } else {
                News::Left(address, card)
            };
            arrivals.note(news, true);
            let began = Instant::now();
            let mut shots = Vec::new();
            let mut charged = false;
            loop {
                event_loop::pump();
                arrivals.frame(Some(monitor.clone()));
                if arrivals.window.is_none() {
                    break;
                }
                let at = began.elapsed().as_millis();
                if at / 80 >= shots.len() as u128 && at < 3900 {
                    shots.push((at, screen::copy(place).unwrap()));
                }
                if number < 2 && at > 2900 && !charged {
                    charged = true;
                    let charges = Charges {
                        left: Some(90),
                        right: Some(80),
                        case: Some(20),
                    };
                    arrivals.note(News::Charges(address, charges), true);
                }
                event_loop::wait_for_frame(Duration::from_millis(100));
            }
            for (at, shot) in shots {
                let name = format!("card-{number}-{at:04}-{}x{}.raw", shot.width, shot.height);
                std::fs::write(folder.join(name), &shot.data).unwrap();
            }
        }
    }

    #[test]
    fn a_failed_attempt_is_not_a_device_that_left() {
        const ADDRESS: u64 = 1;
        let folder = std::env::temp_dir().join(format!("arrivals-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut arrivals = Arrivals::new(Rc::new(Log::open(&folder.join("log"), "test")));
        arrivals.trying.insert(ADDRESS);
        assert!(!arrivals.left(ADDRESS));
        assert!(arrivals.gone.is_empty());
        assert!(arrivals.left(ADDRESS));
        assert!(arrivals.gone.contains_key(&ADDRESS));
        drop(arrivals);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_nap_or_a_lost_connection_is_no_news() {
        let after = |kind, seconds| is_news(kind, Some(Duration::from_secs(seconds)));
        assert!(is_news(Kind::Mouse, None));
        assert!(!after(Kind::Mouse, 600) && after(Kind::Mouse, 3600));
        assert!(!after(Kind::Headphones, 1) && after(Kind::Headphones, 5));
    }
}
