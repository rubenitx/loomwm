//! Pure aggregation: focus intervals, window switches and commands folded into per-day totals.
//!
//! Nothing here reads a clock or a file. The caller reports each focus change (the only moment
//! the state changes, so nothing polls) together with how long the user has been idle.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::date::{Moment, format_date, parse_date};

/// Days kept, today included.
pub const RETENTION_DAYS: i64 = 30;
/// Distinct apps kept per day; the least used are dropped beyond it.
pub const MAX_APPS_PER_DAY: usize = 64;
/// Distinct commands kept per day.
pub const MAX_COMMANDS_PER_DAY: usize = 64;
/// Longer without input than this, and the time since the last input is not counted as focused.
pub const IDLE_AFTER_SECS: u64 = 60;

const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DayStats {
    pub focus_secs: u64,
    /// Seconds focused per executable name.
    pub apps: BTreeMap<String, u64>,
    /// Seconds focused per workspace name.
    pub workspaces: BTreeMap<String, u64>,
    pub switches: u32,
    /// Window switches per local hour of the day.
    pub switches_by_hour: [u32; 24],
    /// Commands executed, by verb (`focus`, `workspace`, ...).
    pub commands: BTreeMap<String, u32>,
}

/// What is stored in `insights.json`: totals per local day, keyed `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub version: u32,
    pub days: BTreeMap<String, DayStats>,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: SCHEMA,
            days: BTreeMap::new(),
        }
    }
}

impl Data {
    /// Parses a stored file; anything unreadable or from a newer schema yields an empty store.
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str::<Self>(text)
            .ok()
            .filter(|data| data.version <= SCHEMA)
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Drops days outside the retention window and bounds every day's maps.
    pub fn prune(&mut self, today: i64) {
        let oldest = today - (RETENTION_DAYS - 1);
        self.days.retain(|key, _| {
            parse_date(key).is_some_and(|day| (oldest..=today + 1).contains(&day))
        });
        for stats in self.days.values_mut() {
            cap(&mut stats.apps, MAX_APPS_PER_DAY);
            cap(&mut stats.commands, MAX_COMMANDS_PER_DAY);
            cap(&mut stats.workspaces, MAX_APPS_PER_DAY);
        }
    }

    fn day_mut(&mut self, day: i64) -> &mut DayStats {
        self.days.entry(format_date(day)).or_default()
    }
}

fn cap<V: Ord + Copy>(map: &mut BTreeMap<String, V>, limit: usize) {
    if map.len() <= limit {
        return;
    }
    let mut ranked: Vec<_> = map
        .iter()
        .map(|(name, value)| (*value, name.clone()))
        .collect();
    ranked.sort_by(|a, b| b.cmp(a));
    for (_, name) in ranked.into_iter().skip(limit) {
        map.remove(&name);
    }
}

/// Name under which time of a window without a known executable is recorded.
pub const UNKNOWN_APP: &str = "unknown";

fn app_key(app: &str) -> String {
    let app = app.trim();
    if app.is_empty() {
        UNKNOWN_APP.to_owned()
    } else {
        app.to_owned()
    }
}

/// The window that has the focus, as the daemon knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub window: u64,
    /// Executable name, such as `firefox.exe`.
    pub app: String,
    pub workspace: String,
}

struct Open {
    focus: Focus,
    since: i64,
}

/// Folds events into [`Data`]. While disabled it records nothing.
pub struct Recorder {
    data: Data,
    enabled: bool,
    open: Option<Open>,
    started: bool,
    dirty: bool,
}

impl Recorder {
    pub fn new(data: Data, enabled: bool) -> Self {
        Self {
            data,
            enabled,
            open: None,
            started: false,
            dirty: false,
        }
    }

    pub fn data(&self) -> &Data {
        &self.data
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Reports whether there is anything to save, and resets the flag.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn set_enabled(&mut self, enabled: bool, now: Moment, idle_secs: u64) {
        if self.enabled && !enabled {
            self.close(now, idle_secs);
            self.open = None;
        }
        self.enabled = enabled;
        if !enabled {
            self.started = false;
        }
    }

    /// The focus moved to `focus` (`None`: nothing managed has it). Repeating the current
    /// focus costs a comparison. `idle_secs` is the time since the last keyboard or mouse input.
    pub fn observe(&mut self, now: Moment, idle_secs: u64, focus: Option<Focus>) {
        if !self.enabled || self.open.as_ref().map(|open| &open.focus) == focus.as_ref() {
            return;
        }
        let previous = self.open.as_ref().map(|open| open.focus.window);
        self.close(now, idle_secs);
        let switched = self.started
            && focus
                .as_ref()
                .is_some_and(|next| previous != Some(next.window));
        if switched {
            let stats = self.data.day_mut(now.day());
            stats.switches += 1;
            stats.switches_by_hour[now.hour()] += 1;
            self.dirty = true;
        }
        self.started = true;
        self.open = focus.map(|focus| Open {
            focus,
            since: now.unix,
        });
    }

    /// A command ran; only its verb is kept.
    pub fn command(&mut self, now: Moment, verb: &str) {
        if !self.enabled || verb.is_empty() {
            return;
        }
        *self
            .data
            .day_mut(now.day())
            .commands
            .entry(verb.to_owned())
            .or_default() += 1;
        self.dirty = true;
    }

    /// Counts the focus interval still open up to `now` and starts a new one, so saved and
    /// displayed totals include the current window.
    pub fn settle(&mut self, now: Moment, idle_secs: u64) {
        if !self.enabled {
            return;
        }
        self.close(now, idle_secs);
        if let Some(open) = &mut self.open {
            open.since = now.unix;
        }
    }

    pub fn clear(&mut self, now: Moment) {
        self.data = Data::default();
        self.dirty = true;
        if let Some(open) = &mut self.open {
            open.since = now.unix;
        }
    }

    fn close(&mut self, now: Moment, idle_secs: u64) {
        let Some(open) = &self.open else { return };
        let idle = i64::try_from(idle_secs).unwrap_or(i64::MAX);
        let end = if idle_secs > IDLE_AFTER_SECS {
            now.unix.saturating_sub(idle)
        } else {
            now.unix
        };
        let end = end.min(now.unix);
        let (focus, mut start) = (open.focus.clone(), open.since);
        let offset = i64::from(now.utc_offset);
        while start < end {
            let day = (start + offset).div_euclid(86_400);
            let day_end = (day + 1) * 86_400 - offset;
            let chunk = end.min(day_end);
            let secs = (chunk - start) as u64;
            let stats = self.data.day_mut(day);
            stats.focus_secs += secs;
            *stats.apps.entry(app_key(&focus.app)).or_default() += secs;
            *stats.workspaces.entry(focus.workspace.clone()).or_default() += secs;
            self.dirty = true;
            start = chunk;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn at(unix: i64) -> Moment {
        Moment {
            unix,
            utc_offset: 0,
        }
    }

    #[test]
    fn a_window_without_an_app_name_is_recorded_as_unknown() {
        let mut r = recorder();
        r.observe(at(0), 0, focus(1, "", "1"));
        r.observe(at(10), 0, None);
        let apps = today(&r, 0).apps;
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[UNKNOWN_APP], 10);
    }

    fn focus(window: u64, app: &str, workspace: &str) -> Option<Focus> {
        Some(Focus {
            window,
            app: app.into(),
            workspace: workspace.into(),
        })
    }

    fn recorder() -> Recorder {
        Recorder::new(Data::default(), true)
    }

    fn today(r: &Recorder, day: i64) -> DayStats {
        r.data()
            .days
            .get(&format_date(day))
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn focused_time_goes_to_the_app_and_workspace_that_had_the_focus() {
        let mut r = recorder();
        r.observe(at(1000), 0, focus(1, "code.exe", "1"));
        r.observe(at(1600), 0, focus(2, "firefox.exe", "2"));
        r.observe(at(1700), 0, focus(1, "code.exe", "1"));
        r.observe(at(1900), 0, None);
        let stats = today(&r, 0);
        assert_eq!(stats.focus_secs, 900);
        assert_eq!(stats.apps["code.exe"], 800);
        assert_eq!(stats.apps["firefox.exe"], 100);
        assert_eq!(stats.workspaces["1"], 800);
        assert_eq!(stats.workspaces["2"], 100);
    }

    #[test]
    fn switches_count_window_changes_but_not_the_first_focus_or_a_repeat() {
        let mut r = recorder();
        r.observe(at(10), 0, focus(1, "a.exe", "1"));
        r.observe(at(20), 0, focus(1, "a.exe", "1"));
        assert_eq!(today(&r, 0).switches, 0);
        r.observe(at(3600 + 5), 0, focus(2, "b.exe", "1"));
        r.observe(at(3600 + 9), 0, focus(1, "a.exe", "1"));
        let stats = today(&r, 0);
        assert_eq!(stats.switches, 2);
        assert_eq!(stats.switches_by_hour[1], 2);
        assert_eq!(stats.switches_by_hour.iter().sum::<u32>(), 2);
    }

    #[test]
    fn moving_a_window_to_another_workspace_splits_time_without_a_switch() {
        let mut r = recorder();
        r.observe(at(0), 0, focus(1, "a.exe", "1"));
        r.observe(at(30), 0, focus(1, "a.exe", "3"));
        r.observe(at(50), 0, None);
        let stats = today(&r, 0);
        assert_eq!(
            (stats.switches, stats.workspaces["1"], stats.workspaces["3"]),
            (0, 30, 20)
        );
    }

    #[test]
    fn time_after_the_last_input_is_not_counted_when_the_user_was_idle() {
        let mut r = recorder();
        r.observe(at(0), 0, focus(1, "a.exe", "1"));
        r.settle(at(300), 240);
        assert_eq!(today(&r, 0).focus_secs, 60);
        r.settle(at(600), 30);
        assert_eq!(today(&r, 0).focus_secs, 360);
        r.observe(at(10_000), 9_000, None);
        assert_eq!(today(&r, 0).focus_secs, 360 + 400);
    }

    #[test]
    fn an_interval_across_midnight_is_split_between_both_days() {
        let mut r = recorder();
        r.observe(at(DAY - 100), 0, focus(1, "a.exe", "1"));
        r.observe(at(DAY + 50), 0, None);
        assert_eq!(today(&r, 0).focus_secs, 100);
        assert_eq!(today(&r, 1).focus_secs, 50);
        let mut east = recorder();
        let moment = |unix| Moment {
            unix,
            utc_offset: 3600,
        };
        east.observe(moment(DAY - 3600 - 10), 0, focus(1, "a.exe", "1"));
        east.observe(moment(DAY - 3600 + 20), 0, None);
        assert_eq!(
            (today(&east, 0).focus_secs, today(&east, 1).focus_secs),
            (10, 20)
        );
    }

    #[test]
    fn commands_are_counted_by_verb_and_empty_verbs_are_ignored() {
        let mut r = recorder();
        r.command(at(5), "focus");
        r.command(at(6), "focus");
        r.command(at(7), "workspace");
        r.command(at(8), "");
        let stats = today(&r, 0);
        assert_eq!(stats.commands["focus"], 2);
        assert_eq!(stats.commands["workspace"], 1);
        assert_eq!(stats.commands.len(), 2);
    }

    #[test]
    fn a_disabled_recorder_records_nothing_and_closes_the_open_interval_when_switched_off() {
        let mut r = Recorder::new(Data::default(), false);
        r.observe(at(0), 0, focus(1, "a.exe", "1"));
        r.command(at(1), "focus");
        r.settle(at(100), 0);
        assert!(r.data().days.is_empty());
        assert!(!r.take_dirty());
        r.set_enabled(true, at(100), 0);
        r.observe(at(100), 0, focus(1, "a.exe", "1"));
        r.set_enabled(false, at(160), 0);
        r.observe(at(500), 0, focus(2, "b.exe", "1"));
        assert_eq!(today(&r, 0).focus_secs, 60);
        assert_eq!(today(&r, 0).switches, 0);
    }

    #[test]
    fn clear_empties_the_store_and_keeps_counting_from_now() {
        let mut r = recorder();
        r.observe(at(0), 0, focus(1, "a.exe", "1"));
        r.command(at(1), "focus");
        r.clear(at(100));
        assert!(r.data().days.is_empty());
        r.observe(at(130), 0, None);
        assert_eq!(today(&r, 0).focus_secs, 30);
        assert!(today(&r, 0).commands.is_empty());
    }

    #[test]
    fn prune_keeps_the_last_thirty_days_and_drops_bad_keys() {
        let mut data = Data::default();
        for day in 0..45 {
            data.days.insert(format_date(day), DayStats::default());
        }
        data.days.insert("not-a-date".into(), DayStats::default());
        data.prune(44);
        assert_eq!(data.days.len(), 30);
        assert!(data.days.contains_key(&format_date(15)));
        assert!(!data.days.contains_key(&format_date(14)));
        assert!(data.days.contains_key(&format_date(44)));
    }

    #[test]
    fn prune_bounds_the_apps_of_a_day_keeping_the_most_used() {
        let mut data = Data::default();
        let stats = data.day_mut(0);
        for n in 0..(MAX_APPS_PER_DAY + 20) {
            stats.apps.insert(format!("app{n:03}.exe"), n as u64 + 1);
        }
        data.prune(0);
        let apps = &data.days[&format_date(0)].apps;
        assert_eq!(apps.len(), MAX_APPS_PER_DAY);
        assert!(apps.contains_key(&format!("app{:03}.exe", MAX_APPS_PER_DAY + 19)));
        assert!(!apps.contains_key("app000.exe"));
    }

    #[test]
    fn data_survives_json_and_unreadable_or_newer_files_become_empty() {
        let mut r = recorder();
        r.observe(at(0), 0, focus(1, "a.exe", "1"));
        r.settle(at(50), 0);
        r.command(at(51), "focus");
        let json = r.data().to_json();
        assert_eq!(Data::from_json(&json), *r.data());
        assert!(json.len() < 600, "{json}");
        for text in [
            "",
            "garbage",
            "[]",
            r#"{"version":99,"days":{"2024-01-01":{}}}"#,
        ] {
            assert_eq!(Data::from_json(text), Data::default(), "{text}");
        }
        assert_eq!(Data::from_json("{}").version, SCHEMA);
    }
}
