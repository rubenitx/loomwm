//! Read side of the store: totals and rankings over the last days, ready to draw or write.

use crate::{date::format_date, recorder::Data};

/// One day of the range, present even when nothing happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayTotal {
    pub day: i64,
    pub date: String,
    pub focus_secs: u64,
    pub switches: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Oldest first, ending with the last day of the range.
    pub days: Vec<DayTotal>,
    pub focus_secs: u64,
    pub switches: u32,
    /// Most used first; ties by name.
    pub apps: Vec<(String, u64)>,
    pub workspaces: Vec<(String, u64)>,
    pub commands: Vec<(String, u32)>,
    pub switches_by_hour: [u32; 24],
}

impl Summary {
    /// The `span` days ending at `today` (so `1` is today alone).
    pub fn of(data: &Data, today: i64, span: u32) -> Self {
        let mut summary = Self::default();
        let mut apps = std::collections::BTreeMap::<&str, u64>::new();
        let mut workspaces = std::collections::BTreeMap::<&str, u64>::new();
        let mut commands = std::collections::BTreeMap::<&str, u32>::new();
        for day in (today - i64::from(span.max(1)) + 1)..=today {
            let date = format_date(day);
            let stats = data
                .days
                .iter()
                .find(|(key, _)| **key == date)
                .map(|(_, s)| s);
            let Some(stats) = stats else {
                summary.days.push(DayTotal {
                    day,
                    date,
                    focus_secs: 0,
                    switches: 0,
                });
                continue;
            };
            summary.focus_secs += stats.focus_secs;
            summary.switches += stats.switches;
            for (name, secs) in &stats.apps {
                *apps.entry(name).or_default() += secs;
            }
            for (name, secs) in &stats.workspaces {
                *workspaces.entry(name).or_default() += secs;
            }
            for (name, count) in &stats.commands {
                *commands.entry(name).or_default() += count;
            }
            for (total, hour) in summary
                .switches_by_hour
                .iter_mut()
                .zip(stats.switches_by_hour)
            {
                *total += hour;
            }
            summary.days.push(DayTotal {
                day,
                date,
                focus_secs: stats.focus_secs,
                switches: stats.switches,
            });
        }
        summary.apps = ranked(apps);
        summary.workspaces = ranked(workspaces);
        summary.commands = ranked(commands);
        summary
    }

    /// The local hour with the most switches, when there were any.
    pub fn busiest_hour(&self) -> Option<usize> {
        self.switches_by_hour
            .iter()
            .enumerate()
            .max_by_key(|&(hour, count)| (*count, std::cmp::Reverse(hour)))
            .filter(|&(_, count)| *count > 0)
            .map(|(hour, _)| hour)
    }

    pub fn is_empty(&self) -> bool {
        self.focus_secs == 0 && self.switches == 0 && self.commands.is_empty()
    }
}

fn ranked<V: Ord + Copy>(map: std::collections::BTreeMap<&str, V>) -> Vec<(String, V)> {
    let mut rows: Vec<_> = map
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// `2 h 05 min`, `12 min`, `< 1 min`.
pub fn format_duration(secs: u64) -> String {
    let minutes = secs / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "< 1 min".to_owned(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

/// The share of `part` in `total`, as a whole percent (0 when there is no total).
pub fn percent(part: u64, total: u64) -> u32 {
    (part * 100 + total / 2).checked_div(total).unwrap_or(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::DayStats;

    fn data() -> Data {
        let mut data = Data::default();
        let mut one = DayStats {
            focus_secs: 3600,
            switches: 10,
            ..DayStats::default()
        };
        one.apps.insert("code.exe".into(), 3000);
        one.apps.insert("firefox.exe".into(), 600);
        one.workspaces.insert("1".into(), 3600);
        one.commands.insert("focus".into(), 4);
        one.switches_by_hour[9] = 6;
        one.switches_by_hour[15] = 4;
        let mut two = DayStats {
            focus_secs: 1200,
            switches: 3,
            ..DayStats::default()
        };
        two.apps.insert("firefox.exe".into(), 1200);
        two.workspaces.insert("2".into(), 1200);
        two.commands.insert("focus".into(), 1);
        two.commands.insert("workspace".into(), 9);
        two.switches_by_hour[15] = 3;
        data.days.insert(format_date(10), one);
        data.days.insert(format_date(12), two);
        data
    }

    #[test]
    fn a_range_totals_ranks_and_lists_every_day_including_empty_ones() {
        let summary = Summary::of(&data(), 12, 7);
        assert_eq!(summary.days.len(), 7);
        assert_eq!(summary.days[0].day, 6);
        assert_eq!(summary.days[6].date, format_date(12));
        assert_eq!(summary.days[5].focus_secs, 0);
        assert_eq!((summary.focus_secs, summary.switches), (4800, 13));
        assert_eq!(summary.apps[0], ("code.exe".to_owned(), 3000));
        assert_eq!(summary.apps[1], ("firefox.exe".to_owned(), 1800));
        assert_eq!(
            summary.workspaces,
            [("1".to_owned(), 3600), ("2".to_owned(), 1200)]
        );
        assert_eq!(
            summary.commands,
            [("workspace".to_owned(), 9), ("focus".to_owned(), 5)]
        );
        assert_eq!(summary.switches_by_hour[15], 7);
        assert_eq!(summary.busiest_hour(), Some(15));
    }

    #[test]
    fn today_alone_ignores_older_days_and_an_empty_range_is_empty() {
        let today = Summary::of(&data(), 12, 1);
        assert_eq!(
            (today.days.len(), today.focus_secs, today.switches),
            (1, 1200, 3)
        );
        let none = Summary::of(&data(), 20, 3);
        assert!(none.is_empty());
        assert_eq!(none.busiest_hour(), None);
        assert_eq!(Summary::of(&data(), 12, 0).days.len(), 1);
    }

    #[test]
    fn durations_and_percentages_read_naturally() {
        assert_eq!(format_duration(0), "< 1 min");
        assert_eq!(format_duration(59), "< 1 min");
        assert_eq!(format_duration(60 * 12), "12 min");
        assert_eq!(format_duration(3600 * 2 + 60 * 5), "2 h 05 min");
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(2, 3), 67);
        assert_eq!(percent(5, 0), 0);
    }
}
