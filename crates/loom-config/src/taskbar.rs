use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarStyle {
    #[default]
    Normal,
    Clear,
    Blur,
    Acrylic,
}

impl TaskbarStyle {
    /// The spelling used in the configuration file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Clear => "clear",
            Self::Blur => "blur",
            Self::Acrylic => "acrylic",
        }
    }

    /// `ACCENT_STATE` value for `SetWindowCompositionAttribute`:
    /// 0 = ACCENT_DISABLED, 2 = ACCENT_ENABLE_TRANSPARENTGRADIENT,
    /// 3 = ACCENT_ENABLE_BLURBEHIND, 4 = ACCENT_ENABLE_ACRYLICBLURBEHIND.
    pub fn accent_state(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::Clear => 2,
            Self::Blur => 3,
            Self::Acrylic => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaskbarConfig {
    pub style: TaskbarStyle,
    pub color: String,
    pub hide: bool,
}

impl Default for TaskbarConfig {
    fn default() -> Self {
        Self {
            style: TaskbarStyle::Normal,
            color: "#00000000".to_owned(),
            hide: false,
        }
    }
}

impl TaskbarConfig {
    /// Parses `color` (`#RRGGBBAA`, or `#RRGGBB` = opaque) into the `0xAABBGGRR`
    /// value that the accent policy's `GradientColor` expects.
    pub fn rgba(&self) -> Result<u32, String> {
        let bad = || {
            format!(
                "invalid taskbar color {:?}: expected #RRGGBB or #RRGGBBAA",
                self.color
            )
        };
        let hex = self.color.strip_prefix('#').ok_or_else(bad)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let value = match hex.len() {
            6 => u32::from_str_radix(hex, 16).map(|rgb| (rgb << 8) | 0xFF),
            8 => u32::from_str_radix(hex, 16),
            _ => return Err(bad()),
        }
        .map_err(|_| bad())?;
        let [r, g, b, a] = value.to_be_bytes();
        Ok(u32::from_le_bytes([r, g, b, a]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<TaskbarConfig, toml::de::Error> {
        toml::from_str(text)
    }

    #[test]
    fn defaults() {
        let config = parse("").unwrap();
        assert_eq!(config, TaskbarConfig::default());
        assert_eq!(config.style, TaskbarStyle::Normal);
        assert_eq!(config.color, "#00000000");
        assert!(!config.hide);
    }

    #[test]
    fn parses_every_style() {
        for (name, style, state) in [
            ("normal", TaskbarStyle::Normal, 0),
            ("clear", TaskbarStyle::Clear, 2),
            ("blur", TaskbarStyle::Blur, 3),
            ("acrylic", TaskbarStyle::Acrylic, 4),
        ] {
            let config = parse(&format!("style = \"{name}\"")).unwrap();
            assert_eq!(config.style, style);
            assert_eq!(style.accent_state(), state);
        }
    }

    #[test]
    fn rejects_unknown_style_and_field() {
        assert!(parse("style = \"glass\"").is_err());
        assert!(parse("colour = \"#000000\"").is_err());
    }

    #[test]
    fn parses_color_and_hide() {
        let config = parse("color = \"#112233\"\nhide = true").unwrap();
        assert!(config.hide);
        assert_eq!(config.color, "#112233");
    }

    #[test]
    fn color_is_abgr() {
        let with = |color: &str| TaskbarConfig {
            color: color.to_owned(),
            ..TaskbarConfig::default()
        };
        assert_eq!(with("#00000000").rgba(), Ok(0));
        assert_eq!(with("#11223344").rgba(), Ok(0x4433_2211));
        assert_eq!(with("#112233").rgba(), Ok(0xFF33_2211));
        assert_eq!(with("#aBcDeF80").rgba(), Ok(0x80EF_CDAB));
    }

    #[test]
    fn bad_colors_name_the_value() {
        for bad in [
            "",
            "112233",
            "#12345",
            "#1234567",
            "#gg0000",
            "#+12345",
            "#112233445",
        ] {
            let config = TaskbarConfig {
                color: bad.to_owned(),
                ..TaskbarConfig::default()
            };
            let error = config.rgba().unwrap_err();
            assert!(error.contains(&format!("{bad:?}")), "{error}");
        }
    }
}
