//! Finds out what connected or left, on a thread that lives until it knows.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use domain::arrival::Way;
use domain::devices::{APPLE, Charges, Kind, airpods_charges};
use platform::bluetooth::{self, Device};
use platform::window::Waker;

use super::{BLINK, News};

/// A device paired just now is not known to Windows at once.
const TRIES: u32 = 24;
const BETWEEN: Duration = Duration::from_millis(250);
/// How often a battery that was not known, or was as it had been, is looked at again.
const LOOKS: u32 = 4;
const BETWEEN_LOOKS: Duration = Duration::from_millis(900);
/// How long AirPods are listened to. Not every message arrives.
const LISTEN: Duration = Duration::from_secs(8);
/// Weaker ones are in another room, or somebody else's.
const NEAR: i16 = -72;

/// Finds the device that connected, and then what becomes known about it.
pub(super) fn look_for(address: u64, news: Sender<News>, waker: Waker) -> std::io::Result<()> {
    run(news, waker, move |tell| {
        if let Some(device) = find(address, true) {
            tell(News::Arrived(address, device.clone()));
            follow(address, &device, tell);
        }
        tell(News::Done(address, Way::Arrives));
    })
}

/// Says that the device left once it has not come back for a moment.
pub(super) fn wait_gone(address: u64, news: Sender<News>, waker: Waker) -> std::io::Result<()> {
    run(news, waker, move |tell| {
        thread::sleep(BLINK);
        if let Some(device) = find(address, false) {
            tell(News::Left(address, device));
        }
        tell(News::Done(address, Way::Leaves));
    })
}

fn run(
    news: Sender<News>,
    waker: Waker,
    work: impl FnOnce(&dyn Fn(News)) + Send + 'static,
) -> std::io::Result<()> {
    let run = move || {
        work(&|one| {
            // Fails only when the dock is ending.
            let _ = news.send(one);
            waker.wake();
        });
    };
    thread::Builder::new()
        .name("bluetooth".into())
        .spawn(run)
        .map(drop)
}

/// The device once Windows says it is connected, or is not: an attempt that fails is heard of too, and so are
/// devices that are not the user's.
fn find(address: u64, connected: bool) -> Option<Device> {
    for _ in 0..TRIES {
        if let Some(device) =
            bluetooth::device(address).filter(|device| device.connected == connected)
        {
            return Some(device);
        }
        thread::sleep(BETWEEN);
    }
    None
}

fn follow(address: u64, device: &Device, tell: &dyn Fn(News)) {
    if let Some((APPLE, product)) = device.product
        && device.kind == Kind::Headphones
    {
        let mut nearest = (NEAR, Charges::default());
        // Without an answer the card just has no charge.
        let _ = bluetooth::hear_apple(LISTEN, |data, strength| {
            if let Some((model, charges)) = airpods_charges(data)
                && model == product
                && charges.is_known()
                && strength >= nearest.0
            {
                if charges != nearest.1 {
                    tell(News::Charges(address, charges));
                }
                nearest = (strength, charges);
            }
            true
        });
        return;
    }
    let mut known = device.battery;
    for _ in 0..LOOKS {
        thread::sleep(BETWEEN_LOOKS);
        let now = bluetooth::device(address).and_then(|device| device.battery);
        if let Some(percent) = now
            && now != known
        {
            known = now;
            tell(News::Battery(address, percent));
        }
    }
}
