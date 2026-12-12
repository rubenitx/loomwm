use std::{fmt, str::FromStr};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Letter(char),
    Digit(u8),
    Function(u8),
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
    Space,
    Tab,
    Escape,
    Backspace,
    Minus,
    Equal,
    Comma,
    Period,
    Backquote,
    Slash,
    Semicolon,
    Quote,
    BracketLeft,
    BracketRight,
    Backslash,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub mods: Modifiers,
    pub key: Key,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseHotkeyError(String);

impl fmt::Display for ParseHotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid hotkey key or modifier: {:?}", self.0)
    }
}

impl std::error::Error for ParseHotkeyError {}

impl FromStr for Hotkey {
    type Err = ParseHotkeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut mods = Modifiers::default();
        let mut parts = input.split('+').map(str::trim).peekable();
        while let Some(part) = parts.next() {
            let lower = part.to_ascii_lowercase();
            if parts.peek().is_none() {
                let key = parse_key(&lower).ok_or_else(|| ParseHotkeyError(part.into()))?;
                return Ok(Self { mods, key });
            }
            let modifier = match lower.as_str() {
                "alt" => &mut mods.alt,
                "ctrl" => &mut mods.ctrl,
                "shift" => &mut mods.shift,
                "win" => &mut mods.win,
                _ => return Err(ParseHotkeyError(part.into())),
            };
            if *modifier {
                return Err(ParseHotkeyError(part.into()));
            }
            *modifier = true;
        }
        Err(ParseHotkeyError(input.into()))
    }
}

pub(crate) fn parse_key(input: &str) -> Option<Key> {
    use Key::*;
    Some(match input {
        "left" => Left,
        "right" => Right,
        "up" => Up,
        "down" => Down,
        "home" => Home,
        "end" => End,
        "enter" => Enter,
        "space" => Space,
        "tab" => Tab,
        "escape" => Escape,
        "backspace" => Backspace,
        "minus" => Minus,
        "equal" => Equal,
        "comma" => Comma,
        "period" => Period,
        "backquote" => Backquote,
        "slash" => Slash,
        "semicolon" => Semicolon,
        "quote" => Quote,
        "bracketleft" => BracketLeft,
        "bracketright" => BracketRight,
        "backslash" => Backslash,
        "pageup" => PageUp,
        "pagedown" => PageDown,
        other => match other.as_bytes() {
            [c @ b'a'..=b'z'] => Letter(char::from(*c)),
            [c @ b'0'..=b'9'] => Digit(*c - b'0'),
            [b'f', b'1'..=b'9'] | [b'f', b'1'..=b'2', b'0'..=b'9'] => {
                let number = other[1..].parse().ok()?;
                if number > 24 {
                    return None;
                }
                Function(number)
            }
            _ => return None,
        },
    })
}
