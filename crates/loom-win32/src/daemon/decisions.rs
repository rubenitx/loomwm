use std::{
    collections::{HashSet, VecDeque},
    time::Duration,
};

use loom_config::{Hotkey, Key, RuleMatch};
use loom_core::{MonitorSnapshot, Rect, WindowId};

/// WinEvents for accessibility children (including the cursor and controls) are irrelevant.
pub(super) fn is_window_event(has_window: bool, object: i32, child: i32) -> bool {
    object == 0 && child == 0 && has_window
}

#[cfg(test)]
#[test]
fn filters_accessibility_children_and_events_without_a_window() {
    assert!(is_window_event(true, 0, 0));
    assert!(!is_window_event(false, 0, 0));
    assert!(!is_window_event(true, -9, 0));
    assert!(!is_window_event(true, 0, 1));
}

#[derive(Default)]
pub(super) struct RingMotion {
    target: Option<WindowId>,
    pending: bool,
}

impl RingMotion {
    pub fn track(&mut self, target: Option<WindowId>) {
        if self.target != target {
            self.target = target;
            self.pending = false;
        }
    }

    pub fn accepts(&self, id: WindowId) -> bool {
        !self.pending && self.target == Some(id)
    }

    pub fn claim_wake(&mut self, id: WindowId) -> bool {
        if !self.accepts(id) {
            return false;
        }
        self.pending = true;
        true
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn frame(&mut self) {
        self.pending = false;
    }
}

#[test]
fn ring_motion_only_wakes_once_per_frame_and_discards_old_targets() {
    let (a, b) = (WindowId(1), WindowId(2));
    let mut motion = RingMotion::default();
    assert!(!motion.claim_wake(a));
    motion.track(Some(a));
    assert!(!motion.claim_wake(b));
    assert!(motion.claim_wake(a));
    assert!(!motion.claim_wake(a));
    assert!(motion.pending());
    motion.frame();
    assert!(!motion.pending());
    assert!(motion.claim_wake(a));
    motion.track(Some(b));
    assert!(!motion.pending());
    assert!(!motion.claim_wake(a));
    assert!(motion.claim_wake(b));
    motion.track(None);
    assert!(!motion.pending());
    assert!(!motion.claim_wake(b));
}

#[derive(Default)]
pub(super) struct ForegroundGuard {
    current: Option<(WindowId, u32, bool)>,
    last_external: Option<u32>,
}

impl ForegroundGuard {
    #[cfg(windows)]
    pub const fn new() -> Self {
        Self {
            current: None,
            last_external: None,
        }
    }

    pub fn record(&mut self, id: WindowId, tick: u32, managed: bool) {
        self.current = Some((id, tick, managed));
        if !managed && id.0 != 0 {
            self.last_external = Some(tick);
        }
    }

    #[cfg(windows)]
    pub fn observe(&mut self, id: WindowId, tick: u32, managed: bool) {
        if self.current.is_none_or(|(current, _, _)| current != id) {
            self.record(id, tick, managed);
        }
    }

    pub fn blocked(&self, now: u32, scheduled: Option<u32>) -> Option<&'static str> {
        if self.current.is_some_and(|(id, tick, managed)| {
            id.0 != 0 && !managed && now.wrapping_sub(tick) < 1_500
        }) {
            return Some("recent unmanaged foreground");
        }
        if let (Some(scheduled), Some(external)) = (scheduled, self.last_external)
            && now.wrapping_sub(external) <= now.wrapping_sub(scheduled)
        {
            return Some("unmanaged foreground changed after focus was scheduled");
        }
        None
    }
}

const FOCUS_ECHO_MS: u32 = 1_000;

#[derive(Default)]
pub(super) struct FocusRequests(VecDeque<(WindowId, u32)>);

impl FocusRequests {
    pub fn record(&mut self, id: WindowId, tick: u32) {
        while self
            .0
            .front()
            .is_some_and(|&(_, old)| tick.wrapping_sub(old) >= FOCUS_ECHO_MS)
        {
            self.0.pop_front();
        }
        self.0.push_back((id, tick));
    }

    pub fn superseded(&self, id: WindowId, event_tick: u32, now: u32) -> bool {
        let Some(&(latest_id, latest_tick)) = self.0.back() else {
            return false;
        };
        // Use the time Windows generated the event, not when it delivered it. A fresh
        // click on a prior target (even in the same tick as the new request) still wins.
        latest_id != id
            && now.wrapping_sub(latest_tick) < FOCUS_ECHO_MS
            && (1..FOCUS_ECHO_MS).contains(&latest_tick.wrapping_sub(event_tick))
            && self.0.iter().any(|&(requested, tick)| {
                requested == id && event_tick.wrapping_sub(tick) < FOCUS_ECHO_MS
            })
    }
}

#[derive(Default)]
pub(super) struct FocusHistory(Vec<WindowId>);

impl FocusHistory {
    pub fn track(&mut self, id: WindowId) {
        if !self.0.contains(&id) {
            self.0.push(id);
        }
    }

    pub fn focus(&mut self, id: WindowId) {
        if let Some(index) = self.0.iter().position(|&entry| entry == id) {
            self.0[..=index].rotate_right(1);
        }
    }

    pub fn forget(&mut self, id: WindowId) {
        self.0.retain(|&entry| entry != id);
    }

    pub fn recent(&self) -> &[WindowId] {
        &self.0
    }
}

pub(super) struct QuakeLaunch {
    pub pid: u32,
    pub executable: String,
    pub existing: HashSet<WindowId>,
}

impl QuakeLaunch {
    pub fn pending(elapsed: Duration) -> bool {
        elapsed < Duration::from_secs(10)
    }

    pub fn matches(&self, elapsed: Duration, id: WindowId, pid: u32, process_path: &str) -> bool {
        let expected = executable_name(&self.executable);
        let actual = executable_name(process_path);
        let same_executable = !actual.is_empty()
            && (actual.eq_ignore_ascii_case(expected)
                || (!expected.contains('.')
                    && actual.eq_ignore_ascii_case(&format!("{expected}.exe"))));
        Self::pending(elapsed)
            && !self.existing.contains(&id)
            && (pid == self.pid || same_executable)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Adoption {
    Ignore,
    Quake,
    Workspace,
}

pub(super) fn window_adoption(
    pending: Option<(&QuakeLaunch, Duration)>,
    id: WindowId,
    pid: u32,
    process_path: &str,
    rules: &RuleMatch<'_>,
) -> Adoption {
    if rules.ignore == Some(true) {
        Adoption::Ignore
    } else if pending
        .is_some_and(|(launch, elapsed)| launch.matches(elapsed, id, pid, process_path))
    {
        Adoption::Quake
    } else {
        Adoption::Workspace
    }
}

fn executable_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or_default()
}

pub(super) fn dim_target(
    enabled: bool,
    strength: f32,
    overlay_visible: bool,
    foreground: Option<WindowId>,
) -> Option<(WindowId, u8)> {
    if !enabled || overlay_visible || !strength.is_finite() {
        return None;
    }
    let alpha = (strength.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some((foreground?, alpha)).filter(|&(_, alpha)| alpha > 0)
}

pub(super) struct WindowFacts<'a> {
    pub visible: bool,
    pub cloaked: bool,
    pub owned: bool,
    pub tool: bool,
    pub no_activate: bool,
    pub resizable: bool,
    pub captionless_popup: bool,
    pub own_process: bool,
    pub class: &'a str,
    pub title: &'a str,
}

pub(super) fn manageable(facts: &WindowFacts<'_>) -> bool {
    facts.visible
        && !facts.cloaked
        && !facts.owned
        && !facts.tool
        && !facts.no_activate
        && facts.resizable
        && !facts.captionless_popup
        && !facts.own_process
        && !facts.title.trim().is_empty()
        && ![
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "DesktopBackgroundClass",
        ]
        .iter()
        .any(|class| facts.class.eq_ignore_ascii_case(class))
}

pub(super) fn adoption_workspace<'a>(
    rect: Rect,
    rule: Option<&'a str>,
    monitors: &'a [MonitorSnapshot],
) -> Option<&'a str> {
    rule.or_else(|| {
        monitors
            .iter()
            .find(|monitor| contains_center(monitor.bounds, rect))
            .map(|monitor| monitor.active_workspace.as_str())
    })
}

pub(super) fn contains_center(area: Rect, rect: Rect) -> bool {
    let x = i64::from(rect.x) + i64::from(rect.w) / 2;
    let y = i64::from(rect.y) + i64::from(rect.h) / 2;
    let left = i64::from(area.x);
    let top = i64::from(area.y);
    (left..left + i64::from(area.w)).contains(&x) && (top..top + i64::from(area.h)).contains(&y)
}

/// A failed native overlay creation may be retried, but not on every refresh.
pub(super) struct DimRetry(std::time::Instant);

impl DimRetry {
    pub fn after_failure(now: std::time::Instant) -> Self {
        Self(now + std::time::Duration::from_secs(5))
    }

    pub fn ready(&self, now: std::time::Instant) -> bool {
        now >= self.0
    }
}

pub(super) fn entering_float_rect(
    last_float: Option<Rect>,
    tiled: Rect,
    area: Rect,
    scratchpad: bool,
) -> Rect {
    if scratchpad {
        tiled
    } else {
        last_float.unwrap_or_else(|| centered_float(tiled, area))
    }
}

pub(super) fn centered_float(rect: Rect, area: Rect) -> Rect {
    let cap = |dimension: i32| (i64::from(dimension) * 4 / 5).max(1) as i32;
    let w = rect.w.clamp(1, cap(area.w));
    let h = rect.h.clamp(1, cap(area.h));
    Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
}

pub(super) fn virtual_hotkey(hotkey: Hotkey) -> (u32, u32) {
    let mods = hotkey.mods;
    let flags = (u32::from(mods.alt))
        | (u32::from(mods.ctrl) << 1)
        | (u32::from(mods.shift) << 2)
        | (u32::from(mods.win) << 3)
        | 0x4000;
    (flags, virtual_key(hotkey.key))
}

/// The Win32 virtual-key code of a configured key.
pub(super) fn virtual_key(key: Key) -> u32 {
    u32::from(key.virtual_key())
}

/// Orders monitors the way workspace `monitor` indexes count them: the primary
/// first, then the rest from left to right (top to bottom on ties).
pub(super) fn monitor_order(a: (bool, Rect), b: (bool, Rect)) -> std::cmp::Ordering {
    b.0.cmp(&a.0)
        .then(a.1.x.cmp(&b.1.x))
        .then(a.1.y.cmp(&b.1.y))
}

pub(super) fn parking_position(screen: Rect) -> (i32, i32) {
    (
        screen.x.saturating_add(screen.w).saturating_add(32),
        screen.y,
    )
}

pub(super) fn still_parked(screen: Rect, actual: Rect) -> bool {
    actual.x >= screen.right()
}

pub(super) fn border_color(rgb: &str) -> Option<u32> {
    let hex = rgb.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some((rgb & 0x0000_ff00) | ((rgb & 0xff_0000) >> 16) | ((rgb & 0xff) << 16))
}

pub(super) fn restoration_move(
    actual: Option<Rect>,
    preferred: Rect,
    area: Rect,
    reopening: bool,
) -> Option<Rect> {
    let target = fit_on_screen(preferred, area);
    (reopening || actual != Some(target)).then_some(target)
}

pub(super) fn fit_on_screen(rect: Rect, area: Rect) -> Rect {
    let w = rect.w.clamp(1, area.w.max(1));
    let h = rect.h.clamp(1, area.h.max(1));
    Rect::new(
        rect.x
            .clamp(area.x, area.x.saturating_add(area.w.max(1) - w)),
        rect.y
            .clamp(area.y, area.y.saturating_add(area.h.max(1) - h)),
        w,
        h,
    )
}

#[test]
fn a_window_remains_parked_until_it_leaves_looms_parking_area() {
    let screen = Rect::new(-1920, -900, 3840, 1980);
    let (x, y) = parking_position(screen);
    assert!(still_parked(screen, Rect::new(x, y, 800, 600)));
    assert!(!still_parked(
        screen,
        Rect::new(screen.right() - 1, y, 800, 600)
    ));
}

#[cfg(test)]
mod monitor_order_tests {
    use super::*;

    #[test]
    fn primary_first_then_left_to_right() {
        let mut monitors = [
            (false, Rect::new(1920, 0, 1920, 1080)),
            (false, Rect::new(-1920, 0, 1920, 1080)),
            (true, Rect::new(0, 0, 1920, 1080)),
            (false, Rect::new(1920, -1080, 1920, 1080)),
        ];
        monitors.sort_by(|a, b| monitor_order(*a, *b));
        let xs: Vec<(i32, i32)> = monitors.iter().map(|(_, r)| (r.x, r.y)).collect();
        assert_eq!(xs, [(0, 0), (-1920, 0), (1920, -1080), (1920, 0)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quake_adopts_only_new_windows_matching_the_launch_before_timeout() {
        let launch = QuakeLaunch {
            pid: 13,
            executable: r"C:\Program Files\WezTerm\wezterm-gui.exe".to_owned(),
            existing: [WindowId(1)].into(),
        };
        let open = Duration::from_secs(4);
        let matching = r"C:\WEZTERM\WEZTERM-GUI.EXE";
        assert!(launch.matches(open, WindowId(2), 13, ""));
        assert!(launch.matches(open, WindowId(2), 99, matching));
        assert!(!launch.matches(open, WindowId(1), 13, matching));
        assert!(!launch.matches(open, WindowId(2), 99, r"C:\wezterm-gui.exe\other.exe"));
        assert!(launch.matches(Duration::from_millis(9_999), WindowId(2), 99, matching));
        assert!(!launch.matches(Duration::from_secs(10), WindowId(2), 13, matching));
    }

    #[test]
    fn quake_takes_precedence_over_workspace_placement_but_keeps_explicit_ignores() {
        let launch = QuakeLaunch {
            pid: 13,
            executable: "wezterm-gui.exe".to_owned(),
            existing: [WindowId(1)].into(),
        };
        let rules = RuleMatch {
            workspace: Some("2"),
            float: Some(false),
            width: Some(0.5),
            ..RuleMatch::default()
        };
        let choose = |secs, id, rules| {
            window_adoption(
                Some((&launch, Duration::from_secs(secs))),
                WindowId(id),
                99,
                r"C:\Program Files\WezTerm\wezterm-gui.exe",
                rules,
            )
        };
        assert_eq!(choose(9, 2, &rules), Adoption::Quake);
        assert_eq!(choose(9, 1, &rules), Adoption::Workspace);
        assert_eq!(choose(10, 2, &rules), Adoption::Workspace);
        let ignored = RuleMatch {
            ignore: Some(true),
            ..rules
        };
        assert_eq!(choose(9, 2, &ignored), Adoption::Ignore);
    }

    #[test]
    fn delayed_echo_cannot_undo_a_newer_focus_request_but_a_new_click_can() {
        let [left, right, other] = [132340, 2230452, 67336].map(WindowId);
        let mut requests = FocusRequests::default();
        requests.record(left, 1_000);
        assert!(!requests.superseded(left, 1_010, 1_020));
        requests.record(right, 1_600);
        assert!(requests.superseded(left, 1_010, 1_625));
        assert!(!requests.superseded(right, 1_610, 1_625));
        assert!(!requests.superseded(other, 1_550, 1_625));
        assert!(!requests.superseded(left, 1_625, 1_630));
        assert!(!requests.superseded(left, 999, 1_625));
        assert!(!requests.superseded(left, 1_010, 2_600));
    }

    #[test]
    fn delayed_echo_detection_handles_win32_tick_wrap_and_repeated_targets() {
        let [a, b, c] = [1, 2, 3].map(WindowId);
        let mut requests = FocusRequests::default();
        requests.record(a, u32::MAX - 300);
        requests.record(b, u32::MAX - 100);
        requests.record(c, 50);
        assert!(requests.superseded(a, u32::MAX - 250, 75));
        assert!(requests.superseded(b, 5, 75));
        requests.record(a, 100);
        assert!(!requests.superseded(a, u32::MAX - 250, 125));
        assert!(!requests.superseded(b, 100, 125));
    }

    #[test]
    fn history_promotes_confirmed_focus_without_duplicates_and_forgets_removed_windows() {
        let [a, b, c, missing] = [1, 2, 3, 4].map(loom_core::WindowId);
        let mut history = FocusHistory::default();
        for id in [a, b, c, a] {
            history.track(id);
        }
        assert_eq!(history.recent(), [a, b, c]);
        for id in [b, a, c, c, missing] {
            history.focus(id);
        }
        assert_eq!(history.recent(), [c, a, b]);
        history.forget(c);
        history.track(c);
        assert_eq!(history.recent(), [a, b, c]);
    }

    #[test]
    fn dimming_converts_strength_to_rounded_alpha_and_respects_visibility() {
        let window = loom_core::WindowId(1);
        let visible = |strength| dim_target(true, strength, false, Some(window));
        assert_eq!(visible(0.05), Some((window, 13)));
        assert_eq!(visible(0.5), Some((window, 128)));
        assert_eq!(visible(1.5), Some((window, 255)));
        for strength in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            assert_eq!(visible(strength), None);
        }
        assert_eq!(dim_target(false, 0.5, false, Some(window)), None);
        assert_eq!(dim_target(true, 0.5, true, Some(window)), None);
        assert_eq!(dim_target(true, 0.5, false, None), None);
    }

    fn candidate() -> WindowFacts<'static> {
        WindowFacts {
            visible: true,
            cloaked: false,
            owned: false,
            tool: false,
            no_activate: false,
            resizable: true,
            captionless_popup: false,
            own_process: false,
            class: "Editor",
            title: "Document",
        }
    }

    #[test]
    fn a_resizable_captionless_popup_is_not_manageable() {
        let popup = WindowFacts {
            captionless_popup: true,
            ..candidate()
        };
        assert!(popup.captionless_popup);
        assert!(!manageable(&popup));
        assert!(manageable(&candidate()));
    }

    #[test]
    fn recent_unmanaged_foreground_blocks_activation_and_invalidates_delayed_focus() {
        let mut foreground = ForegroundGuard::default();
        foreground.record(WindowId(9), u32::MAX - 99, false);
        assert!(foreground.blocked(1_399, None).is_some());
        assert_eq!(foreground.blocked(1_400, None), None);
        assert!(foreground.blocked(2_000, Some(u32::MAX - 200)).is_some());
        assert_eq!(foreground.blocked(2_000, Some(1_500)), None);
        foreground.record(WindowId(1), 2_000, true);
        assert_eq!(foreground.blocked(2_001, None), None);
        assert!(foreground.blocked(2_001, Some(u32::MAX - 200)).is_some());
    }

    #[test]
    fn only_manage_eligible_application_windows() {
        assert!(manageable(&candidate()));
        for invalid in [
            WindowFacts {
                visible: false,
                ..candidate()
            },
            WindowFacts {
                cloaked: true,
                ..candidate()
            },
            WindowFacts {
                owned: true,
                ..candidate()
            },
            WindowFacts {
                tool: true,
                ..candidate()
            },
            WindowFacts {
                no_activate: true,
                ..candidate()
            },
            WindowFacts {
                resizable: false,
                ..candidate()
            },
            WindowFacts {
                own_process: true,
                ..candidate()
            },
            WindowFacts {
                title: " ",
                ..candidate()
            },
        ] {
            assert!(!manageable(&invalid));
        }
        for class in [
            "Progman",
            "workerw",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
        ] {
            assert!(!manageable(&WindowFacts {
                class,
                ..candidate()
            }));
        }
    }

    #[test]
    fn adoption_uses_the_active_workspace_under_the_center_unless_ruled_otherwise() {
        use loom_core::{LayoutSettings, MonitorId, MonitorInfo, World};

        let mut world = World::new(LayoutSettings::default(), vec![]);
        let monitor = |id, x| MonitorInfo {
            id: MonitorId(id),
            name: id.to_string(),
            bounds: Rect::new(x, 0, 1000, 600),
            work_area: Rect::new(x, 40, 1000, 560),
        };
        world.set_monitors(vec![monitor(1, 0), monitor(2, -1000)]);
        world.execute(&"workspace 4".parse().unwrap());
        world.execute(&"workspace 1".parse().unwrap());
        let snapshot = world.snapshot();
        let monitors = &snapshot.monitors;
        assert_eq!(
            adoption_workspace(Rect::new(-90, 0, 100, 50), None, monitors),
            Some("4")
        );
        assert_eq!(
            adoption_workspace(Rect::new(-50, 0, 100, 50), None, monitors),
            Some("1")
        );
        assert_eq!(
            adoption_workspace(Rect::new(-90, 0, 100, 50), Some("rule"), monitors),
            Some("rule")
        );
        assert_eq!(
            adoption_workspace(Rect::new(0, -200, 100, 50), None, monitors),
            None
        );
    }

    #[test]
    fn dim_creation_retries_only_after_the_backoff() {
        use std::time::{Duration, Instant};

        let now = Instant::now();
        let retry = DimRetry::after_failure(now);
        assert!(!retry.ready(now));
        assert!(!retry.ready(now + Duration::from_millis(4999)));
        assert!(retry.ready(now + Duration::from_secs(5)));
        let retry = DimRetry::after_failure(now + Duration::from_secs(5));
        assert!(!retry.ready(now + Duration::from_secs(5)));
        assert!(retry.ready(now + Duration::from_secs(10)));
    }

    #[test]
    fn refloat_uses_the_moved_rect_instead_of_the_latest_tiled_rect() {
        let area = Rect::new(-1000, 32, 1000, 800);
        let tiled = Rect::new(-984, 48, 968, 768);
        let moved = Rect::new(-930, 190, 445, 341);
        assert_eq!(entering_float_rect(Some(moved), tiled, area, false), moved);
        assert_eq!(
            entering_float_rect(None, tiled, area, false),
            centered_float(tiled, area)
        );
        assert_eq!(entering_float_rect(Some(moved), tiled, area, true), tiled);
    }

    #[test]
    fn toggle_centers_on_the_work_area_and_caps_each_dimension_at_eighty_percent() {
        let area = Rect::new(-1000, 40, 1000, 600);
        assert_eq!(
            centered_float(Rect::new(0, 0, 250, 200), area),
            Rect::new(-625, 240, 250, 200)
        );
        assert_eq!(
            centered_float(Rect::new(0, 0, 1000, 900), area),
            Rect::new(-900, 100, 800, 480)
        );
        assert_eq!(
            centered_float(Rect::new(0, 0, 950, 200), area),
            Rect::new(-900, 240, 800, 200)
        );
    }

    #[test]
    fn converts_virtual_keys_and_sets_no_repeat() {
        for (binding, flags, key) in [
            ("a", 0x4000, 0x41),
            ("alt+1", 0x4001, 0x31),
            ("ctrl+win+tab", 0x400a, 0x09),
            ("alt+shift+f24", 0x4005, 0x87),
            ("shift+f1", 0x4004, 0x70),
            ("alt+left", 0x4001, 0x25),
            ("ctrl+equal", 0x4002, 0xbb),
            ("alt+backquote", 0x4001, 0xc0),
        ] {
            assert_eq!(virtual_hotkey(binding.parse().unwrap()), (flags, key));
        }
    }

    #[test]
    fn parks_to_the_right_of_the_whole_virtual_desktop() {
        assert_eq!(
            parking_position(Rect::new(-1920, -900, 3840, 1980)),
            (1952, -900)
        );
        assert_eq!(parking_position(Rect::new(0, 0, 1920, 1080)), (1952, 0));
    }

    #[test]
    fn converts_rgb_to_dwm_colorref() {
        assert_eq!(border_color("#17fff9"), Some(0x00f9_ff17));
        assert_eq!(border_color("#F000AC"), Some(0x00ac_00f0));
        for invalid in [
            "",
            "17fff9",
            "#+abcd1",
            "#abc",
            "#abcdef00",
            "#abcdefgh",
            "#üabcd",
        ] {
            assert_eq!(border_color(invalid), None);
        }
    }

    #[test]
    fn shutdown_restoration_skips_unchanged_geometry_but_not_parked_or_reopening_windows() {
        let area = Rect::new(-1000, -20, 1000, 760);
        let visible = Rect::new(-800, 0, 300, 240);
        let parked = Rect::new(2100, 400, 400, 1200);
        assert_eq!(restoration_move(Some(visible), visible, area, false), None);
        assert_eq!(restoration_move(None, visible, area, false), Some(visible));
        assert_eq!(
            restoration_move(Some(visible), visible, area, true),
            Some(visible)
        );
        assert_eq!(
            restoration_move(Some(parked), parked, area, false),
            Some(Rect::new(-400, -20, 400, 760))
        );
    }

    #[test]
    fn restoration_clamps_position_and_size_to_the_monitor_work_area() {
        let area = Rect::new(-1000, -20, 1000, 760);
        assert_eq!(
            fit_on_screen(Rect::new(2100, 400, 400, 1200), area),
            Rect::new(-400, -20, 400, 760)
        );
        let already_visible = Rect::new(-800, 0, 300, 240);
        assert_eq!(fit_on_screen(already_visible, area), already_visible);
    }
}
