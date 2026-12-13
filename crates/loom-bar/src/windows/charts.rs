//! The Insights page's drawings: cards, ranked bars, the hourly sparkline and daily columns.
//! Every chart grows in when it appears, staggered, unless motion is off.

use std::time::Duration;

use gpui::{Animation, AnimationExt, FontWeight, div, ease_out_quint, prelude::*, px, relative};

use super::kit::{self, Accent, muted};
use crate::ui::{
    insights::{DayBar, Row},
    motion::stagger,
};

const SPARK_HEIGHT: f32 = 84.0;
const DAY_HEIGHT: f32 = 96.0;

fn animated<E>(
    element: E,
    duration: Duration,
    id: (&'static str, usize),
    apply: impl Fn(E, f32) -> E + 'static,
) -> gpui::AnyElement
where
    E: IntoElement + gpui::Styled + 'static,
    gpui::AnimationElement<E>: IntoElement,
{
    if duration.is_zero() {
        apply(element, 1.0).into_any_element()
    } else {
        element
            .with_animation(
                id,
                Animation::new(duration).with_easing(ease_out_quint()),
                apply,
            )
            .into_any_element()
    }
}

/// A glass card with a title.
pub(super) fn card(title: &str, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(kit::white(0.08))
        .bg(kit::hsla(kit::GLASS).opacity(0.62))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(kit::text_color(kit::MUTED))
                .child(title.to_uppercase()),
        )
        .child(body)
}

/// A headline number that fades up with the other cards of its row.
pub(super) fn stat_card(
    label: &str,
    value: String,
    accent: Option<Accent>,
    duration: Duration,
    key: usize,
) -> gpui::AnyElement {
    let body = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(kit::white(0.08))
        .bg(kit::white(0.03))
        .child(muted(label.to_owned()).text_size(px(12.0)))
        .child(
            div()
                .text_size(px(26.0))
                .font_weight(FontWeight::SEMIBOLD)
                .overflow_hidden()
                .whitespace_nowrap()
                .when_some(accent, |el, accent| el.text_color(accent.color))
                .child(value),
        );
    animated(body, duration, ("stat", key), move |el, t| {
        let p = stagger(t, key);
        el.opacity(p).mt(px(8.0 * (1.0 - p)))
    })
}

/// Ranked lines: name, a bar relative to the top entry, the value and the share.
pub(super) fn ranked_bars(
    rows: &[Row],
    accent: Accent,
    duration: Duration,
    scope: &'static str,
    key: usize,
    empty: &str,
) -> gpui::Div {
    if rows.is_empty() {
        return div().child(muted(empty.to_owned()));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(rows.iter().enumerate().map(|(index, row)| {
            let fraction = row.fraction;
            let fill = div()
                .h_full()
                .rounded_full()
                .bg(accent.color.opacity(if index == 0 { 0.95 } else { 0.6 }))
                .w(relative(fraction));
            let fill = animated(fill, duration, (scope, key * 100 + index), move |el, t| {
                el.w(relative(fraction * stagger(t, index)))
            });
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(row.name.clone()),
                        )
                        .child(muted(row.value.clone()).text_size(px(12.5)))
                        .child(
                            muted(format!("{}%", row.share))
                                .w(px(38.0))
                                .text_size(px(12.0))
                                .flex()
                                .justify_end(),
                        ),
                )
                .child(
                    div()
                        .h(px(6.0))
                        .w_full()
                        .rounded_full()
                        .bg(kit::white(0.07))
                        .child(fill),
                )
        }))
}

/// Switches per hour of the day; the current hour is outlined.
pub(super) fn hour_sparkline(
    line: &[f32; 24],
    current_hour: usize,
    accent: Accent,
    duration: Duration,
    key: usize,
) -> gpui::Div {
    let columns = line.iter().enumerate().map(|(hour, &height)| {
        let bar = div()
            .w_full()
            .rounded_t(px(3.0))
            .h(px((SPARK_HEIGHT * height).max(2.0)))
            .bg(if height > 0.0 {
                accent
                    .color
                    .opacity(if hour == current_hour { 1.0 } else { 0.62 })
            } else {
                kit::white(0.09)
            });
        let bar = animated(bar, duration, ("hour", key * 100 + hour), move |el, t| {
            el.h(px((SPARK_HEIGHT * height * stagger(t, hour / 3)).max(2.0)))
        });
        div()
            .flex_1()
            .h(px(SPARK_HEIGHT))
            .flex()
            .items_end()
            .child(bar)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().flex().gap(px(3.0)).children(columns))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(11.0))
                .text_color(kit::text_color(kit::FIELD))
                .children(["00", "06", "12", "18", "23"].map(|hour| div().child(hour))),
        )
}

/// One column per day with its focused time.
pub(super) fn day_columns(
    bars: &[DayBar],
    accent: Accent,
    duration: Duration,
    key: usize,
) -> gpui::Div {
    div()
        .flex()
        .gap(px(10.0))
        .children(bars.iter().enumerate().map(|(index, day)| {
            let height = day.fraction;
            let column = div()
                .w_full()
                .rounded_t(px(5.0))
                .h(px((DAY_HEIGHT * height).max(2.0)))
                .bg(if day.today {
                    accent.color
                } else {
                    accent.color.opacity(0.5)
                });
            let column = animated(
                column,
                duration,
                ("day", key * 100 + index),
                move |el, t| el.h(px((DAY_HEIGHT * height * stagger(t, index)).max(2.0))),
            );
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    muted(day.value.clone())
                        .text_size(px(11.0))
                        .whitespace_nowrap(),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(DAY_HEIGHT))
                        .flex()
                        .items_end()
                        .child(column),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .when(day.today, |el| {
                            el.font_weight(FontWeight::SEMIBOLD)
                                .text_color(accent.color)
                        })
                        .child(day.label),
                )
        }))
}
