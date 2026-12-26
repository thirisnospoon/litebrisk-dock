//! New notifications as cards of the dock's, over Windows' own banner, which is there but not
//! seen (ADR 0031). A click goes through the card to the banner; only the cross is the card's own.

mod view;

use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use platform::banners::BannerWatch;
use platform::input;
use platform::monitor::Monitor;
use platform::notices::{self, Notice};
use platform::shell::{self, Apartment, Pixels};
use platform::signal::Signal;
use platform::window::{self, Options, Waker, Window};
use store::Log;

use super::app::APPS_FOLDER;
use crate::product;
use view::View;

/// An older notification is not the one the banner is about, in seconds.
const NEW: u64 = 10;
/// A higher banner has buttons, a picture or a field to answer in, which the card does not show;
/// in pixels at 100 % scale.
const PLAIN_HEIGHT: f32 = 190.0;
const ICON: u32 = 40;

/// What a card shows.
struct Card {
    notice: Notice,
    icon: Option<Pixels>,
}

pub(super) struct Banners {
    watch: Option<BannerWatch>,
    /// The watch could not be set: not tried again until the setting is turned on anew.
    failed: bool,
    signal: Option<Signal>,
    window: Option<Window<View>>,
    news: (Sender<Option<Card>>, Receiver<Option<Card>>),
    /// A thread is reading what the banner is about.
    asked: bool,
    /// The banner itself is shown until it goes.
    given_way: bool,
    /// The notification on the card.
    shown: u32,
    log: Rc<Log>,
}

impl Banners {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            watch: None,
            failed: false,
            signal: None,
            window: None,
            news: channel(),
            asked: false,
            given_way: false,
            shown: 0,
            log,
        }
    }

    /// Follows the banner while `wanted` and makes one frame of the card if anything changed.
    /// Returns whether it drew. `waker` is that of the window whose loop calls this.
    pub(super) fn frame(&mut self, wanted: bool, waker: &Waker) -> bool {
        self.follow(wanted, waker);
        if self.signal.as_ref().is_some_and(Signal::take) {
            self.banner_changed(waker);
        }
        while let Ok(card) = self.news.1.try_recv() {
            self.asked = false;
            self.receive(card);
        }
        let Some((drew, looks, dismissed, closed)) = self.window.as_ref().and_then(|window| {
            window.with(|view, window| {
                let looks = view.take_look();
                let dismissed = view.take_dismissed();
                (view.frame(window), looks, dismissed, view.is_closed())
            })
        }) else {
            return false;
        };
        if closed {
            self.window = None;
            platform::memory::give_back_freed();
            return false;
        }
        if dismissed {
            self.dismiss();
        } else if looks {
            self.look();
        }
        drew
    }

    fn follow(&mut self, wanted: bool, waker: &Waker) {
        if !wanted {
            self.watch = None;
            self.failed = false;
            self.close();
        } else if self.watch.is_none() && !self.failed {
            let signal = Signal::new(waker.clone());
            match BannerWatch::new(&signal) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => {
                    self.failed = true;
                    self.log.warn(format_args!("{error}"));
                }
            }
            self.signal = Some(signal);
        }
    }

    /// A banner came or went.
    fn banner_changed(&mut self, waker: &Waker) {
        let Some(watch) = &self.watch else {
            return;
        };
        if watch.place().is_none() {
            // The next one is hidden from the start.
            watch.set_seen(false);
            self.given_way = false;
            self.close();
            return;
        }
        if self.asked {
            return;
        }
        let (news, waker) = (self.news.0.clone(), waker.clone());
        let read = move || {
            // Fails only when the dock is ending.
            let _ = news.send(newest());
            waker.wake();
        };
        match thread::Builder::new().name("notice".into()).spawn(read) {
            Ok(_) => self.asked = true,
            Err(error) => {
                self.log.warn(format_args!("notification: {error}"));
                self.give_way();
            }
        }
    }

    /// Shows the card, or Windows' banner when there is more to it or it is not known.
    fn receive(&mut self, card: Option<Card>) {
        let Some(place) = self.watch.as_ref().and_then(BannerWatch::place) else {
            return;
        };
        let monitors = Monitor::all().unwrap_or_default();
        let on = monitors
            .into_iter()
            .find(|monitor| monitor.bounds.contains(place.center()));
        let (Some(card), Some(monitor)) = (card, on) else {
            return self.give_way();
        };
        if self.given_way || place.height() as f32 > PLAIN_HEIGHT * monitor.scale() {
            return self.give_way();
        }
        let options = Options {
            class: product::BANNER_CLASS,
            title: product::TITLE,
            topmost: true,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: true,
        };
        let log = Rc::clone(&self.log);
        let made = Window::create(options, |window| {
            View::new(window, &card, place, &monitor, log)
        });
        match made {
            Ok(window) => {
                window.with(View::start);
                self.window = Some(window);
                self.shown = card.notice.id;
            }
            Err(error) => {
                self.log.warn(format_args!("notification: {error}"));
                self.give_way();
            }
        }
    }

    /// Looks where the pointer is, and whether the banner has grown, while the card shows.
    fn look(&mut self) {
        let Some(place) = self.watch.as_ref().and_then(BannerWatch::place) else {
            return self.close();
        };
        let Some((pointed, scale)) = self.window.as_ref().and_then(|window| {
            window.with(|view, window| (view.point(window, window::pointer()), view.scale()))
        }) else {
            return;
        };
        // The right button may open a menu of the banner's, which would not be seen.
        let menu = pointed && input::right_button_held();
        if menu || place.height() as f32 > PLAIN_HEIGHT * scale {
            self.give_way();
        }
    }

    fn dismiss(&mut self) {
        let id = self.shown;
        // Waits for Windows, so not on this thread. The banner goes with the notification.
        let spawned = thread::Builder::new()
            .name("notice".into())
            .spawn(move || notices::dismiss(id));
        match spawned {
            Ok(_) => self.close(),
            Err(error) => {
                self.log.warn(format_args!("notification: {error}"));
                self.give_way();
            }
        }
    }

    fn give_way(&mut self) {
        self.given_way = true;
        if let Some(watch) = &self.watch {
            watch.set_seen(true);
        }
        self.close();
    }

    fn close(&mut self) {
        if let Some(window) = &self.window {
            window.with(View::close);
        }
    }
}

/// The notification that has just come.
fn newest() -> Option<Card> {
    let notice = notices::all().ok()??.into_iter().next()?;
    if notice.age > NEW || (notice.title.is_empty() && notice.body.is_empty()) {
        return None;
    }
    let icon = (!notice.app_id.is_empty())
        .then(|| {
            let _apartment = Apartment::enter().ok()?;
            shell::icon(&format!("{APPS_FOLDER}{}", notice.app_id), 2 * ICON).ok()
        })
        .flatten();
    Some(Card { notice, icon })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use platform::event_loop;
    use platform::screen;

    use super::*;

    /// Shows cards for the banners of eight seconds and writes what the screen shows of them to
    /// the folder in `SHOTS`.
    #[test]
    #[ignore = "hides the notifications of other programs for some seconds"]
    fn show_the_cards() {
        struct Idle;
        impl platform::window::Handler for Idle {
            fn event(&mut self, _: platform::window::WindowRef, _: platform::window::Event) {}
        }
        let folder = std::path::PathBuf::from(std::env::var_os("SHOTS").unwrap());
        let log = Rc::new(Log::open(&folder.join("card.log"), "test"));
        let options = Options {
            class: "LitebriskDockNoticeTest",
            title: "test",
            topmost: false,
            tool: true,
            no_activate: true,
            composited: false,
            click_through: false,
        };
        let window = Window::create(options, |_| Ok(Idle)).unwrap();
        let mut banners = Banners::new(log);
        let began = Instant::now();
        let mut shots: Vec<(u128, bool, Pixels)> = Vec::new();
        while began.elapsed() < Duration::from_secs(8) {
            event_loop::pump();
            banners.frame(true, &window.as_ref().waker());
            let at = began.elapsed().as_millis();
            let place = banners.watch.as_ref().and_then(BannerWatch::place);
            if let Some(place) = place.filter(|place| place.height() > 0)
                && at / 60 > shots.last().map_or(0, |(at, ..)| at / 60)
            {
                shots.push((at, banners.given_way, screen::copy(place).unwrap()));
            }
            event_loop::wait_for_frame(Duration::from_millis(20));
        }
        for (at, given_way, shot) in &shots {
            let name = format!(
                "notice-{at:05}-{given_way}-{}x{}.raw",
                shot.width, shot.height
            );
            std::fs::write(folder.join(name), &shot.data).unwrap();
        }
        assert!(!shots.is_empty(), "no banner came");
    }
}
