//! Shared, wall-clock exit timeline for all bars and panels.

use std::time::Duration;

use crate::ui::motion::{duration, ease};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    Fade,
    Unweave,
}

pub(super) fn timing(enabled: bool, system: bool, speed: f32) -> (Style, Duration) {
    if enabled && system {
        (
            Style::Unweave,
            duration(true, true, speed, 120).min(Duration::from_millis(160)),
        )
    } else {
        (Style::Fade, Duration::from_millis(50))
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Frame {
    pub bar_opacity: f32,
    pub retract: f32,
    pub card_opacity: f32,
    pub threads: f32,
}

impl Style {
    pub fn sample(self, progress: f32) -> Frame {
        let p = progress.clamp(0.0, 1.0);
        match self {
            Self::Fade => Frame {
                bar_opacity: 1.0 - p,
                retract: 0.0,
                card_opacity: 0.0,
                threads: 0.0,
            },
            Self::Unweave => Frame {
                bar_opacity: 1.0 - ease(p / 0.72),
                retract: ease(p / 0.72),
                card_opacity: ease(p / 0.35) * (1.0 - ease((p - 0.40) / 0.60)),
                threads: 4.0 * ((p - 0.30) / 0.70).max(0.0).powi(2) * (1.0 - p),
            },
        }
    }
}

#[cfg(windows)]
pub(super) fn card(frame: &Frame, height: f32, accent: gpui::Hsla) -> gpui::Div {
    use super::kit;
    use gpui::{div, prelude::*, px};

    let card_height = (height - 4.0).clamp(0.0, 34.0);
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .relative()
                .w(px(160.0))
                .h(px(card_height))
                .flex()
                .items_center()
                .justify_center()
                .children((-2_i16..=2).map(|row| {
                    let y = f32::from(row);
                    let width = 32.0 + frame.retract * (92.0 - y.abs() * 18.0);
                    div()
                        .absolute()
                        .left(px((160.0 - width) / 2.0 + y * frame.retract * 6.0))
                        .top(px(card_height * (0.5 + y * 0.16)))
                        .w(px(width))
                        .h(px(1.0))
                        .rounded_full()
                        .bg(accent.opacity(frame.threads))
                }))
                .child(
                    div()
                        .w(px(44.0 + 26.0 * (1.0 - frame.retract)))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(9.0))
                        .border_1()
                        .border_color(accent.opacity(0.35))
                        .bg(kit::hsla(kit::GLASS).opacity(kit::GLASS_OPACITY))
                        .opacity(frame.card_opacity)
                        .child(kit::animated_logo(
                            card_height * 0.74,
                            accent,
                            frame.card_opacity,
                        )),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{Style, timing};
    use std::time::Duration;

    #[test]
    fn farewell_keeps_the_existing_exit_budget_at_every_speed() {
        for (speed, ms) in [(0.5, 160), (1.0, 120), (2.0, 60)] {
            assert_eq!(
                timing(true, true, speed),
                (Style::Unweave, Duration::from_millis(ms))
            );
        }
    }

    #[test]
    fn farewell_uses_a_shorter_stationary_fade_for_either_motion_preference() {
        for (enabled, system) in [(false, true), (true, false), (false, false)] {
            assert_eq!(
                timing(enabled, system, 2.0),
                (Style::Fade, Duration::from_millis(50))
            );
        }
        let frame = Style::Fade.sample(0.5);
        assert_eq!(frame.bar_opacity, 0.5);
        assert_eq!(frame.retract, 0.0);
        assert_eq!(frame.card_opacity, 0.0);
        assert_eq!(frame.threads, 0.0);
    }

    #[test]
    fn farewell_unweaves_the_bar_into_the_card_then_leaves_no_visible_frame() {
        let sample = |p| Style::Unweave.sample(p);
        assert_eq!(sample(-1.0), sample(0.0));
        assert_eq!(sample(0.0).bar_opacity, 1.0);
        assert_eq!(sample(0.0).retract, 0.0);
        assert_eq!(sample(0.0).card_opacity, 0.0);
        assert_eq!(sample(0.0).threads, 0.0);
        assert!(sample(0.4).bar_opacity < sample(0.2).bar_opacity);
        assert!(sample(0.4).retract > sample(0.2).retract);
        assert!(sample(0.4).card_opacity > sample(0.2).card_opacity);
        assert!(sample(0.8).threads > sample(0.4).threads);
        assert!(sample(0.8).card_opacity < sample(0.4).card_opacity);
        assert_eq!(sample(1.0), sample(2.0));
        assert_eq!(sample(1.0).bar_opacity, 0.0);
        assert_eq!(sample(1.0).card_opacity, 0.0);
        assert_eq!(sample(1.0).threads, 0.0);
    }
}
