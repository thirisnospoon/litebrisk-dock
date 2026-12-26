//! The wheel over an app's icon turns the volume of that app.

use platform::sound::Volume;
use platform::window::WindowRef;

use super::{Dock, Kind};
use crate::dock::worker::Job;

/// What one notch of the wheel changes, as a part of the app's range.
const STEP: f32 = 0.05;
const NOTCH: f32 = 120.0;

#[derive(Debug, Default)]
pub(super) struct AppVolume {
    /// A change is on its way; what the wheel turned since waits here, in notches.
    turning: bool,
    turned: f32,
    /// The item turned, by its name, and its volume; `None` when it has no sound now.
    known: Option<(String, Option<Volume>)>,
}

impl Dock {
    /// The wheel turned over an item, by so many notches, up being positive.
    pub(super) fn turn_app_volume(&mut self, window: WindowRef, turn: i32) {
        let item = self.tip.over.and_then(|index| self.items.get(index));
        let item = item.filter(|item| {
            matches!(item.kind, Kind::Pin(_) | Kind::Running)
                && (item.running() || !item.elsewhere.is_empty())
        });
        let Some((name, exe)) = item.and_then(|item| Some((item.name.clone(), item.key.exe()?)))
        else {
            return;
        };
        let exe = exe.to_owned();
        self.app_volume.turned -= turn as f32 / NOTCH;
        if self.app_volume.turning {
            return;
        }
        if let (Some((sound, _)), Some(worker)) = (&self.notifications.status.signals, &self.worker)
        {
            self.app_volume.turning = true;
            worker.submit(Job::TurnApp {
                signal: sound.clone(),
                name,
                exe,
                by: std::mem::take(&mut self.app_volume.turned) * STEP,
            });
            // The label says what the volume is now; the pictures would take its place.
            self.close_previews(window);
            self.update_tip(window);
        }
    }

    pub(super) fn app_volume_answered(
        &mut self,
        window: WindowRef,
        name: String,
        result: platform::Result<Option<Volume>>,
    ) {
        self.app_volume.turning = false;
        match result {
            Ok(volume) => {
                self.app_volume.known = Some((name, volume));
                self.forget_app_volume();
                self.refresh_tip(window);
            }
            Err(error) => self.log.warn(format_args!("{error}")),
        }
        if self.app_volume.turned != 0.0 {
            self.turn_app_volume(window, 0);
        }
    }

    /// Once the pointer is on another item its label is only the name again.
    pub(super) fn forget_app_volume(&mut self) {
        let over = self.tip.over.and_then(|index| self.items.get(index));
        let over = over.map(|item| item.name.as_str());
        if self
            .app_volume
            .known
            .as_ref()
            .is_some_and(|(name, _)| Some(name.as_str()) != over)
        {
            self.app_volume.known = None;
        }
        if over.is_none() {
            self.app_volume.turned = 0.0;
        }
    }

    /// The line about the volume in an item's label.
    pub(super) fn app_volume_line(&self, item: &str) -> Option<String> {
        let (name, volume) = self.app_volume.known.as_ref()?;
        (name == item).then(|| describe(*volume))
    }
}

fn describe(volume: Option<Volume>) -> String {
    match volume {
        Some(volume) if volume.muted => "Volume off".into(),
        Some(volume) => format!("Volume {}%", volume.percent),
        None => "No sound from it now".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_says_what_the_volume_is() {
        let volume = |percent, muted| Some(Volume { percent, muted });
        assert_eq!(describe(volume(40, false)), "Volume 40%");
        assert_eq!(describe(volume(40, true)), "Volume off");
        assert_eq!(describe(None), "No sound from it now");
    }
}
