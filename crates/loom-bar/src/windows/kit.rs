//! The glass look of the welcome tour and settings: palette, controls and the mock desktop.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Div, ElementId, FontWeight, Hsla, SharedString, Stateful, div,
    ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
};
use loom_core::LayoutKind;

use crate::ui::{color, text::TextInput, welcome::App};

pub(super) const GLASS: u32 = 0x0f1117;
pub(super) const BACKDROP: u32 = 0x0b0c11;
pub(super) const TEXT: u32 = 0xf6f3f8;
pub(super) const MUTED: u32 = 0xacaaba;
pub(super) const FIELD: u32 = 0x747182;
pub(super) const WARNING: u32 = 0xffc299;
pub(super) const GLASS_OPACITY: f32 = 0.94;

pub(super) fn white(alpha: f32) -> Hsla {
    Hsla::from(rgb(0xffffff)).opacity(alpha)
}

pub(super) fn hsla(value: u32) -> Hsla {
    Hsla::from(rgb(value))
}

pub(super) fn text_color(value: u32) -> Hsla {
    hsla(value)
}

/// The accent and the colour of text drawn on top of it.
#[derive(Clone, Copy)]
pub(super) struct Accent {
    pub color: Hsla,
    pub ink: Hsla,
}

impl Accent {
    pub fn new(rgb24: u32) -> Self {
        Self {
            color: hsla(rgb24),
            ink: hsla(color::ink_for(rgb24)),
        }
    }
}

/// The rounded glass surface fills the window so DWM does not draw a second silhouette.
pub(super) fn shell(accent: Accent, content: impl IntoElement) -> Div {
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(hsla(GLASS).opacity(GLASS_OPACITY))
        .font_family("Segoe UI")
        .text_size(px(14.0))
        .text_color(text_color(TEXT))
        .child(
            // Use the entire inset panel so no edge of a smaller glow can show through.
            div()
                .absolute()
                .inset_0()
                .rounded(px(13.0))
                .bg(linear_gradient(
                    225.0,
                    linear_color_stop(accent.color.opacity(0.16), 0.0),
                    linear_color_stop(accent.color.opacity(0.0), 0.48),
                )),
        )
        .child(content)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonKind {
    Primary,
    Outline,
    Ghost,
}

pub(super) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    accent: Accent,
    enabled: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .h(px(40.0))
        .px(px(14.0))
        .rounded(px(10.0))
        .border_1()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap();
    let styled = match kind {
        ButtonKind::Primary => base
            .bg(accent.color)
            .border_color(accent.color)
            .text_color(accent.ink)
            .hover(|style| style.bg(accent.color.opacity(0.85))),
        ButtonKind::Outline => base
            .border_color(text_color(FIELD))
            .hover(|style| style.bg(white(0.05))),
        ButtonKind::Ghost => base
            .border_color(white(0.0))
            .hover(|style| style.bg(white(0.05))),
    };
    let label = label.into();
    let styled = styled.when(!label.is_empty(), |el| el.child(label));
    if enabled {
        styled.cursor_pointer().active(|style| style.opacity(0.79))
    } else {
        styled.opacity(0.45)
    }
}

pub(super) fn keycap(label: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(5.0))
        .border_1()
        .border_b_2()
        .border_color(white(0.23))
        .bg(white(0.04))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(super) fn chord(caps: &[String]) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.0))
        .children(caps.iter().map(|cap| keycap(cap.clone())))
}

pub(super) fn muted(label: impl Into<SharedString>) -> Div {
    div().text_color(text_color(MUTED)).child(label.into())
}

pub(super) fn eyebrow(label: &str, accent: Accent) -> Div {
    div()
        .text_size(px(11.5))
        .font_weight(FontWeight::BOLD)
        .text_color(accent.color)
        .child(label.to_uppercase())
}

pub(super) fn heading(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.08))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// A pill switch, the design's toggle.
pub(super) fn switch(id: impl Into<ElementId>, on: bool, accent: Accent) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .w(px(44.0))
        .h(px(26.0))
        .px(px(4.0))
        .rounded_full()
        .border_1()
        .border_color(if on { accent.color } else { text_color(FIELD) })
        .bg(if on { accent.color } else { hsla(0x272933) })
        .cursor_pointer()
        .when(on, |el| el.justify_end())
        .hover(|style| style.border_color(accent.color.opacity(0.78)))
        .active(|style| style.opacity(0.79))
        .child(
            div()
                .size(px(16.0))
                .rounded_full()
                .bg(if on { accent.ink } else { hsla(0xc9c8d1) }),
        )
}

/// A labelled row with a switch on the right.
pub(super) fn toggle_row(
    id: impl Into<ElementId>,
    title: &str,
    detail: &str,
    on: bool,
    accent: Accent,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .min_h(px(56.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(white(0.08))
        .cursor_pointer()
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().child(title.to_owned()))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(text_color(MUTED))
                        .child(detail.to_owned()),
                ),
        )
        .child(switch("switch", on, accent))
}

pub(super) fn swatch(
    id: impl Into<ElementId>,
    hex: &str,
    selected: bool,
    accent: Accent,
) -> Stateful<Div> {
    let tone = color::rgb(hex);
    let ink = color::ink_for(tone);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(44.0))
        .rounded(px(10.0))
        .border(px(if selected { 2.0 } else { 1.0 }))
        .border_color(if selected {
            accent.color
        } else {
            text_color(FIELD)
        })
        .cursor_pointer()
        .hover(|style| style.bg(white(0.05)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.0))
                .rounded_full()
                .bg(hsla(tone))
                .text_color(hsla(ink))
                .font_weight(FontWeight::BOLD)
                .when(selected, |el| el.child("✓")),
        )
}

/// A one-line text field. The caret is drawn as a thin bar while focused.
pub(super) fn field(
    id: impl Into<ElementId>,
    input: &TextInput,
    placeholder: &str,
    focused: bool,
    invalid: bool,
    accent: Accent,
) -> Stateful<Div> {
    let empty = input.text.is_empty();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(1.0))
        .h(px(40.0))
        .px(px(12.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(if invalid {
            text_color(WARNING)
        } else if focused {
            accent.color
        } else {
            text_color(FIELD)
        })
        .bg(white(0.02))
        .cursor_text()
        .overflow_hidden()
        .child(
            div()
                .truncate()
                .when(empty, |el| el.text_color(text_color(MUTED)))
                .when(input.selected, |el| el.bg(accent.color.opacity(0.25)))
                .child(if empty {
                    placeholder.to_owned()
                } else {
                    input.text.clone()
                }),
        )
        .when(focused && !input.selected, |el| {
            el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(accent.color))
        })
}

/// An outlined choice card, used for modifiers, layouts and taskbar styles.
pub(super) fn choice(
    id: impl Into<ElementId>,
    title: &str,
    note: &str,
    selected: bool,
    accent: Accent,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .p(px(11.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(if selected {
            accent.color
        } else {
            text_color(FIELD)
        })
        .bg(if selected {
            white(0.06)
        } else {
            hsla(GLASS).opacity(0.6)
        })
        .cursor_pointer()
        .hover(|style| style.bg(white(0.07)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .flex_none()
                        .size(px(14.0))
                        .rounded_full()
                        .border_1()
                        .border_color(if selected {
                            accent.color
                        } else {
                            text_color(FIELD)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |el| {
                            el.child(div().size(px(8.0)).rounded_full().bg(accent.color))
                        }),
                )
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(text_color(MUTED))
                .child(note.to_owned()),
        )
}

/// A small animated preview of a layout, replayed whenever the choice changes.
pub(super) fn layout_thumb(
    layout: LayoutKind,
    selected: bool,
    accent: Accent,
    duration: Duration,
) -> impl IntoElement {
    let tile = |lit: bool| {
        div().flex_1().rounded(px(4.0)).bg(if lit && selected {
            accent.color.opacity(0.65)
        } else {
            hsla(0x393747)
        })
    };
    let row = div()
        .flex()
        .gap(px(3.0))
        .h(px(45.0))
        .p(px(5.0))
        .rounded(px(6.0))
        .bg(hsla(BACKDROP));
    let (name, body) = match layout {
        LayoutKind::Niri => (
            "thumb-niri",
            row.child(tile(true)).child(tile(false)).child(tile(false)),
        ),
        LayoutKind::Dwindle => (
            "thumb-dwindle",
            row.child(tile(true)).child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(tile(false))
                    .child(tile(false)),
            ),
        ),
    };
    if duration.is_zero() {
        body.into_any_element()
    } else {
        body.with_animation(
            (name, usize::from(selected)),
            Animation::new(duration).with_easing(ease_out_quint()),
            |el, t| el.opacity(0.4 + 0.6 * t),
        )
        .into_any_element()
    }
}

/// The brand mark: three columns, the focused one lit.
pub(super) fn logo(size: f32) -> Div {
    animated_logo(size, hsla(0x17fff9), 1.0)
}

pub(super) fn animated_logo(size: f32, accent: Hsla, progress: f32) -> Div {
    let column = |index: f32, left: f32, width: f32, top: f32, height: f32, tone: Hsla| {
        let p = crate::ui::motion::ease((progress - index * 0.075) / 0.30);
        div()
            .absolute()
            .left(px(size * left))
            .top(px(size * (top + (1.0 - p) * 0.19)))
            .w(px(size * width))
            .h(px(size * height * p))
            .opacity(p)
            .rounded(px(size * 0.05))
            .bg(tone)
    };
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px(size * 0.22))
        .border_1()
        .border_color(accent.opacity(0.4))
        .bg(linear_gradient(
            135.0,
            linear_color_stop(hsla(0x1b1e2e), 0.0),
            linear_color_stop(hsla(0x0b0c13), 1.0),
        ))
        .child(column(
            0.0,
            0.12,
            0.15,
            0.2,
            0.6,
            hsla(0x7c86b8).opacity(0.35),
        ))
        .child(column(1.0, 0.31, 0.3, 0.2, 0.6, accent))
        .child(column(
            2.0,
            0.66,
            0.22,
            0.2,
            0.27,
            hsla(0xa78bfa).opacity(0.85),
        ))
        .child(column(
            3.0,
            0.66,
            0.22,
            0.53,
            0.27,
            hsla(0xa78bfa).opacity(0.5),
        ))
}

pub(super) fn toast(message: &str, error: bool) -> Div {
    div()
        .absolute()
        .right(px(16.0))
        .bottom(px(16.0))
        .max_w(px(420.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(white(0.2))
        .bg(hsla(0x171922))
        .text_size(px(13.0))
        .text_color(if error {
            text_color(WARNING)
        } else {
            text_color(0xffffff)
        })
        .child(if error {
            message.to_owned()
        } else {
            format!("✓ {message}")
        })
}

/// What the mock desktop shows.
pub(super) struct Mock<'a> {
    pub layout: LayoutKind,
    pub accent: u32,
    pub border: u32,
    pub title: bool,
    pub stats: bool,
    pub clock: bool,
    pub dim: bool,
    pub workspace: u8,
    pub windows: &'a [App],
    pub focused: App,
    pub overlay: bool,
}

fn app_icon(app: App, size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(4.0))
        .bg(hsla(app.tint()))
        .text_color(hsla(0x101119))
        .text_size(px(size * 0.66))
        .font_weight(FontWeight::BOLD)
        .child(app.glyph())
}

fn island() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(6.0))
        .h(px(26.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(white(0.08))
        .bg(hsla(GLASS).opacity(0.93))
        .text_size(px(11.0))
}

fn tile(app: App, focused: bool, border: Hsla, dim: bool) -> Div {
    let lines = (0..if app == App::Term { 7 } else { 5 }).map(|index| {
        let width = [0.93, 0.78, 0.55][index % 3];
        div()
            .h(px(4.0))
            .w(relative(width))
            .rounded(px(4.0))
            .bg(if index == 0 {
                hsla(app.tint()).opacity(0.5)
            } else {
                hsla(0x9ba1c5).opacity(0.28)
            })
    });
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(7.0))
        .border_1()
        .border_color(if focused { border } else { white(0.16) })
        .bg(hsla(0x151823))
        .when(dim && !focused, |el| el.opacity(0.58))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .p(px(6.0))
                .border_b_1()
                .border_color(white(0.08))
                .text_size(px(10.5))
                .child(app_icon(app, 14.0))
                .child(div().flex_1().truncate().child(app.name()))
                .when(focused, |el| {
                    el.child(div().text_size(px(9.5)).child("Focus"))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(10.0))
                .children(lines),
        )
}

/// The bar and the tiles of a pretend desktop, drawn with the user's own colours.
pub(super) fn mock_desktop(mock: &Mock<'_>, duration: Duration) -> Div {
    let accent = hsla(mock.accent);
    let border = hsla(mock.border);
    let chips = (1..=3u8).map(|number| {
        let active = number == mock.workspace;
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(5.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(if active { accent } else { accent.opacity(0.0) })
            .when(active, |el| el.font_weight(FontWeight::BOLD))
            .child(format!(
                "{number}{}",
                if active {
                    if number == 1 { " Web" } else { " Term" }
                } else {
                    ""
                }
            ))
            .when(active, |el| el.child(app_icon(mock.focused, 14.0)))
    });
    let bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(5.0))
        .mb(px(12.0))
        .child(div().flex_none().when(mock.title, |el| {
            el.child(
                island()
                    .child(app_icon(mock.focused, 14.0))
                    .child(mock.focused.name()),
            )
        }))
        .child(island().flex_none().gap(px(2.0)).children(chips))
        .child(div().flex_none().when(mock.stats || mock.clock, |el| {
            el.child(
                island()
                    .when(mock.stats, |el| el.child("CPU 14% · RAM 42%"))
                    .when(mock.clock, |el| el.child("17:28")),
            )
        }));
    let tiles =
        match mock.layout {
            LayoutKind::Niri => div().flex().gap(px(7.0)).h(px(150.0)).children(
                mock.windows
                    .iter()
                    .map(|&app| tile(app, app == mock.focused, border, mock.dim)),
            ),
            LayoutKind::Dwindle => {
                let mut windows = mock.windows.iter().copied();
                let first = windows.next();
                div()
                    .flex()
                    .gap(px(7.0))
                    .h(px(150.0))
                    .children(first.map(|app| tile(app, app == mock.focused, border, mock.dim)))
                    .child(div().flex_1().flex().flex_col().gap(px(7.0)).children(
                        windows.map(|app| tile(app, app == mock.focused, border, mock.dim)),
                    ))
            }
        };
    let name = match mock.layout {
        LayoutKind::Niri => "mock-niri",
        LayoutKind::Dwindle => "mock-dwindle",
    };
    div()
        .relative()
        .overflow_hidden()
        .p(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(white(0.08))
        .bg(linear_gradient(
            155.0,
            linear_color_stop(hsla(0x2c2d4f), 0.0),
            linear_color_stop(hsla(0x161925), 0.7),
        ))
        .text_color(text_color(TEXT))
        .child(bar)
        .child(if duration.is_zero() {
            tiles.into_any_element()
        } else {
            tiles
                .with_animation(
                    (name, usize::from(mock.workspace)),
                    Animation::new(duration).with_easing(ease_out_quint()),
                    |el, t| el.opacity(0.35 + 0.65 * t),
                )
                .into_any_element()
        })
        .when(mock.overlay, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(hsla(0x07080d).opacity(0.73))
                    .child(
                        div()
                            .w(px(300.0))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(8.0))
                            .rounded(px(14.0))
                            .border_1()
                            .border_color(white(0.08))
                            .bg(hsla(GLASS))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .px(px(6.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Command palette"),
                                    )
                                    .child(muted("Esc closes")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(9.0))
                                    .p(px(7.0))
                                    .rounded(px(7.0))
                                    .bg(accent.opacity(0.18))
                                    .text_size(px(12.0))
                                    .child(app_icon(mock.focused, 16.0))
                                    .child(format!("Focus {}", mock.focused.name())),
                            )
                            .child(div().p(px(7.0)).text_size(px(12.0)).child(format!(
                                "Workspace {} · {}",
                                mock.workspace,
                                if mock.workspace == 1 { "Web" } else { "Term" }
                            ))),
                    ),
            )
        })
}
