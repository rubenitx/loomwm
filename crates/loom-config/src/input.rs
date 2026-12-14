//! Input-layer configuration: double-tap triggers, key remapping and wheel inversion.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::Deserialize;

use crate::{Error, Hotkey, Key, hotkey::parse_key};

/// A modifier that can be double-tapped. Left and right keys count as the same modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoubleTapModifier {
    Alt,
    Ctrl,
    Shift,
    Win,
}

impl DoubleTapModifier {
    pub const ALL: [Self; 4] = [Self::Alt, Self::Ctrl, Self::Shift, Self::Win];

    /// Stable index into per-modifier tables.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// `None` when `name` is not a double-tap binding at all; the inner error names a bad modifier.
    pub(crate) fn from_binding(name: &str) -> Option<Result<Self, String>> {
        let lower = name.trim().to_ascii_lowercase();
        let modifier = lower.strip_prefix("double-")?;
        Some(match modifier {
            "alt" => Ok(Self::Alt),
            "ctrl" => Ok(Self::Ctrl),
            "shift" => Ok(Self::Shift),
            "win" => Ok(Self::Win),
            _ => Err(format!(
                "invalid double-tap modifier: {modifier:?} (expected alt, ctrl, shift or win)"
            )),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DoubleTapBinding {
    pub name: String,
    pub modifier: DoubleTapModifier,
    pub command: loom_core::Command,
}

/// A physical key that can be a remap source or target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemapKey {
    Key(Key),
    CapsLock,
    LCtrl,
    RCtrl,
    LAlt,
    RAlt,
    LShift,
    RShift,
    LWin,
    RWin,
    Apps,
    Insert,
    Delete,
    PrintScreen,
    ScrollLock,
    Pause,
    NumLock,
}

impl RemapKey {
    pub fn virtual_key(self) -> u8 {
        match self {
            Self::Key(key) => key.virtual_key(),
            key => {
                Self::PHYSICAL
                    .iter()
                    .find(|(_, physical)| *physical == key)
                    .unwrap()
                    .0
            }
        }
    }

    pub fn from_virtual_key(vk: u8) -> Option<Self> {
        Self::PHYSICAL
            .iter()
            .find(|&&(code, _)| code == vk)
            .map(|&(_, key)| key)
            .or_else(|| Key::from_virtual_key(vk).map(Self::Key))
    }

    const PHYSICAL: &[(u8, Self)] = &[
        (0x14, Self::CapsLock),
        (0xa0, Self::LShift),
        (0xa1, Self::RShift),
        (0xa2, Self::LCtrl),
        (0xa3, Self::RCtrl),
        (0xa4, Self::LAlt),
        (0xa5, Self::RAlt),
        (0x5b, Self::LWin),
        (0x5c, Self::RWin),
        (0x5d, Self::Apps),
        (0x2d, Self::Insert),
        (0x2e, Self::Delete),
        (0x2c, Self::PrintScreen),
        (0x91, Self::ScrollLock),
        (0x13, Self::Pause),
        (0x90, Self::NumLock),
    ];

    /// The name the configuration file uses for this key.
    pub fn name(self) -> String {
        match self {
            Self::Key(key) => key.name(),
            Self::CapsLock => "capslock".into(),
            Self::LCtrl => "lctrl".into(),
            Self::RCtrl => "rctrl".into(),
            Self::LAlt => "lalt".into(),
            Self::RAlt => "ralt".into(),
            Self::LShift => "lshift".into(),
            Self::RShift => "rshift".into(),
            Self::LWin => "lwin".into(),
            Self::RWin => "rwin".into(),
            Self::Apps => "apps".into(),
            Self::Insert => "insert".into(),
            Self::Delete => "delete".into(),
            Self::PrintScreen => "printscreen".into(),
            Self::ScrollLock => "scrolllock".into(),
            Self::Pause => "pause".into(),
            Self::NumLock => "numlock".into(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseRemapKeyError(String);

impl fmt::Display for ParseRemapKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid key name: {:?}", self.0)
    }
}

impl std::error::Error for ParseRemapKeyError {}

impl FromStr for RemapKey {
    type Err = ParseRemapKeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let lower = input.trim().to_ascii_lowercase();
        Ok(match lower.as_str() {
            "capslock" => Self::CapsLock,
            // The bare modifier names mean the left key.
            "lctrl" | "ctrl" => Self::LCtrl,
            "rctrl" => Self::RCtrl,
            "lalt" | "alt" => Self::LAlt,
            "ralt" => Self::RAlt,
            "lshift" | "shift" => Self::LShift,
            "rshift" => Self::RShift,
            "lwin" | "win" => Self::LWin,
            "rwin" => Self::RWin,
            "apps" => Self::Apps,
            "insert" => Self::Insert,
            "delete" => Self::Delete,
            "printscreen" => Self::PrintScreen,
            "scrolllock" => Self::ScrollLock,
            "pause" => Self::Pause,
            "numlock" => Self::NumLock,
            other => Self::Key(parse_key(other).ok_or_else(|| ParseRemapKeyError(input.into()))?),
        })
    }
}

/// How long a dual-role key waits before acting as its hold target.
pub const DUAL_ROLE_HOLD_MS: u32 = 180;

/// Make `from` behave as `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remap {
    pub from: RemapKey,
    /// Immediate target, or the held target when `tap` is set.
    pub to: RemapKey,
    pub tap: Option<RemapKey>,
}

/// Generic mouse input reported by the low-level Win32 hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MouseButton {
    X1,
    X2,
    Middle,
    TiltLeft,
    TiltRight,
}

impl MouseButton {
    pub const ALL: [Self; 5] = [
        Self::X1,
        Self::X2,
        Self::Middle,
        Self::TiltLeft,
        Self::TiltRight,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::X1 => "x1",
            Self::X2 => "x2",
            Self::Middle => "middle",
            Self::TiltLeft => "tilt-left",
            Self::TiltRight => "tilt-right",
        }
    }

    pub const fn is_tilt(self) -> bool {
        matches!(self, Self::TiltLeft | Self::TiltRight)
    }
}

impl FromStr for MouseButton {
    type Err = Error;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|button| button.name() == name)
            .ok_or_else(|| Error(format!("invalid mouse button: {name:?}")))
    }
}

/// A button or tilt emits one key press, one chord, or one window-manager command.
#[derive(Debug, Clone, PartialEq)]
pub enum MouseAction {
    Key(RemapKey),
    Chord(Hotkey),
    Command(loom_core::Command),
}

impl MouseAction {
    pub fn parse_key(text: &str) -> Result<Self, Error> {
        if text.contains('+') {
            text.parse()
                .map(Self::Chord)
                .map_err(|error: crate::ParseHotkeyError| Error(error.to_string()))
        } else {
            text.parse()
                .map(Self::Key)
                .map_err(|error: ParseRemapKeyError| Error(error.to_string()))
        }
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        if matches!(self, Self::Command(loom_core::Command::Exec(_))) {
            return Err(Error("exec cannot be bound to a mouse button".into()));
        }
        Ok(())
    }

    /// The field and value used by the TOML editor and MCP.
    pub fn field(&self) -> (&'static str, String) {
        match self {
            Self::Key(key) => ("key", key.name()),
            Self::Chord(chord) => ("key", chord.to_string()),
            Self::Command(command) => ("command", command.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputConfig {
    /// Maximum time between the two presses of a double-tap.
    pub double_tap_ms: u32,
    pub invert_wheel: bool,
    pub invert_horizontal_wheel: bool,
    pub remap: Vec<Remap>,
    pub mouse_buttons: BTreeMap<MouseButton, MouseAction>,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            double_tap_ms: 300,
            invert_wheel: false,
            invert_horizontal_wheel: false,
            remap: Vec::new(),
            mouse_buttons: BTreeMap::new(),
        }
    }
}

impl InputConfig {
    const DOUBLE_TAP_MS: std::ops::RangeInclusive<u32> = 50..=2000;

    pub(crate) fn from_raw(raw: RawInput) -> Result<Self, Error> {
        if !Self::DOUBLE_TAP_MS.contains(&raw.double_tap_ms) {
            return Err(Error(format!(
                "invalid input.double_tap_ms: {} (expected {}..={})",
                raw.double_tap_ms,
                Self::DOUBLE_TAP_MS.start(),
                Self::DOUBLE_TAP_MS.end()
            )));
        }
        let mut remap = Vec::new();
        for (from_name, target) in raw.remap {
            let key = |name: &str| {
                name.parse::<RemapKey>()
                    .map_err(|error| Error(format!("input.remap {from_name:?}: {error}")))
            };
            let from = key(&from_name)?;
            if remap.iter().any(|r: &Remap| r.from == from) {
                return Err(Error(format!(
                    "input.remap {from_name:?}: key is remapped twice"
                )));
            }
            let (to, tap) = if let toml::Value::String(to) = target {
                (key(&to)?, None)
            } else {
                let TapHold { tap, hold } = target.try_into().map_err(|_| {
                    Error(format!(
                        "input.remap {from_name:?}: expected a string or a table with string tap and hold keys"
                    ))
                })?;
                (key(&hold)?, Some(key(&tap)?))
            };
            remap.push(Remap { from, to, tap });
        }
        let mut mouse_buttons = BTreeMap::new();
        for (name, action) in raw.mouse_buttons {
            let button = name.parse::<MouseButton>()?;
            let action = match action {
                RawMouseAction::Key { key } => MouseAction::parse_key(&key)?,
                RawMouseAction::Command { command } => {
                    let parsed = command
                        .parse::<loom_core::Command>()
                        .map_err(|error| Error(error.to_string()))?;
                    MouseAction::Command(parsed)
                }
            };
            action.validate()?;
            mouse_buttons.insert(button, action);
        }
        Ok(Self {
            double_tap_ms: raw.double_tap_ms,
            invert_wheel: raw.invert_wheel,
            invert_horizontal_wheel: raw.invert_horizontal_wheel,
            remap,
            mouse_buttons,
        })
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct RawInput {
    double_tap_ms: u32,
    invert_wheel: bool,
    invert_horizontal_wheel: bool,
    remap: BTreeMap<String, toml::Value>,
    mouse_buttons: BTreeMap<String, RawMouseAction>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum RawMouseAction {
    Key { key: String },
    Command { command: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TapHold {
    tap: String,
    hold: String,
}

impl Default for RawInput {
    fn default() -> Self {
        let InputConfig {
            double_tap_ms,
            invert_wheel,
            invert_horizontal_wheel,
            ..
        } = InputConfig::default();
        Self {
            double_tap_ms,
            invert_wheel,
            invert_horizontal_wheel,
            remap: BTreeMap::new(),
            mouse_buttons: BTreeMap::new(),
        }
    }
}
