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

impl Key {
    /// The Win32 virtual key used by both shortcut registration and input remapping.
    pub fn virtual_key(self) -> u8 {
        match self {
            Self::Letter(letter) => letter.to_ascii_uppercase() as u8,
            Self::Digit(digit) => b'0' + digit,
            Self::Function(number) => 0x6f + number,
            key => {
                Self::NAMED
                    .iter()
                    .find(|(_, named)| *named == key)
                    .unwrap()
                    .0
            }
        }
    }

    pub fn from_virtual_key(vk: u8) -> Option<Self> {
        match vk {
            b'A'..=b'Z' => Some(Self::Letter(char::from(vk.to_ascii_lowercase()))),
            b'0'..=b'9' => Some(Self::Digit(vk - b'0')),
            0x70..=0x87 => Some(Self::Function(vk - 0x6f)),
            _ => Self::NAMED
                .iter()
                .find(|&&(code, _)| code == vk)
                .map(|&(_, key)| key),
        }
    }

    const NAMED: &[(u8, Self)] = &[
        (0x25, Self::Left),
        (0x27, Self::Right),
        (0x26, Self::Up),
        (0x28, Self::Down),
        (0x24, Self::Home),
        (0x23, Self::End),
        (0x0d, Self::Enter),
        (0x20, Self::Space),
        (0x09, Self::Tab),
        (0x1b, Self::Escape),
        (0x08, Self::Backspace),
        (0xbd, Self::Minus),
        (0xbb, Self::Equal),
        (0xbc, Self::Comma),
        (0xbe, Self::Period),
        (0xc0, Self::Backquote),
        (0xbf, Self::Slash),
        (0xba, Self::Semicolon),
        (0xde, Self::Quote),
        (0xdb, Self::BracketLeft),
        (0xdd, Self::BracketRight),
        (0xdc, Self::Backslash),
        (0x21, Self::PageUp),
        (0x22, Self::PageDown),
    ];

    /// The name the configuration file uses for this key, e.g. `left` or `f5`.
    pub fn name(self) -> String {
        use Key::*;
        match self {
            Letter(letter) => letter.to_string(),
            Digit(digit) => digit.to_string(),
            Function(number) => format!("f{number}"),
            Left => "left".into(),
            Right => "right".into(),
            Up => "up".into(),
            Down => "down".into(),
            Home => "home".into(),
            End => "end".into(),
            Enter => "enter".into(),
            Space => "space".into(),
            Tab => "tab".into(),
            Escape => "escape".into(),
            Backspace => "backspace".into(),
            Minus => "minus".into(),
            Equal => "equal".into(),
            Comma => "comma".into(),
            Period => "period".into(),
            Backquote => "backquote".into(),
            Slash => "slash".into(),
            Semicolon => "semicolon".into(),
            Quote => "quote".into(),
            BracketLeft => "bracketleft".into(),
            BracketRight => "bracketright".into(),
            Backslash => "backslash".into(),
            PageUp => "pageup".into(),
            PageDown => "pagedown".into(),
        }
    }
}

/// Canonical spelling: modifiers in the order ctrl, alt, shift, win, then the key.
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.mods.ctrl, "ctrl"),
            (self.mods.alt, "alt"),
            (self.mods.shift, "shift"),
            (self.mods.win, "win"),
        ] {
            if held {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key.name())
    }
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
