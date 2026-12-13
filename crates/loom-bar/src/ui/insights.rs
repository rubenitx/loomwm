//! What the Insights page draws, as plain values: ranked rows, bar fractions and the sparkline.

use loom_insights::{Summary, format_duration, percent, summary::DayTotal};

/// The period the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Range {
    Today,
    Week,
}

impl Range {
    pub const ALL: [Self; 2] = [Self::Today, Self::Week];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Week => "Last 7 days",
        }
    }

    pub const fn span(self) -> u32 {
        match self {
            Self::Today => 1,
            Self::Week => 7,
        }
    }
}

/// One ranked line: a name, its value, its share of the whole and its bar relative to the top.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub name: String,
    pub value: String,
    pub share: u32,
    pub fraction: f32,
}

/// The smallest bar that is still visible.
const MIN_BAR: f32 = 0.03;

fn fraction(value: u64, max: u64) -> f32 {
    if value == 0 || max == 0 {
        0.0
    } else {
        (value as f32 / max as f32).clamp(MIN_BAR, 1.0)
    }
}

/// `code.exe` shown as `Code`.
pub(crate) fn app_label(exe: &str) -> String {
    let name = exe.strip_suffix(".exe").unwrap_or(exe);
    capitalize(name)
}

/// `focus` shown as `Focus`; `toggle-palette` as `Toggle palette`.
pub(crate) fn command_label(verb: &str) -> String {
    capitalize(&verb.replace('-', " "))
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The `limit` most used apps or workspaces by time.
pub(crate) fn time_rows(
    rows: &[(String, u64)],
    limit: usize,
    label: fn(&str) -> String,
) -> Vec<Row> {
    let total: u64 = rows.iter().map(|(_, secs)| secs).sum();
    let max = rows.iter().map(|(_, secs)| *secs).max().unwrap_or(0);
    rows.iter()
        .take(limit)
        .map(|(name, secs)| Row {
            name: label(name),
            value: format_duration(*secs),
            share: percent(*secs, total),
            fraction: fraction(*secs, max),
        })
        .collect()
}

/// The `limit` most used commands.
pub(crate) fn count_rows(rows: &[(String, u32)], limit: usize) -> Vec<Row> {
    let total: u64 = rows.iter().map(|(_, count)| u64::from(*count)).sum();
    let max = rows
        .iter()
        .map(|(_, count)| u64::from(*count))
        .max()
        .unwrap_or(0);
    rows.iter()
        .take(limit)
        .map(|(name, count)| Row {
            name: command_label(name),
            value: count.to_string(),
            share: percent(u64::from(*count), total),
            fraction: fraction(u64::from(*count), max),
        })
        .collect()
}

/// Heights (0..=1) of the 24 hourly columns; the busiest hour is full height.
pub(crate) fn sparkline(counts: &[u32; 24]) -> [f32; 24] {
    let max = counts.iter().copied().max().unwrap_or(0);
    counts.map(|count| fraction(u64::from(count), u64::from(max)))
}

/// `Mon`..`Sun` for a day number (day 0, 1970-01-01, was a Thursday).
pub(crate) fn weekday(day: i64) -> &'static str {
    ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][day.rem_euclid(7) as usize]
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DayBar {
    pub label: &'static str,
    pub value: String,
    pub fraction: f32,
    pub today: bool,
}

/// One column per day of the range, the last one being today.
pub(crate) fn day_bars(days: &[DayTotal]) -> Vec<DayBar> {
    let max = days.iter().map(|day| day.focus_secs).max().unwrap_or(0);
    days.iter()
        .enumerate()
        .map(|(index, day)| DayBar {
            label: weekday(day.day),
            value: format_duration(day.focus_secs),
            fraction: fraction(day.focus_secs, max),
            today: index + 1 == days.len(),
        })
        .collect()
}

/// The headline cards: focused time, switches and the most used app.
pub(crate) fn headline(summary: &Summary) -> [(String, String); 3] {
    [
        (
            "Focused time".to_owned(),
            format_duration(summary.focus_secs),
        ),
        ("Window switches".to_owned(), summary.switches.to_string()),
        (
            "Top app".to_owned(),
            summary
                .apps
                .first()
                .map_or_else(|| "—".to_owned(), |(name, _)| app_label(name)),
        ),
    ]
}

/// `14:00`, the busiest hour of the range, or a dash.
pub(crate) fn busiest(summary: &Summary) -> String {
    summary
        .busiest_hour()
        .map_or_else(|| "—".to_owned(), |hour| format!("{hour:02}:00"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_ranked_labelled_and_scaled_to_the_top_entry() {
        let rows = time_rows(
            &[
                ("code.exe".into(), 3000),
                ("firefox.exe".into(), 600),
                ("tiny.exe".into(), 1),
            ],
            2,
            app_label,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Code");
        assert_eq!(
            (rows[0].value.as_str(), rows[0].share, rows[0].fraction),
            ("50 min", 83, 1.0)
        );
        assert_eq!(rows[1].share, 17);
        assert!((rows[1].fraction - 0.2).abs() < 1e-6);
        let tiny = time_rows(&[("a.exe".into(), 1000), ("b.exe".into(), 1)], 5, app_label);
        assert_eq!(tiny[1].fraction, MIN_BAR);
        assert!(time_rows(&[], 5, app_label).is_empty());
    }

    #[test]
    fn command_rows_name_verbs_in_words() {
        let rows = count_rows(&[("toggle-palette".into(), 6), ("focus".into(), 3)], 5);
        assert_eq!(rows[0].name, "Toggle palette");
        assert_eq!(
            (rows[0].value.as_str(), rows[0].share, rows[1].fraction),
            ("6", 67, 0.5)
        );
        assert_eq!(app_label("Notepad"), "Notepad");
        assert_eq!(app_label(""), "");
    }

    #[test]
    fn the_sparkline_scales_to_the_busiest_hour_and_keeps_quiet_hours_flat() {
        let mut counts = [0u32; 24];
        counts[9] = 10;
        counts[15] = 5;
        counts[16] = 1;
        let line = sparkline(&counts);
        assert_eq!((line[9], line[15], line[0]), (1.0, 0.5, 0.0));
        assert_eq!(line[16], 0.1);
        assert_eq!(sparkline(&[0; 24]), [0.0; 24]);
    }

    #[test]
    fn weekdays_follow_the_calendar_and_the_last_day_is_marked_today() {
        assert_eq!(weekday(0), "Thu");
        assert_eq!(weekday(4), "Mon");
        assert_eq!(weekday(-1), "Wed");
        let days: Vec<_> = (4..7)
            .map(|day| DayTotal {
                day,
                date: String::new(),
                focus_secs: (day as u64 - 3) * 600,
                switches: 0,
            })
            .collect();
        let bars = day_bars(&days);
        assert_eq!(
            bars.iter().map(|b| b.label).collect::<Vec<_>>(),
            ["Mon", "Tue", "Wed"]
        );
        assert_eq!(bars[2].fraction, 1.0);
        assert!(bars[2].today && !bars[0].today);
        assert_eq!(bars[0].value, "10 min");
    }

    #[test]
    fn headline_and_busiest_hour_fall_back_to_a_dash_without_data() {
        let empty = Summary::default();
        assert_eq!(headline(&empty)[2].1, "—");
        assert_eq!(headline(&empty)[0].1, "< 1 min");
        assert_eq!(busiest(&empty), "—");
        let mut busy = Summary {
            apps: vec![("firefox.exe".into(), 5)],
            ..Summary::default()
        };
        busy.switches_by_hour[14] = 3;
        assert_eq!(headline(&busy)[2].1, "Firefox");
        assert_eq!(busiest(&busy), "14:00");
    }

    #[test]
    fn ranges_cover_today_and_a_week() {
        assert_eq!(Range::ALL.map(Range::span), [1, 7]);
        assert_eq!(Range::Week.label(), "Last 7 days");
    }
}
