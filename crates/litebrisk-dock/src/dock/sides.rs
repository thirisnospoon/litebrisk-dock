//! Keeps a dock on every monitor besides the main one, and all of them alike (ADR 0018).

use std::collections::HashMap;
use std::rc::Rc;

use platform::apps::WindowId;
use platform::monitor::Monitor;
use platform::taskband::Marks;
use platform::window::{Options, Window};
use store::Log;

use super::app::{Common, Dock, News, Spot};
use crate::product;

pub(super) struct Sides {
    /// By the id of the monitor.
    docks: Vec<(String, Window<Dock>)>,
    log: Rc<Log>,
}

impl Sides {
    pub(super) fn new(log: Rc<Log>) -> Self {
        Self {
            docks: Vec::new(),
            log,
        }
    }

    /// Opens and closes docks as monitors come and go, tells each what happened in the others
    /// and makes their frames. Returns whether any drew.
    pub(super) fn run(&mut self, main: &Window<Dock>) -> bool {
        if let Some((monitors, common, marks)) = main
            .with(|dock, _| {
                let monitors = dock.take_side_monitors()?;
                Some((monitors, dock.common(), dock.marks().clone()))
            })
            .flatten()
        {
            self.keep(monitors, &common, &marks);
        }
        self.pass_on(main);
        let mut drew = false;
        for (_, dock) in &self.docks {
            drew |= dock.with(Dock::frame).unwrap_or(false);
        }
        drew
    }

    fn keep(&mut self, monitors: Vec<Monitor>, common: &Common, marks: &HashMap<WindowId, Marks>) {
        self.docks
            .retain(|(id, _)| monitors.iter().any(|monitor| monitor.id == *id));
        for monitor in monitors {
            if self.docks.iter().any(|(id, _)| *id == monitor.id) {
                continue;
            }
            let options = Options {
                class: product::SIDE_CLASS,
                title: product::TITLE,
                topmost: true,
                tool: true,
                no_activate: true,
                composited: true,
                click_through: false,
            };
            let id = monitor.id.clone();
            let (common, log) = (common.clone(), Rc::clone(&self.log));
            match Window::create(options, |window| {
                Dock::beside_main(window, monitor, common, log)
            }) {
                Ok(dock) => {
                    dock.with(|dock, window| {
                        dock.start_beside_main(window);
                        dock.adopt_marks(window, marks.clone());
                    });
                    self.docks.push((id, dock));
                }
                Err(error) => self.log.error(format_args!("{error}")),
            }
        }
    }

    fn pass_on(&self, main: &Window<Dock>) {
        let all = || std::iter::once(main).chain(self.docks.iter().map(|(_, dock)| dock));
        for (from, dock) in all().enumerate() {
            let News {
                common,
                marks,
                exit,
            } = dock.with(|dock, _| dock.take_news()).unwrap_or_default();
            if exit {
                main.with(|dock, _| dock.exit());
                return;
            }
            for (_, other) in all().enumerate().filter(|(to, _)| *to != from) {
                other.with(|dock, window| {
                    if let Some(common) = &common {
                        dock.adopt(window, common.clone());
                    }
                    if let Some(marks) = &marks {
                        dock.adopt_marks(window, marks.clone());
                    }
                });
            }
        }
    }

    pub(super) fn docks(&self) -> impl Iterator<Item = &Window<Dock>> {
        self.docks.iter().map(|(_, dock)| dock)
    }

    /// Where the launchpad's item was clicked, if it was.
    pub(super) fn take_launchpad_click(&self) -> Option<Spot> {
        self.docks
            .iter()
            .find_map(|(_, dock)| dock.with(|dock, _| dock.take_launchpad_click()).flatten())
    }

    pub(super) fn note_launchpad(&self, open: bool) {
        for (_, dock) in &self.docks {
            dock.with(|dock, window| dock.note_launchpad(window, open));
        }
    }
}
