//! The file itself: folded lines, the events in them, and their occurrences.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use crate::date::{Civil, Date};
use crate::repeat::Rule;
use crate::zone::{self, Shift, Zone};
use crate::{Here, Occurrence};

/// Far past any real calendar.
const MOST_EVENTS: usize = 50_000;
/// The most occurrences of one event in one question.
const MOST_OF_ONE: usize = 1000;
/// The most zones in one file.
const MOST_ZONES: usize = 500;
/// The most steps through the rules of a file in one question; a second or two of work.
const MOST_STEPS: u64 = 10_000_000;
/// The most text kept of a title.
const MOST_TITLE: usize = 200;

/// When something begins or ends, as the file says it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum When {
    Day(Date),
    /// Seconds since 1970.
    Moment(i64),
    /// On the clock of a zone; of whoever reads it without one.
    Clock(Civil, Option<String>),
}

impl When {
    fn date(&self) -> Date {
        match self {
            Self::Day(date) => *date,
            Self::Moment(moment) => Civil::from_utc(*moment).date,
            Self::Clock(at, _) => at.date,
        }
    }

    /// The same time on another day.
    fn on(&self, day: Date) -> Self {
        match self {
            Self::Day(_) => Self::Day(day),
            Self::Moment(moment) => Self::Moment(
                Civil {
                    date: day,
                    ..Civil::from_utc(*moment)
                }
                .as_utc(),
            ),
            Self::Clock(at, zone) => Self::Clock(Civil { date: day, ..*at }, zone.clone()),
        }
    }

    /// A day counts from midnight here.
    fn moment(&self, clocks: &Clocks<impl Here>) -> i64 {
        match self {
            Self::Day(date) => clocks.here.moment(Civil::midnight(*date)),
            Self::Moment(moment) => *moment,
            Self::Clock(at, zone) => zone
                .as_ref()
                .and_then(|zone| clocks.zones.get(zone))
                .map_or_else(|| clocks.here.moment(*at), |zone| zone.moment(*at)),
        }
    }
}

struct Clocks<'a, H> {
    zones: &'a HashMap<String, Zone>,
    here: &'a H,
    /// What is left of [`MOST_STEPS`].
    steps: Cell<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Length {
    Days(i32),
    Seconds(i64),
}

#[derive(Debug, Clone)]
struct Event {
    id: String,
    title: String,
    start: When,
    end: Option<When>,
    length: Option<Length>,
    rule: Option<Rule>,
    /// Besides the rule's.
    more: Vec<When>,
    without: Vec<When>,
    /// It stands for the occurrence of the event with its id that began then.
    instead: Option<When>,
    cancelled: bool,
}

/// The events of a calendar.
#[derive(Debug, Clone, Default)]
pub struct Calendar {
    /// What its owner calls it.
    pub name: Option<String>,
    events: Vec<Event>,
    zones: HashMap<String, Zone>,
}

/// Reads a calendar. `None` when the text is not one. Events that cannot be read are left out,
/// and so are those over before `since`.
#[must_use]
pub fn parse(text: &str, since: Date) -> Option<Calendar> {
    let mut calendar = Calendar::default();
    let mut lines = Lines::new(text);
    let first = lines.next()?;
    if !first
        .trim_start_matches('\u{FEFF}')
        .trim()
        .eq_ignore_ascii_case("BEGIN:VCALENDAR")
    {
        return None;
    }
    let mut draft: Option<Draft> = None;
    // Inside an event, how deep in the parts of it that are something else, as reminders.
    let mut inside = 0usize;
    let mut zone: Option<zone::Draft> = None;
    let mut shift: Option<Shift> = None;
    let steps = Cell::new(MOST_STEPS);
    for line in lines {
        let Some(property) = Property::parse(&line) else {
            continue;
        };
        let part = property.value.trim();
        match (property.name.as_str(), &mut draft) {
            ("BEGIN", None) if part.eq_ignore_ascii_case("VEVENT") => {
                draft = Some(Draft::default());
                inside = 0;
            }
            ("BEGIN", Some(_)) => inside += 1,
            ("END", Some(_)) if inside > 0 => inside -= 1,
            ("END", Some(_)) => {
                let event = draft.take().and_then(Draft::finish);
                calendar
                    .events
                    .extend(event.filter(|event| event.matters(since)));
                if calendar.events.len() >= MOST_EVENTS {
                    break;
                }
            }
            (_, Some(event)) if inside == 0 => event.set(&property),
            ("X-WR-CALNAME", None) if zone.is_none() => {
                calendar.name = Some(plain(&property.value)).filter(|name| !name.is_empty());
            }
            ("BEGIN", None) if part.eq_ignore_ascii_case("VTIMEZONE") => {
                zone = Some(zone::Draft::default());
            }
            ("BEGIN", None) if zone.is_some() => shift = Some(Shift::default()),
            ("END", None) if part.eq_ignore_ascii_case("VTIMEZONE") => {
                if let Some(draft) = zone.take()
                    && calendar.zones.len() < MOST_ZONES
                {
                    let name = draft.name.clone();
                    calendar
                        .zones
                        .extend(draft.finish(&steps).map(|zone| (name, zone)));
                }
            }
            ("END", None) => {
                if let (Some(zone), Some(shift)) = (&mut zone, shift.take()) {
                    zone.add(shift);
                }
            }
            (name, None) => match (&mut zone, &mut shift) {
                (Some(_), Some(shift)) => set_shift(shift, name, &property.value),
                (Some(zone), None) if name == "TZID" => part.clone_into(&mut zone.name),
                _ => {}
            },
            _ => {}
        }
    }
    Some(calendar)
}

fn set_shift(shift: &mut Shift, name: &str, value: &str) {
    let clock = |text: &str| match moment_of(text, None)? {
        When::Clock(at, _) => Some(at),
        When::Moment(moment) => Some(Civil::from_utc(moment)),
        When::Day(day) => Some(Civil::midnight(day)),
    };
    match name {
        "DTSTART" => shift.start = clock(value),
        "TZOFFSETFROM" => shift.from = zone::offset(value),
        "TZOFFSETTO" => shift.to = zone::offset(value),
        "RRULE" => shift.rule = Rule::parse(value),
        "RDATE" => shift
            .more
            .extend(value.split(',').filter_map(clock).take(MOST_OF_ONE)),
        _ => {}
    }
}

impl Calendar {
    /// What falls on the days from `from` to before `to`, in the order it begins.
    pub fn occurrences(&self, from: Date, to: Date, here: &impl Here) -> Vec<Occurrence> {
        let clocks = &Clocks {
            zones: &self.zones,
            here,
            steps: Cell::new(MOST_STEPS),
        };
        let mut replaced: HashMap<&str, HashSet<i64>> = HashMap::new();
        for event in &self.events {
            if let Some(instead) = &event.instead {
                replaced
                    .entry(&event.id)
                    .or_default()
                    .insert(instead.moment(clocks));
            }
        }
        let none = HashSet::new();
        let mut found = Vec::new();
        for event in self.events.iter().filter(|event| !event.cancelled) {
            let gone = match event.instead {
                Some(_) => &none,
                None => replaced.get(event.id.as_str()).unwrap_or(&none),
            };
            event.occurrences(from, to, clocks, gone, &mut found);
        }
        found.sort_by(|a, b| (a.start, !a.all_day, &a.title).cmp(&(b.start, !b.all_day, &b.title)));
        found
    }
}

impl Event {
    /// Whether it may still show on `since` or later; close to the edge the answer is yes.
    fn matters(&self, since: Date) -> bool {
        let last = self.end.as_ref().unwrap_or(&self.start).date();
        self.rule.is_some()
            || !self.more.is_empty()
            || self.instead.is_some()
            || self.length.is_some()
            || last.plus(1) >= since
    }

    fn occurrences(
        &self,
        from: Date,
        to: Date,
        clocks: &Clocks<impl Here>,
        replaced: &HashSet<i64>,
        found: &mut Vec<Occurrence>,
    ) {
        let (begins, ends) = (
            clocks.here.moment(Civil::midnight(from)),
            clocks.here.moment(Civil::midnight(to)),
        );
        let without: HashSet<i64> = self.without.iter().map(|at| at.moment(clocks)).collect();
        let length = self.length(clocks);
        let mut add = |start: &When| {
            let moment = start.moment(clocks);
            if without.contains(&moment) || replaced.contains(&moment) {
                return;
            }
            let seen = self.seen(start, moment, length, clocks);
            let last = clocks.here.moment(seen.end);
            if moment < ends && (last > begins || (last == moment && moment >= begins)) {
                found.push(seen);
            }
        };
        let Some(rule) = self.rule.as_ref().filter(|_| self.instead.is_none()) else {
            add(&self.start);
            self.more.iter().take(MOST_OF_ONE).for_each(add);
            return;
        };
        let until = rule.until.as_deref().and_then(|text| moment_of(text, None));
        let last = until.map(|until| match until {
            // All of the last day.
            When::Day(day) => clocks.here.moment(Civil::midnight(day.plus(1))) - 1,
            other => other.moment(clocks),
        });
        let mut shown = 0;
        for (at, day) in rule.days(self.start.date(), &clocks.steps).enumerate() {
            if rule.count.is_some_and(|count| at >= count as usize) {
                break;
            }
            let start = self.start.on(day);
            let moment = start.moment(clocks);
            if moment >= ends || last.is_some_and(|last| moment > last) || shown >= MOST_OF_ONE {
                break;
            }
            shown += usize::from(moment >= begins);
            add(&start);
        }
        self.more.iter().take(MOST_OF_ONE).for_each(add);
    }

    fn length(&self, clocks: &Clocks<impl Here>) -> Length {
        match (&self.start, &self.end, self.length) {
            (When::Day(start), Some(end), _) => Length::Days(end.date().since(*start).max(1)),
            (When::Day(_), None, Some(Length::Days(days))) => Length::Days(days.max(1)),
            (When::Day(_), None, _) => Length::Days(1),
            (start, Some(end), _) => {
                Length::Seconds((end.moment(clocks) - start.moment(clocks)).max(0))
            }
            (_, None, Some(length)) => length,
            (_, None, None) => Length::Seconds(0),
        }
    }

    fn seen(
        &self,
        start: &When,
        moment: i64,
        length: Length,
        clocks: &Clocks<impl Here>,
    ) -> Occurrence {
        let (start, end, all_day) = match (start, length) {
            (When::Day(day), Length::Days(days)) => {
                (Civil::midnight(*day), Civil::midnight(day.plus(days)), true)
            }
            (_, length) => {
                let seconds = match length {
                    Length::Days(days) => i64::from(days) * 86_400,
                    Length::Seconds(seconds) => seconds,
                };
                let end = moment.saturating_add(seconds);
                (clocks.here.clock(moment), clocks.here.clock(end), false)
            }
        };
        Occurrence {
            title: self.title.clone(),
            start,
            end,
            all_day,
        }
    }
}

#[derive(Default)]
struct Draft {
    id: String,
    title: String,
    start: Option<When>,
    end: Option<When>,
    length: Option<Length>,
    rule: Option<Rule>,
    more: Vec<When>,
    without: Vec<When>,
    instead: Option<When>,
    cancelled: bool,
}

impl Draft {
    fn set(&mut self, property: &Property) {
        let value = property.value.as_str();
        let when = || moment_of(value, property.zone.as_deref());
        let all = || {
            value
                .split(',')
                .filter_map(|one| moment_of(one, property.zone.as_deref()))
                .take(MOST_OF_ONE)
        };
        match property.name.as_str() {
            "UID" => value.trim().clone_into(&mut self.id),
            "SUMMARY" => self.title = plain(value),
            "DTSTART" => self.start = when(),
            "DTEND" => self.end = when(),
            "DURATION" => self.length = duration(value),
            "RRULE" => self.rule = Rule::parse(value),
            "RDATE" => self.more.extend(all()),
            "EXDATE" => self.without.extend(all()),
            "RECURRENCE-ID" => self.instead = when(),
            "STATUS" => self.cancelled = value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    fn finish(self) -> Option<Event> {
        Some(Event {
            start: self.start?,
            id: self.id,
            title: self.title,
            end: self.end,
            length: self.length,
            rule: self.rule,
            more: self.more,
            without: self.without,
            instead: self.instead,
            cancelled: self.cancelled,
        })
    }
}

/// The lines of the file. A line that begins with a space goes on from the one before.
struct Lines<'a> {
    rest: std::iter::Peekable<std::str::Lines<'a>>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            rest: text.lines().peekable(),
        }
    }
}

impl Iterator for Lines<'_> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        /// Descriptions with pictures in them are not read whole.
        const MOST: usize = 16 * 1024;
        let mut line = self.rest.next()?.to_owned();
        while let Some(more) = self
            .rest
            .next_if(|next| next.starts_with(' ') || next.starts_with('\t'))
        {
            if line.len() < MOST {
                line.push_str(&more[1..]);
            }
        }
        Some(line)
    }
}

struct Property {
    name: String,
    zone: Option<String>,
    value: String,
}

impl Property {
    /// `NAME;PARAMETER=...:value`, where a quoted parameter may hold a colon.
    fn parse(line: &str) -> Option<Self> {
        let mut quoted = false;
        let colon = line.find(|c| {
            quoted ^= c == '"';
            c == ':' && !quoted
        })?;
        let (head, value) = (&line[..colon], &line[colon + 1..]);
        let mut parts = head.split(';');
        let name = parts.next()?.trim().to_ascii_uppercase();
        let zone = parts
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("TZID"))
            .map(|(_, zone)| zone.trim_matches('"').to_owned());
        Some(Self {
            name,
            zone,
            value: value.to_owned(),
        })
    }
}

/// The moment of a time written in UTC.
pub(crate) fn utc(text: &str) -> Option<i64> {
    match moment_of(text, None)? {
        When::Moment(moment) => Some(moment),
        _ => None,
    }
}

/// `20261224`, `20261224T180000` or `20261224T180000Z`.
fn moment_of(text: &str, zone: Option<&str>) -> Option<When> {
    let text = text.trim();
    // A period: only when it begins matters.
    let text = text.split('/').next()?;
    let number = |from: usize, to: usize| -> Option<u32> {
        let digits = text.get(from..to)?;
        digits
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| digits.parse().ok())?
    };
    let date = Date::new(
        i32::try_from(number(0, 4)?).ok()?,
        number(4, 6)?,
        number(6, 8)?,
    )?;
    if text.len() == 8 {
        return Some(When::Day(date));
    }
    if !text.get(8..9)?.eq_ignore_ascii_case("T") {
        return None;
    }
    let (hour, minute, second) = (number(9, 11)?, number(11, 13)?, number(13, 15).unwrap_or(0));
    if hour > 23 || minute > 59 {
        return None;
    }
    let at = Civil {
        date,
        // A leap second is the one before it.
        seconds: hour * 3600 + minute * 60 + second.min(59),
    };
    Some(if text.ends_with(['Z', 'z']) {
        When::Moment(at.as_utc())
    } else {
        When::Clock(at, zone.map(str::to_owned))
    })
}

/// `P1D`, `PT1H30M`, `P2W`.
fn duration(text: &str) -> Option<Length> {
    let text = text.trim().trim_start_matches('+');
    let (mut days, mut seconds) = (0i64, 0i64);
    let mut number = String::new();
    for c in text.strip_prefix(['P', 'p'])?.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        if c.eq_ignore_ascii_case(&'T') {
            continue;
        }
        let count: i64 = std::mem::take(&mut number)
            .parse()
            .ok()
            .filter(|&n| n < 1_000_000)?;
        match c.to_ascii_uppercase() {
            'W' => days += count * 7,
            'D' => days += count,
            'H' => seconds += count * 3600,
            'M' => seconds += count * 60,
            'S' => seconds += count,
            _ => return None,
        }
    }
    Some(if seconds == 0 {
        Length::Days(i32::try_from(days).ok()?)
    } else {
        Length::Seconds(days * 86_400 + seconds)
    })
}

/// A text without its escapes, on one line.
fn plain(text: &str) -> String {
    let mut shown = String::new();
    let mut escaped = false;
    for c in text.trim().chars().take(4 * MOST_TITLE) {
        match (escaped, c) {
            (false, '\\') => {
                escaped = true;
                continue;
            }
            (true, 'n' | 'N') => shown.push(' '),
            (_, c) if c.is_control() => shown.push(' '),
            (_, c) => shown.push(c),
        }
        escaped = false;
    }
    shown.trim().chars().take(MOST_TITLE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Here it is UTC+2.
    struct Fake;

    impl Here for Fake {
        fn moment(&self, at: Civil) -> i64 {
            at.as_utc() - 7200
        }

        fn clock(&self, moment: i64) -> Civil {
            Civil::from_utc(moment + 7200)
        }
    }

    /// UTC+3, and an hour later from July to the end of the year.
    const EAST: &str = "\
BEGIN:VTIMEZONE
TZID:East
BEGIN:STANDARD
DTSTART:16010101T000000
TZOFFSETFROM:+0400
TZOFFSETTO:+0300
RRULE:FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=1
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010701T000000
TZOFFSETFROM:+0300
TZOFFSETTO:+0400
RRULE:FREQ=YEARLY;BYMONTH=7;BYMONTHDAY=1
END:DAYLIGHT
END:VTIMEZONE
";

    fn day(year: i32, month: u32, day: u32) -> Date {
        Date::new(year, month, day).unwrap()
    }

    fn file(events: &str) -> String {
        format!(
            "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work\\, home\r\n{}\r\nEND:VCALENDAR\r\n",
            (EAST.to_owned() + events.trim()).replace('\n', "\r\n")
        )
    }

    fn shown(events: &str, from: Date, to: Date) -> Vec<String> {
        let calendar = parse(&file(events), day(2000, 1, 1)).unwrap();
        calendar
            .occurrences(from, to, &Fake)
            .iter()
            .map(|one| {
                let (_, month, day) = one.start.date.parts();
                let (hour, minute) = one.start.time();
                let kind = if one.all_day { "all day" } else { "" };
                format!("{day}.{month} {hour}:{minute:02} {} {kind}", one.title)
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn events_come_in_order_on_the_clock_here() {
        let events = "
BEGIN:VEVENT
UID:1
DTSTART:20261224T160000Z
DTEND:20261224T170000Z
SUMMARY:Call with a very long na
 me\\, folded
END:VEVENT
BEGIN:VEVENT
UID:2
DTSTART;VALUE=DATE:20261224
DTEND;VALUE=DATE:20261226
SUMMARY:Holiday
BEGIN:VALARM
SUMMARY:Not the title
END:VALARM
END:VEVENT
BEGIN:VEVENT
UID:3
DTSTART;TZID=\"East\":20261224T100000
SUMMARY:East
END:VEVENT
BEGIN:VEVENT
UID:4
STATUS:CANCELLED
DTSTART:20261224T160000Z
SUMMARY:Off
END:VEVENT";
        assert_eq!(
            shown(events, day(2026, 12, 24), day(2026, 12, 25)),
            [
                "24.12 0:00 Holiday all day",
                "24.12 8:00 East",
                "24.12 18:00 Call with a very long name, folded"
            ]
        );
        assert_eq!(
            shown(events, day(2026, 12, 25), day(2026, 12, 26)),
            ["24.12 0:00 Holiday all day"]
        );
        assert!(shown(events, day(2026, 12, 26), day(2026, 12, 27)).is_empty());
    }

    #[test]
    fn a_series_keeps_its_clock_time_and_its_exceptions() {
        let events = "
BEGIN:VEVENT
UID:s
DTSTART;TZID=East:20260624T100000
DURATION:PT30M
RRULE:FREQ=WEEKLY;UNTIL=20260722T235959Z
EXDATE;TZID=East:20260701T100000
SUMMARY:Weekly
END:VEVENT
BEGIN:VEVENT
UID:s
RECURRENCE-ID;TZID=East:20260708T100000
DTSTART;TZID=East:20260709T150000
SUMMARY:Moved
END:VEVENT";
        assert_eq!(
            shown(events, day(2026, 6, 1), day(2026, 9, 1)),
            [
                "24.6 9:00 Weekly",
                "9.7 13:00 Moved",
                "15.7 8:00 Weekly",
                "22.7 8:00 Weekly"
            ]
        );
    }

    #[test]
    fn a_count_is_from_the_beginning_of_the_series() {
        let events = "
BEGIN:VEVENT
UID:c
DTSTART;VALUE=DATE:20261201
RRULE:FREQ=DAILY;COUNT=5
SUMMARY:Five
END:VEVENT";
        let days = shown(events, day(2026, 12, 4), day(2027, 1, 1));
        assert_eq!(days, ["4.12 0:00 Five all day", "5.12 0:00 Five all day"]);
    }

    #[test]
    fn an_occurrence_is_on_every_day_it_touches() {
        let text = file(
            "
BEGIN:VEVENT
UID:n
DTSTART:20261224T210000Z
DTEND:20261225T010000Z
SUMMARY:Night
END:VEVENT",
        );
        let calendar = parse(&text, day(2026, 1, 1)).unwrap();
        let found = calendar.occurrences(day(2026, 12, 1), day(2027, 1, 1), &Fake);
        let on = |of| found[0].is_on(day(2026, 12, of));
        assert_eq!([on(23), on(24), on(25), on(26)], [false, true, true, false]);
        assert_eq!(calendar.name.as_deref(), Some("Work, home"));
    }

    #[test]
    fn what_is_over_is_not_kept() {
        let text = file(
            "
BEGIN:VEVENT
UID:o
DTSTART:20200101T100000Z
DTEND:20200101T110000Z
END:VEVENT",
        );
        assert!(parse(&text, day(2026, 1, 1)).unwrap().events.is_empty());
    }

    #[test]
    fn a_damaged_file_does_no_harm() {
        assert!(parse("<!doctype html>", day(2026, 1, 1)).is_none());
        assert!(parse("", day(2026, 1, 1)).is_none());
        let events = "
BEGIN:VEVENT
UID:x
DTSTART:2026ё224
DTSTART:20261399
DTEND;TZID=:99999999T999999
DURATION:PёD
RRULE:FREQ=DAILY;COUNT=99999999999
END:VEVENT
BEGIN:VEVENT
DTSTART:20261224T100000Z
DURATION:-PT1H
RRULE:FREQ=SECONDLY
END:VEVENT";
        assert_eq!(shown(events, day(2026, 12, 1), day(2027, 1, 1)).len(), 1);
        let text = file(events);
        for end in (0..text.len()).filter(|&end| text.is_char_boundary(end)) {
            let _ = parse(&text[..end], day(2026, 1, 1));
        }
    }
}
