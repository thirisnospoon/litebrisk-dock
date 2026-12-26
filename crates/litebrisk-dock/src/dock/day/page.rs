//! What the panel shows, as pieces to draw and places to click. Lengths are in DIPs.

use calendar::Date;
use platform::clock::{self, Region};
use platform::compose::{Color, RectF};
use store::settings::Town;
use weather::{Forecast, Place, Sky};

use super::agenda::{Known, MOST_CALENDARS, Planned, SHOWN_DAYS};
use super::notices::Notices;
use crate::dock::style;

pub(super) const WIDTH: f32 = 328.0;
pub(super) const PAD: f32 = 16.0;
pub(super) const INSIDE: f32 = WIDTH - 2.0 * PAD;
pub(super) const HEADER: f32 = 52.0;
const WEATHER: f32 = 46.0;
const MONTH: f32 = 36.0;
const NAMES: f32 = 24.0;
const WEEK: f32 = 36.0;
const DAY: f32 = 28.0;
const DOT: f32 = 4.0;
const EVENT: f32 = 38.0;
/// How many events are shown at once.
const EVENTS: usize = 4;
pub(super) const FOOTER: f32 = 44.0;
pub(super) const BUTTON: f32 = 28.0;
pub(super) const ROW: f32 = 34.0;
const LINE: f32 = 17.0;

pub(super) const TITLE: (f32, u16) = (15.0, 600);
pub(super) const STRONG: (f32, u16) = (13.0, 600);
pub(super) const BODY: (f32, u16) = (13.0, 400);
pub(super) const SMALL: (f32, u16) = (11.5, 400);
const DEGREES: (f32, u16) = (20.0, 600);

const WEATHER_SITE: &str = "https://open-meteo.com/";
const GOOGLE: &str = "https://calendar.google.com/calendar/r/settings";
const OUTLOOK: &str = "https://outlook.live.com/calendar/0/options/calendar/SharedCalendars";

/// How many letters of `SMALL` surely fit on a line.
const LETTERS: usize = 50;

const EMOJI_FONT: &str = "Segoe UI Emoji";
const NEXT_GLYPH: &str = "\u{E76C}";
const LINE_FILL: Color = Color::rgba(255, 255, 255, 0.10);
const TODAY_INK: Color = Color::rgba(18, 26, 34, 1.0);
const PROBLEM: Color = Color::rgba(255, 190, 110, 1.0);
/// One per calendar, in turn.
const COLORS: [Color; 6] = [
    Color::rgba(96, 205, 255, 1.0),
    Color::rgba(255, 159, 104, 1.0),
    Color::rgba(126, 217, 146, 1.0),
    Color::rgba(200, 160, 255, 1.0),
    Color::rgba(255, 214, 102, 1.0),
    Color::rgba(255, 138, 160, 1.0),
];

/// What a click does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Day(Date),
    /// Back to the month of today.
    Today,
    /// Months to turn by.
    Turn(i32),
    /// The next events of the day.
    More,
    /// Shows the notifications.
    Notifications,
    /// The next ones of them.
    MoreNotices,
    /// Opens the program a notification is from.
    Open(u32),
    Dismiss(Vec<u32>),
    /// Opens Windows' own list.
    WindowsList,
    /// Opens this site: where the weather is from, or the settings of calendars.
    Site(&'static str),
    Settings,
    Back,
    AddCopied,
    Remove(String),
    /// The town at this place among the answers.
    Choose(usize),
    ForgetTown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Piece {
    Text {
        text: String,
        font: &'static str,
        size: f32,
        weight: u16,
        /// Where its left end, middle or right end is, and the middle of the line.
        at: (f32, f32),
        side: Side,
        most: f32,
        color: Color,
    },
    Fill(RectF, f32, Color),
    Edge(RectF, f32, Color),
}

#[derive(Debug, Default)]
pub(super) struct Page {
    pub(super) height: f32,
    pub(super) pieces: Vec<Piece>,
    pub(super) targets: Vec<(RectF, Target)>,
}

/// What there is to show.
pub(super) struct Model {
    pub(super) region: Region,
    pub(super) today: Date,
    /// The first day of the month shown.
    pub(super) month: Date,
    pub(super) chosen: Date,
    pub(super) calendars: Vec<Known>,
    /// Those of the days shown.
    pub(super) events: Vec<Planned>,
    /// How many events of the day were turned past.
    pub(super) skipped: usize,
    pub(super) town: Option<Town>,
    pub(super) forecast: Option<Forecast>,
    pub(super) settings: bool,
    /// The notifications, while they are shown instead of the month.
    pub(super) notices: Option<Notices>,
    /// The town being typed, and the answers to it.
    pub(super) typed: String,
    pub(super) found: Vec<Place>,
    /// What came of the last thing done in the settings; `true` for a problem.
    pub(super) note: Option<(String, bool)>,
}

impl Model {
    /// The first day of the first week shown.
    pub(super) fn first_shown(&self) -> Date {
        let first = calendar::Weekday::ALL[self.region.first_day.min(6)];
        self.month.back_to(first)
    }

    fn events_on(&self, day: Date) -> impl Iterator<Item = &Planned> {
        self.events
            .iter()
            .filter(move |event| event.what.is_on(day))
    }

    /// Turns to the next events of the day, and from the last back to the first.
    pub(super) fn show_more(&mut self) {
        let next = self.skipped + EVENTS - 1;
        let count = self.events_on(self.chosen).count();
        self.skipped = if next < count { next } else { 0 };
    }

    pub(super) fn page(&self) -> Page {
        if self.settings {
            self.settings_page()
        } else if let Some(notices) = &self.notices {
            notices.page()
        } else {
            self.month_page()
        }
    }

    fn month_page(&self) -> Page {
        let mut page = Page::default();
        page.text(
            clock::day_text(self.chosen.parts()),
            TITLE,
            PAD,
            28.0,
            style::TEXT_COLOR,
        );
        page.button(
            WIDTH - PAD - BUTTON + 4.0,
            14.0,
            style::GEAR_GLYPH,
            Target::Settings,
        );
        let mut top = HEADER;
        if let Some(town) = &self.town {
            self.weather(&mut page, town, top);
            top += WEATHER;
        }

        page.text(
            clock::month_text(self.month.parts()),
            STRONG,
            PAD,
            top + 16.0,
            style::TEXT_COLOR,
        );
        page.target(rect(PAD - 8.0, top + 2.0, 190.0, BUTTON), Target::Today);
        let right = WIDTH - PAD - BUTTON + 4.0;
        page.button(
            right - BUTTON - 4.0,
            top + 2.0,
            style::BACK_GLYPH,
            Target::Turn(-1),
        );
        page.button(right, top + 2.0, NEXT_GLYPH, Target::Turn(1));
        top += MONTH;

        let column = INSIDE / 7.0;
        let middle = |at: usize| PAD + (at as f32 + 0.5) * column;
        for at in 0..7 {
            let name = &self.region.days[(self.region.first_day + at) % 7];
            page.put(
                name.clone(),
                SMALL,
                (middle(at), top + 10.0),
                Side::Middle,
                style::DAY_COLOR,
            );
        }
        top += NAMES;
        let first = self.first_shown();
        for at in 0..SHOWN_DAYS as usize {
            let day = first.plus(at as i32);
            let place = (middle(at % 7), top + (at / 7) as f32 * WEEK + DAY / 2.0);
            self.day(&mut page, day, place, column);
        }
        top += 6.0 * WEEK + 4.0;
        page.line(top);
        top += 8.0;
        top = self.day_events(&mut page, top);
        page.line(top);

        let label = "Notifications";
        page.text(
            label.into(),
            BODY,
            PAD,
            top + FOOTER / 2.0,
            style::TEXT_COLOR,
        );
        page.target(
            rect(PAD - 8.0, top + 7.0, 110.0, 30.0),
            Target::Notifications,
        );
        if self.town.is_some() {
            let at = (WIDTH - PAD, top + FOOTER / 2.0);
            page.put(
                "Weather: Open-Meteo.com".into(),
                SMALL,
                at,
                Side::Right,
                style::DAY_COLOR,
            );
            page.target(
                rect(WIDTH - PAD - 142.0, top + 7.0, 150.0, 30.0),
                Target::Site(WEATHER_SITE),
            );
        }
        page.height = top + FOOTER;
        page
    }

    fn weather(&self, page: &mut Page, town: &Town, top: f32) {
        let day = self.forecast.as_ref().and_then(|forecast| {
            let date = self.chosen.parts();
            forecast.days.iter().find(|day| day.date == date)
        });
        let now = self
            .forecast
            .as_ref()
            .map(|forecast| forecast.now)
            .filter(|_| self.chosen == self.today);
        let range = |low: f64, high: f64| format!("{} / {}", degrees(low), degrees(high));
        let (sky, daylight, main, side) = match (now, day) {
            (Some(now), day) => (
                now.sky,
                now.daylight,
                degrees(now.degrees),
                day.map(|day| range(day.low, day.high)),
            ),
            (None, Some(day)) => (day.sky, true, range(day.low, day.high), None),
            (None, None) => {
                let words = if self.forecast.is_some() {
                    "No forecast for this day"
                } else {
                    "No weather yet"
                };
                let words = format!("{}: {}", town.name, words.to_lowercase());
                return page.text(words, SMALL, PAD, top + 18.0, style::DAY_COLOR);
            }
        };
        let mut left = PAD;
        if let Some(sky) = sky {
            page.pieces.push(Piece::Text {
                text: picture(sky, daylight).into(),
                font: EMOJI_FONT,
                size: 22.0,
                weight: 400,
                at: (left + 14.0, top + 18.0),
                side: Side::Middle,
                most: 40.0,
                color: style::TEXT_COLOR,
            });
            left += 38.0;
        }
        let wide = if now.is_some() { 48.0 } else { 104.0 };
        page.pieces.push(text(
            main,
            DEGREES,
            (left, top + 18.0),
            Side::Left,
            wide,
            style::TEXT_COLOR,
        ));
        left += wide + 6.0;
        let most = WIDTH - PAD - left - if side.is_some() { 74.0 } else { 0.0 };
        let named = sky.map_or("", Sky::name).to_owned();
        for (line, words, color) in [
            (9.0, named, style::TEXT_COLOR),
            (26.0, town.name.clone(), style::DAY_COLOR),
        ] {
            page.pieces.push(text(
                words,
                SMALL,
                (left, top + line),
                Side::Left,
                most,
                color,
            ));
        }
        if let Some(side) = side {
            let at = (WIDTH - PAD, top + 18.0);
            page.put(side, SMALL, at, Side::Right, style::DAY_COLOR);
        }
    }

    fn day(&self, page: &mut Page, day: Date, (x, y): (f32, f32), wide: f32) {
        let (_, _, number) = day.parts();
        let circle = rect(x - DAY / 2.0, y - DAY / 2.0, DAY, DAY);
        let inside = day.first_of_month() == self.month;
        let mut look = (
            BODY,
            if inside {
                style::TEXT_COLOR
            } else {
                style::FAINT_COLOR
            },
        );
        if day == self.today {
            page.pieces
                .push(Piece::Fill(circle, DAY / 2.0, style::UPDATE_COLOR));
            look = (STRONG, TODAY_INK);
        }
        if day == self.chosen {
            let edge = if day == self.today { 2.0 } else { 0.0 };
            let around = rect(
                circle.left - edge,
                circle.top - edge,
                DAY + 2.0 * edge,
                DAY + 2.0 * edge,
            );
            page.pieces
                .push(Piece::Edge(around, DAY / 2.0 + edge, style::VALUE_FILL));
        }
        page.put(number.to_string(), look.0, (x, y), Side::Middle, look.1);
        // A dot for each calendar with something on the day.
        let mut marks: Vec<usize> = self.events_on(day).map(|event| event.calendar).collect();
        marks.sort_unstable();
        marks.dedup();
        marks.truncate(4);
        let step = DOT + 2.0;
        let left = x - (marks.len() as f32 * step - 2.0) / 2.0;
        for (at, calendar) in marks.into_iter().enumerate() {
            let dot = rect(left + at as f32 * step, y + DAY / 2.0 + 2.0, DOT, DOT);
            page.pieces
                .push(Piece::Fill(dot, DOT / 2.0, color_of(calendar)));
        }
        page.target(
            rect(x - wide / 2.0, y - DAY / 2.0 - 2.0, wide, WEEK),
            Target::Day(day),
        );
    }

    /// Returns where the rest of the page begins.
    fn day_events(&self, page: &mut Page, top: f32) -> f32 {
        if self.calendars.is_empty() {
            page.text(
                "Add your calendars: Google, Outlook, iCloud".into(),
                SMALL,
                PAD,
                top + ROW / 2.0,
                style::TEXT_COLOR,
            );
            page.target(rect(PAD - 8.0, top, INSIDE + 16.0, ROW), Target::Settings);
            return top + ROW + 8.0;
        }
        let events: Vec<&Planned> = self.events_on(self.chosen).collect();
        if events.is_empty() {
            let at = top + EVENT / 2.0;
            page.text("Nothing planned".into(), SMALL, PAD, at, style::DAY_COLOR);
        }
        // The last place says how many more there are.
        let fits = events.len() <= EVENTS;
        let shown = if fits { EVENTS } else { EVENTS - 1 };
        let skipped = if fits { 0 } else { self.skipped };
        for (at, event) in events.iter().skip(skipped).take(shown).enumerate() {
            let top = top + at as f32 * EVENT;
            let bar = rect(PAD, top + 5.0, 3.0, EVENT - 10.0);
            page.pieces
                .push(Piece::Fill(bar, 1.5, color_of(event.calendar)));
            let title = Some(event.what.title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or("Busy");
            let left = PAD + 12.0;
            page.text(title.to_owned(), BODY, left, top + 11.0, style::TEXT_COLOR);
            page.text(self.hours(event), SMALL, left, top + 27.0, style::DAY_COLOR);
        }
        if !fits {
            let after = events.len().saturating_sub(skipped + shown);
            let words = if after > 0 {
                format!("{after} more")
            } else {
                "Back to the first".into()
            };
            let top = top + shown as f32 * EVENT;
            page.text(
                words,
                SMALL,
                PAD + 12.0,
                top + EVENT / 2.0,
                style::TEXT_COLOR,
            );
            page.target(
                rect(PAD - 8.0, top + 4.0, INSIDE + 16.0, EVENT - 8.0),
                Target::More,
            );
        }
        let mut bottom = top + EVENTS as f32 * EVENT;
        if let Some(known) = self.calendars.iter().find(|known| known.problem.is_some()) {
            let words = format!("{} could not be read", known.name);
            page.text(words, SMALL, PAD, bottom + LINE / 2.0, PROBLEM);
            bottom += LINE;
        }
        bottom + 8.0
    }

    fn hours(&self, event: &Planned) -> String {
        let what = &event.what;
        if what.all_day {
            return "All day".into();
        }
        let time = |at: calendar::Civil| {
            let (hour, minute) = at.time();
            clock::time_text(hour, minute)
        };
        let starts = what.start.date == self.chosen;
        let ends = what.end.date == self.chosen;
        match (starts, ends) {
            _ if what.end == what.start => time(what.start),
            (true, true) => format!("{} – {}", time(what.start), time(what.end)),
            (true, false) => format!("From {}", time(what.start)),
            (false, true) => format!("Until {}", time(what.end)),
            (false, false) => "All day".into(),
        }
    }

    fn settings_page(&self) -> Page {
        let mut page = Page::default();
        page.button(PAD - 6.0, 14.0, style::BACK_GLYPH, Target::Back);
        page.text(
            "Calendar and weather".into(),
            TITLE,
            PAD + 30.0,
            28.0,
            style::TEXT_COLOR,
        );
        let mut top = HEADER;
        page.text(
            "Calendars".into(),
            STRONG,
            PAD,
            top + 8.0,
            style::TEXT_COLOR,
        );
        top += 24.0;
        for (at, known) in self.calendars.iter().enumerate() {
            let middle = top + ROW / 2.0;
            let dot = rect(PAD, middle - 4.0, 8.0, 8.0);
            page.pieces.push(Piece::Fill(dot, 4.0, color_of(at)));
            let (words, color) = match &known.problem {
                Some(problem) => (format!("{}: {problem}", known.name), PROBLEM),
                None => (known.name.clone(), style::TEXT_COLOR),
            };
            let most = INSIDE - 18.0 - BUTTON;
            page.pieces.push(text(
                words,
                BODY,
                (PAD + 18.0, middle),
                Side::Left,
                most,
                color,
            ));
            page.button(
                WIDTH - PAD - BUTTON + 4.0,
                middle - BUTTON / 2.0,
                style::CLOSE_GLYPH,
                Target::Remove(known.id.clone()),
            );
            top += ROW;
        }
        if self.calendars.len() < MOST_CALENDARS {
            page.text(
                "1. Open the settings of your calendars".into(),
                SMALL,
                PAD,
                top + LINE / 2.0,
                style::DAY_COLOR,
            );
            top += LINE + 5.0;
            let half = (INSIDE - 8.0) / 2.0;
            let google = rect(PAD, top, half, ROW);
            page.wide_button(google, "Google Calendar", Target::Site(GOOGLE));
            let outlook = rect(PAD + half + 8.0, top, half, ROW);
            page.wide_button(outlook, "Outlook", Target::Site(OUTLOOK));
            top += ROW + 10.0;
            for line in [
                "2. Google: choose the calendar on the left and copy",
                "    its “Secret address in iCal format”.",
                "    Outlook: publish the calendar and copy the ICS link.",
                "3. Come back here and add it",
            ] {
                page.text(line.into(), SMALL, PAD, top + LINE / 2.0, style::DAY_COLOR);
                top += LINE;
            }
            top += 5.0;
            let add = rect(PAD, top, INSIDE, ROW);
            page.wide_button(add, "Add the copied address", Target::AddCopied);
            top += ROW;
        }
        if let Some((words, problem)) = &self.note {
            let color = if *problem { PROBLEM } else { style::TEXT_COLOR };
            top += 6.0;
            for line in lines(words) {
                page.text(line, SMALL, PAD, top + LINE / 2.0, color);
                top += LINE;
            }
        }
        top += 12.0;
        page.line(top);
        top += 12.0;
        page.text("Weather".into(), STRONG, PAD, top + 8.0, style::TEXT_COLOR);
        top += 24.0;
        if let Some(town) = &self.town {
            let middle = top + ROW / 2.0;
            page.text(town.name.clone(), BODY, PAD, middle, style::TEXT_COLOR);
            page.button(
                WIDTH - PAD - BUTTON + 4.0,
                middle - BUTTON / 2.0,
                style::CLOSE_GLYPH,
                Target::ForgetTown,
            );
            top += ROW;
        } else {
            let field = rect(PAD, top + 2.0, INSIDE, ROW);
            page.pieces
                .push(Piece::Fill(field, style::HIGHLIGHT_RADIUS, LINE_FILL));
            page.pieces.push(Piece::Edge(
                field,
                style::HIGHLIGHT_RADIUS,
                style::TRACK_FILL,
            ));
            let (words, color) = if self.typed.is_empty() {
                ("Your town, then Enter".to_owned(), style::DAY_COLOR)
            } else {
                (format!("{}|", self.typed), style::TEXT_COLOR)
            };
            page.text(words, BODY, PAD + 10.0, top + 2.0 + ROW / 2.0, color);
            top += ROW + 8.0;
            for (at, place) in self.found.iter().enumerate() {
                let words = if place.region.is_empty() {
                    place.name.clone()
                } else {
                    format!("{}, {}", place.name, place.region)
                };
                page.text(words, BODY, PAD, top + ROW / 2.0, style::TEXT_COLOR);
                page.target(rect(PAD - 8.0, top, INSIDE + 16.0, ROW), Target::Choose(at));
                top += ROW;
            }
        }
        page.text(
            "Open-Meteo.com, asked only while this is open.".into(),
            SMALL,
            PAD,
            top + LINE / 2.0 + 2.0,
            style::DAY_COLOR,
        );
        page.height = top + LINE + PAD;
        page
    }
}

impl Page {
    pub(super) fn text(
        &mut self,
        words: String,
        look: (f32, u16),
        left: f32,
        middle: f32,
        color: Color,
    ) {
        let most = WIDTH - PAD - left;
        self.pieces
            .push(text(words, look, (left, middle), Side::Left, most, color));
    }

    pub(super) fn put(
        &mut self,
        words: String,
        look: (f32, u16),
        at: (f32, f32),
        side: Side,
        color: Color,
    ) {
        self.pieces.push(text(words, look, at, side, INSIDE, color));
    }

    pub(super) fn target(&mut self, place: RectF, target: Target) {
        self.targets.push((place, target));
    }

    pub(super) fn button(&mut self, left: f32, top: f32, glyph: &str, target: Target) {
        self.pieces.push(Piece::Text {
            text: glyph.into(),
            font: style::ICON_FONT,
            size: 12.0,
            weight: 400,
            at: (left + BUTTON / 2.0, top + BUTTON / 2.0),
            side: Side::Middle,
            most: BUTTON,
            color: style::TEXT_COLOR,
        });
        self.target(rect(left, top, BUTTON, BUTTON), target);
    }

    pub(super) fn wide_button(&mut self, place: RectF, words: &str, target: Target) {
        self.pieces.push(Piece::Fill(
            place,
            style::HIGHLIGHT_RADIUS,
            style::BUTTON_FILL,
        ));
        let middle = (
            (place.left + place.right) / 2.0,
            (place.top + place.bottom) / 2.0,
        );
        self.put(words.into(), BODY, middle, Side::Middle, style::TEXT_COLOR);
        self.target(place, target);
    }

    pub(super) fn line(&mut self, top: f32) {
        self.pieces
            .push(Piece::Fill(rect(PAD, top, INSIDE, 1.0), 0.0, LINE_FILL));
    }
}

pub(super) fn text(
    text: String,
    (size, weight): (f32, u16),
    at: (f32, f32),
    side: Side,
    most: f32,
    color: Color,
) -> Piece {
    Piece::Text {
        text,
        font: style::TEXT_FONT,
        size,
        weight,
        at,
        side,
        most,
        color,
    }
}

pub(super) fn rect(left: f32, top: f32, width: f32, height: f32) -> RectF {
    RectF {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn color_of(calendar: usize) -> Color {
    COLORS[calendar % COLORS.len()]
}

/// Breaks a sentence between words into lines that fit.
fn lines(words: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in words.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= LETTERS => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// Whole degrees; never "-0".
fn degrees(value: f64) -> String {
    format!("{}°", value.round() as i32)
}

fn picture(sky: Sky, daylight: bool) -> &'static str {
    match sky {
        Sky::Clear if daylight => "\u{2600}",
        Sky::Clear => "\u{1F319}",
        Sky::PartlyCloudy => "\u{26C5}",
        Sky::Cloudy => "\u{2601}",
        Sky::Fog => "\u{1F32B}",
        Sky::Drizzle => "\u{1F326}",
        Sky::Rain => "\u{1F327}",
        Sky::Snow => "\u{1F328}",
        Sky::Thunderstorm => "\u{26C8}",
    }
}

#[cfg(test)]
mod tests {
    use calendar::{Civil, Occurrence};

    use super::*;

    fn date(year: i32, month: u32, day: u32) -> Date {
        Date::new(year, month, day).unwrap()
    }

    fn model(events: usize) -> Model {
        let today = date(2026, 12, 24);
        let event = |at: usize| Planned {
            calendar: 0,
            what: Occurrence {
                title: format!("Event {at}"),
                start: Civil {
                    date: today,
                    seconds: at as u32 * 3600,
                },
                end: Civil {
                    date: today,
                    seconds: at as u32 * 3600 + 1800,
                },
                all_day: false,
            },
        };
        Model {
            region: Region {
                first_day: 0,
                days: std::array::from_fn(|day| day.to_string()),
                fahrenheit: false,
                language: "en".into(),
            },
            today,
            month: today.first_of_month(),
            chosen: today,
            calendars: vec![Known {
                id: "1".into(),
                name: "Work".into(),
                problem: None,
            }],
            events: (0..events).map(event).collect(),
            skipped: 0,
            town: None,
            forecast: None,
            settings: false,
            notices: None,
            typed: String::new(),
            found: Vec::new(),
            note: None,
        }
    }

    fn words(page: &Page) -> Vec<&str> {
        page.pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn weeks_begin_where_the_region_says() {
        let mut model = model(0);
        // 1 December 2026 is a Tuesday.
        assert_eq!(model.first_shown(), date(2026, 11, 30));
        model.region.first_day = 6;
        assert_eq!(model.first_shown(), date(2026, 11, 29));
        assert!(words(&model.page()).contains(&"Nothing planned"));
    }

    #[test]
    fn every_event_of_a_full_day_can_be_reached() {
        let mut model = model(9);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3 {
            let page = model.page();
            seen.extend(
                words(&page)
                    .into_iter()
                    .filter(|text| text.starts_with("Event"))
                    .map(str::to_owned),
            );
            assert!(
                page.targets
                    .iter()
                    .any(|(_, target)| *target == Target::More)
            );
            model.show_more();
        }
        assert_eq!((seen.len(), model.skipped), (9, 0));
    }

    #[test]
    fn pages_keep_everything_inside() {
        let mut model = model(12);
        model.town = Some(Town {
            name: "Town".into(),
            latitude: 0.0,
            longitude: 0.0,
        });
        for settings in [false, true] {
            model.settings = settings;
            let page = model.page();
            for (place, target) in &page.targets {
                assert!(
                    place.left >= 0.0 && place.right <= WIDTH && place.bottom <= page.height,
                    "{target:?}"
                );
            }
        }
        // On a 1080p screen at 150 % there are 720, less the dock.
        model.settings = false;
        assert!(model.page().height < 620.0);
    }

    #[test]
    fn a_long_note_is_broken_between_words() {
        let note = "What is copied is not a calendar's address. Copy the other one first";
        let broken = lines(note);
        assert_eq!(broken.len(), 2);
        assert_eq!(broken.join(" "), note);
        assert!(lines("").is_empty());
    }

    #[test]
    fn degrees_are_whole() {
        assert_eq!(degrees(-0.4), "0°");
        assert_eq!(degrees(-2.6), "-3°");
    }
}
