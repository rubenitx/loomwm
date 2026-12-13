//! The Markdown report the user exports from the Insights page.

use crate::{
    date::format_date,
    recorder::Data,
    summary::{Summary, format_duration, percent},
};

const TOP: usize = 10;

/// File name of the report for the day `today`.
pub fn file_name(today: i64) -> String {
    format!("loomwm-report-{}.md", format_date(today))
}

/// The report: today, the last seven days with daily totals, and the last thirty.
pub fn markdown(data: &Data, today: i64, version: &str) -> String {
    let mut out = format!(
        "# loomwm activity report\n\nGenerated {} with loomwm {version}. The numbers are collected \
         on this computer only and never leave it.\n",
        format_date(today)
    );
    section(&mut out, "Today", &Summary::of(data, today, 1), false);
    section(&mut out, "Last 7 days", &Summary::of(data, today, 7), true);
    section(
        &mut out,
        "Last 30 days",
        &Summary::of(data, today, 30),
        true,
    );
    out
}

fn section(out: &mut String, title: &str, summary: &Summary, daily: bool) {
    out.push_str(&format!("\n## {title}\n\n"));
    if summary.is_empty() {
        out.push_str("No activity recorded.\n");
        return;
    }
    out.push_str(&format!(
        "- Focused time: {}\n- Window switches: {}\n",
        format_duration(summary.focus_secs),
        summary.switches
    ));
    if let Some(hour) = summary.busiest_hour() {
        out.push_str(&format!(
            "- Busiest hour: {hour:02}:00 ({} switches)\n",
            summary.switches_by_hour[hour]
        ));
    }
    table(
        out,
        "Top apps",
        "App",
        &summary.apps,
        summary.focus_secs,
        true,
    );
    table(
        out,
        "Time per workspace",
        "Workspace",
        &summary.workspaces,
        summary.focus_secs,
        true,
    );
    let commands: Vec<_> = summary
        .commands
        .iter()
        .map(|(n, c)| (n.clone(), u64::from(*c)))
        .collect();
    let total: u64 = commands.iter().map(|(_, count)| count).sum();
    table(
        out,
        "Most used commands",
        "Command",
        &commands,
        total,
        false,
    );
    if daily {
        out.push_str("\n### Daily totals\n\n| Day | Focused | Switches |\n| --- | ---: | ---: |\n");
        for day in summary.days.iter().rev().take(14) {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                day.date,
                format_duration(day.focus_secs),
                day.switches
            ));
        }
    }
}

fn table(
    out: &mut String,
    title: &str,
    head: &str,
    rows: &[(String, u64)],
    total: u64,
    time: bool,
) {
    if rows.is_empty() {
        return;
    }
    let (value, share) = if time {
        ("Time", "Share")
    } else {
        ("Uses", "Share")
    };
    out.push_str(&format!(
        "\n### {title}\n\n| {head} | {value} | {share} |\n| --- | ---: | ---: |\n"
    ));
    for (name, amount) in rows.iter().take(TOP) {
        let shown = if time {
            format_duration(*amount)
        } else {
            amount.to_string()
        };
        out.push_str(&format!(
            "| {} | {shown} | {}% |\n",
            escape(name),
            percent(*amount, total)
        ));
    }
}

fn escape(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::DayStats;

    fn data() -> Data {
        let mut data = Data::default();
        let mut stats = DayStats {
            focus_secs: 7500,
            switches: 12,
            ..DayStats::default()
        };
        stats.apps.insert("code.exe".into(), 6000);
        stats.apps.insert("we|rd.exe".into(), 1500);
        stats.workspaces.insert("1".into(), 7500);
        stats.commands.insert("focus".into(), 8);
        stats.switches_by_hour[14] = 12;
        data.days.insert(format_date(100), stats);
        data
    }

    #[test]
    fn the_report_lists_today_the_week_and_the_month_with_tables() {
        let text = markdown(&data(), 100, "0.1.0");
        assert!(text.starts_with("# loomwm activity report\n"));
        assert!(text.contains("Generated 1970-04-11 with loomwm 0.1.0"));
        for heading in [
            "## Today",
            "## Last 7 days",
            "## Last 30 days",
            "### Top apps",
            "### Daily totals",
        ] {
            assert!(text.contains(heading), "{heading}");
        }
        assert!(text.contains("- Focused time: 2 h 05 min"));
        assert!(text.contains("- Busiest hour: 14:00 (12 switches)"));
        assert!(text.contains("| code.exe | 1 h 40 min | 80% |"));
        assert!(text.contains("| we\\|rd.exe | 25 min | 20% |"));
        assert!(text.contains("| focus | 8 | 100% |"));
        assert!(text.contains("| 1970-04-11 | 2 h 05 min | 12 |"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn an_empty_store_still_yields_a_readable_report() {
        let text = markdown(&Data::default(), 5, "0.1.0");
        assert_eq!(text.matches("No activity recorded.").count(), 3);
        assert!(!text.contains("| --- |"));
    }

    #[test]
    fn the_file_name_carries_the_date() {
        assert_eq!(file_name(100), "loomwm-report-1970-04-11.md");
    }
}
