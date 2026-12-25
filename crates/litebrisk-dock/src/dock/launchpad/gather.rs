//! Fills the cache on disk before the launchpad is first opened, so that opening has its
//! icons too. Runs once after an installation: with a cache there is nothing to do.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use domain::launchpad::{MAX_APPS, Order};
use platform::process;
use platform::shell::{self, Apartment};
use store::cache::Cache;
use store::{Loaded, launchpad as file};

use super::library::{IconSizes, Known, Library};
use super::loader;
use super::worker::sorted;

/// An icon handler that hangs does not keep the helper alive for longer.
const LONGEST: Duration = Duration::from_secs(60);

/// Starts gathering for a screen at `scale` and gives the cache to `save`, which runs on
/// another thread. Everything it does is at the lowest priority.
pub(in crate::dock) fn gather(
    cache: PathBuf,
    order: Option<PathBuf>,
    scale: f32,
    save: impl FnOnce(Cache, PathBuf) + Send + 'static,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name("gather".into())
        .spawn(move || {
            process::lower_this_thread();
            if Cache::exists(&cache) {
                return;
            }
            if let Some(found) = find(order.as_deref(), IconSizes::at(scale)) {
                save(found, cache);
            }
        })?;
    Ok(())
}

/// `None` when the shell does not list the programs; opening the launchpad then says why.
fn find(order: Option<&Path>, sizes: IconSizes) -> Option<Cache> {
    let _apartment = Apartment::enter().ok()?;
    let mut library = Library::default();
    // Which icons the folders show depends on the order. It is only read here.
    let order = match order.map(file::load) {
        Some(Ok(Loaded::Present(order))) => order,
        _ => Order::default(),
    };
    library.set_order(order, false);
    library.set_programs(sorted(shell::programs(MAX_APPS).ok()?));

    let wanted = library.all_icons(sizes);
    let count = wanted.len();
    let (out, answers) = mpsc::channel();
    let answer = move |answer| {
        let _ = out.send(answer);
    };
    // The launchpad asks again when it opens, and says why there are none.
    let requests = loader::start(true, answer, |_| {}).ok()?;
    for key in wanted {
        requests.send(key).ok()?;
    }
    // What does not come in time, or has no icon, is asked for when it is shown.
    let deadline = Instant::now() + LONGEST;
    for _ in 0..count {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((key, icon)) = answers.recv_timeout(left) else {
            break;
        };
        if let Some(pixels) = icon {
            let at = SystemTime::now();
            library.icons.insert(key, Known { pixels, at });
        }
    }
    Some(library.to_cache())
}
