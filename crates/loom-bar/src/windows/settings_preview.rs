use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Div, FontWeight, Hsla, div, ease_out_quint, linear_color_stop,
    linear_gradient, prelude::*, px, rgb,
};
use loom_config::{BarModule, BarZone, Config, WorkspaceLabel};
use loom_core::LayoutKind;

use super::{
    clock::preview_time,
    kit::{self, Accent, muted},
};
use crate::ui::color;

pub(super) fn desktop(
    config: &Config,
    monitor: usize,
    accent: Accent,
    border: Hsla,
    replay: usize,
) -> Div {
    let bar = &config.bar;
    let outer = config.layout.perimeter_gap() as f32 * 0.18;
    let inner = config.layout.gap.clamp(0, 200) as f32 * 0.18;
    let tile = |title: &'static str, focused: bool| {
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(7.0))
            .border(px(if focused && config.border.enabled {
                config.border.width as f32
            } else {
                1.0
            }))
            .border_color(if focused && config.border.enabled {
                border
            } else {
                kit::white(0.13)
            })
            .bg(rgb(0x151925))
            .p(px(8.0))
            .child(
                div()
                    .truncate()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(
                [0x45496a, 0x383c55, 0x2d3148]
                    .into_iter()
                    .map(|tone| div().my(px(5.0)).h(px(3.0)).rounded_full().bg(rgb(tone))),
            )
            .when(config.dim.enabled && !focused, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(kit::hsla(0x000000).opacity(config.dim.strength)),
                )
            })
    };
    let niri = config.layout.default_layout == LayoutKind::Niri;
    let tiles = div()
        .flex()
        .flex_1()
        .min_h_0()
        .gap(px(inner))
        .p(px(outer))
        .child(tile("Browser", true))
        .child(if niri {
            tile("Editor", false)
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(inner))
                .child(tile("Editor", false))
                .child(tile("Terminal", false))
        });
    let (clock, date) = preview_time(bar);
    let icon_size = bar.icon_size as f32 * 0.75;
    let icon = |glyph, background| {
        div()
            .flex_none()
            .size(px(icon_size))
            .rounded(px(3.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(icon_size * 0.7))
            .bg(rgb(background))
            .child(glyph)
    };
    let workspaces = || {
        div().flex().gap(px(2.0)).items_center().children(
            [
                ("1", "Web", true, false),
                ("2", "Code", false, false),
                ("3", "Chat", false, true),
            ]
            .into_iter()
            .filter(|&(_, _, _, empty)| !empty || !bar.hide_empty_workspaces)
            .map(|(number, name, focused, empty)| {
                let label = if !bar.show_labels {
                    if empty { "·" } else { "" }.to_owned()
                } else {
                    match bar.workspace_label {
                        WorkspaceLabel::Number => number.to_owned(),
                        WorkspaceLabel::Name => name.to_owned(),
                        WorkspaceLabel::Both => format!("{number} {name}"),
                    }
                };
                let icons = if bar.show_app_icons && !empty {
                    bar.max_icons.unwrap_or(3)
                } else {
                    0
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .px(px(3.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(if focused {
                        accent.color
                    } else {
                        kit::white(0.0)
                    })
                    .when(empty, |el| el.opacity(0.5))
                    .child(label)
                    .children(
                        [("W", 0x287a96), ("E", 0x8054ad), ("T", 0x4c7555)]
                            .into_iter()
                            .take(icons)
                            .map(|(glyph, bg)| icon(glyph, bg)),
                    )
            }),
        )
    };
    let module = |module| match module {
        BarModule::FocusedTitle => div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(3.0))
            .child(icon("W", 0x287a96))
            .child(div().truncate().child("Browser")),
        BarModule::Workspaces => workspaces(),
        BarModule::Cpu => div().child("CPU 14%"),
        BarModule::Ram => div().child("RAM 42%"),
        BarModule::Battery => div().child("▣ 86%"),
        BarModule::Clock => div().child(clock.clone()),
        BarModule::Date => div().child(date.clone()),
    };
    let modules = bar.modules();
    let sample_bar = div()
        .flex()
        .flex_none()
        .justify_between()
        .gap(px(3.0))
        .p(px(3.0))
        .min_h(px(bar.height as f32 * 0.68))
        .text_size(px(bar.font_size as f32 * 0.73))
        .when(bar.blur, |el| el.bg(rgb(0x414067)))
        .children(BarZone::ALL.map(|zone| {
            let items = modules.zone(zone);
            let group = div().flex().min_w_0().items_center();
            let group = match zone {
                BarZone::Left => group.flex_1(),
                BarZone::Center => group,
                BarZone::Right => group.flex_1().justify_end(),
            };
            group.when(!items.is_empty() || zone == BarZone::Left, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .items_center()
                        .gap(px(3.0))
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(bar.radius as f32 * 0.7))
                        .border_1()
                        .border_color(kit::white(0.08))
                        .bg(kit::hsla(kit::GLASS).opacity(bar.background_opacity))
                        .when(zone == BarZone::Left, |el| el.child(kit::logo(icon_size)))
                        .children(items.iter().copied().map(module)),
                )
            })
        }));
    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(9.0))
        .border_1()
        .border_color(kit::white(0.1))
        .bg(linear_gradient(
            150.0,
            linear_color_stop(kit::hsla(0x414067), 0.0),
            linear_color_stop(kit::hsla(0x161b2c), 1.0),
        ))
        .when(bar.monitor_enabled(monitor), |el| el.child(sample_bar))
        .child(div().h(px(134.0)).flex().flex_col().child(
            if config.animations.enabled && config.animations.duration_ms > 0 {
                let duration = Duration::from_secs_f64(
                    f64::from(config.animations.duration_ms)
                        / (1000.0 * f64::from(config.animations.speed)),
                );
                tiles
                    .with_animation(
                        ("layout-motion", replay),
                        Animation::new(duration).with_easing(ease_out_quint()),
                        |el, fraction| el.opacity(0.25 + 0.75 * fraction),
                    )
                    .into_any_element()
            } else {
                tiles.into_any_element()
            },
        ))
        .child(
            div()
                .px(px(8.0))
                .pb(px(5.0))
                .text_size(px(10.0))
                .child(muted(if !bar.monitor_enabled(monitor) {
                    "Bar hidden on this display"
                } else if bar.blur {
                    "Frosted backdrop · simulated"
                } else {
                    "Desktop sample"
                })),
        )
}

pub(super) fn preview_border(config: &Config, draft: Option<&str>) -> Hsla {
    let draft = draft.and_then(loom_config::normalize_hex_rgb);
    kit::hsla(color::rgb(draft.as_deref().unwrap_or(&config.border.color)))
}
