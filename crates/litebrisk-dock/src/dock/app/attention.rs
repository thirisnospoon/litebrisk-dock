//! Apps that want attention: their windows flash, as on the taskbar. The icon hops once and
//! its dot turns into a coloured bar until the user turns to the window.

use std::collections::HashSet;
use std::time::Duration;

use domain::hop;
use platform::RectPx;
use platform::apps::{self, WindowId};
use platform::window::WindowRef;

use super::{Dock, Item};
use crate::dock::style;

/// The most windows remembered; a flash is any program's to send.
const MAX_WINDOWS: usize = 256;

#[derive(Debug, Default)]
pub(super) struct Attention {
    /// The windows that flashed since the user was last in them.
    windows: HashSet<WindowId>,
    /// The items hopping now, by name, and for how long.
    hops: Vec<(String, Duration)>,
}

impl Attention {
    pub(super) fn wanted_by(&self, item: &Item) -> bool {
        item.windows.iter().any(|w| self.windows.contains(w))
    }

    pub(super) fn is_settled(&self) -> bool {
        self.hops.is_empty()
    }
}

impl Dock {
    pub(super) fn window_flashed(&mut self, window: WindowRef, flashed: WindowId) {
        if apps::foreground() == Some(flashed)
            || self.attention.windows.len() >= MAX_WINDOWS
            // Each blink says so again.
            || !self.attention.windows.insert(flashed)
        {
            return;
        }
        // One not listed yet shows its bar when it is.
        let item = self.items.iter().find(|i| i.windows.contains(&flashed));
        if let Some(name) = item.map(|item| item.name.clone()) {
            if !self.attention.hops.iter().any(|(n, _)| *n == name) {
                self.attention.hops.push((name, Duration::ZERO));
                self.apply_hit_region(window);
            }
            self.show_attention();
        }
    }

    /// Forgets the window the user is in now.
    pub(super) fn attend_foreground(&mut self) {
        if let Some(front) = apps::foreground()
            && self.attention.windows.remove(&front)
        {
            self.show_attention();
        }
    }

    /// Forgets windows that have closed, after a new listing.
    pub(super) fn prune_attention(&mut self) {
        let running = &self.running;
        self.attention
            .windows
            .retain(|w| running.iter().any(|r| r.window == *w));
        self.show_attention();
    }

    fn show_attention(&mut self) {
        let wanted: Vec<bool> = self
            .items
            .iter()
            .map(|item| self.attention.wanted_by(item))
            .collect();
        if let Some(scene) = &mut self.scene {
            match scene.set_attention(&wanted) {
                Ok(changed) => self.dirty |= changed,
                Err(error) => self.log.warn(format_args!("{error}")),
            }
        }
    }

    pub(super) fn step_hops(&mut self, window: WindowRef, dt: Duration) {
        if self.attention.hops.is_empty() {
            return;
        }
        for (_, elapsed) in &mut self.attention.hops {
            *elapsed += dt;
        }
        let before = self.attention.hops.len();
        self.attention
            .hops
            .retain(|(_, elapsed)| hop::height(*elapsed).is_some());
        if self.attention.hops.len() != before {
            self.apply_hit_region(window);
        }
    }

    /// How far each hopping item is above its place, in pixels.
    pub(super) fn lifts(&self) -> Vec<(usize, f32)> {
        self.attention
            .hops
            .iter()
            .filter_map(|(name, elapsed)| {
                let index = self.items.iter().position(|item| item.name == *name)?;
                Some((index, hop::height(*elapsed)? * self.hop_height()))
            })
            .collect()
    }

    fn hop_height(&self) -> f32 {
        style::HOP * self.geometry.metrics.icon * self.geometry.scale
    }

    /// The room the hopping icons need above the background, magnified ones too.
    pub(super) fn hop_regions(&self) -> Vec<RectPx> {
        let geometry = &self.geometry;
        let half = geometry.metrics.max_icon() * geometry.scale;
        let top = (geometry.row_top - self.hop_height()).max(0.0) as i32;
        self.lifts()
            .into_iter()
            .filter_map(|(index, _)| self.layout.slots.get(index))
            .map(|slot| {
                let center = geometry.to_client(slot.center);
                RectPx {
                    left: (center - half) as i32,
                    top,
                    right: (center + half) as i32,
                    bottom: geometry.background_top as i32,
                }
            })
            .collect()
    }
}
