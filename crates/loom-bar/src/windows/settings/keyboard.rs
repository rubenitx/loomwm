use gpui::{ClickEvent, Context, FontWeight, ModifiersChangedEvent, Window, div, prelude::*, px};
use loom_config::{ConfigEdit, MouseButton, RemapKey};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;

use super::{Field, SettingsView, button, choice, field, heading, kit, muted};
use crate::ui::{
    chord::key_from_name,
    settings::{RemapPreset, remap_change, step_double_tap},
    text::TextInput,
};
use kit::ButtonKind;

const ROWS: &[&str] = &[
    "escape f1 f2 f3 f4 f5 f6 f7 f8 f9 f10 f11 f12 delete",
    "backquote 1 2 3 4 5 6 7 8 9 0 minus equal backspace",
    "tab q w e r t y u i o p bracketleft bracketright backslash",
    "capslock a s d f g h j k l semicolon quote enter",
    "lshift z x c v b n m comma period slash rshift up",
    "lctrl lwin lalt space ralt rwin apps rctrl left down right",
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Slot {
    #[default]
    Key,
    Tap,
    Hold,
}

#[derive(Default)]
pub(super) struct Keyboard {
    pub source: Option<RemapKey>,
    browse: bool,
    pub search: TextInput,
    slot: Slot,
    tap: Option<RemapKey>,
    hold: Option<RemapKey>,
    pub listening: Option<Slot>,
}

fn label(key: RemapKey) -> String {
    use RemapKey::*;
    match key {
        Key(key) => crate::palette::key_hint(loom_config::Hotkey {
            mods: Default::default(),
            key,
        }),
        CapsLock => "Caps Lock".into(),
        LCtrl => "L Ctrl".into(),
        RCtrl => "R Ctrl".into(),
        LAlt => "L Alt".into(),
        RAlt => "R Alt".into(),
        LShift => "L Shift".into(),
        RShift => "R Shift".into(),
        LWin => "L Win".into(),
        RWin => "R Win".into(),
        Apps => "Menu".into(),
        Insert => "Insert".into(),
        Delete => "Del".into(),
        PrintScreen => "Print Screen".into(),
        ScrollLock => "Scroll Lock".into(),
        Pause => "Pause".into(),
        NumLock => "Num Lock".into(),
    }
}

impl SettingsView {
    fn pick_source(&mut self, source: RemapKey) {
        self.stop_capture();
        self.set_field(None);
        let current = self
            .config
            .input
            .remap
            .iter()
            .find(|rule| rule.from == source);
        let tap = current.and_then(|rule| rule.tap);
        self.keyboard = Keyboard {
            source: Some(source),
            slot: if tap.is_some() { Slot::Tap } else { Slot::Key },
            tap,
            hold: current
                .filter(|rule| rule.tap.is_some())
                .map(|rule| rule.to),
            ..Keyboard::default()
        };
    }

    fn pick_target(&mut self, slot: Slot, target: RemapKey) {
        self.stop_capture();
        self.set_field(None);
        let Some(source) = self.keyboard.source else {
            self.pick_source(target);
            return;
        };
        match slot {
            Slot::Key => {
                self.edit(if source == target {
                    ConfigEdit::ClearRemap(source.name())
                } else {
                    remap_change(source, target, None)
                });
            }
            Slot::Tap | Slot::Hold => {
                if slot == Slot::Tap {
                    self.keyboard.tap = Some(target);
                    if self.keyboard.hold.is_none() {
                        self.keyboard.slot = Slot::Hold;
                    }
                } else {
                    self.keyboard.hold = Some(target);
                    if self.keyboard.tap.is_none() {
                        self.keyboard.slot = Slot::Tap;
                    }
                }
                if let (Some(tap), Some(hold)) = (self.keyboard.tap, self.keyboard.hold) {
                    self.edit(remap_change(source, hold, Some(tap)));
                }
            }
        }
        self.keyboard.search = TextInput::default();
    }

    pub(super) fn record_remap(&mut self, name: &str) {
        let Some(slot) = self.keyboard.listening else {
            return;
        };
        let key = key_from_name(name)
            .map(RemapKey::Key)
            .or_else(|| name.parse().ok());
        if let Some(key) = key {
            self.pick_target(slot, key);
        } else {
            self.record_error =
                Some("That key is not available. Try another, or pick one from the list.".into());
        }
    }

    pub(super) fn record_remap_modifier(
        &mut self,
        _: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.keyboard.listening else {
            return;
        };
        use RemapKey::*;
        let key = [
            CapsLock, LCtrl, RCtrl, LShift, RShift, LAlt, RAlt, LWin, RWin,
        ]
        .into_iter()
        .find(|key| {
            // SAFETY: GPUI is delivering a keyboard message on this foreground thread.
            (unsafe { GetKeyState(i32::from(key.virtual_key())) }) < 0
        });
        if let Some(key) = key {
            self.pick_target(slot, key);
            cx.notify();
        }
    }

    pub(super) fn input_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let input = &self.config.input;
        let presets = [
            ("Caps Lock → Ctrl", "A second Ctrl within reach."),
            ("Caps Lock → Esc / Ctrl", "Esc on tap, Ctrl on hold."),
            ("Caps Lock → Esc", "Escape without leaving home row."),
            ("Left Alt ↔ Left Win", "Swap the two left modifiers."),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(Self::group(
                "Quick presets",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(presets.chunks(2).enumerate().map(|(row, pair)| {
                        div()
                            .flex()
                            .gap(px(6.0))
                            .children(pair.iter().enumerate().map(
                                move |(column, &(title, detail))| {
                                    let index = row * 2 + column;
                                    let preset = RemapPreset::ALL[index];
                                    choice(
                                        ("remap-preset", index),
                                        title,
                                        detail,
                                        preset.active(&self.config),
                                        accent,
                                    )
                                    .flex_1()
                                    .min_w_0()
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.stop_capture();
                                            this.set_field(None);
                                            this.keyboard = Keyboard::default();
                                            this.edit(preset.edit());
                                            cx.notify();
                                        },
                                    ))
                                },
                            ))
                    })),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .flex_wrap()
                    .child(heading("Keyboard", 18.0))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .child(
                                button(
                                    "more-remap-keys",
                                    "All keys",
                                    ButtonKind::Ghost,
                                    accent,
                                    true,
                                )
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, _, cx| {
                                        this.stop_capture();
                                        this.set_field(None);
                                        this.keyboard = Keyboard {
                                            browse: !this.keyboard.browse,
                                            ..Keyboard::default()
                                        };
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "reset-all-remaps",
                                    "Reset all",
                                    ButtonKind::Outline,
                                    accent,
                                    !input.remap.is_empty(),
                                )
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, _, cx| {
                                        if !this.config.input.remap.is_empty() {
                                            this.stop_capture();
                                            this.set_field(None);
                                            this.keyboard = Keyboard::default();
                                            this.edit(ConfigEdit::Batch(
                                                this.config
                                                    .input
                                                    .remap
                                                    .iter()
                                                    .map(|rule| {
                                                        ConfigEdit::ClearRemap(rule.from.name())
                                                    })
                                                    .collect(),
                                            ));
                                            cx.notify();
                                        }
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                muted("Click a key to edit it. Accent keys have a remap. US layout shown.")
                    .text_size(px(12.0)),
            )
            .when(
                self.keyboard.source.is_some() || self.keyboard.browse,
                |el| el.child(self.key_chooser(cx)),
            )
            .child(self.keyboard_map(cx))
            .when(!input.remap.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(input.remap.iter().map(|rule| {
                            let source = rule.from;
                            let description = match rule.tap {
                                Some(tap) => format!(
                                    "{} · tap {} / hold {}",
                                    label(source),
                                    label(tap),
                                    label(rule.to)
                                ),
                                None => format!("{} → {}", label(source), label(rule.to)),
                            };
                            button(
                                ("mapped-key", usize::from(source.virtual_key())),
                                description,
                                ButtonKind::Outline,
                                accent,
                                true,
                            )
                            .h(px(30.0))
                            .text_size(px(12.0))
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.pick_source(source);
                                    cx.notify();
                                },
                            ))
                        })),
                )
            })
            .child(
                muted("Remaps work in elevated apps only when loomwm also runs elevated.")
                    .text_size(px(12.0)),
            )
            .child(Self::group(
                "Mouse buttons",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(muted(
                        "Configure with loomc mcp or [input.mouse_buttons] in config.toml.",
                    ))
                    .children(MouseButton::ALL.into_iter().map(|button| {
                        let description = input
                            .mouse_buttons
                            .get(&button)
                            .map_or_else(|| "Default".into(), |action| action.field().1);
                        div()
                            .flex()
                            .justify_between()
                            .gap(px(8.0))
                            .child(muted(match button {
                                MouseButton::X1 => "Side button 1",
                                MouseButton::X2 => "Side button 2",
                                MouseButton::Middle => "Middle click",
                                MouseButton::TiltLeft => "Tilt left",
                                MouseButton::TiltRight => "Tilt right",
                            }))
                            .child(muted(description))
                    })),
            ))
            .child(Self::group(
                "Double-tap speed",
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(self.stepper(
                        cx,
                        "tap",
                        format!("{} ms", input.double_tap_ms),
                        |this, direction| {
                            this.edit(ConfigEdit::DoubleTapMs(step_double_tap(
                                this.config.input.double_tap_ms,
                                direction,
                            )));
                        },
                    ))
                    .child(
                        muted("Bind \"double-ctrl\" and friends in [keybindings].")
                            .text_size(px(12.0)),
                    ),
            ))
            .child(self.toggle(
                cx,
                "wheel",
                "Invert the scroll wheel",
                "Natural vertical scrolling.",
                input.invert_wheel,
                ConfigEdit::InvertWheel,
            ))
            .child(self.toggle(
                cx,
                "hwheel",
                "Invert horizontal scrolling",
                "Natural sideways scrolling.",
                input.invert_horizontal_wheel,
                ConfigEdit::InvertHorizontalWheel,
            ))
    }

    fn keyboard_map(&self, cx: &Context<Self>) -> gpui::Div {
        let accent = self.accent();
        let legend = |key| self.config.input.remap.iter().find(|rule| rule.from == key);
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(8.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(kit::white(0.10))
            .bg(kit::hsla(kit::BACKDROP))
            .children(ROWS.iter().map(|row| {
                div()
                    .flex()
                    .gap(px(3.0))
                    .children(row.split_whitespace().map(|name| {
                        let key: RemapKey = name
                            .parse()
                            .expect("visual keyboard uses configured key names");
                        let mapping = legend(key);
                        let selected = self.keyboard.source == Some(key);
                        let legend = mapping.map(|rule| match rule.tap {
                            Some(tap) => format!("{} / {}", label(tap), label(rule.to)),
                            None => label(rule.to),
                        });
                        div()
                            .id(("physical-key", usize::from(key.virtual_key())))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .items_center()
                            .flex_basis(px(0.0))
                            .flex_grow(match name {
                                "space" => 5.0,
                                "capslock" | "backspace" | "enter" | "lshift" | "rshift" => 1.8,
                                _ => 1.0,
                            })
                            .min_w_0()
                            .h(px(38.0))
                            .overflow_hidden()
                            .rounded(px(6.0))
                            .border_1()
                            .border_b_2()
                            .border_color(if selected || mapping.is_some() {
                                accent.color.opacity(if selected { 1.0 } else { 0.62 })
                            } else {
                                kit::white(0.16)
                            })
                            .bg(if mapping.is_some() {
                                accent.color.opacity(0.12)
                            } else {
                                kit::white(0.055)
                            })
                            .cursor_pointer()
                            .hover(|el| el.bg(kit::white(0.14)))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .whitespace_nowrap()
                                    .child(label(key)),
                            )
                            .when_some(legend, |el, legend| {
                                el.child(
                                    div()
                                        .max_w_full()
                                        .truncate()
                                        .text_size(px(9.0))
                                        .text_color(accent.color)
                                        .child(legend),
                                )
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.pick_source(key);
                                cx.notify();
                            }))
                    }))
            }))
    }

    fn key_chooser(&self, cx: &Context<Self>) -> gpui::Div {
        let accent = self.accent();
        let keyboard = &self.keyboard;
        let source = keyboard.source;
        let slot = keyboard.slot;
        let search = keyboard.search.text.trim().to_ascii_lowercase();
        let current = self
            .config
            .input
            .remap
            .iter()
            .find(|rule| Some(rule.from) == source);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(accent.color.opacity(0.55))
            .bg(kit::hsla(kit::BACKDROP))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(source.map_or_else(
                                || "Choose a key to remap".into(),
                                |key| format!("Remap {}", label(key)),
                            )),
                    )
                    .child(
                        button("close-key-chooser", "Done", ButtonKind::Ghost, accent, true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.stop_capture();
                                this.set_field(None);
                                this.keyboard = Keyboard::default();
                                cx.notify();
                            })),
                    ),
            )
            .when_some(source, |el, source| {
                el.child(
                    div().flex().gap(px(6.0)).flex_wrap().children(
                        [
                            (Slot::Key, "Single key".into()),
                            (
                                Slot::Tap,
                                keyboard
                                    .tap
                                    .map_or("On tap".into(), |key| format!("Tap: {}", label(key))),
                            ),
                            (
                                Slot::Hold,
                                keyboard.hold.map_or("On hold".into(), |key| {
                                    format!("Hold: {}", label(key))
                                }),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (target, title))| {
                            button(
                                ("which-target", index),
                                title,
                                if target == slot {
                                    ButtonKind::Primary
                                } else {
                                    ButtonKind::Outline
                                },
                                accent,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.stop_capture();
                                    this.keyboard.slot = target;
                                    cx.notify();
                                },
                            ))
                        }),
                    ),
                )
                .when(slot != Slot::Key, |el| {
                    el.child(
                        muted(format!(
                            "Choose both keys to save. Hold for {} ms or use with another key.",
                            loom_config::DUAL_ROLE_HOLD_MS
                        ))
                        .text_size(px(12.0)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .flex_wrap()
                        .child(
                            button(
                                "listen-remap",
                                if keyboard.listening.is_some() {
                                    "Listening… · Cancel"
                                } else {
                                    "Press a key"
                                },
                                ButtonKind::Outline,
                                accent,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, window, cx| {
                                    this.set_field(None);
                                    if this.keyboard.listening.is_some() {
                                        this.stop_capture();
                                    } else {
                                        window.focus(&this.focus, cx);
                                        this.record_error = None;
                                        this.keyboard.listening = Some(slot);
                                        this.update_capture();
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .when_some(current, |el, _| {
                            el.child(
                                button(
                                    "reset-physical-key",
                                    "Reset key",
                                    ButtonKind::Ghost,
                                    accent,
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        this.edit(ConfigEdit::ClearRemap(source.name()));
                                        this.pick_source(source);
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                )
            })
            .when_some(self.record_error.as_ref(), |el, error| {
                el.child(
                    div()
                        .text_color(kit::text_color(kit::WARNING))
                        .child(error.clone()),
                )
            })
            .child(
                field(
                    "remap-search",
                    &keyboard.search,
                    if source.is_some() {
                        "Find a target key…"
                    } else {
                        "Find a source key…"
                    },
                    self.field == Some(Field::RemapSearch),
                    false,
                    accent,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.stop_capture();
                    this.set_field(Some(Field::RemapSearch));
                    cx.notify();
                })),
            )
            .child(
                div()
                    .id("available-keys")
                    .max_h(px(138.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(
                        (0..=u8::MAX)
                            .filter_map(RemapKey::from_virtual_key)
                            .filter_map(|key| {
                                let title = label(key);
                                (title.to_ascii_lowercase().contains(&search)
                                    || key.name().contains(&search))
                                .then(|| {
                                    let selected = current.is_some_and(|rule| match slot {
                                        Slot::Key => rule.tap.is_none() && rule.to == key,
                                        Slot::Tap => rule.tap == Some(key),
                                        Slot::Hold => rule.tap.is_some() && rule.to == key,
                                    });
                                    button(
                                        ("target-key", usize::from(key.virtual_key())),
                                        title,
                                        if selected {
                                            ButtonKind::Primary
                                        } else {
                                            ButtonKind::Ghost
                                        },
                                        accent,
                                        true,
                                    )
                                    .h(px(30.0))
                                    .px(px(6.0))
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.pick_target(slot, key);
                                            cx.notify();
                                        },
                                    ))
                                })
                            }),
                    ),
            )
    }
}
