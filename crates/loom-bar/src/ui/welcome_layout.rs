//! Welcome stage geometry in logical pixels, measured against the actual viewport.

pub(crate) const BODY_INSET: f32 = 44.0;
pub(crate) const COLUMN_GAP: f32 = 36.0;
pub(crate) const FIXED_COLUMN: f32 = 340.0;
const MIN_WIDE_COLUMN: f32 = 430.0;
const SHELL_BORDERS: f32 = 2.0;

#[derive(Debug, PartialEq)]
pub(crate) enum Stage {
    SideBySide { wide: f32 },
    Stacked { width: f32 },
}

pub(crate) fn stage(viewport_width: f32) -> Stage {
    let width = (viewport_width - 2.0 * BODY_INSET - SHELL_BORDERS).max(0.0);
    let wide = width - FIXED_COLUMN - COLUMN_GAP;
    if wide >= MIN_WIDE_COLUMN {
        Stage::SideBySide { wide }
    } else {
        Stage::Stacked { width }
    }
}

#[cfg(test)]
mod tests {
    use super::{Stage, stage};

    #[test]
    fn welcome_uses_fixed_copy_and_gives_remaining_width_to_preview() {
        // Both a 1920px display at 100% and a 1280-DIP display at 150% can
        // accommodate the Welcome window's preferred 1000-DIP width.
        assert_eq!(stage(1000.0), Stage::SideBySide { wide: 534.0 });
        assert_eq!(stage(950.0), Stage::SideBySide { wide: 484.0 });
    }

    #[test]
    fn welcome_stacks_before_preview_becomes_too_narrow() {
        assert_eq!(stage(896.0), Stage::SideBySide { wide: 430.0 });
        assert_eq!(stage(895.0), Stage::Stacked { width: 805.0 });
        assert_eq!(stage(600.0), Stage::Stacked { width: 510.0 });
    }
}
