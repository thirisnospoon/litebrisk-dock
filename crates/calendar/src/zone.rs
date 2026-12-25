//! Time zones, as a calendar's file describes them.

use std::cell::Cell;

use crate::date::Civil;
use crate::repeat::Rule;

/// The most changes kept: two a year since 1601, where Outlook begins.
const MOST_CHANGES: usize = 1500;
/// The most rules in one zone.
const MOST_SHIFTS: usize = 256;

/// One rule of a zone: when it goes to another offset.
#[derive(Debug, Default)]
pub(crate) struct Shift {
    /// On the clock before the change.
    pub(crate) start: Option<Civil>,
    pub(crate) from: Option<i64>,
    pub(crate) to: Option<i64>,
    pub(crate) rule: Option<Rule>,
    pub(crate) more: Vec<Civil>,
}

#[derive(Debug, Default)]
pub(crate) struct Draft {
    pub(crate) name: String,
    shifts: Vec<Shift>,
}

impl Draft {
    pub(crate) fn add(&mut self, shift: Shift) {
        if self.shifts.len() < MOST_SHIFTS {
            self.shifts.push(shift);
        }
    }

    pub(crate) fn finish(self, steps: &Cell<u64>) -> Option<Zone> {
        let mut changes: Vec<Change> = Vec::new();
        for shift in self.shifts {
            let (Some(start), Some(from), Some(to)) = (shift.start, shift.from, shift.to) else {
                continue;
            };
            let mut add = |at: Civil| {
                changes.push(Change {
                    at: at.as_utc(),
                    from,
                    to,
                });
            };
            match &shift.rule {
                Some(rule) => {
                    let until = rule.until_moment();
                    rule.days(start.date, steps)
                        .take(rule.count.map_or(usize::MAX, |count| count as usize))
                        .map(|date| Civil { date, ..start })
                        .take_while(|at| until.is_none_or(|until| at.as_utc() - from <= until))
                        .take(MOST_CHANGES)
                        .for_each(&mut add);
                }
                None => add(start),
            }
            shift.more.into_iter().take(MOST_CHANGES).for_each(add);
        }
        changes.sort_by_key(|change| change.at);
        let before = changes.first()?.from;
        Some(Zone { before, changes })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    /// On the clock before it, as if that were UTC.
    at: i64,
    from: i64,
    to: i64,
}

/// How far the clock of a zone is ahead of UTC, at every time.
#[derive(Debug, Clone)]
pub(crate) struct Zone {
    before: i64,
    changes: Vec<Change>,
}

impl Zone {
    /// The moment of a clock time. Of an hour that comes twice the first is meant.
    pub(crate) fn moment(&self, at: Civil) -> i64 {
        let local = at.as_utc();
        let gone = self
            .changes
            .partition_point(|change| change.at + (change.to - change.from).min(0) <= local);
        // Back an hour, the clock shows the hour before the change again.
        let offset = match gone.checked_sub(1).map(|last| self.changes[last]) {
            Some(change) if local < change.at => change.from,
            Some(change) => change.to,
            None => self.before,
        };
        local - offset
    }
}

/// `+0200` or `-053000`, in seconds.
pub(crate) fn offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.trim().split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if !matches!(digits.len(), 4 | 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize| -> i64 {
        digits
            .get(from..from + 2)
            .and_then(|part| part.parse().ok())
            .unwrap_or(0)
    };
    Some(sign * (part(0) * 3600 + part(2) * 60 + part(4)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::Date;

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Civil {
        Civil {
            date: Date::new(year, month, day).unwrap(),
            seconds: hour * 3600 + minute * 60,
        }
    }

    fn new_york() -> Zone {
        let mut draft = Draft::default();
        for (start, from, to, rule) in [
            (
                at(2007, 3, 11, 2, 0),
                "-0500",
                "-0400",
                "BYMONTH=3;BYDAY=2SU",
            ),
            (
                at(2007, 11, 4, 2, 0),
                "-0400",
                "-0500",
                "BYMONTH=11;BYDAY=1SU",
            ),
        ] {
            draft.add(Shift {
                start: Some(start),
                from: offset(from),
                to: offset(to),
                rule: Rule::parse(&format!("FREQ=YEARLY;{rule}")),
                more: Vec::new(),
            });
        }
        draft.finish(&Cell::new(u64::MAX)).unwrap()
    }

    #[test]
    fn offsets_follow_the_rules() {
        let zone = new_york();
        let ahead = |when: Civil| (when.as_utc() - zone.moment(when)) / 3600;
        assert_eq!(ahead(at(2026, 12, 24, 12, 0)), -5);
        assert_eq!(ahead(at(2026, 7, 1, 12, 0)), -4);
        assert_eq!(ahead(at(2026, 3, 8, 1, 59)), -5);
        assert_eq!(ahead(at(2026, 3, 8, 3, 0)), -4);
        assert_eq!(ahead(at(2000, 7, 1, 0, 0)), -5);
        // The hour that comes twice, and the first after it.
        assert_eq!(ahead(at(2026, 11, 1, 1, 30)), -4);
        assert_eq!(ahead(at(2026, 11, 1, 2, 0)), -5);
    }

    #[test]
    fn offsets_are_read() {
        assert_eq!(offset("+0530"), Some(19_800));
        assert_eq!(offset("-013015"), Some(-5415));
        for bad in ["", "0200", "+2", "+02ё", "+02:00"] {
            assert_eq!(offset(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_zone_without_a_rule_is_none() {
        assert!(Draft::default().finish(&Cell::new(1)).is_none());
    }
}
