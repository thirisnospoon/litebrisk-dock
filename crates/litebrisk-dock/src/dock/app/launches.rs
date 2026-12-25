//! Programs that start grow out of their icons (ADR 0026).

use std::time::Duration;

use domain::apps::AppKey;
use platform::RectPx;
use platform::apps;
use platform::minimizing;
use platform::opening::{self, Concealed, Moment, ShowWatch};
use platform::window::WindowRef;

use super::drops::APPS_FOLDER;
use super::{Dock, Kind};

pub(super) const LAUNCH_TIMER: usize = 15;
/// How long the first window of a program is waited for.
const PATIENCE: Duration = Duration::from_secs(15);

/// A program that was started from the dock and has no window yet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launch {
    name: String,
    /// Unknown for a program that is not in the dock.
    key: AppKey,
    at: Moment,
}

#[derive(Debug, Default)]
pub(super) struct Launches {
    waiting: Vec<Launch>,
    /// Alive while there are any.
    watch: Option<ShowWatch>,
    /// Hidden windows with the icon each comes out of.
    opened: Vec<(Concealed, RectPx)>,
}

impl Dock {
    /// Before a program is started: has its first window grow out of its icon, unless it runs
    /// already.
    pub(super) fn expect_window(&mut self, window: WindowRef, name: &str) {
        let item = self.items.iter().find(|item| item.name == name);
        let runs = item.is_some_and(|item| item.running() || !item.elsewhere.is_empty());
        if runs
            || (item.is_none() && !name.starts_with(APPS_FOLDER))
            || self.minimize_style().is_none()
            || !minimizing::is_motion_wanted()
        {
            return;
        }
        let launch = Launch {
            name: name.to_owned(),
            key: item.map(|item| item.key.clone()).unwrap_or_default(),
            at: Moment::now(),
        };
        if self.launches.watch.is_none() {
            self.launches.watch = ShowWatch::new(window)
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
        self.launches.waiting.retain(|other| other.name != name);
        self.launches.waiting.push(launch);
        window.set_timer(LAUNCH_TIMER, PATIENCE);
    }

    /// Hides the first window of each program waited for, until its picture has grown.
    pub(super) fn window_shown(&mut self, window: WindowRef) {
        let Some(watch) = &self.launches.watch else {
            return;
        };
        for shown in watch.take() {
            let Some((app, started)) = apps::owner(shown) else {
                continue;
            };
            let key = AppKey::new(app.app_id.as_deref(), app.exe.as_deref());
            let Some(at) = whose(&self.launches.waiting, &key, started) else {
                continue;
            };
            let icon = self.launch_place(&self.launches.waiting[at].name);
            // A splash screen or the inner window of a Store app comes first; the program's own
            // window is still to come.
            if let Some(icon) = icon
                && let Some(concealed) = Concealed::new(shown)
            {
                self.launches.waiting.remove(at);
                self.launches.opened.push((concealed, icon));
            }
        }
        if self.launches.waiting.is_empty() {
            self.stop_expecting(window);
        }
    }

    pub(super) fn stop_expecting(&mut self, window: WindowRef) {
        window.kill_timer(LAUNCH_TIMER);
        self.launches.waiting.clear();
        self.launches.watch = None;
    }

    /// Where the icon of a program is, or the launchpad's for one that is not in the dock.
    fn launch_place(&self, name: &str) -> Option<RectPx> {
        let mut items = self.items.iter();
        let index = items.position(|item| item.name == name).or_else(|| {
            self.items
                .iter()
                .position(|item| item.kind == Kind::Launchpad)
        })?;
        self.item_place(index)
    }

    pub(crate) fn take_opened(&mut self) -> Vec<(Concealed, RectPx)> {
        std::mem::take(&mut self.launches.opened)
    }

    /// Before anything is hidden: a dock that crashed may have left a window hidden.
    pub(super) fn give_windows_back(&self) {
        let count = opening::give_back();
        if count > 0 {
            self.log
                .info(format_args!("{count} hidden windows were given back"));
        }
    }
}

/// Which of the programs waited for a window belongs to: the one it names, else the first if
/// its process is new, as with a program that starts another one.
fn whose(waiting: &[Launch], key: &AppKey, started: Option<Moment>) -> Option<usize> {
    let by_name = waiting.iter().position(|launch| launch.key.same_app(key));
    by_name.or_else(|| {
        let started = started?;
        waiting.iter().position(|launch| launch.at <= started)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_belongs_to_the_program_it_names_or_to_a_new_process() {
        let before = Moment::now();
        let launch = |exe: &str| Launch {
            name: exe.to_owned(),
            key: AppKey::new(None, Some(exe)),
            at: Moment::now(),
        };
        let waiting = [launch("a.exe"), launch("b.exe")];
        let key = |exe| AppKey::new(None, Some(exe));
        assert_eq!(whose(&waiting, &key("b.exe"), None), Some(1));
        assert_eq!(whose(&waiting, &key("c.exe"), Some(Moment::now())), Some(0));
        assert_eq!(whose(&waiting, &key("c.exe"), None), None);
        if before < waiting[0].at {
            assert_eq!(whose(&waiting, &key("c.exe"), Some(before)), None);
        }
    }
}
