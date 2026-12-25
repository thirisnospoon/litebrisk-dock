//! Calendars as other programs publish them (RFC 5545, `.ics`): the events, how they repeat,
//! and what falls on which day. No I/O; the clock here comes from the caller, other time zones
//! from the file.
//!
//! What is read is what calendars for people use. A rule with a part this does not know, such
//! as numbered weeks, shows its first event only rather than wrong ones.

mod date;
mod ics;
mod repeat;
mod zone;

pub use date::{Civil, Date, Weekday};
pub use ics::{Calendar, parse};

/// The clock on this PC.
pub trait Here {
    /// The moment, in seconds since 1970, at which it shows `at`.
    fn moment(&self, at: Civil) -> i64;
    /// What it shows at a moment.
    fn clock(&self, moment: i64) -> Civil;
}

/// An event on the clock here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub title: String,
    /// The first day; for an all-day event at 0:00.
    pub start: Civil,
    /// When it is over: for an all-day event 0:00 of the day after the last.
    pub end: Civil,
    pub all_day: bool,
}

impl Occurrence {
    /// Whether any of it is on `day`.
    #[must_use]
    pub fn is_on(&self, day: Date) -> bool {
        let begins = Civil::midnight(day);
        let ends = Civil::midnight(day.plus(1));
        self.start < ends && (self.end > begins || (self.end == self.start && self.start == begins))
    }
}
