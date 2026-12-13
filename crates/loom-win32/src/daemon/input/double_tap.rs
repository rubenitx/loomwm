//! Detects a modifier pressed and released twice on its own.

use loom_config::DoubleTapModifier;

/// What the input layer saw, reduced to what double-tap detection cares about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::daemon) enum Input {
    Modifier {
        modifier: DoubleTapModifier,
        /// Which physical key; left and right count as the same modifier.
        right: bool,
    },
    /// Any other key or mouse button.
    Other,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    modifier: DoubleTapModifier,
    at: u32,
}

/// State machine fed with every key event in order.
///
/// A trigger fires on the release of the second tap, so a tap that turns into a chord
/// never fires. The window is measured from the first press to the second press.
#[derive(Debug)]
pub(in crate::daemon) struct DoubleTap {
    window_ms: u32,
    /// Physical modifier keys currently down, one bit per (modifier, side).
    held: u8,
    /// The modifier pressed alone and not yet released or interrupted.
    candidate: Option<Press>,
    /// The previous clean tap.
    last_tap: Option<Press>,
}

impl DoubleTap {
    pub fn new(window_ms: u32) -> Self {
        Self {
            window_ms,
            held: 0,
            candidate: None,
            last_tap: None,
        }
    }

    /// Feed one event; `at` is a millisecond tick that may wrap. Returns the modifier whose
    /// double-tap just completed.
    pub fn event(&mut self, input: Input, down: bool, at: u32) -> Option<DoubleTapModifier> {
        let Input::Modifier { modifier, right } = input else {
            self.cancel();
            return None;
        };
        let bit = 1 << (modifier.index() * 2 + usize::from(right));
        if down {
            if self.held & bit != 0 {
                return None;
            }
            self.held |= bit;
            if self.held == bit {
                self.candidate = Some(Press { modifier, at });
            } else {
                self.cancel();
            }
            return None;
        }
        self.held &= !bit;
        let press = self.candidate.take()?;
        match self.last_tap.take() {
            Some(previous)
                if previous.modifier == press.modifier
                    && press.at.wrapping_sub(previous.at) <= self.window_ms =>
            {
                Some(press.modifier)
            }
            _ => {
                self.last_tap = Some(press);
                None
            }
        }
    }

    pub fn pending(&self) -> bool {
        self.candidate.is_some() || self.last_tap.is_some()
    }

    fn cancel(&mut self) {
        self.candidate = None;
        self.last_tap = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DoubleTapModifier::*;

    fn left(modifier: DoubleTapModifier) -> Input {
        Input::Modifier {
            modifier,
            right: false,
        }
    }

    fn right(modifier: DoubleTapModifier) -> Input {
        Input::Modifier {
            modifier,
            right: true,
        }
    }

    /// Runs `(input, down, at)` events and returns every trigger with its event index.
    fn run(window: u32, events: &[(Input, bool, u32)]) -> Vec<(usize, DoubleTapModifier)> {
        let mut machine = DoubleTap::new(window);
        events
            .iter()
            .enumerate()
            .filter_map(|(i, &(input, down, at))| {
                machine.event(input, down, at).map(|modifier| (i, modifier))
            })
            .collect()
    }

    #[test]
    fn two_quick_taps_fire_on_the_second_release() {
        let events = [
            (left(Ctrl), true, 0),
            (left(Ctrl), false, 50),
            (left(Ctrl), true, 150),
            (left(Ctrl), false, 200),
        ];
        assert_eq!(run(300, &events), [(3, Ctrl)]);
    }

    #[test]
    fn the_window_is_inclusive_and_measured_between_presses() {
        let at = |second| {
            [
                (left(Alt), true, 1000),
                (left(Alt), false, 1100),
                (left(Alt), true, second),
                (left(Alt), false, second + 400),
            ]
        };
        assert_eq!(run(300, &at(1300)), [(3, Alt)]);
        assert_eq!(run(300, &at(1301)), []);
    }

    #[test]
    fn a_slow_second_tap_starts_a_new_pair() {
        let events = [
            (left(Shift), true, 0),
            (left(Shift), false, 10),
            (left(Shift), true, 1000),
            (left(Shift), false, 1010),
            (left(Shift), true, 1100),
            (left(Shift), false, 1110),
        ];
        assert_eq!(run(300, &events), [(5, Shift)]);
    }

    #[test]
    fn another_key_in_between_cancels() {
        for between in [(Input::Other, true, 60), (Input::Other, false, 60)] {
            let events = [
                (left(Ctrl), true, 0),
                (left(Ctrl), false, 50),
                between,
                (left(Ctrl), true, 100),
                (left(Ctrl), false, 150),
            ];
            assert_eq!(run(300, &events), []);
        }
    }

    #[test]
    fn a_chord_on_either_tap_never_fires() {
        let chord_on_second = [
            (left(Ctrl), true, 0),
            (left(Ctrl), false, 50),
            (left(Ctrl), true, 100),
            (Input::Other, true, 120),
            (Input::Other, false, 140),
            (left(Ctrl), false, 160),
        ];
        assert_eq!(run(300, &chord_on_second), []);
        let chord_on_first = [
            (left(Ctrl), true, 0),
            (Input::Other, true, 20),
            (Input::Other, false, 40),
            (left(Ctrl), false, 60),
            (left(Ctrl), true, 100),
            (left(Ctrl), false, 150),
        ];
        assert_eq!(run(300, &chord_on_first), []);
    }

    #[test]
    fn two_modifiers_together_are_a_chord() {
        let events = [
            (left(Ctrl), true, 0),
            (left(Shift), true, 10),
            (left(Shift), false, 20),
            (left(Ctrl), false, 30),
            (left(Ctrl), true, 40),
            (left(Shift), true, 50),
            (left(Shift), false, 60),
            (left(Ctrl), false, 70),
        ];
        assert_eq!(run(300, &events), []);
    }

    #[test]
    fn different_modifiers_do_not_pair_up() {
        let events = [
            (left(Ctrl), true, 0),
            (left(Ctrl), false, 10),
            (left(Alt), true, 20),
            (left(Alt), false, 30),
        ];
        assert_eq!(run(300, &events), []);
    }

    #[test]
    fn left_and_right_variants_are_the_same_modifier() {
        let events = [
            (left(Win), true, 0),
            (left(Win), false, 50),
            (right(Win), true, 100),
            (right(Win), false, 150),
        ];
        assert_eq!(run(300, &events), [(3, Win)]);
    }

    #[test]
    fn both_sides_held_at_once_is_not_a_tap() {
        let events = [
            (left(Ctrl), true, 0),
            (right(Ctrl), true, 10),
            (right(Ctrl), false, 20),
            (left(Ctrl), false, 30),
        ];
        assert_eq!(run(300, &events), []);
    }

    #[test]
    fn autorepeat_of_a_held_modifier_is_ignored() {
        let slow = [
            (left(Ctrl), true, 0),
            (left(Ctrl), true, 500),
            (left(Ctrl), true, 530),
            (left(Ctrl), false, 560),
            (left(Ctrl), true, 600),
            (left(Ctrl), false, 650),
        ];
        assert_eq!(run(300, &slow), []);
        let quick = [
            (left(Ctrl), true, 0),
            (left(Ctrl), true, 20),
            (left(Ctrl), false, 40),
            (left(Ctrl), true, 100),
            (left(Ctrl), false, 140),
        ];
        assert_eq!(run(300, &quick), [(4, Ctrl)]);
    }

    #[test]
    fn a_third_tap_needs_a_new_pair() {
        let tap = |at| [(left(Ctrl), true, at), (left(Ctrl), false, at + 10)];
        let events: Vec<_> = [0, 100, 200, 300].into_iter().flat_map(tap).collect();
        assert_eq!(run(300, &events), [(3, Ctrl), (7, Ctrl)]);
    }

    #[test]
    fn the_tick_counter_may_wrap() {
        let events = [
            (left(Ctrl), true, u32::MAX - 20),
            (left(Ctrl), false, u32::MAX - 10),
            (left(Ctrl), true, 50),
            (left(Ctrl), false, 60),
        ];
        assert_eq!(run(300, &events), [(3, Ctrl)]);
    }
}
