//! How an event repeats: the `RRULE` of an event, as the days it falls on.

use std::cell::Cell;

use crate::date::{Date, Weekday, days_in};
use crate::ics;

/// Steps after which a rule that never matches is given up: more than fifty years of days.
const MOST_STEPS: u32 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Every {
    Day,
    Week,
    Month,
    Year,
}

/// The last day or moment of a rule, as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    every: Every,
    interval: u32,
    pub(crate) count: Option<u32>,
    /// As in the file; the caller knows the event's zone.
    pub(crate) until: Option<String>,
    /// With the place in the month or year: 2 for the second, -1 for the last, 0 for each.
    days: Vec<(i32, Weekday)>,
    /// From the end when negative.
    month_days: Vec<i32>,
    months: Vec<u32>,
    places: Vec<i32>,
    week_start: Weekday,
}

impl Rule {
    /// `None` for a rule with a part that is not known.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut rule = Self {
            every: Every::Day,
            interval: 1,
            count: None,
            until: None,
            days: Vec::new(),
            month_days: Vec::new(),
            months: Vec::new(),
            places: Vec::new(),
            week_start: Weekday::Monday,
        };
        let mut every = None;
        for part in text.trim().split(';').filter(|part| !part.is_empty()) {
            let (name, value) = part.split_once('=')?;
            match name.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    every = Some(match value.to_ascii_uppercase().as_str() {
                        "DAILY" => Every::Day,
                        "WEEKLY" => Every::Week,
                        "MONTHLY" => Every::Month,
                        "YEARLY" => Every::Year,
                        _ => return None,
                    });
                }
                "INTERVAL" => rule.interval = value.parse().ok().filter(|&by| by > 0)?,
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => rule.until = Some(value.to_owned()),
                "BYDAY" => rule.days = list(value, numbered)?,
                "BYMONTHDAY" => rule.month_days = list(value, |day| within(day, 31))?,
                "BYMONTH" => {
                    rule.months = list(value, |month| {
                        month.parse().ok().filter(|month| (1..=12).contains(month))
                    })?;
                }
                "BYSETPOS" => rule.places = list(value, |place| within(place, 366))?,
                "WKST" => rule.week_start = weekday(value)?,
                _ => return None,
            }
        }
        rule.every = every?;
        Some(rule)
    }

    /// The moment of its end, when that is in UTC.
    pub(crate) fn until_moment(&self) -> Option<i64> {
        ics::utc(self.until.as_deref()?)
    }

    /// The days it falls on from the first, which counts whether it follows the rule or not.
    /// Neither the count nor the end is looked at. Each step is taken off `steps`; with none
    /// left it ends.
    pub(crate) fn days<'a>(
        &'a self,
        first: Date,
        steps: &'a Cell<u64>,
    ) -> impl Iterator<Item = Date> + 'a {
        let later = (0..MOST_STEPS)
            .map_while(move |step| {
                steps.set(steps.get().checked_sub(1)?);
                let by = i32::try_from(step.checked_mul(self.interval)?).ok()?;
                self.period(first, by)
            })
            .flatten()
            .filter(move |&day| day > first);
        std::iter::once(first).chain(later)
    }

    /// The days of the period `by` after that of `first`, in order. `None` past the last year.
    fn period(&self, first: Date, by: i32) -> Option<Vec<Date>> {
        const LAST_YEAR: i32 = 2200;
        let (year, month, day) = first.parts();
        let in_reach = |date: Date| (date.parts().0 <= LAST_YEAR).then_some(date);
        let mut days = match self.every {
            Every::Day => {
                if by > 400_000 {
                    return None;
                }
                let date = in_reach(first.plus(by))?;
                let (_, _, of_month) = date.parts();
                let length = days_in(date.parts().0, date.parts().1) as i32;
                let fits = (self.days.is_empty()
                    || self.days.iter().any(|&(_, day)| day == date.weekday()))
                    && (self.month_days.is_empty()
                        || self.month_days.iter().any(|&day| {
                            day == of_month as i32 || length + 1 + day == of_month as i32
                        }));
                fits.then_some(date).into_iter().collect()
            }
            Every::Week => {
                if by > 60_000 {
                    return None;
                }
                let week = in_reach(first.back_to(self.week_start).plus(by * 7))?;
                if self.days.is_empty() {
                    vec![week.plus(first.weekday().since(self.week_start))]
                } else {
                    self.days
                        .iter()
                        .map(|&(_, day)| week.plus(day.since(self.week_start)))
                        .collect()
                }
            }
            Every::Month => {
                let months = year.checked_mul(12)? + month as i32 - 1;
                let months = months.checked_add(by)?;
                let year = months.div_euclid(12);
                if year > LAST_YEAR {
                    return None;
                }
                self.of_month(year, months.rem_euclid(12) as u32 + 1, day)
            }
            Every::Year => {
                let year = year.checked_add(by).filter(|&year| year <= LAST_YEAR)?;
                if self.months.is_empty() && self.month_days.is_empty() && !self.days.is_empty() {
                    let from = Date::new(year, 1, 1)?;
                    let length = Date::new(year + 1, 1, 1)?.since(from);
                    self.named(from, length)
                } else {
                    let own = [month];
                    let months = if self.months.is_empty() {
                        &own
                    } else {
                        self.months.as_slice()
                    };
                    months
                        .iter()
                        .flat_map(|&month| self.of_month(year, month, day))
                        .collect()
                }
            }
        };
        if !self.months.is_empty() {
            days.retain(|day| self.months.contains(&day.parts().1));
        }
        days.sort_unstable();
        days.dedup();
        if !self.places.is_empty() {
            let count = days.len() as i32;
            let mut chosen: Vec<Date> = self
                .places
                .iter()
                .map(|&place| if place > 0 { place - 1 } else { count + place })
                .filter_map(|at| days.get(usize::try_from(at).ok()?).copied())
                .collect();
            chosen.sort_unstable();
            chosen.dedup();
            days = chosen;
        }
        Some(days)
    }

    /// The days of a month: those numbered, those named, or `day` when it has one.
    fn of_month(&self, year: i32, month: u32, day: u32) -> Vec<Date> {
        let length = days_in(year, month) as i32;
        let Some(from) = Date::new(year, month, 1) else {
            return Vec::new();
        };
        if self.month_days.is_empty() && self.days.is_empty() {
            return Date::new(year, month, day).into_iter().collect();
        }
        let numbered: Vec<Date> = self
            .month_days
            .iter()
            .map(|&day| if day > 0 { day } else { length + 1 + day })
            .filter(|day| (1..=length).contains(day))
            .map(|day| from.plus(day - 1))
            .collect();
        if self.days.is_empty() {
            return numbered;
        }
        let mut named = self.named(from, length);
        if !self.month_days.is_empty() {
            named.retain(|day| numbered.contains(day));
        }
        named
    }

    /// The named weekdays among the `length` days from `from`.
    fn named(&self, from: Date, length: i32) -> Vec<Date> {
        let mut found = Vec::new();
        for &(place, day) in &self.days {
            let first = day.since(from.weekday());
            let count = (length - first + 6) / 7;
            let at = |week: i32| from.plus(first + week * 7);
            match place {
                0 => found.extend((0..count).map(at)),
                place => {
                    let week = if place > 0 { place - 1 } else { count + place };
                    found.extend((0..count).contains(&week).then(|| at(week)));
                }
            }
        }
        found
    }
}

fn list<T>(text: &str, read: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    text.split(',').map(|item| read(item.trim())).collect()
}

/// A number from 1 to `most`, or from the end.
fn within(text: &str, most: i32) -> Option<i32> {
    let number: i32 = text.parse().ok()?;
    (number != 0 && (-most..=most).contains(&number)).then_some(number)
}

/// A weekday with its place before it, as `-1FR`.
fn numbered(text: &str) -> Option<(i32, Weekday)> {
    let (place, day) = text.split_at_checked(text.len().checked_sub(2)?)?;
    let place = if place.is_empty() {
        0
    } else {
        within(place, 53)?
    };
    Some((place, weekday(day)?))
}

fn weekday(text: &str) -> Option<Weekday> {
    const NAMES: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let at = NAMES
        .iter()
        .position(|name| name.eq_ignore_ascii_case(text.trim()))?;
    Some(Weekday::ALL[at])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(rule: &str, first: (i32, u32, u32), most: usize) -> Vec<(i32, u32, u32)> {
        let first = Date::new(first.0, first.1, first.2).unwrap();
        let rule = Rule::parse(rule).unwrap();
        rule.days(first, &Cell::new(u64::MAX))
            .take(most)
            .map(Date::parts)
            .collect()
    }

    #[test]
    fn days_and_weeks_repeat() {
        assert_eq!(
            days("FREQ=DAILY;INTERVAL=10", (1997, 9, 2), 3),
            [(1997, 9, 2), (1997, 9, 12), (1997, 9, 22)]
        );
        assert_eq!(
            days(
                "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=TU,TH",
                (1997, 9, 2),
                5
            ),
            [
                (1997, 9, 2),
                (1997, 9, 4),
                (1997, 9, 16),
                (1997, 9, 18),
                (1997, 9, 30)
            ]
        );
        // The examples of RFC 5545 that differ by where a week starts.
        assert_eq!(
            days(
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=MO",
                (1997, 8, 5),
                4
            ),
            [(1997, 8, 5), (1997, 8, 10), (1997, 8, 19), (1997, 8, 24)]
        );
        assert_eq!(
            days(
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=SU",
                (1997, 8, 5),
                4
            ),
            [(1997, 8, 5), (1997, 8, 17), (1997, 8, 19), (1997, 8, 31)]
        );
    }

    #[test]
    fn months_repeat_by_number_by_name_and_from_the_end() {
        assert_eq!(
            days("FREQ=MONTHLY", (2026, 1, 31), 3),
            [(2026, 1, 31), (2026, 3, 31), (2026, 5, 31)]
        );
        assert_eq!(
            days("FREQ=MONTHLY;BYMONTHDAY=-1", (2026, 1, 31), 3),
            [(2026, 1, 31), (2026, 2, 28), (2026, 3, 31)]
        );
        assert_eq!(
            days("FREQ=MONTHLY;BYDAY=1SU,-1SU;INTERVAL=2", (1997, 9, 7), 4),
            [(1997, 9, 7), (1997, 9, 28), (1997, 11, 2), (1997, 11, 30)]
        );
        // Friday the 13th, and the last working day.
        assert_eq!(
            days("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13", (1998, 2, 13), 3),
            [(1998, 2, 13), (1998, 3, 13), (1998, 11, 13)]
        );
        assert_eq!(
            days(
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
                (2026, 1, 30),
                3
            ),
            [(2026, 1, 30), (2026, 2, 27), (2026, 3, 31)]
        );
    }

    #[test]
    fn years_repeat() {
        assert_eq!(
            days("FREQ=YEARLY", (2024, 2, 29), 3),
            [(2024, 2, 29), (2028, 2, 29), (2032, 2, 29)]
        );
        assert_eq!(
            days("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", (2026, 11, 26), 2),
            [(2026, 11, 26), (2027, 11, 25)]
        );
        assert_eq!(
            days("FREQ=YEARLY;BYDAY=20MO", (1997, 5, 19), 3),
            [(1997, 5, 19), (1998, 5, 18), (1999, 5, 17)]
        );
    }

    #[test]
    fn what_is_not_known_is_no_rule() {
        for text in [
            "",
            "FREQ=HOURLY",
            "FREQ=YEARLY;BYWEEKNO=20",
            "FREQ=DAILY;INTERVAL=0",
            "FREQ=WEEKLY;BYDAY=XX",
            "FREQ=WEEKLY;BYDAY=ё",
            "BYDAY=MO",
        ] {
            assert_eq!(Rule::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_rule_that_never_matches_ends() {
        assert_eq!(
            days("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", (2026, 1, 1), 9).len(),
            1
        );
        assert!(days("FREQ=DAILY;INTERVAL=4294967295", (2026, 1, 1), 9).len() == 1);
        assert!(days("FREQ=MONTHLY;INTERVAL=2147483647", (2026, 1, 1), 9).len() == 1);
    }
}
