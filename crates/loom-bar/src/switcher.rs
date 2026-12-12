use std::{cell::Cell, ops::Range};

use loom_core::Rect;

const MARGIN: i32 = 14;
const GAP: i32 = 10;
const CARD_WIDTH: i32 = 184;
const MAX_VISIBLE: usize = 6;
pub(super) const CARD_HEIGHT: i32 = 142;
pub(super) const HEIGHT: i32 = CARD_HEIGHT + 2 * MARGIN;
pub(super) const SHADOW_MARGIN: i32 = 14;

#[derive(Default)]
pub(super) struct KeyGate(Cell<bool>);

impl KeyGate {
    pub fn cancel(&self) {
        self.0.set(true);
    }

    pub fn suppress_request(&self, alt: bool, escape: bool) -> bool {
        let cancelled = self.0.get();
        self.0.set(alt && (cancelled || escape));
        cancelled || escape
    }
}

pub(super) fn take_steps(seen: &mut [u64; 2], requests: [u64; 2]) -> [u64; 2] {
    let previous = std::mem::replace(seen, requests);
    std::array::from_fn(|i| requests[i].wrapping_sub(previous[i]))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Opening {
    Cancel,
    Commit,
    Activate,
}

pub(super) fn opening(
    positioned: bool,
    foreground_unchanged: bool,
    alt: bool,
    escape: bool,
) -> Opening {
    if !positioned || !foreground_unchanged || escape {
        Opening::Cancel
    } else if !alt {
        Opening::Commit
    } else {
        Opening::Activate
    }
}

pub(super) fn placement(monitor: Rect, dpi: u32, len: usize, selected: usize) -> Option<Rect> {
    let scale = f64::from(dpi) / 96.0;
    let margin = SHADOW_MARGIN * 2;
    let logical_width = (f64::from(monitor.w) / scale).floor() as i32;
    let strip = layout(logical_width - margin, len, selected)?;
    let physical = |value| (f64::from(value) * scale).ceil() as i32;
    let width = physical(strip.width + margin).min(monitor.w);
    let height = physical(HEIGHT + margin).min(monitor.h);
    Some(Rect::new(
        monitor.x + (monitor.w - width) / 2,
        monitor.y + (monitor.h - height) / 2,
        width,
        height,
    ))
}

pub(super) fn selection(current: Option<usize>, len: usize, steps: [u64; 2]) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let [next, prev] = steps;
    let base = current
        .filter(|&index| index < len)
        .unwrap_or(if next == 0 { 0 } else { len - 1 });
    let next = (next % len as u64) as usize;
    let prev = (prev % len as u64) as usize;
    Some(((base + next) % len + len - prev) % len)
}

pub(super) struct Strip {
    pub width: i32,
    pub indices: Range<usize>,
    card_width: i32,
}

impl Strip {
    pub fn card(&self, index: usize) -> Rect {
        Rect::new(
            MARGIN + index as i32 * (self.card_width + GAP),
            MARGIN,
            self.card_width,
            CARD_HEIGHT,
        )
    }
}

pub(super) fn layout(available: i32, len: usize, selected: usize) -> Option<Strip> {
    if available < MARGIN * 2 + 32 || selected >= len {
        return None;
    }
    let interior = available - MARGIN * 2;
    let card_width = CARD_WIDTH.min(interior);
    let count = (((interior as i64 + i64::from(GAP)) / i64::from(card_width + GAP)) as usize)
        .min(MAX_VISIBLE)
        .min(len);
    let start = selected.saturating_sub(count / 2).min(len - count);
    Some(Strip {
        width: MARGIN * 2 + count as i32 * (card_width + GAP) - GAP,
        indices: start..start + count,
        card_width,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_suppresses_reopening_until_alt_is_released() {
        let keys = KeyGate::default();
        assert!(!keys.suppress_request(true, false));
        keys.cancel();
        assert!(keys.suppress_request(true, false));
        assert!(keys.suppress_request(false, false)); // swallow any queued steps at release
        assert!(!keys.suppress_request(true, false));
        assert!(keys.suppress_request(true, true));
        assert!(keys.suppress_request(true, false));
    }

    #[test]
    fn rechecks_modifiers_and_foreground_before_activating_a_created_popup() {
        assert_eq!(opening(true, true, true, false), Opening::Activate);
        assert_eq!(opening(true, true, false, false), Opening::Commit);
        assert_eq!(opening(true, true, false, true), Opening::Cancel);
        assert_eq!(opening(true, false, true, false), Opening::Cancel);
        assert_eq!(opening(false, true, true, false), Opening::Cancel);
    }

    #[test]
    fn requests_seen_during_close_are_not_replayed_after_commit() {
        let mut seen = [u64::MAX, 5];
        assert_eq!(take_steps(&mut seen, [0, 7]), [1, 2]);
        assert_eq!(take_steps(&mut seen, [0, 7]), [0, 0]);
        assert_eq!(take_steps(&mut seen, [1, 7]), [1, 0]);
    }

    #[test]
    fn centers_the_popup_in_physical_pixels_on_a_scaled_secondary_monitor() {
        let monitor = Rect::new(-1440, -180, 1440, 900);
        assert_eq!(
            placement(monitor, 120, 2, 1),
            Some(Rect::new(-992, 146, 543, 248))
        );
        let narrow = Rect::new(-100, 0, 100, 110);
        assert_eq!(placement(narrow, 96, 2, 0), Some(narrow));
    }

    #[test]
    fn steps_from_current_focus_and_wraps_in_both_directions() {
        assert_eq!(selection(None, 0, [1, 0]), None);
        assert_eq!(selection(Some(0), 1, [1, 0]), Some(0));
        assert_eq!(selection(Some(0), 4, [1, 0]), Some(1));
        assert_eq!(selection(Some(0), 4, [0, 1]), Some(3));
        assert_eq!(selection(Some(3), 4, [1, 0]), Some(0));
        assert_eq!(selection(Some(2), 4, [3, 2]), Some(3));
        assert_eq!(selection(Some(1), 4, [1, 1]), Some(1));
        assert_eq!(selection(None, 4, [1, 0]), Some(0));
        assert_eq!(selection(None, 4, [0, 1]), Some(3));
    }

    #[test]
    fn strip_fits_the_monitor_and_keeps_the_selection_visible_in_mru_order() {
        assert_eq!(HEIGHT, 170);
        let strip = layout(660, 9, 8).unwrap();
        assert_eq!(strip.indices, 6..9);
        assert_eq!(strip.card(0), loom_core::Rect::new(14, 14, 184, 142));
        assert_eq!(strip.card(2).right() + 14, strip.width);
        assert_eq!(layout(660, 9, 0).unwrap().indices, 0..3);
        assert_eq!(layout(660, 2, 1).unwrap().indices, 0..2);
        let narrow = layout(120, 9, 4).unwrap();
        assert_eq!(narrow.indices, 4..5);
        assert_eq!(narrow.width, 120);
        assert!(layout(20, 2, 0).is_none());
        assert!(layout(660, 0, 0).is_none());
    }
}
