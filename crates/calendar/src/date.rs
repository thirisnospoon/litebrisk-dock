//! Days and clock times of the Gregorian calendar.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// How many days after `other` it comes, 0 to 6.
    #[must_use]
    pub fn since(self, other: Self) -> i32 {
        (self as i32 - other as i32).rem_euclid(7)
    }
}

/// A day, as the number of days since 1 January 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(i32);

impl Date {
    /// `None` when there is no such day, or its year does not have four digits.
    #[must_use]
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let valid = (1000..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in(year, month)).contains(&day);
        valid.then(|| Self::count(year, month, day))
    }

    /// Howard Hinnant's `days_from_civil`: years begin in March, so the leap day is the last.
    fn count(year: i32, month: u32, day: u32) -> Self {
        let year = year - i32::from(month <= 2);
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let month = (month as i32 + 9) % 12;
        let of_year = (153 * month + 2) / 5 + day as i32 - 1;
        let days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
        Self(era * 146_097 + days - 719_468)
    }

    /// The year, the month and the day.
    #[must_use]
    pub fn parts(self) -> (i32, u32, u32) {
        let days = self.0 + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        let year = year + era * 400 + i32::from(month <= 2);
        (year, month as u32, day as u32)
    }

    #[must_use]
    pub fn weekday(self) -> Weekday {
        // 1 January 1970 was a Thursday.
        Weekday::ALL[(self.0 + 3).rem_euclid(7) as usize]
    }

    #[must_use]
    pub fn plus(self, days: i32) -> Self {
        Self(self.0.saturating_add(days))
    }

    /// How many days after `other` it is.
    #[must_use]
    pub fn since(self, other: Self) -> i32 {
        self.0 - other.0
    }

    #[must_use]
    pub fn first_of_month(self) -> Self {
        let (_, _, day) = self.parts();
        self.plus(1 - day as i32)
    }

    /// The same day `by` months later, or the last of a shorter month.
    #[must_use]
    pub fn plus_months(self, by: i32) -> Self {
        let (year, month, day) = self.parts();
        let months = year * 12 + month as i32 - 1 + by;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
        Self::count(year, month, day.min(days_in(year, month)))
    }

    /// The last day not after it that is a `day`.
    #[must_use]
    pub fn back_to(self, day: Weekday) -> Self {
        self.plus(-self.weekday().since(day))
    }
}

pub(crate) fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A day and a time on the clock, without a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Civil {
    pub date: Date,
    /// Seconds since midnight.
    pub seconds: u32,
}

impl Civil {
    const DAY: i64 = 86_400;

    #[must_use]
    pub fn midnight(date: Date) -> Self {
        Self { date, seconds: 0 }
    }

    /// Seconds since 1970, as if the clock showed UTC.
    #[must_use]
    pub fn as_utc(self) -> i64 {
        i64::from(self.date.0) * Self::DAY + i64::from(self.seconds)
    }

    /// The reverse of [`as_utc`](Self::as_utc).
    #[must_use]
    pub fn from_utc(moment: i64) -> Self {
        let days = moment.div_euclid(Self::DAY);
        Self {
            date: Date(i32::try_from(days).unwrap_or(if days < 0 {
                i32::MIN / 2
            } else {
                i32::MAX / 2
            })),
            seconds: moment.rem_euclid(Self::DAY) as u32,
        }
    }

    /// Hours and minutes.
    #[must_use]
    pub fn time(self) -> (u32, u32) {
        (self.seconds / 3600, self.seconds / 60 % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_and_named() {
        assert_eq!(Date::new(1970, 1, 1), Some(Date(0)));
        let eve = Date::new(2026, 12, 24).unwrap();
        assert_eq!(eve.weekday(), Weekday::Thursday);
        assert_eq!(eve.parts(), (2026, 12, 24));
        assert_eq!(Date::new(2026, 2, 29), None);
        assert_eq!(
            Date::new(2028, 2, 29).unwrap().plus(1).parts(),
            (2028, 3, 1)
        );
        let mut day = Date::new(1899, 12, 31).unwrap();
        for _ in 0..80_000 {
            let (year, month, of_month) = day.parts();
            assert_eq!(Date::new(year, month, of_month), Some(day));
            day = day.plus(1);
        }
    }

    #[test]
    fn months_are_stepped_through() {
        let last = Date::new(2026, 1, 31).unwrap();
        assert_eq!(last.plus_months(1).parts(), (2026, 2, 28));
        assert_eq!(last.plus_months(-2).parts(), (2025, 11, 30));
        assert_eq!(last.first_of_month().parts(), (2026, 1, 1));
        assert_eq!(last.back_to(Weekday::Monday).parts(), (2026, 1, 26));
        assert_eq!(last.back_to(Weekday::Saturday), last);
    }

    #[test]
    fn clock_times_before_1970_are_in_their_day() {
        let at = Civil::from_utc(-1);
        assert_eq!((at.date.parts(), at.time()), ((1969, 12, 31), (23, 59)));
        assert_eq!(at.as_utc(), -1);
    }
}
