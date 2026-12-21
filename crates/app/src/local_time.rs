//! The server's timestamps in the viewer's own time zone, worded as the design does
//! ("Today at 10:24").

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// a calendar day
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    year: i64,
    /// 1 to 12
    month: i64,
    day: i64,
}

impl Day {
    /// days since 1970-01-01, for telling which days are neighbours
    /// (Howard Hinnant's `days_from_civil`)
    fn number(self) -> i64 {
        let year = self.year - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((self.month + 9) % 12) + 2) / 5 + self.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// "Today", "Yesterday" or the date
    pub fn label(self, today: Day) -> String {
        match today.number() - self.number() {
            0 => "Today".into(),
            1 => "Yesterday".into(),
            _ => {
                let month = MONTHS[(self.month - 1).clamp(0, 11) as usize];
                format!("{} {month} {}", self.day, self.year)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub day: Day,
    hour: i64,
    minute: i64,
}

impl LocalTime {
    /// `millis` since 1970, in the viewer's time zone as it was at that moment
    #[cfg(target_arch = "wasm32")]
    pub fn from_millis(millis: i64) -> Self {
        let date = js_sys::Date::new(&(millis as f64).into());
        Self {
            day: Day {
                year: date.get_full_year().into(),
                month: i64::from(date.get_month()) + 1,
                day: date.get_date().into(),
            },
            hour: date.get_hours().into(),
            minute: date.get_minutes().into(),
        }
    }

    /// `millis` since 1970, in the viewer's time zone as it was at that moment
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_millis(millis: i64) -> Self {
        let local = jiff::Timestamp::from_millisecond(millis)
            .unwrap_or_default()
            .to_zoned_datetime(jiff::tz::TimeZone::system());
        Self {
            day: Day {
                year: local.year().into(),
                month: local.month().into(),
                day: local.day().into(),
            },
            hour: local.hour().into(),
            minute: local.minute().into(),
        }
    }

    pub fn now() -> Self {
        Self::from_millis(crate::now_millis())
    }

    pub fn clock(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// "Today at 10:24"
    pub fn label(self, today: Day) -> String {
        format!("{} at {}", self.day.label(today), self.clock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn day(year: i64, month: i64, day: i64) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn day_numbers() {
        assert_eq!(day(1970, 1, 1).number(), 0);
        assert_eq!(day(2000, 3, 1).number(), 11_017);
        assert_eq!(day(1969, 12, 31).number(), -1);
    }

    #[test]
    fn labels_days() {
        let today = day(2027, 1, 1);
        assert_eq!(today.label(today), "Today");
        assert_eq!(day(2026, 12, 31).label(today), "Yesterday");
        assert_eq!(day(2026, 12, 30).label(today), "30 December 2026");
        assert_eq!(day(2027, 1, 2).label(today), "2 January 2027");
        // across a leap day
        assert_eq!(day(2028, 2, 29).label(day(2028, 3, 1)), "Yesterday");
        assert_eq!(day(2027, 2, 28).label(day(2027, 3, 1)), "Yesterday");
    }

    #[test]
    fn labels_times() {
        let time = LocalTime {
            day: day(2026, 12, 2),
            hour: 9,
            minute: 5,
        };
        assert_eq!(time.clock(), "09:05");
        assert_eq!(time.label(day(2026, 12, 2)), "Today at 09:05");
    }
}
