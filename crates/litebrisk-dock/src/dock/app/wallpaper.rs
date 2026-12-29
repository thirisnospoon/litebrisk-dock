//! The living wallpaper's settings and its thread (ADR 0033).

use std::borrow::Cow;

use platform::window::WindowRef;
use store::settings::Landscape;
use store::{DataDir, Log};

use super::Dock;
use crate::dock::options::{WALLPAPER_FAILED, WALLPAPER_SLIDESHOW};
use crate::dock::wallpaper::{Keeper, News, Wanted};
use crate::wallpaper::WallpaperOwner;

pub(super) struct LivingWallpaper {
    /// `None` without a data folder, and once the dock leaves.
    owner: Option<WallpaperOwner>,
    /// Started with its first use.
    keeper: Option<Keeper>,
    stage: Stage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Quiet,
    /// This many percent of the first picture.
    Preparing(u32),
    Failed,
    /// It did not turn on: Windows changes the wallpaper by itself.
    Refused,
}

impl LivingWallpaper {
    pub(super) fn new(data: Option<&DataDir>) -> Self {
        Self {
            owner: data.map(WallpaperOwner::new),
            keeper: None,
            stage: Stage::Quiet,
        }
    }

    /// What the setting's row says when that is not its name.
    pub(super) fn label(&self) -> Option<Cow<'static, str>> {
        match self.stage {
            Stage::Quiet => None,
            Stage::Preparing(percent) => Some(format!("Drawing the wallpaper: {percent}%").into()),
            Stage::Failed => Some(WALLPAPER_FAILED.into()),
            Stage::Refused => Some(WALLPAPER_SLIDESHOW.into()),
        }
    }

    /// To be called once a minute, and when the wallpaper may be seen again.
    pub(super) fn look(&self) {
        if let Some(keeper) = &self.keeper {
            keeper.look();
        }
    }

    /// Lets go of the wallpaper, and gives the user's own back when `restore` says so.
    pub(super) fn leave(&mut self, restore: bool, log: &Log) {
        self.keeper = None;
        if let Some(owner) = self.owner.take()
            && restore
        {
            owner.give_back(log);
        }
    }
}

impl Dock {
    /// After the start: goes on with the wallpaper, or gives back one that a crash left.
    pub(super) fn resume_wallpaper(&mut self, window: WindowRef) {
        let left = self
            .wallpaper
            .owner
            .as_ref()
            .is_some_and(WallpaperOwner::has_recorded);
        if self.settings.living_wallpaper || left {
            self.keep_wallpaper(window, false);
        }
    }

    /// Has the thread do what the settings say; the first picture is drawn `now`, or with the
    /// next minute.
    pub(super) fn keep_wallpaper(&mut self, window: WindowRef, now: bool) {
        if self.wallpaper.keeper.is_none() {
            let Some(owner) = self.wallpaper.owner.clone() else {
                return;
            };
            match Keeper::start(owner, window.waker()) {
                Ok(keeper) => self.wallpaper.keeper = Some(keeper),
                Err(error) => return self.log.error(format_args!("the wallpaper: {error}")),
            }
        }
        let wanted = self.settings.living_wallpaper.then(|| Wanted {
            landscape: self.settings.landscape,
            town: self.settings.weather.clone(),
            weather: self.settings.landscape_weather,
        });
        if let Some(keeper) = &self.wallpaper.keeper {
            keeper.want(wanted, now);
        }
    }

    pub(super) fn poll_wallpaper(&mut self) {
        while let Some(news) = self.wallpaper.keeper.as_ref().and_then(Keeper::news) {
            match news {
                News::Preparing(percent) => self.wallpaper.stage = Stage::Preparing(percent),
                News::Shown => self.wallpaper.stage = Stage::Quiet,
                News::Failed => self.wallpaper.stage = Stage::Failed,
                News::OtherChosen => {
                    self.log
                        .info(format_args!("another wallpaper was chosen; ours is off"));
                    self.wallpaper_went_off(Stage::Quiet);
                }
                News::ChangesByItself => self.wallpaper_went_off(Stage::Refused),
                News::Note(note) => {
                    self.log.info(format_args!("{note}"));
                    continue;
                }
                News::Problem(problem) => {
                    self.log.warn(format_args!("the wallpaper: {problem}"));
                    continue;
                }
            }
            self.show_panel();
        }
    }

    fn wallpaper_went_off(&mut self, stage: Stage) {
        self.wallpaper.stage = stage;
        self.settings.living_wallpaper = false;
        self.save_settings();
    }

    pub(super) fn toggle_wallpaper(&mut self, window: WindowRef) {
        self.settings.living_wallpaper = !self.settings.living_wallpaper;
        self.wallpaper_chosen(window);
    }

    pub(super) fn choose_landscape(&mut self, window: WindowRef, choice: usize) {
        if let Some(&landscape) = Landscape::ALL.get(choice)
            && self.settings.living_wallpaper
        {
            self.settings.landscape = landscape;
            self.wallpaper_chosen(window);
        }
    }

    pub(super) fn toggle_landscape_weather(&mut self, window: WindowRef) {
        if self.settings.living_wallpaper && self.settings.weather.is_some() {
            self.settings.landscape_weather = !self.settings.landscape_weather;
            self.wallpaper_chosen(window);
        }
    }

    /// Whether the wallpaper has the weather of the user's town.
    pub(super) fn shows_weather(&self) -> bool {
        self.settings.landscape_weather && self.settings.weather.is_some()
    }

    fn wallpaper_chosen(&mut self, window: WindowRef) {
        self.wallpaper.stage = Stage::Quiet;
        self.save_settings();
        self.keep_wallpaper(window, true);
        self.show_panel();
    }
}
