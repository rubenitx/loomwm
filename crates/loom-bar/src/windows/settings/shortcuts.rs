use gpui::{ClickEvent, Context, FontWeight, div, prelude::*, px};
use loom_config::{ConfigEdit, Hotkey, Modifiers, bound_command};
use loom_core::Command;

use super::{Field, SettingsView, button, field, heading, kit, muted};
use crate::ui::{
    chord::{caps, capture},
    settings::{
        ShortcutConflict, ShortcutRow, change_shortcut, default_shortcut, filter_shortcuts,
        shortcut_rows,
    },
    text::TextInput,
    titles::command_title,
};
use kit::ButtonKind;

#[derive(Clone, PartialEq)]
pub(super) struct Recording {
    command: Command,
    old: Option<Hotkey>,
    anchor: Option<Hotkey>,
}

pub(super) struct Conflict {
    recording: Recording,
    proposal: ShortcutConflict,
}

impl SettingsView {
    fn start_shortcut(&mut self, recording: Recording) {
        self.set_field(None);
        self.conflict = None;
        self.record_error = None;
        self.recording = (self.recording.as_ref() != Some(&recording)).then_some(recording);
        self.update_capture();
    }

    pub(super) fn record_shortcut(&mut self, mods: Modifiers, key: &str) {
        let Some(recording) = self.recording.clone() else {
            return;
        };
        match capture(mods, key) {
            Ok(hotkey) => self.propose_shortcut(recording, hotkey, None),
            Err(error) => self.record_error = Some(error.to_string()),
        }
    }

    fn propose_shortcut(&mut self, recording: Recording, new: Hotkey, confirmed: Option<&Command>) {
        self.stop_capture();
        let bindings = &self.config.keybindings;
        let replace = confirmed.is_some() && confirmed == bound_command(bindings, new);
        match change_shortcut(bindings, &recording.command, recording.old, new, replace) {
            Ok(Some(edit)) => self.edit(edit),
            Ok(None) => {}
            Err(proposal) => {
                self.conflict = Some(Conflict {
                    recording,
                    proposal,
                })
            }
        }
    }

    pub(super) fn shortcuts(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let rows = shortcut_rows(&self.config.keybindings, &self.shortcut_actions);
        let shown = filter_shortcuts(&rows, &self.search.text);
        let search = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                field(
                    "shortcut-search",
                    &self.search,
                    "Search shortcuts…",
                    self.field == Some(Field::Search),
                    false,
                    accent,
                )
                .flex_1()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.stop_capture();
                    this.set_field(Some(Field::Search));
                    cx.notify();
                })),
            )
            .child(muted(format!("{} of {} shown", shown.len(), rows.len())).text_size(px(12.0)))
            .when(!self.search.text.is_empty(), |el| {
                el.child(
                    button("clear-search", "Clear", ButtonKind::Ghost, accent, true).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.search = TextInput::default();
                            cx.notify();
                        }),
                    ),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(search)
            .when(shown.is_empty(), |el| {
                el.child(
                    div()
                        .py(px(20.0))
                        .child(heading("No matching shortcuts", 18.0)),
                )
            })
            .children(
                shown
                    .into_iter()
                    .map(|index| self.shortcut_row(cx, index, &rows[index])),
            )
    }

    fn shortcut_conflict(&self, cx: &Context<Self>, conflict: &Conflict) -> gpui::Div {
        let accent = self.accent();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(kit::text_color(kit::WARNING).opacity(0.65))
            .bg(kit::white(0.04))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                "{} is already used by {}",
                caps(conflict.proposal.hotkey).join("+"),
                command_title(&conflict.proposal.owner),
            )))
            .child(muted(format!(
                "Replace it with {}? No changes have been saved.",
                command_title(&conflict.recording.command)
            )))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        button(
                            "replace-shortcut",
                            "Replace",
                            ButtonKind::Primary,
                            accent,
                            true,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                if let Some(conflict) = this.conflict.take() {
                                    this.propose_shortcut(
                                        conflict.recording,
                                        conflict.proposal.hotkey,
                                        Some(&conflict.proposal.owner),
                                    );
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .child(
                        button("cancel-conflict", "Cancel", ButtonKind::Ghost, accent, true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.stop_capture();
                                cx.notify();
                            })),
                    ),
            )
    }

    fn shortcut_row(&self, cx: &Context<Self>, index: usize, row: &ShortcutRow) -> gpui::Div {
        let accent = self.accent();
        let current = Recording {
            command: row.command.clone(),
            old: row.hotkey,
            anchor: row.hotkey,
        };
        let add = Recording {
            old: None,
            ..current.clone()
        };
        let on_row = |recording: &Recording| {
            recording.command == row.command && recording.anchor == row.hotkey
        };
        let active = self.recording.as_ref().is_some_and(on_row);
        let conflict = self
            .conflict
            .as_ref()
            .filter(|conflict| on_row(&conflict.recording));
        let default = default_shortcut(&row.command).filter(|key| Some(*key) != row.hotkey);
        let edit = current.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if active {
                accent.color.opacity(0.65)
            } else {
                kit::white(0.08)
            })
            .bg(kit::white(if active { 0.06 } else { 0.025 }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().child(row.title.clone()))
                            .child(muted(row.group).text_size(px(12.0))),
                    )
                    .child(
                        button(
                            ("record-shortcut", index),
                            if active {
                                "Listening…"
                            } else if row.hotkey.is_some() {
                                ""
                            } else {
                                "Add binding"
                            },
                            ButtonKind::Outline,
                            accent,
                            true,
                        )
                        .when(!active && row.hotkey.is_some(), |el| {
                            el.child(kit::chord(&row.caps))
                        })
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                if active {
                                    this.stop_capture();
                                } else {
                                    this.start_shortcut(edit.clone());
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .flex_wrap()
                    .when_some(row.hotkey, |el, key| {
                        el.child(
                            button(
                                ("add-shortcut", index),
                                "+ Add another",
                                ButtonKind::Ghost,
                                accent,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.start_shortcut(add.clone());
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            button(
                                ("remove-shortcut", index),
                                "Remove",
                                ButtonKind::Ghost,
                                accent,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.stop_capture();
                                    this.edit(ConfigEdit::UnsetKeybinding(key));
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when_some(default, |el, key| {
                        el.child(
                            button(
                                ("reset-shortcut", index),
                                "Reset to default",
                                ButtonKind::Ghost,
                                accent,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.propose_shortcut(current.clone(), key, None);
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .when_some(conflict, |el, conflict| {
                el.child(self.shortcut_conflict(cx, conflict))
            })
            .when(active, |el| {
                el.child(
                    muted("Press the new combination together · Esc cancels").text_size(px(12.0)),
                )
            })
            .when_some(
                self.record_error.as_ref().filter(|_| active),
                |el, error| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(kit::text_color(kit::WARNING))
                            .child(error.clone()),
                    )
                },
            )
    }
}
