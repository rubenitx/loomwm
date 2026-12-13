//! Accent colours and hex input.

use loom_config::normalize_hex_rgb;

/// Name, hex and note of the swatches offered by the tour and the settings.
pub(crate) const SWATCHES: [(&str, &str, &str); 6] = [
    ("Punch pink", "#f43888", "Personal preset"),
    ("Loom cyan", "#17fff9", "loomwm default"),
    ("Iris", "#ae9bff", ""),
    ("Apricot", "#ffc18a", ""),
    ("Mint", "#87e6b4", ""),
    ("Sky", "#93c4ff", ""),
];

pub(crate) const INVALID_HEX: &str = "Use six hex digits, like #F43888.";

/// A hex field's text as the `#rrggbb` that can be saved, or what to tell the user.
pub(crate) fn validate(text: &str) -> Result<String, &'static str> {
    normalize_hex_rgb(text).ok_or(INVALID_HEX)
}

/// `0xRRGGBB` of a `#rrggbb` string; invalid input falls back to the loomwm cyan.
pub(crate) fn rgb(hex: &str) -> u32 {
    parse_rgb(hex).unwrap_or(0x17fff9)
}

/// The swatch name for `hex`, if it is one of the offered colours.
pub(crate) fn swatch_name(hex: &str) -> Option<&'static str> {
    let hex = normalize_hex_rgb(hex)?;
    SWATCHES
        .iter()
        .find(|(_, swatch, _)| *swatch == hex)
        .map(|(name, ..)| *name)
}

pub(crate) const PICKER_PRESETS: [(&str, u32); 6] = [
    ("Punch pink", 0xf43888),
    ("Loom cyan", 0x17fff9),
    ("Iris", 0x905cff),
    ("Apricot", 0xff923d),
    ("Mint", 0x2ad994),
    ("Sky", 0x389bff),
];

pub(crate) fn parse_rgb(text: &str) -> Result<u32, &'static str> {
    validate(text).and_then(|hex| u32::from_str_radix(&hex[1..], 16).map_err(|_| INVALID_HEX))
}

pub(crate) fn hex(rgb: u32) -> String {
    format!("#{rgb:06x}")
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    pub fn from_rgb(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        let [r, g, b] = [r, g, b].map(|channel| f32::from(channel) / 255.0);
        let value = r.max(g).max(b);
        let delta = value - r.min(g).min(b);
        let sector = if delta == 0.0 {
            0.0
        } else if value == r {
            (g - b) / delta
        } else if value == g {
            2.0 + (b - r) / delta
        } else {
            4.0 + (r - g) / delta
        };
        Self {
            hue: (sector / 6.0).rem_euclid(1.0),
            saturation: if value == 0.0 { 0.0 } else { delta / value },
            value,
        }
    }

    pub fn to_rgb(self) -> u32 {
        let sector = self.hue.rem_euclid(1.0) * 6.0;
        let value = self.value.clamp(0.0, 1.0);
        let chroma = value * self.saturation.clamp(0.0, 1.0);
        let middle = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
        let channels = match sector as u8 {
            0 => [chroma, middle, 0.0],
            1 => [middle, chroma, 0.0],
            2 => [0.0, chroma, middle],
            3 => [0.0, middle, chroma],
            4 => [middle, 0.0, chroma],
            _ => [chroma, 0.0, middle],
        };
        let [r, g, b] = channels.map(|channel| ((channel + value - chroma) * 255.0).round() as u8);
        u32::from_be_bytes([0, r, g, b])
    }
}

#[derive(Default)]
pub(crate) struct RecentColors(Vec<u32>);

impl RecentColors {
    pub const LIMIT: usize = 6;

    pub fn record(&mut self, rgb: u32) {
        self.0.retain(|&color| color != rgb);
        self.0.insert(0, rgb);
        self.0.truncate(Self::LIMIT);
    }

    pub fn colors(&self) -> &[u32] {
        &self.0
    }
}

/// Dark or light text for a surface painted with `accent`, whichever reads better.
pub(crate) fn ink_for(accent: u32) -> u32 {
    let [_, r, g, b] = accent.to_be_bytes();
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
    if luminance > 0.35 { 0x0b0c11 } else { 0xffffff }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_input_is_normalized_or_explained() {
        assert_eq!(validate("F43888"), Ok("#f43888".into()));
        assert_eq!(validate(" #FFF "), Ok("#ffffff".into()));
        assert_eq!(validate("#12345"), Err(INVALID_HEX));
        assert_eq!(validate("pink"), Err(INVALID_HEX));
        assert_eq!(validate(""), Err(INVALID_HEX));
    }

    #[test]
    fn swatches_are_valid_and_found_by_hex_in_any_spelling() {
        for (_, hex, _) in SWATCHES {
            assert_eq!(validate(hex).as_deref(), Ok(hex));
        }
        assert_eq!(swatch_name("#F43888"), Some("Punch pink"));
        assert_eq!(swatch_name("17fff9"), Some("Loom cyan"));
        assert_eq!(swatch_name("#010203"), None);
        assert_eq!(swatch_name("nope"), None);
    }

    #[test]
    fn rgb_falls_back_to_the_default_accent() {
        assert_eq!(rgb("#f43888"), 0xf43888);
        assert_eq!(rgb("teal"), 0x17fff9);
        assert_eq!(rgb("bad"), 0xbbaadd, "three digits are shorthand");
    }

    #[test]
    fn picker_round_trips_rgb_and_hex_and_wraps_hue() {
        for rgb in [
            0, 0xffffff, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0xf43888, 0x123456,
        ] {
            assert_eq!(parse_rgb(&hex(Hsv::from_rgb(rgb).to_rgb())), Ok(rgb));
        }
        assert_eq!(
            Hsv {
                hue: 1.0,
                saturation: 1.0,
                value: 1.0
            }
            .to_rgb(),
            0xff0000
        );
        assert_eq!(
            Hsv {
                hue: 0.5,
                saturation: 0.0,
                value: 0.5
            }
            .to_rgb(),
            0x808080
        );
    }

    #[test]
    fn picker_parses_shorthand_without_accepting_partial_or_alpha_hex() {
        assert_eq!(hex(0x0123fe), "#0123fe");
        assert_eq!(parse_rgb(" #AbC "), Ok(0xaabbcc));
        assert_eq!(parse_rgb("0123FE"), Ok(0x0123fe));
        for invalid in ["", "#1", "#1234", "#12345", "#12345678", "#abczef"] {
            assert_eq!(parse_rgb(invalid), Err(INVALID_HEX));
        }
    }

    #[test]
    fn picker_presets_use_exact_rgb_values() {
        assert_eq!(
            PICKER_PRESETS,
            [
                ("Punch pink", 0xf43888),
                ("Loom cyan", 0x17fff9),
                ("Iris", 0x905cff),
                ("Apricot", 0xff923d),
                ("Mint", 0x2ad994),
                ("Sky", 0x389bff),
            ]
        );
    }

    #[test]
    fn recent_colours_are_unique_newest_first_and_bounded() {
        let mut recent = RecentColors::default();
        assert!(recent.colors().is_empty());
        for rgb in 1..=7 {
            recent.record(rgb);
        }
        assert_eq!(recent.colors(), &[7, 6, 5, 4, 3, 2]);
        recent.record(4);
        recent.record(4);
        assert_eq!(recent.colors(), &[4, 7, 6, 5, 3, 2]);
    }

    #[test]
    fn text_on_an_accent_stays_readable() {
        assert_eq!(ink_for(0x17fff9), 0x0b0c11);
        assert_eq!(ink_for(0xffc18a), 0x0b0c11);
        assert_eq!(ink_for(0x1a237e), 0xffffff);
    }
}
