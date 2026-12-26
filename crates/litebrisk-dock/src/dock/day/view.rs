//! The panel's window.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use domain::clock::FrameClock;
use domain::spring::Spring;
use platform::compose::{Compositor, Layer, Paint, RectF, Transform};
use platform::text::{Font, Fonts, Text};
use platform::window::{Button, Event, Handler, WindowRef};
use platform::{PointPx, RectPx, apps, clipboard, clock};
use store::Log;
use store::settings::Town;

use super::agenda::{self, Done, Job, Listener};
use super::notices::Notices;
use super::page::{Model, Page, Piece, Side, Target, WIDTH};
use super::{Click, Wish};
use crate::dock::draw::{LARGE_FILL, draw_background, rounded};
use crate::dock::{style, unfold};

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;

const RADIUS: f32 = 12.0;
/// The longest name of a town typed.
const MOST_TYPED: usize = 60;
/// One notch of the wheel.
const NOTCH: i32 = 120;
pub(super) struct View {
    compositor: Compositor,
    fonts: Fonts,
    log: Rc<Log>,
    scale: f32,
    click: Click,
    model: Model,
    page: Page,
    /// The first day whose events were asked for.
    asked: calendar::Date,
    agenda: Sender<Job>,
    done: Receiver<Done>,
    closed: Arc<AtomicBool>,

    panel: Layer,
    highlight: Layer,
    content: Layer,
    /// The height of the page the background was drawn for.
    drawn: f32,

    /// The target under the pointer, or chosen with Tab.
    marked: Option<usize>,
    pressed: Option<Target>,
    wheel: i32,
    opening: Spring,
    left: Option<Instant>,
    wishes: Vec<Wish>,
    clock: FrameClock,
    /// The page has to be made anew.
    stale: bool,
    dirty: bool,
    lost: bool,
}

impl View {
    pub(super) fn new(
        window: WindowRef,
        click: Click,
        agenda: Sender<Job>,
        log: Rc<Log>,
    ) -> platform::Result<Self> {
        let compositor = Compositor::new(window)?;
        let layer = || compositor.create_layer();
        let today = agenda::today();
        let model = Model {
            region: clock::region(),
            today,
            month: today.first_of_month(),
            chosen: today,
            calendars: Vec::new(),
            events: Vec::new(),
            skipped: 0,
            town: click.town.clone(),
            forecast: None,
            settings: false,
            notices: None,
            typed: String::new(),
            found: Vec::new(),
            note: None,
        };
        let from = model.first_shown();
        let (sender, done) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        // The thread ends only with the process.
        let _ = agenda.send(Job::Open {
            listener: Listener {
                done: sender,
                waker: window.waker(),
                closed: Arc::clone(&closed),
            },
            town: click.town.clone(),
            from,
        });
        let view = Self {
            fonts: Fonts::new()?,
            log,
            scale: click.monitor.scale(),
            click,
            model,
            page: Page::default(),
            asked: from,
            agenda,
            done,
            closed,
            panel: layer()?,
            highlight: layer()?,
            content: layer()?,
            drawn: 0.0,
            marked: None,
            pressed: None,
            wheel: 0,
            opening: Spring::new(0.0, style::OPEN_SETTLE),
            left: None,
            wishes: Vec::new(),
            clock: FrameClock::default(),
            stale: true,
            dirty: true,
            lost: false,
            compositor,
        };
        view.compositor.root().add(&view.panel)?;
        view.panel.add(&view.highlight)?;
        view.panel.add(&view.content)?;
        Ok(view)
    }

    pub(super) fn start(&mut self, window: WindowRef) {
        self.opening.set_target(1.0);
        self.frame(window);
        self.clock.reset();
        window.set_visible(true);
        if !window.activate() {
            self.log
                .warn(format_args!("the calendar could not take the focus"));
        }
    }

    /// Starts closing. `refocus` gives the focus back to the window that had it. False when
    /// it was closing already.
    pub(super) fn leave(&mut self, refocus: bool) -> bool {
        if self.left.is_some() {
            return false;
        }
        self.left = Some(Instant::now());
        self.closed.store(true, Ordering::Relaxed);
        self.opening.retime(style::CLOSE_SETTLE);
        self.opening.set_target(0.0);
        self.dirty = true;
        if refocus
            && let Some(previous) = self.click.previous
            && apps::is_user_window(previous)
        {
            apps::activate(previous);
        }
        true
    }

    /// When it began to close.
    pub(super) fn left(&self) -> Option<Instant> {
        self.left
    }

    pub(super) fn is_closed(&self) -> bool {
        self.lost || (self.left.is_some() && self.opening.is_settled() && !self.dirty)
    }

    pub(super) fn take_wishes(&mut self) -> Vec<Wish> {
        std::mem::take(&mut self.wishes)
    }

    fn checked(&mut self, result: platform::Result<()>) {
        if let Err(error) = result {
            self.log.warn(format_args!("calendar: {error}"));
            self.lost |= error.is_device_lost() || self.compositor.is_lost();
        }
    }

    fn receive(&mut self) {
        while let Ok(done) = self.done.try_recv() {
            match done {
                Done::Calendars(calendars) => self.model.calendars = calendars,
                // Those of a month turned past do not matter any more.
                Done::Events { from, events } if from == self.model.first_shown() => {
                    self.model.events = events;
                }
                Done::Events { .. } => {}
                Done::Forecast(forecast) => self.model.forecast = forecast,
                Done::Added(Ok(name)) => {
                    self.model.note = Some((format!("{name} is added"), false))
                }
                Done::Added(Err(problem)) => self.model.note = Some((sentence(&problem), true)),
                Done::Found(Ok(found)) => {
                    self.model.note = found
                        .is_empty()
                        .then(|| ("No town of that name".to_owned(), true));
                    self.model.found = found;
                }
                Done::Found(Err(problem)) => self.model.note = Some((sentence(&problem), true)),
                Done::Notices(found) => {
                    if let Some(notices) = &mut self.model.notices {
                        notices.receive(found);
                    }
                }
                Done::Problem(problem) => self.log.warn(format_args!("calendar: {problem}")),
            }
            self.stale = true;
        }
    }

    pub(super) fn frame(&mut self, window: WindowRef) -> bool {
        self.receive();
        if self.stale && !self.lost {
            let made = self.make_page(window);
            self.checked(made);
        }
        if self.lost || (!self.dirty && self.opening.is_settled()) {
            self.clock.reset();
            return false;
        }
        let step = match self.compositor.next_frame() {
            Ok((next, period)) => self.clock.step(next, period),
            Err(error) => {
                self.checked(Err(error));
                Duration::ZERO
            }
        };
        self.dirty = false;
        self.opening.step(step);
        let shown = self.show();
        self.checked(shown);
        true
    }

    fn show(&self) -> platform::Result<()> {
        let open = self.opening.value().clamp(0.0, 1.0);
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            right: (WIDTH * self.scale).round(),
            bottom: self.drawn,
        };
        self.panel
            .set_transform(unfold::transform(rect, open, self.scale))?;
        self.panel.set_opacity(unfold::opacity(open))?;
        self.compositor.commit()
    }

    fn make_page(&mut self, window: WindowRef) -> platform::Result<()> {
        self.stale = false;
        self.dirty = true;
        let marked = self
            .marked
            .and_then(|at| self.page.targets.get(at))
            .map(|(_, target)| target.clone());
        self.page = self.model.page();
        self.marked = marked.and_then(|marked| {
            let same = |(_, target): &(RectF, Target)| *target == marked;
            self.page.targets.iter().position(same)
        });
        let width = (WIDTH * self.scale).round();
        let height = (self.page.height * self.scale).round();
        if self.drawn != height {
            self.panel.set_image(Some(&draw_background(
                &self.compositor,
                width,
                height,
                RADIUS * self.scale,
                LARGE_FILL,
            )?))?;
            self.drawn = height;
            let (right, bottom) = self.click.corner;
            let monitor = self.click.monitor.bounds;
            let left = (right - width as i32).max(monitor.left);
            let top = (bottom - height as i32).max(monitor.top);
            window.set_bounds(RectPx {
                left,
                top,
                right: left + width as i32,
                // Room to rise from.
                bottom: top + height as i32 + (style::RISE * self.scale).ceil() as i32,
            })?;
        }
        self.draw_pieces(width, height)?;
        self.show_highlight()
    }

    fn draw_pieces(&self, width: f32, height: f32) -> platform::Result<()> {
        let scale = self.scale;
        let mut texts: Vec<(Text, f32, f32, platform::compose::Color)> = Vec::new();
        for piece in &self.page.pieces {
            if let Piece::Text {
                text,
                font,
                size,
                weight,
                at,
                side,
                most,
                color,
            } = piece
            {
                let font = Font {
                    family: font,
                    size: size * scale,
                    weight: *weight,
                };
                let text = self.fonts.layout_within(text, font, most * scale)?;
                let x = at.0 * scale
                    - match side {
                        Side::Left => 0.0,
                        Side::Middle => text.width / 2.0,
                        Side::Right => text.width,
                    };
                let y = at.1 * scale - text.height / 2.0;
                texts.push((text, x.round(), y.round(), *color));
            }
        }
        let mut drawn = Ok(());
        let image = self
            .compositor
            .create_image(width as u32, height as u32, |canvas| {
                drawn = self
                    .page
                    .pieces
                    .iter()
                    .try_for_each(|piece| match piece {
                        Piece::Fill(rect, radius, color) => canvas.fill_round_rect(
                            scaled(*rect, scale),
                            radius * scale,
                            Paint::Solid(*color),
                        ),
                        Piece::Edge(rect, radius, color) => canvas.stroke_round_rect(
                            scaled(*rect, scale),
                            radius * scale,
                            1.5 * scale,
                            Paint::Solid(*color),
                        ),
                        Piece::Text { .. } => Ok(()),
                    })
                    .and_then(|()| {
                        texts.iter().try_for_each(|(text, x, y, color)| {
                            canvas.draw_text(text, *x, *y, *color)
                        })
                    });
            })?;
        drawn?;
        self.content.set_image(Some(&image))
    }

    /// The highlight goes to the target marked. Days have a round one.
    fn show_highlight(&mut self) -> platform::Result<()> {
        self.dirty = true;
        let Some((rect, target)) = self.marked.and_then(|at| self.page.targets.get(at)) else {
            return self.highlight.set_opacity(0.0);
        };
        let mut rect = scaled(*rect, self.scale);
        let mut radius = style::HIGHLIGHT_RADIUS * self.scale;
        if matches!(target, Target::Day(_)) {
            // Around the number, as today's circle is.
            let (edge, middle) = (28.0 * self.scale, (rect.left + rect.right) / 2.0);
            let top = rect.top + 2.0 * self.scale;
            rect = RectF {
                left: (middle - edge / 2.0).round(),
                top: top.round(),
                right: (middle + edge / 2.0).round(),
                bottom: (top + edge).round(),
            };
            radius = edge / 2.0;
        }
        self.highlight.set_image(Some(&rounded(
            &self.compositor,
            rect.right - rect.left,
            rect.bottom - rect.top,
            radius,
            style::HOVER_FILL,
        )?))?;
        self.highlight
            .set_transform(Transform::translate(rect.left, rect.top))?;
        self.highlight.set_opacity(1.0)
    }

    fn mark(&mut self, marked: Option<usize>) {
        if self.marked != marked {
            self.marked = marked;
            let shown = self.show_highlight();
            self.checked(shown);
        }
    }

    fn target_at(&self, point: PointPx) -> Option<usize> {
        let (x, y) = (point.x as f32 / self.scale, point.y as f32 / self.scale);
        self.page.targets.iter().position(|(rect, _)| {
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
        })
    }

    /// Shows the month of `day` and chooses the day.
    fn choose(&mut self, day: calendar::Date) {
        self.model.chosen = day;
        self.model.month = day.first_of_month();
        self.model.skipped = 0;
        self.stale = true;
        let from = self.model.first_shown();
        if from != self.asked {
            self.asked = from;
            self.model.events.clear();
            let _ = self.agenda.send(Job::Show(from));
        }
    }

    fn set_town(&mut self, town: Option<Town>) {
        self.model.town.clone_from(&town);
        self.model.forecast = None;
        self.model.typed.clear();
        self.model.found.clear();
        self.model.note = None;
        let _ = self.agenda.send(Job::Town(town.clone()));
        self.wishes.push(Wish::Town(town));
    }

    fn run(&mut self, window: WindowRef, target: Target) {
        self.stale = true;
        match target {
            Target::Day(day) => self.choose(day),
            Target::Today => self.choose(self.model.today),
            Target::Turn(by) => self.choose(self.model.chosen.plus_months(by)),
            Target::More => self.model.show_more(),
            Target::Settings => {
                self.model.settings = true;
                self.model.note = None;
            }
            Target::Back if self.model.settings => self.model.settings = false,
            Target::Back => self.model.notices = None,
            Target::Notifications => {
                self.model.notices = Some(Notices::default());
                let _ = self.agenda.send(Job::Notices);
            }
            Target::MoreNotices => {
                if let Some(notices) = &mut self.model.notices {
                    notices.turn(1);
                }
            }
            Target::Open(id) => {
                let app = self.model.notices.as_ref().and_then(|all| all.app_of(id));
                if let Some(app) = app {
                    self.wishes.push(Wish::Program(app));
                    let _ = self.agenda.send(Job::Dismiss(vec![id]));
                    self.leave(false);
                }
            }
            Target::Dismiss(ids) => {
                if let Some(notices) = &mut self.model.notices {
                    notices.forget(&ids);
                }
                let _ = self.agenda.send(Job::Dismiss(ids));
            }
            Target::WindowsList => {
                self.wishes.push(Wish::Notifications);
                self.leave(false);
            }
            Target::Site(address) => {
                self.wishes.push(Wish::Page(address));
                self.leave(false);
            }
            Target::AddCopied => {
                // The longest address kept, in units no shorter than its bytes.
                let copied = clipboard::text(window, 4 * platform::secrets::MOST);
                self.model.note = Some(match copied {
                    Ok(text) => {
                        let _ = self.agenda.send(Job::Add(text.unwrap_or_default()));
                        ("Reading the calendar".to_owned(), false)
                    }
                    Err(error) => (sentence(&error.to_string()), true),
                });
            }
            Target::Remove(id) => {
                self.model.note = None;
                let _ = self.agenda.send(Job::Remove(id));
            }
            Target::Choose(at) => {
                if let Some(place) = self.model.found.get(at) {
                    self.set_town(Some(Town {
                        name: place.name.clone(),
                        latitude: place.latitude,
                        longitude: place.longitude,
                    }));
                }
            }
            Target::ForgetTown => self.set_town(None),
        }
    }

    fn typing(&self) -> bool {
        self.model.settings && self.model.town.is_none()
    }

    fn typed(&mut self, c: char) {
        let line = &mut self.model.typed;
        if line.chars().count() < MOST_TYPED && !(line.is_empty() && c.is_whitespace()) {
            line.push(c);
            self.stale = true;
        }
    }

    fn key(&mut self, window: WindowRef, key: u16) {
        let day = |by| self.model.chosen.plus(by);
        match key {
            VK_ESCAPE if self.model.settings || self.model.notices.is_some() => {
                self.run(window, Target::Back)
            }
            VK_ESCAPE => {
                self.leave(true);
            }
            VK_TAB => {
                // Days have the arrow keys.
                let count = self.page.targets.len();
                let from = self.marked.map_or(0, |at| at + 1);
                let next = (0..count)
                    .map(|by| (from + by) % count)
                    .find(|&at| !matches!(self.page.targets[at].1, Target::Day(_)));
                self.mark(next);
            }
            VK_RETURN => {
                let marked = self.marked.and_then(|at| self.page.targets.get(at));
                if let Some((_, target)) = marked {
                    let target = target.clone();
                    self.run(window, target);
                } else if self.typing() && !self.model.typed.is_empty() {
                    self.model.note = Some(("Looking for the town".into(), false));
                    self.model.found.clear();
                    self.stale = true;
                    let _ = self.agenda.send(Job::Find(self.model.typed.clone()));
                }
            }
            VK_BACK if self.typing() => {
                self.model.typed.pop();
                self.stale = true;
            }
            _ if self.model.settings || self.model.notices.is_some() => {}
            VK_LEFT => self.choose(day(-1)),
            VK_RIGHT => self.choose(day(1)),
            VK_UP => self.choose(day(-7)),
            VK_DOWN => self.choose(day(7)),
            VK_PRIOR => self.run(window, Target::Turn(-1)),
            VK_NEXT => self.run(window, Target::Turn(1)),
            VK_HOME => self.run(window, Target::Today),
            _ => {}
        }
    }

    fn turned(&mut self, by: i32) {
        if self.model.settings {
            return;
        }
        self.wheel += by;
        let months = self.wheel / NOTCH;
        self.wheel -= months * NOTCH;
        if months == 0 {
            return;
        }
        if let Some(notices) = &mut self.model.notices {
            notices.turn(months);
            self.stale = true;
        } else {
            self.choose(self.model.chosen.plus_months(months));
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Handler for View {
    fn event(&mut self, window: WindowRef, event: Event) {
        if self.left.is_some() {
            return;
        }
        match event {
            Event::PointerMove(point) => {
                let over = self.target_at(point);
                self.mark(over);
            }
            Event::PointerLeave => self.mark(None),
            Event::ButtonDown(Button::Left, point) => {
                self.pressed = self
                    .target_at(point)
                    .map(|at| self.page.targets[at].1.clone());
            }
            Event::ButtonUp(Button::Left, point) => {
                let over = self.target_at(point).map(|at| &self.page.targets[at].1);
                if self.pressed.as_ref() == over
                    && let Some(target) = self.pressed.take()
                {
                    self.run(window, target);
                }
                self.pressed = None;
            }
            Event::Wheel(by) => self.turned(by),
            Event::Key(key) => self.key(window, key),
            Event::Text(c) if self.typing() => self.typed(c),
            Event::ClockChanged => {
                self.model.today = agenda::today();
                self.stale = true;
            }
            Event::Deactivated => {
                self.leave(false);
            }
            Event::DisplayChanged
            | Event::DpiChanged
            | Event::CloseRequested
            | Event::SessionEnding => {
                self.leave(true);
            }
            _ => {}
        }
    }
}

fn scaled(rect: RectF, scale: f32) -> RectF {
    RectF {
        left: (rect.left * scale).round(),
        top: (rect.top * scale).round(),
        right: (rect.right * scale).round(),
        bottom: (rect.bottom * scale).round(),
    }
}

fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
