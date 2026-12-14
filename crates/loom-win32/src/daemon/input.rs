//! Platform-independent core of the low-level input layer.
//!
//! The hook callbacks in `platform::input` only call into [`Engine`], which consults tables
//! built ahead of time from the configuration and never blocks.

mod double_tap;
mod remap;
mod wheel;

use loom_config::{Config, DoubleTapModifier, MouseAction, MouseButton, RemapKey};
use loom_core::Command;

use double_tap::{DoubleTap, Input};
#[cfg(windows)]
pub(super) use remap::InjectedKeys;
pub(super) use remap::Target;
use remap::{RemapTable, Remapper};
pub(super) use wheel::Axis;
use wheel::WheelInversion;

/// What to do with one physical key event.
#[derive(Debug, Default, PartialEq)]
pub(super) struct KeyResult {
    /// Swallow the event and inject this key in the same direction instead.
    pub replace: Option<Target>,
    /// A double-tap trigger completed on this event.
    pub trigger: Option<Command>,
    pub before: Option<Target>,
    pub pulse: Option<Target>,
    pub suppressed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum MouseResult {
    Pass,
    Swallow,
    Keys([Option<Target>; 5]),
    Command(Command),
}

#[derive(Debug)]
pub(super) struct Engine {
    double_taps: [Option<Command>; 4],
    double_tap: DoubleTap,
    remapper: Remapper,
    wheel: WheelInversion,
    double_tap_ms: u32,
    capturing: bool,
    mouse_actions: [Option<MouseResult>; 5],
    swallowed_buttons: [bool; 5],
}

impl Engine {
    pub fn new(config: &Config) -> Self {
        let mut double_taps = [const { None }; 4];
        for binding in &config.double_taps {
            double_taps[binding.modifier.index()] = Some(binding.command.clone());
        }
        Self {
            double_taps,
            double_tap: DoubleTap::new(config.input.double_tap_ms),
            double_tap_ms: config.input.double_tap_ms,
            capturing: false,
            mouse_actions: std::array::from_fn(|i| {
                config
                    .input
                    .mouse_buttons
                    .get(&MouseButton::ALL[i])
                    .map(mouse_action)
            }),
            swallowed_buttons: [false; 5],
            remapper: Remapper::new(RemapTable::new(&config.input.remap)),
            wheel: WheelInversion {
                vertical: config.input.invert_wheel,
                horizontal: config.input.invert_horizontal_wheel,
            },
        }
    }

    /// Keep in-flight key routes while replacing the tables used for new presses.
    pub fn replace(&mut self, mut new: Self) {
        new.remapper.keep_routes_from(&mut self.remapper);
        new.capturing = self.capturing;
        new.swallowed_buttons = self.swallowed_buttons;
        *self = new;
    }

    pub fn set_capture(&mut self, capturing: bool) -> Vec<Target> {
        self.capturing = capturing;
        self.double_tap = DoubleTap::new(self.double_tap_ms);
        self.release_all()
    }

    pub fn wants_keyboard(&self) -> bool {
        !self.capturing
            && (self.has_double_taps() || self.has_remaps() || self.remapper.has_replaced_keys())
    }

    pub fn wants_mouse(&self) -> bool {
        (!self.capturing && (self.has_double_taps() || self.remapper.has_dual_role()))
            || self.wheel.is_active()
            || self.wants_mouse_remaps()
    }

    pub fn wants_mouse_remaps(&self) -> bool {
        self.swallowed_buttons.contains(&true)
            || (!self.capturing && self.mouse_actions.iter().any(Option::is_some))
    }

    /// Pulse once on a press or tilt, and swallow only the paired release of a mapped press.
    pub fn mouse_remap(&mut self, button: MouseButton, down: bool) -> MouseResult {
        let idx = button as usize;
        if !down {
            return if std::mem::take(&mut self.swallowed_buttons[idx]) {
                MouseResult::Swallow
            } else {
                MouseResult::Pass
            };
        }
        if self.swallowed_buttons[idx] {
            return MouseResult::Swallow;
        }
        if self.capturing {
            return MouseResult::Pass;
        }
        let Some(action) = &self.mouse_actions[idx] else {
            return MouseResult::Pass;
        };
        self.swallowed_buttons[idx] = !button.is_tilt();
        action.clone()
    }

    pub fn tracks_key(&self, vk: u8) -> bool {
        !self.capturing
            && (self.remapper.routes(vk)
                || (self.has_double_taps() && matches!(classify(vk), Input::Modifier { .. })))
    }

    #[cfg(windows)]
    pub fn replaced_key(&self, vk: u32) -> bool {
        u8::try_from(vk).is_ok_and(|vk| self.remapper.is_replaced(vk))
    }

    pub fn hold_pending(&self) -> bool {
        self.remapper.pending()
    }

    pub fn hold_timeout(&mut self, now: u32) -> Option<Target> {
        self.remapper.timeout(now)
    }

    pub fn commit_hold(&mut self) -> Option<Target> {
        self.remapper.commit_hold()
    }

    pub fn tap_pending(&self) -> bool {
        self.double_tap.pending()
    }

    pub fn inverts(&self, axis: Axis) -> bool {
        match axis {
            Axis::Vertical => self.wheel.vertical,
            Axis::Horizontal => self.wheel.horizontal,
        }
    }

    fn has_double_taps(&self) -> bool {
        self.double_taps.iter().any(Option::is_some)
    }

    fn has_remaps(&self) -> bool {
        self.remapper.is_active()
    }

    /// A physical key event; `time` is the event's millisecond tick.
    pub fn key(&mut self, vk: u32, down: bool, time: u32) -> KeyResult {
        let Ok(vk) = u8::try_from(vk) else {
            return KeyResult::default();
        };
        if self.capturing {
            return KeyResult::default();
        }
        let remap = self.remapper.key(vk, down, time);
        let trigger = if self.has_double_taps() {
            // Remapped keys count as what they became, so "capslock" = "ctrl" can double-tap.
            // A dual-role key used as a hold is not a double-tap gesture.
            let effective = remap.replace.map_or(vk, |target| target.vk);
            self.double_tap
                .event(classify(effective), down, time)
                .and_then(|modifier| self.double_taps[modifier.index()].clone())
        } else {
            None
        };
        KeyResult {
            replace: remap.replace,
            before: remap.before,
            pulse: remap.pulse,
            suppressed: remap.suppressed,
            trigger,
        }
    }

    /// A mouse button press: it turns a modifier tap into a chord.
    pub fn mouse_button(&mut self, time: u32) {
        if !self.capturing && self.has_double_taps() {
            self.double_tap.event(Input::Other, true, time);
        }
    }

    /// A wheel event; returns the delta to inject instead, or `None` to pass it through.
    pub fn wheel(&mut self, axis: Axis, mouse_data: u32, time: u32) -> Option<i32> {
        // Ctrl+wheel and friends are chords too.
        self.mouse_button(time);
        self.wheel.inverted(axis, mouse_data)
    }

    /// Forget every held remapped key and return the targets to release.
    pub fn release_all(&mut self) -> Vec<Target> {
        self.remapper.release_all()
    }
}

fn mouse_action(action: &MouseAction) -> MouseResult {
    match action {
        MouseAction::Key(key) => {
            MouseResult::Keys([None, None, None, None, Some(Target::of(*key))])
        }
        MouseAction::Chord(chord) => {
            let mods = chord.mods;
            MouseResult::Keys([
                mods.ctrl.then(|| Target::of(RemapKey::LCtrl)),
                mods.alt.then(|| Target::of(RemapKey::LAlt)),
                mods.shift.then(|| Target::of(RemapKey::LShift)),
                mods.win.then(|| Target::of(RemapKey::LWin)),
                Some(Target::of(RemapKey::Key(chord.key))),
            ])
        }
        MouseAction::Command(command) => MouseResult::Command(command.clone()),
    }
}

fn classify(vk: u8) -> Input {
    let (modifier, right) = match vk {
        0x10 | 0xa0 => (DoubleTapModifier::Shift, false),
        0xa1 => (DoubleTapModifier::Shift, true),
        0x11 | 0xa2 => (DoubleTapModifier::Ctrl, false),
        0xa3 => (DoubleTapModifier::Ctrl, true),
        0x12 | 0xa4 => (DoubleTapModifier::Alt, false),
        0xa5 => (DoubleTapModifier::Alt, true),
        0x5b => (DoubleTapModifier::Win, false),
        0x5c => (DoubleTapModifier::Win, true),
        _ => return Input::Other,
    };
    Input::Modifier { modifier, right }
}

#[cfg(test)]
mod tests;
