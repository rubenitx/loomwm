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
    normalize_hex_rgb(hex)
        .and_then(|hex| u32::from_str_radix(&hex[1..], 16).ok())
        .unwrap_or(0x17fff9)
}

/// The swatch name for `hex`, if it is one of the offered colours.
pub(crate) fn swatch_name(hex: &str) -> Option<&'static str> {
    let hex = normalize_hex_rgb(hex)?;
    SWATCHES
        .iter()
        .find(|(_, swatch, _)| *swatch == hex)
        .map(|(name, ..)| *name)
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
    fn text_on_an_accent_stays_readable() {
        assert_eq!(ink_for(0x17fff9), 0x0b0c11);
        assert_eq!(ink_for(0xffc18a), 0x0b0c11);
        assert_eq!(ink_for(0x1a237e), 0xffffff);
    }
}
