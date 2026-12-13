//! Mouse wheel inversion.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::daemon) enum Axis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::daemon) struct WheelInversion {
    pub vertical: bool,
    pub horizontal: bool,
}

/// The signed delta stored in the high word of a wheel event's `mouseData`.
pub(in crate::daemon) fn delta(mouse_data: u32) -> i32 {
    i32::from((mouse_data >> 16) as u16 as i16)
}

impl WheelInversion {
    pub fn is_active(self) -> bool {
        self.vertical || self.horizontal
    }

    /// The delta to inject in place of a wheel event, or `None` to let it through.
    pub fn inverted(self, axis: Axis, mouse_data: u32) -> Option<i32> {
        let enabled = match axis {
            Axis::Vertical => self.vertical,
            Axis::Horizontal => self.horizontal,
        };
        let delta = delta(mouse_data);
        (enabled && delta != 0).then(|| delta.saturating_neg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: WheelInversion = WheelInversion {
        vertical: true,
        horizontal: true,
    };

    fn data(delta: i16) -> u32 {
        u32::from(delta as u16) << 16
    }

    #[test]
    fn reads_the_signed_high_word() {
        assert_eq!(delta(data(120)), 120);
        assert_eq!(delta(data(-120)), -120);
        assert_eq!(delta(data(i16::MIN) | 0xffff), i32::from(i16::MIN));
    }

    #[test]
    fn inverts_each_axis_independently() {
        let vertical = WheelInversion {
            vertical: true,
            horizontal: false,
        };
        assert_eq!(vertical.inverted(Axis::Vertical, data(120)), Some(-120));
        assert_eq!(vertical.inverted(Axis::Vertical, data(-240)), Some(240));
        assert_eq!(vertical.inverted(Axis::Horizontal, data(120)), None);
        let horizontal = WheelInversion {
            vertical: false,
            horizontal: true,
        };
        assert_eq!(horizontal.inverted(Axis::Horizontal, data(-120)), Some(120));
        assert_eq!(horizontal.inverted(Axis::Vertical, data(-120)), None);
    }

    #[test]
    fn high_resolution_deltas_keep_their_size() {
        assert_eq!(BOTH.inverted(Axis::Vertical, data(15)), Some(-15));
        assert_eq!(BOTH.inverted(Axis::Vertical, data(-1)), Some(1));
    }

    #[test]
    fn the_extreme_delta_does_not_overflow() {
        assert_eq!(BOTH.inverted(Axis::Vertical, data(i16::MIN)), Some(32768));
    }

    #[test]
    fn a_zero_delta_and_the_default_pass_through() {
        assert_eq!(BOTH.inverted(Axis::Vertical, 0), None);
        assert_eq!(
            WheelInversion::default().inverted(Axis::Vertical, data(120)),
            None
        );
        assert!(!WheelInversion::default().is_active());
        assert!(BOTH.is_active());
    }
}
