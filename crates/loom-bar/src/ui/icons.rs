//! Embedded line icons used by the Settings navigation.

use super::settings::Section;

fn section_icon(section: Section) -> (&'static str, &'static [u8]) {
    macro_rules! icon {
        ($file:literal) => {
            (
                concat!("icons/", $file, ".svg"),
                include_bytes!(concat!("../../assets/icons/", $file, ".svg")),
            )
        };
    }
    match section {
        Section::General => icon!("general"),
        Section::Appearance => icon!("appearance"),
        Section::Shortcuts => icon!("shortcuts"),
        Section::Layout => icon!("layout"),
        Section::Bar => icon!("bar"),
        Section::Input => icon!("input"),
        Section::Assistant => icon!("assistant"),
        Section::Taskbar => icon!("taskbar"),
        Section::Insights => icon!("insights"),
        Section::Rules => icon!("rules"),
        Section::WhatsNew => icon!("whats-new"),
        Section::About => icon!("about"),
    }
}

pub(crate) fn section_icon_path(section: Section) -> &'static str {
    section_icon(section).0
}

fn load_icon(path: &str) -> Option<&'static [u8]> {
    Section::ALL
        .into_iter()
        .map(section_icon)
        .find_map(|(name, bytes)| (name == path).then_some(bytes))
}

#[cfg(windows)]
pub(crate) struct IconAssets;

#[cfg(windows)]
impl gpui::AssetSource for IconAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(load_icon(path).map(std::borrow::Cow::Borrowed))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        Ok(Section::ALL
            .into_iter()
            .map(section_icon_path)
            .filter(|name| name.starts_with(path))
            .map(Into::into)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{load_icon, section_icon_path};
    use crate::ui::settings::Section;
    use std::{collections::HashSet, str};

    #[test]
    fn every_settings_section_has_its_own_embedded_stroke_icon() {
        let mut paths = HashSet::new();
        let mut drawings = HashSet::new();
        for section in Section::ALL {
            let path = section_icon_path(section);
            let svg = str::from_utf8(load_icon(path).expect(path)).expect(path);
            assert!(paths.insert(path), "reused path {path}");
            assert!(drawings.insert(svg), "reused drawing at {path}");
            for attribute in [
                "viewBox=\"0 0 24 24\"",
                "stroke=\"currentColor\"",
                "stroke-width=\"1.75\"",
                "stroke-linecap=\"round\"",
                "stroke-linejoin=\"round\"",
            ] {
                assert!(svg.contains(attribute), "missing {attribute} in {path}");
            }
        }
        assert_eq!(load_icon("icons/not-embedded.svg"), None);
    }
}
