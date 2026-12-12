//! Input-layer configuration: double-tap triggers, key remapping and wheel inversion.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::Deserialize;

use crate::{Error, Key, hotkey::parse_key};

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

/// Make `from` behave as `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remap {
    pub from: RemapKey,
    pub to: RemapKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputConfig {
    /// Maximum time between the two presses of a double-tap.
    pub double_tap_ms: u32,
    pub invert_wheel: bool,
    pub invert_horizontal_wheel: bool,
    pub remap: Vec<Remap>,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            double_tap_ms: 300,
            invert_wheel: false,
            invert_horizontal_wheel: false,
            remap: Vec::new(),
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
        for (from_name, to_name) in raw.remap {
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
            remap.push(Remap {
                from,
                to: key(&to_name)?,
            });
        }
        Ok(Self {
            double_tap_ms: raw.double_tap_ms,
            invert_wheel: raw.invert_wheel,
            invert_horizontal_wheel: raw.invert_horizontal_wheel,
            remap,
        })
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct RawInput {
    double_tap_ms: u32,
    invert_wheel: bool,
    invert_horizontal_wheel: bool,
    remap: BTreeMap<String, String>,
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
        }
    }
}
