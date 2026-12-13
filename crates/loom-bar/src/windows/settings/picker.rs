//! Settings colour editor. A drag previews locally and saves only on release.

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Background, Bounds, Canvas, Context, CursorStyle, DispatchPhase, Div, FocusHandle,
    FontWeight, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Stateful,
    Window, canvas, div, linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use loom_config::ConfigEdit;

use super::{Field, SettingsView, kit};
use crate::{
    ui::color::{self, Hsv, PICKER_PRESETS, RecentColors, hex, parse_rgb},
    windows::kit::{ButtonKind, button, field, hsla, muted, white},
};

pub(super) struct Picker {
    pub open: Option<Field>,
    launchers: [FocusHandle; 2],
    sv: FocusHandle,
    hue: FocusHandle,
    hex: FocusHandle,
    presets: [FocusHandle; PICKER_PRESETS.len()],
    recent_stops: [FocusHandle; RecentColors::LIMIT],
    match_accent: FocusHandle,
    pub scroll: ScrollHandle,
    reveal: Rc<Cell<bool>>,
    recent: RecentColors,
    drag: Option<(Surface, Hsv)>,
    last: Option<Hsv>,
}

impl Picker {
    pub fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            open: None,
            launchers: [stop(), stop()],
            sv: stop(),
            hue: stop(),
            hex: stop(),
            presets: std::array::from_fn(|_| stop()),
            recent_stops: std::array::from_fn(|_| stop()),
            match_accent: stop(),
            scroll: ScrollHandle::new(),
            reveal: Rc::default(),
            recent: RecentColors::default(),
            drag: None,
            last: None,
        }
    }

    pub fn reset(&mut self) {
        self.open = None;
        self.drag = None;
        self.last = None;
    }

    pub fn focused_hex(&self, window: &Window) -> Option<Field> {
        self.open.filter(|_| self.hex.is_focused(window))
    }

    pub fn reveal_tab_stop(&self) {
        self.reveal.set(true);
    }

    fn reveal_focus(&self, focus: &FocusHandle) -> Canvas<()> {
        let (focus, scroll, reveal) = (focus.clone(), self.scroll.clone(), Rc::clone(&self.reveal));
        canvas(
            move |bounds, window, _| {
                if focus.is_focused(window) && reveal.replace(false) {
                    let viewport = scroll.bounds();
                    let dy = if bounds.top() < viewport.top()
                        || bounds.size.height > viewport.size.height
                    {
                        viewport.top() - bounds.top()
                    } else {
                        (viewport.bottom() - bounds.bottom()).min(px(0.0))
                    };
                    if dy != px(0.0) {
                        let scroll = scroll.clone();
                        window.on_next_frame(move |window, _| {
                            let mut offset = scroll.offset();
                            offset.y += dy;
                            scroll.set_offset(offset);
                            window.refresh();
                        });
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn launcher(&self, which: Field) -> &FocusHandle {
        &self.launchers[usize::from(which == Field::Border)]
    }

    fn hsv(&self, rgb: u32) -> Hsv {
        self.drag
            .map(|(_, hsv)| hsv)
            .or_else(|| self.last.filter(|hsv| hsv.to_rgb() == rgb))
            .unwrap_or_else(|| Hsv::from_rgb(rgb))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Sv,
    Hue,
}

fn ramp(angle: f32, from: gpui::Hsla, to: gpui::Hsla) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(from, 0.0),
        linear_color_stop(to, 1.0),
    )
}

fn sample(rgb: u32) -> Div {
    div()
        .size(px(18.0))
        .flex_none()
        .rounded(px(5.0))
        .bg(hsla(rgb))
}

impl SettingsView {
    pub(super) fn color_rgb(&self, which: Field) -> u32 {
        color::rgb(if which == Field::Border {
            &self.config.border.color
        } else {
            &self.config.bar.accent
        })
    }

    pub(super) fn typed_rgb(&self, which: Field) -> Option<u32> {
        let input = if which == Field::Border {
            &self.border_text
        } else {
            &self.accent_text
        };
        parse_rgb(&input.text).ok()
    }

    pub(super) fn picker_preview(&self, which: Field) -> Option<u32> {
        if self.picker.open != Some(which) {
            return None;
        }
        if let Some((_, hsv)) = self.picker.drag {
            return Some(hsv.to_rgb());
        }
        (self.field == Some(which))
            .then(|| self.typed_rgb(which))
            .flatten()
    }

    pub(super) fn choose_color(&mut self, which: Field, rgb: u32) {
        self.field = None;
        if rgb != self.color_rgb(which) {
            let hex = hex(rgb);
            if which == Field::Border {
                self.edit(ConfigEdit::BorderColor(hex));
            } else {
                self.set_accent(&hex);
            }
            if self.color_rgb(which) == rgb {
                self.picker.recent.record(rgb);
            }
        } else {
            self.refresh_texts();
        }
    }

    pub(super) fn dismiss_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(which) = self.picker.open {
            self.field = None;
            self.picker.reset();
            self.refresh_texts();
            window.focus(self.picker.launcher(which), cx);
            self.picker.reveal_tab_stop();
        }
    }

    pub(super) fn colors(&self, cx: &Context<Self>, which: Field) -> Div {
        let (id, label) = if which == Field::Border {
            ("border-picker", "Focused border")
        } else {
            ("accent-picker", "Accent colour")
        };
        let open = self.picker.open == Some(which);
        let rgb = self
            .picker_preview(which)
            .unwrap_or_else(|| self.color_rgb(which));
        let accent = self.accent();
        let launcher = div()
            .id(id)
            .track_focus(self.picker.launcher(which))
            .relative()
            .child(self.picker.reveal_focus(self.picker.launcher(which)))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .min_h(px(40.0))
            .px(px(10.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(kit::text_color(kit::FIELD))
            .focus_visible(move |el| el.border_color(accent.color))
            .hover(|el| el.bg(white(0.06)))
            .cursor_pointer()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(sample(rgb))
                    .child(muted(hex(rgb)).text_size(px(12.0)))
                    .child(muted(if open { "▴" } else { "▾" })),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_field(None);
                this.picker.reset();
                if !open {
                    this.picker.open = Some(which);
                }
                window.focus(this.picker.launcher(which), cx);
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(launcher)
            .when(open, |el| el.child(self.picker_body(cx, which, rgb)))
    }

    fn picker_body(&self, cx: &Context<Self>, which: Field, rgb: u32) -> Div {
        let hsv = self.picker.hsv(rgb);
        let input = if which == Field::Border {
            &self.border_text
        } else {
            &self.accent_text
        };
        let readout = crate::ui::text::TextInput::new(hex(rgb));
        let editing = self.field == Some(which);
        let invalid = editing && self.typed_rgb(which).is_none();
        let accent = self.accent();
        let hex_control = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(sample(rgb))
            .child(muted("Hex").text_size(px(12.0)))
            .child(
                field(
                    "picker-hex",
                    if editing { input } else { &readout },
                    "#F43888",
                    editing,
                    invalid,
                    accent,
                )
                .w(px(112.0))
                .track_focus(&self.picker.hex)
                .relative()
                .child(self.picker.reveal_focus(&self.picker.hex))
                .focus_visible(move |el| el.border_color(accent.color))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.picker.hex, cx);
                    if this.field != Some(which) {
                        this.set_field(Some(which));
                    }
                    cx.notify();
                })),
            )
            .when(invalid, |el| {
                el.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(kit::text_color(kit::WARNING))
                        .child("Use three or six hex digits."),
                )
            });
        let presets = div().flex().flex_wrap().gap(px(5.0)).children(
            PICKER_PRESETS
                .into_iter()
                .enumerate()
                .map(|(index, (name, preset))| {
                    self.color_chip(
                        cx,
                        which,
                        ("preset", index),
                        name.to_owned(),
                        preset,
                        preset == rgb,
                    )
                }),
        );
        let recent = div().flex().flex_wrap().gap(px(5.0)).children(
            self.picker
                .recent
                .colors()
                .iter()
                .copied()
                .enumerate()
                .map(|(index, recent)| {
                    self.color_chip(
                        cx,
                        which,
                        ("recent", index),
                        hex(recent),
                        recent,
                        recent == rgb,
                    )
                }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(white(0.08))
            .bg(hsla(kit::GLASS).opacity(0.65))
            .child(muted("Saturation / brightness").text_size(px(12.0)))
            .child(self.color_surface(cx, which, Surface::Sv, hsv))
            .child(muted("Hue").text_size(px(12.0)))
            .child(self.color_surface(cx, which, Surface::Hue, hsv))
            .child(hex_control)
            .child(muted("Presets").text_size(px(12.0)))
            .child(presets)
            .when(!self.picker.recent.colors().is_empty(), |el| {
                el.child(muted("Recent").text_size(px(12.0))).child(recent)
            })
            .when(which == Field::Border, |el| {
                let same = self.color_rgb(Field::Accent);
                el.child(
                    button(
                        "match-accent",
                        "Same as accent",
                        ButtonKind::Outline,
                        accent,
                        true,
                    )
                    .self_start()
                    .track_focus(&self.picker.match_accent)
                    .relative()
                    .child(self.picker.reveal_focus(&self.picker.match_accent))
                    .focus_visible(move |el| el.border_color(accent.color))
                    .when(rgb == same, |button| button.child("✓"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.picker.last = None;
                        this.choose_color(which, same);
                        cx.notify();
                    })),
                )
            })
    }

    fn color_chip(
        &self,
        cx: &Context<Self>,
        which: Field,
        id: (&'static str, usize),
        label: String,
        rgb: u32,
        selected: bool,
    ) -> Stateful<Div> {
        let accent = self.accent();
        let focus = if id.0 == "preset" {
            &self.picker.presets[id.1]
        } else {
            &self.picker.recent_stops[id.1]
        };
        div()
            .id(id)
            .track_focus(focus)
            .relative()
            .child(self.picker.reveal_focus(focus))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.0))
            .p(px(5.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(if selected { accent.color } else { white(0.13) })
            .focus_visible(move |el| el.border_color(white(1.0)))
            .hover(|el| el.bg(white(0.06)))
            .text_size(px(12.0))
            .child(sample(rgb))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.picker.last = None;
                this.choose_color(which, rgb);
                cx.notify();
            }))
    }

    fn color_surface(
        &self,
        cx: &Context<Self>,
        which: Field,
        surface: Surface,
        hsv: Hsv,
    ) -> Stateful<Div> {
        let (id, focus, height, x, y) = match surface {
            Surface::Sv => (
                "picker-sv",
                &self.picker.sv,
                116.0,
                hsv.saturation,
                1.0 - hsv.value,
            ),
            Surface::Hue => ("picker-hue", &self.picker.hue, 20.0, hsv.hue, 0.5),
        };
        let accent = self.accent();
        let hue_rgb = |hue| {
            Hsv {
                hue,
                saturation: 1.0,
                value: 1.0,
            }
            .to_rgb()
        };
        let body = match surface {
            Surface::Sv => div()
                .size_full()
                .bg(ramp(90.0, white(1.0), hsla(hue_rgb(hsv.hue))))
                .child(
                    div()
                        .size_full()
                        .bg(ramp(180.0, hsla(0).opacity(0.0), hsla(0))),
                ),
            Surface::Hue => div().size_full().flex().children((0..6).map(|i| {
                div().flex_1().h_full().bg(ramp(
                    90.0,
                    hsla(hue_rgb(i as f32 / 6.0)),
                    hsla(hue_rgb((i + 1) as f32 / 6.0)),
                ))
            })),
        };
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measured = Rc::clone(&bounds);
        let during_drag = Rc::clone(&bounds);
        let move_drag = cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            if e.dragging() {
                this.sample_drag(which, surface, during_drag.get(), e.position, cx);
            } else if this.picker.open == Some(which)
                && this
                    .picker
                    .drag
                    .is_some_and(|(active, _)| active == surface)
            {
                this.picker.drag = None;
                cx.notify();
            }
        });
        let finish_drag = cx.listener(move |this, e: &MouseUpEvent, _, cx| {
            if e.button == MouseButton::Left
                && this.picker.open == Some(which)
                && this
                    .picker
                    .drag
                    .is_some_and(|(active, _)| active == surface)
            {
                this.sample_drag(which, surface, measured.get(), e.position, cx);
                if let Some((_, hsv)) = this.picker.drag.take() {
                    this.picker.last = Some(hsv);
                    this.choose_color(which, hsv.to_rgb());
                    cx.notify();
                }
            }
        });
        // Listen outside the hitbox too, so Windows mouse capture can finish the drag at an edge.
        let down = Rc::clone(&bounds);
        let focus_on_press = focus.clone();
        div()
            .id(id)
            .track_focus(focus)
            .relative()
            .child(self.picker.reveal_focus(focus))
            .h(px(height))
            .rounded(px(7.0))
            .overflow_hidden()
            .border_1()
            .border_color(white(0.15))
            .focus_visible(move |el| el.border_color(accent.color))
            .cursor(CursorStyle::Crosshair)
            .child(body)
            .child(
                canvas(
                    move |area, _, _| {
                        bounds.set(area);
                        area
                    },
                    move |_, _, window, _| {
                        window.on_mouse_event(move |e, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                move_drag(e, window, cx);
                            }
                        });
                        window.on_mouse_event(move |e, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                finish_drag(e, window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .ml(px(-6.0))
                    .mt(px(-6.0))
                    .size(px(12.0))
                    .rounded_full()
                    .border_2()
                    .border_color(white(1.0))
                    .bg(hsla(if surface == Surface::Hue {
                        hue_rgb(hsv.hue)
                    } else {
                        hsv.to_rgb()
                    })),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    if this.picker.open != Some(which) {
                        return;
                    }
                    this.set_field(None);
                    window.focus(&focus_on_press, cx);
                    this.picker.drag = Some((surface, this.picker.hsv(this.color_rgb(which))));
                    this.sample_drag(which, surface, down.get(), e.position, cx);
                }),
            )
            .on_key_down(
                cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                    if this.picker.open != Some(which) {
                        return;
                    }
                    let mut hsv = this.picker.hsv(this.color_rgb(which));
                    let step = if e.keystroke.modifiers.shift {
                        0.10
                    } else {
                        0.02
                    };
                    match (surface, e.keystroke.key.as_str()) {
                        (Surface::Hue, "left" | "right") => {
                            hsv.hue = (hsv.hue
                                + if e.keystroke.key == "left" {
                                    -step
                                } else {
                                    step
                                })
                            .rem_euclid(1.0);
                        }
                        (Surface::Sv, "left") => hsv.saturation = (hsv.saturation - step).max(0.0),
                        (Surface::Sv, "right") => hsv.saturation = (hsv.saturation + step).min(1.0),
                        (Surface::Sv, "up") => hsv.value = (hsv.value + step).min(1.0),
                        (Surface::Sv, "down") => hsv.value = (hsv.value - step).max(0.0),
                        _ => return,
                    }
                    this.picker.last = Some(hsv);
                    this.choose_color(which, hsv.to_rgb());
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn sample_drag(
        &mut self,
        which: Field,
        surface: Surface,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.picker.open != Some(which) {
            return;
        }
        let Some((active, hsv)) = &mut self.picker.drag else {
            return;
        };
        if *active != surface || bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
            return;
        }
        let x = f32::from(position.x - bounds.origin.x) / f32::from(bounds.size.width);
        match surface {
            Surface::Sv => {
                let y = f32::from(position.y - bounds.origin.y) / f32::from(bounds.size.height);
                hsv.saturation = x.clamp(0.0, 1.0);
                hsv.value = 1.0 - y.clamp(0.0, 1.0);
            }
            Surface::Hue => hsv.hue = x.clamp(0.0, 1.0),
        }
        cx.notify();
    }
}
