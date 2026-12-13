//! Turning a pressed key and its modifiers into a shortcut.

use std::fmt;

use loom_config::{Hotkey, Key, Modifiers};

use crate::palette::key_hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChordError {
    NeedsModifier,
    UnsupportedKey,
}

impl fmt::Display for ChordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NeedsModifier => {
                "Add a modifier (Ctrl, Alt, Shift or Win) so typing never triggers it."
            }
            Self::UnsupportedKey => "That key cannot be used in a shortcut. Press another one.",
        })
    }
}

/// The shortcut key named by GPUI's lowercase key string, such as `a`, `3`, `left` or `\``.
pub(crate) fn key_from_name(name: &str) -> Option<Key> {
    let name = name.trim();
    let mut chars = name.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        return Some(match only {
            'A'..='Z' => Key::Letter(only.to_ascii_lowercase()),
            'a'..='z' => Key::Letter(only),
            '0'..='9' => Key::Digit(only as u8 - b'0'),
            '`' => Key::Backquote,
            '-' => Key::Minus,
            '=' => Key::Equal,
            ',' => Key::Comma,
            '.' => Key::Period,
            '/' => Key::Slash,
            ';' => Key::Semicolon,
            '\'' => Key::Quote,
            '[' => Key::BracketLeft,
            ']' => Key::BracketRight,
            '\\' => Key::Backslash,
            _ => return None,
        });
    }
    // Named keys share the configuration file's spelling (left, enter, f5, pageup...).
    format!("alt+{}", name.to_ascii_lowercase())
        .parse::<Hotkey>()
        .ok()
        .map(|hotkey| hotkey.key)
}

/// A shortcut needs at least one modifier, so ordinary typing never triggers it.
pub(crate) fn capture(mut mods: Modifiers, key: &str) -> Result<Hotkey, ChordError> {
    // GPUI reports shifted US punctuation as the symbol, with Shift cleared.
    let key = key.trim();
    let key = if key.len() == 1 {
        const SHIFTED: [(&str, &str); 21] = [
            ("~", "`"),
            ("!", "1"),
            ("@", "2"),
            ("#", "3"),
            ("$", "4"),
            ("%", "5"),
            ("^", "6"),
            ("&", "7"),
            ("*", "8"),
            ("(", "9"),
            (")", "0"),
            ("_", "-"),
            ("+", "="),
            ("{", "["),
            ("}", "]"),
            ("|", "\\"),
            (":", ";"),
            ("\"", "'"),
            ("<", ","),
            (">", "."),
            ("?", "/"),
        ];
        SHIFTED
            .iter()
            .find_map(|&(symbol, base)| (key == symbol).then_some(base))
            .map_or(key, |base| {
                mods.shift = true;
                base
            })
    } else {
        key
    };
    let key = key_from_name(key).ok_or(ChordError::UnsupportedKey)?;
    if !(mods.alt || mods.ctrl || mods.shift || mods.win) {
        return Err(ChordError::NeedsModifier);
    }
    Ok(Hotkey { mods, key })
}

/// The labels of each key cap, e.g. `["Ctrl", "Alt", "Space"]`.
pub(crate) fn caps(hotkey: Hotkey) -> Vec<String> {
    key_hint(hotkey).split('+').map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(alt: bool, ctrl: bool, shift: bool, win: bool) -> Modifiers {
        Modifiers {
            alt,
            ctrl,
            shift,
            win,
        }
    }

    #[test]
    fn a_chord_with_a_modifier_becomes_a_hotkey() {
        assert_eq!(
            capture(mods(true, false, true, false), "right"),
            Ok("alt+shift+right".parse().unwrap())
        );
        assert_eq!(
            capture(mods(true, true, false, false), "space"),
            Ok("ctrl+alt+space".parse().unwrap())
        );
        assert_eq!(
            capture(mods(false, false, false, true), "3"),
            Ok("win+3".parse().unwrap())
        );
        assert_eq!(
            capture(mods(true, false, false, false), "`"),
            Ok("alt+backquote".parse().unwrap())
        );
        assert_eq!(
            capture(mods(true, false, false, false), "f5"),
            Ok("alt+f5".parse().unwrap())
        );
    }

    #[test]
    fn recorded_names_are_normalized_before_chord_validation() {
        let chord = capture(mods(true, true, true, false), "  F24 ").unwrap();
        assert_eq!(chord.to_string(), "ctrl+alt+shift+f24");
        assert_eq!(
            capture(mods(false, true, false, false), "+")
                .unwrap()
                .to_string(),
            "ctrl+shift+equal"
        );
        assert_eq!(
            capture(mods(false, false, false, false), " a "),
            Err(ChordError::NeedsModifier)
        );
    }

    #[test]
    fn shifted_us_symbols_record_their_base_key_with_shift() {
        for (symbol, name) in [
            ("~", "backquote"),
            ("!", "1"),
            ("@", "2"),
            ("#", "3"),
            ("$", "4"),
            ("%", "5"),
            ("^", "6"),
            ("&", "7"),
            ("*", "8"),
            ("(", "9"),
            (")", "0"),
            ("_", "minus"),
            ("+", "equal"),
            ("{", "bracketleft"),
            ("}", "bracketright"),
            ("|", "backslash"),
            (":", "semicolon"),
            ("\"", "quote"),
            ("<", "comma"),
            (">", "period"),
            ("?", "slash"),
        ] {
            assert_eq!(
                capture(Modifiers::default(), symbol),
                Ok(format!("shift+{name}").parse().unwrap())
            );
        }
    }

    #[test]
    fn typing_keys_without_a_modifier_are_refused_with_a_reason() {
        let error = capture(mods(false, false, false, false), "a").unwrap_err();
        assert_eq!(error, ChordError::NeedsModifier);
        assert_eq!(
            error.to_string(),
            "Add a modifier (Ctrl, Alt, Shift or Win) so typing never triggers it."
        );
    }

    #[test]
    fn keys_a_hotkey_cannot_name_are_unsupported() {
        for key in ["insert", "delete", "menu", "back", "é", "", "alt", "ab"] {
            assert_eq!(
                capture(mods(true, false, false, false), key),
                Err(ChordError::UnsupportedKey),
                "{key:?}"
            );
        }
    }

    #[test]
    fn key_caps_read_naturally() {
        assert_eq!(
            caps("ctrl+alt+space".parse().unwrap()),
            ["Ctrl", "Alt", "Space"]
        );
        assert_eq!(
            caps("alt+shift+left".parse().unwrap()),
            ["Alt", "Shift", "←"]
        );
        assert_eq!(caps("alt+period".parse().unwrap()), ["Alt", "."]);
    }
}
