//! Calendar arithmetic on day numbers (days since 1970-01-01), without a date library.

/// The proleptic Gregorian date of a day number.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day number of a date.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DD`, the key of a day in the stored file.
pub fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The day number of a `YYYY-MM-DD` key, or `None` for anything else.
pub fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    (civil_from_days(days) == (year, month, day)).then_some(days)
}

/// A moment in time with the local UTC offset, so day and hour buckets follow the user's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Seconds since the Unix epoch.
    pub unix: i64,
    /// Local time minus UTC, in seconds.
    pub utc_offset: i32,
}

impl Moment {
    fn local(self) -> i64 {
        self.unix + i64::from(self.utc_offset)
    }

    /// The local day number.
    pub fn day(self) -> i64 {
        self.local().div_euclid(86_400)
    }

    /// The local hour, 0..=23.
    pub fn hour(self) -> usize {
        (self.local().rem_euclid(86_400) / 3600) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_numbers_round_trip_through_dates_across_leap_years() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(19_782), "2024-02-29");
        assert_eq!(parse_date("2024-02-29"), Some(19_782));
        for day in (-800..40_000).step_by(37) {
            assert_eq!(parse_date(&format_date(day)), Some(day));
        }
    }

    #[test]
    fn parse_date_rejects_everything_that_is_not_a_real_date() {
        for text in [
            "",
            "2024",
            "2024-13-01",
            "2023-02-29",
            "2024-02-30",
            "a-b-c",
            "2024-01-01-01",
        ] {
            assert_eq!(parse_date(text), None, "{text}");
        }
    }

    #[test]
    fn moment_buckets_follow_the_local_offset() {
        let utc = Moment {
            unix: 86_400 + 23 * 3600 + 59,
            utc_offset: 0,
        };
        assert_eq!((utc.day(), utc.hour()), (1, 23));
        let east = Moment {
            utc_offset: 3600,
            ..utc
        };
        assert_eq!((east.day(), east.hour()), (2, 0));
        let west = Moment {
            utc_offset: -86_400,
            ..utc
        };
        assert_eq!((west.day(), west.hour()), (0, 23));
    }
}
