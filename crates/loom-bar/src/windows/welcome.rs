//! The first-run welcome tour (S17): six skippable steps in the glass look.

use std::{cell::Cell, rc::Rc, sync::Arc, sync::mpsc::Sender};

use gpui::{
    AnyElement, App, AsyncApp, ClickEvent, Context, DisplayId, FocusHandle, FontWeight,
    KeyDownEvent, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowControlArea, WindowHandle, WindowKind, WindowOptions, div, prelude::*, px,
};
use loom_config::{Config, ConfigEdit, Modifiers};
use loom_core::{Command, LayoutKind};

use super::{
    edit::{EditSink, Target, Toast, fit_to_display},
    kit::{
        self, Accent, ButtonKind, Mock, button, choice, chord, eyebrow, field, heading, muted,
        swatch,
    },
    native::{ActivateWindow, interactive_desktop, raise},
};
use crate::{
    BarAction, BarModel, EditOutcome,
    ui::{
        chord::{self as chords, caps},
        color,
        text::TextInput,
        welcome::{Advance, Modifier, PracticeAction, REBINDABLE, Screen, Step, Welcome},
        welcome_layout::{BODY_INSET, COLUMN_GAP, FIXED_COLUMN, Stage, stage},
        window_request::WindowRequest,
    },
};

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 680.0;

pub(super) struct WelcomeView {
    motion: super::motion::Panel,
    thumbnail_motion: std::time::Duration,
    desktop_motion: std::time::Duration,
    focus: FocusHandle,
    state: Welcome,
    sink: Rc<EditSink>,
    actions: Sender<BarAction>,
    toast: Option<Toast>,
    /// Waiting for the answer to the final write; the window closes when it is saved.
    finishing: Option<bool>,
    hex: TextInput,
    hex_focused: bool,
}

impl WelcomeView {
    fn new(
        config: &Config,
        sink: Rc<EditSink>,
        actions: Sender<BarAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let state = Welcome::new(config);
        Self {
            motion: Default::default(),
            thumbnail_motion: super::motion::timing(&config.animations, 420),
            desktop_motion: super::motion::timing(&config.animations, 360),
            focus,
            hex: TextInput::new(state.accent_text.clone()),
            state,
            sink,
            actions,
            toast: None,
            finishing: None,
            hex_focused: false,
        }
    }

    fn accent(&self) -> Accent {
        Accent::new(color::rgb(&self.state.accent))
    }

    fn send(&self, edits: Vec<ConfigEdit>) {
        self.sink.send(Target::Welcome, ConfigEdit::Batch(edits));
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        self.hex_focused = false;
        let edits = self.state.skip();
        self.send(edits);
        cx.notify();
    }

    fn finish(&mut self, open_settings: bool, cx: &mut Context<Self>) {
        self.hex_focused = false;
        self.finishing = Some(open_settings);
        self.send(self.state.finish_edits());
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        self.hex_focused = false;
        if self.state.next() == Advance::Finished {
            self.finish(false, cx);
        }
        cx.notify();
    }

    pub fn on_outcome(
        &mut self,
        outcome: EditOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (outcome, self.finishing.take()) {
            (Ok(()), Some(open_settings)) => {
                if open_settings {
                    let _ = self.actions.send(BarAction::Run(Command::Settings));
                }
                self.motion.close(window);
            }
            (Ok(()), None) => self.toast = Some(Toast::saved()),
            (Err(error), _) => self.toast = Some(Toast::error(error)),
        }
        cx.notify();
    }

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        if self.toast.as_ref().is_some_and(Toast::expired) {
            self.toast = None;
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let mods = Modifiers {
            alt: held.alt,
            ctrl: held.control,
            shift: held.shift,
            win: held.platform,
        };
        if self.state.rebinding.is_some() {
            if key == "escape" {
                self.state.cancel_rebind();
            } else {
                self.state.capture(mods, key);
            }
        } else if self.hex_focused {
            if matches!(key, "escape" | "enter") {
                self.hex_focused = false;
            } else {
                let pasted = held
                    .control
                    .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
                    .flatten();
                let typed = event.keystroke.key_char.as_deref();
                if self
                    .hex
                    .key(key, typed, held.control || held.alt, pasted.as_deref())
                {
                    self.state.set_accent_text(&self.hex.text);
                }
            }
        } else if key == "escape" {
            match self.state.screen {
                Screen::Skipped => self.motion.close(window),
                Screen::Step(_) if self.state.practice.close_overlay() => {}
                Screen::Step(_) => self.skip(cx),
            }
        } else if let Ok(hotkey) = chords::capture(mods, key) {
            // The daemon releases its hotkeys while this window is open, so the real
            // shortcut chords arrive here and drive the mock desktop.
            if self.state.press(hotkey).is_none() {
                return;
            }
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    fn mock(&self, hero_layout: Option<LayoutKind>) -> Mock<'_> {
        let accent = color::rgb(&self.state.accent);
        Mock {
            layout: hero_layout.unwrap_or(self.state.layout),
            accent,
            border: accent,
            title: true,
            stats: true,
            clock: true,
            dim: false,
            workspace: self.state.practice.workspace,
            windows: self.state.practice.windows(),
            focused: self.state.practice.focused(),
            overlay: self.state.practice.overlay,
        }
    }

    fn art(&self, title: &str, tag: &str, note: &str) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .p(px(22.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(kit::white(0.08))
            .bg(kit::hsla(kit::GLASS).opacity(0.85))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.0))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .child(muted(tag.to_owned())),
            )
            .child(kit::mock_desktop(&self.mock(None), self.desktop_motion))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.0))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(note.to_owned()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_color(kit::text_color(kit::MUTED))
                            .child(div().size(px(10.0)).rounded_full().bg(self.accent().color))
                            .child(self.state.accent.clone()),
                    ),
            )
    }

    fn copy(&self, label: &str, title: &str, body: &str) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(eyebrow(label, self.accent()))
            .child(heading(title.to_owned(), 40.0))
            .child(
                div()
                    .max_w(px(380.0))
                    .text_size(px(16.0))
                    .line_height(px(24.0))
                    .text_color(kit::text_color(kit::MUTED))
                    .child(body.to_owned()),
            )
    }

    fn columns(
        stage: Stage,
        wide_first: bool,
        left: impl IntoElement,
        right: impl IntoElement,
    ) -> gpui::Div {
        let (left_width, right_width) = match stage {
            Stage::Stacked { width } => (width, width),
            Stage::SideBySide { wide } if wide_first => (wide, FIXED_COLUMN),
            Stage::SideBySide { wide } => (FIXED_COLUMN, wide),
        };
        div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(COLUMN_GAP))
            .when(matches!(stage, Stage::Stacked { .. }), |el| el.flex_col())
            .child(div().flex_none().w(px(left_width)).child(left))
            .child(div().flex_none().w(px(right_width)).child(right))
    }

    fn stage_view(step: Option<Step>, body: AnyElement) -> gpui::Stateful<gpui::Div> {
        div()
            .id(("stage", step.map_or(Step::ALL.len(), Step::index)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .min_h_full()
                    .child(body),
            )
    }

    fn group(&self, legend: &str, body: impl IntoElement) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(legend.to_owned()),
            )
            .child(body)
    }

    fn step_body(&self, step: Step, stage: Stage, cx: &Context<Self>) -> AnyElement {
        let accent = self.accent();
        match step {
            Step::Hello => Self::columns(
                stage,
                false,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(kit::logo(70.0))
                    .child(self.copy(
                        "Hello",
                        "Windows that find their place.",
                        "loomwm lines your windows up and keeps them tidy, so you never drag one again. One minute to make it yours.",
                    )),
                self.art("This is your desktop", "Live preview", "Brave · Cursor · WezTerm"),
            )
            .into_any_element(),
            Step::Workflow => {
                let modifiers = div().flex().gap(px(8.0)).children(
                    Modifier::ALL.into_iter().enumerate().map(|(index, modifier)| {
                        choice(
                            ("modifier", index),
                            modifier.label(),
                            modifier.note(),
                            self.state.modifier == modifier,
                            accent,
                        )
                        .flex_1()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.state.select_modifier(modifier);
                            cx.notify();
                        }))
                    }),
                );
                let layouts = div().flex().gap(px(8.0)).children(
                    [
                        (LayoutKind::Niri, "Scrolling columns", "Slide between windows."),
                        (LayoutKind::Dwindle, "Dwindle", "Split space into tiles."),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (layout, title, note))| {
                        let selected = self.state.layout == layout;
                        choice(("layout", index), title, note, selected, accent)
                            .flex_1()
                            .child(kit::layout_thumb(layout, selected, accent, self.thumbnail_motion))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.state.layout = layout;
                                cx.notify();
                            }))
                    }),
                );
                Self::columns(
                    stage,
                    false,
                    self.copy(
                        "Your style",
                        "How do you like to work?",
                        "Pick a modifier and a layout. The preview follows, and you can change both later.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(22.0))
                        .child(self.group("Modifier", modifiers))
                        .child(self.group("Layout", layouts))
                        .child(muted(
                            "The palette keeps its own shortcut. You can change any shown binding later.",
                        )
                        .text_size(px(12.0))),
                )
                .into_any_element()
            }
            Step::Accent => {
                let swatches = div().flex().flex_wrap().gap(px(8.0)).children(
                    color::SWATCHES.into_iter().enumerate().map(|(index, (_, hex, _))| {
                        swatch(("swatch", index), hex, self.state.accent == hex, accent)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.state.select_accent(hex);
                                this.hex = TextInput::new(this.state.accent_text.clone());
                                this.hex_focused = false;
                                cx.notify();
                            }))
                    }),
                );
                let status = match (self.state.accent_error, color::swatch_name(&self.state.accent)) {
                    (Some(error), _) => div().text_color(kit::text_color(kit::WARNING)).child(error),
                    (None, Some(name)) => muted(name),
                    (None, None) => muted("Custom colour"),
                };
                let custom = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(muted("Custom"))
                            .child(
                                field(
                                    "hex",
                                    &self.hex,
                                    "#F43888",
                                    self.hex_focused,
                                    self.state.accent_error.is_some(),
                                    accent,
                                )
                                .w(px(150.0))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.hex_focused = true;
                                    this.hex.selected = !this.hex.text.is_empty();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(status.text_size(px(12.0)));
                Self::columns(
                    stage,
                    false,
                    self.copy(
                        "Your colour",
                        "Pick your glow.",
                        "The accent outlines the active workspace and the focused window.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(18.0))
                        .child(self.group("Accent colour", swatches))
                        .child(custom)
                        .child(self.art("Bar and border", "Updates live", "Focused window")),
                )
                .into_any_element()
            }
            Step::Practice => self.practice_body(stage, cx).into_any_element(),
            Step::Shortcuts => {
                let rows = REBINDABLE.iter().enumerate().map(|(index, (title, detail, command))| {
                    let listening = self.state.rebinding.as_ref() == Some(command);
                    let keys = self
                        .state
                        .hotkey_of(command)
                        .map(caps)
                        .unwrap_or_default();
                    let command = command.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .py(px(10.0))
                        .border_b_1()
                        .border_color(kit::white(0.08))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(div().font_weight(FontWeight::SEMIBOLD).child(*title))
                                        .child(muted(*detail).text_size(px(12.0))),
                                )
                                .child(
                                    button(
                                        ("rebind", index),
                                        if listening { "Listening…" } else { "" },
                                        ButtonKind::Outline,
                                        accent,
                                        true,
                                    )
                                    .when(listening, |el| el.border_color(accent.color))
                                    .when(!listening, |el| el.child(chord(&keys)))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if this.state.rebinding.as_ref() == Some(&command) {
                                            this.state.cancel_rebind();
                                        } else {
                                            this.state.start_rebind(command.clone());
                                        }
                                        cx.notify();
                                    })),
                                ),
                        )
                        .when(listening, |el| {
                            el.child(muted("Press new keys together. Esc cancels.").text_size(px(12.5)))
                        })
                        .when_some(
                            self.state.rebind_error.clone().filter(|_| listening),
                            |el, error| {
                                el.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(kit::text_color(kit::WARNING))
                                        .child(error),
                                )
                            },
                        )
                });
                Self::columns(
                    stage,
                    false,
                    self.copy(
                        "Your keys",
                        "Make it yours.",
                        "Click a shortcut, then press the keys you want. Conflicts are flagged before anything changes.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .child(div().flex().flex_col().children(rows))
                        .child(
                            muted("This screen keeps only these three. All the rest are in Settings → Shortcuts.")
                                .text_size(px(12.0))
                                .pt(px(10.0)),
                        ),
                )
                .into_any_element()
            }
            Step::Ready => {
                let five = [
                    ("Find anything", PracticeAction::Palette),
                    ("Focus left", PracticeAction::FocusLeft),
                    ("Focus right", PracticeAction::FocusRight),
                    ("Move a window", PracticeAction::MoveRight),
                    ("Switch workspace", PracticeAction::Workspace2),
                ];
                let hotkeys = self.state.practice_hotkeys();
                Self::columns(
                    stage,
                    false,
                    self.copy(
                        "Ready",
                        "Five keys, that is all.",
                        "These cover most days. The palette lists every other command.",
                    ),
                    div().flex().flex_col().children(five.into_iter().map(|(title, action)| {
                        let keys = hotkeys
                            .iter()
                            .find(|(candidate, _)| *candidate == action)
                            .map(|(_, hotkey)| caps(*hotkey))
                            .unwrap_or_default();
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(12.0))
                            .border_b_1()
                            .border_color(kit::white(0.08))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(chord(&keys))
                    })),
                )
                .into_any_element()
            }
        }
    }

    fn practice_body(&self, stage: Stage, cx: &Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let hotkeys = self.state.practice_hotkeys();
        let rows = PracticeAction::CHECKLIST
            .into_iter()
            .enumerate()
            .map(|(index, action)| {
                let tried = self.state.practice.tried(action);
                let keys = hotkeys
                    .iter()
                    .find(|(candidate, _)| *candidate == action)
                    .map(|(_, hotkey)| caps(*hotkey))
                    .unwrap_or_default();
                div()
                    .id(("try", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .min_h(px(44.0))
                    .px(px(3.0))
                    .border_b_1()
                    .border_color(kit::white(0.08))
                    .cursor_pointer()
                    .hover(|style| style.bg(kit::white(0.04)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.state.try_action(action);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(13.0))
                            .child(
                                div()
                                    .w(px(20.0))
                                    .text_color(accent.color)
                                    .font_weight(FontWeight::BOLD)
                                    .child(if tried { "✓" } else { "○" }),
                            )
                            .child(action.title()),
                    )
                    .child(chord(&keys))
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(20.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(eyebrow("Practice", accent))
                    .child(heading("Try it for real.", 40.0))
                    .child(muted(
                        "Press the shortcuts on your keyboard, or click a row. Nothing here touches your windows.",
                    )),
            )
            .child(Self::columns(
                stage,
                true,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(self.art(
                        "Practice desktop",
                        &format!("Workspace {}", self.state.practice.workspace),
                        "Press the keys",
                    ))
                    .child(muted(self.state.practice.feedback.clone())),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(kit::white(0.08))
                    .bg(kit::hsla(kit::GLASS).opacity(0.85))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Flight checklist"))
                    .child(
                        muted(format!(
                            "{} of 5 tried · Click any row to try it without keys.",
                            self.state.practice.tried_count()
                        ))
                        .text_size(px(12.0)),
                    )
                    .child(div().flex().flex_col().children(rows))
                    .child(
                        button("reset", "Reset practice", ButtonKind::Ghost, accent, true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.state.reset_practice();
                                cx.notify();
                            })),
                    ),
            ))
    }

    fn skipped(&self, stage: Stage, cx: &Context<Self>) -> AnyElement {
        let accent = self.accent();
        let actions = self.actions.clone();
        Self::columns(
            stage,
            false,
            div()
                .flex()
                .flex_col()
                .gap(px(24.0))
                .child(self.copy(
                    "Skipped",
                    "All good. Defaults are on.",
                    "Alt shortcuts, scrolling columns and the cyan accent. Everything is one click away in Settings.",
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(
                            button("open-settings", "Open settings  →", ButtonKind::Primary, accent, true)
                                .on_click(cx.listener(move |this, _, window, _| {
                                    let _ = actions.send(BarAction::Run(Command::Settings));
                                    this.motion.close(window);
                                })),
                        )
                        .child(
                            button("restart", "Start the tour", ButtonKind::Outline, accent, true)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.state.restart();
                                    cx.notify();
                                })),
                        ),
                ),
            self.art("Default setup", "What you get", "Alt · scrolling columns"),
        )
        .into_any_element()
    }
}

impl Render for WelcomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visibility = self.motion.sample(window, cx);
        let stage = stage(f32::from(window.viewport_size().width));
        let accent = self.accent();
        let step = self.state.step();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(60.0))
            .px(px(22.0))
            .border_b_1()
            .border_color(kit::white(0.08))
            .child(kit::logo(30.0))
            .child(
                div()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("loomwm"),
            )
            .child(
                div()
                    .pl(px(12.0))
                    .border_l_1()
                    .border_color(kit::white(0.08))
                    .text_color(kit::text_color(kit::MUTED))
                    .child("Welcome"),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(match step {
                Some(_) => button("skip", "Skip", ButtonKind::Ghost, accent, true)
                    .child(kit::keycap("Esc"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.skip(cx)))
                    .into_any_element(),
                None => button("close", "Close", ButtonKind::Ghost, accent, true)
                    .on_click(cx.listener(|this, _, window, _| this.motion.close(window)))
                    .into_any_element(),
            });
        let body = match step {
            Some(step) => {
                let meter = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(18.0))
                    .child(
                        muted(format!(
                            "Step {} of {} · {}",
                            step.index() + 1,
                            Step::ALL.len(),
                            step.title()
                        ))
                        .text_size(px(12.0)),
                    )
                    .child(div().flex().gap(px(5.0)).w(px(180.0)).children(
                        Step::ALL.into_iter().map(|candidate| {
                            let tone = if candidate == step {
                                accent.color
                            } else if candidate.index() < step.index() {
                                accent.color.opacity(0.58)
                            } else {
                                kit::white(0.15)
                            };
                            div().flex_1().h(px(3.0)).rounded_full().bg(tone)
                        }),
                    ));
                let last = step == Step::Ready;
                let hint = match step {
                    Step::Practice => {
                        format!("{}/5 tried — optional", self.state.practice.tried_count())
                    }
                    Step::Ready => "Saved to config.toml when you finish.".into(),
                    _ => "Esc skips the tour.".into(),
                };
                let footer = div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(14.0))
                    .pt(px(14.0))
                    .border_t_1()
                    .border_color(kit::white(0.08))
                    .child(
                        button(
                            "back",
                            "←  Back",
                            ButtonKind::Ghost,
                            accent,
                            step != Step::Hello,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.state.back();
                                cx.notify();
                            },
                        )),
                    )
                    .child(muted(hint).text_size(px(12.0)))
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .when(last, |el| {
                                el.child(
                                    button(
                                        "finish-open",
                                        "Open settings",
                                        ButtonKind::Outline,
                                        accent,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _, cx| {
                                            this.finish(true, cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                button(
                                    "next",
                                    match step {
                                        Step::Hello => "Let's go  →",
                                        Step::Ready => "Done",
                                        _ => "Next  →",
                                    },
                                    ButtonKind::Primary,
                                    accent,
                                    true,
                                )
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.next(cx))),
                            ),
                    );
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(px(BODY_INSET))
                    .pt(px(26.0))
                    .pb(px(18.0))
                    .child(meter.flex_none())
                    .child(Self::stage_view(
                        Some(step),
                        self.step_body(step, stage, cx),
                    ))
                    .child(footer)
            }
            None => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(px(BODY_INSET))
                .py(px(26.0))
                .child(Self::stage_view(None, self.skipped(stage, cx))),
        };
        let content = div()
            .size_full()
            .id("welcome")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(kit::shell(
                accent,
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(body)
                    .children(
                        self.toast
                            .as_ref()
                            .map(|toast| kit::toast(&toast.text, toast.error)),
                    ),
            ));
        super::motion::panel(window, visibility, content)
    }
}

pub(super) struct WelcomeHost {
    handle: Option<WindowHandle<WelcomeView>>,
    requests: WindowRequest,
    sink: Rc<EditSink>,
    actions: Sender<BarAction>,
    /// Set while the tour is open: the daemon releases its hotkeys so practice sees the chords.
    pub capture: Rc<Cell<bool>>,
}

impl WelcomeHost {
    pub fn new(actions: Sender<BarAction>, sink: Rc<EditSink>, startup: bool) -> Self {
        Self {
            handle: None,
            requests: WindowRequest::new(startup),
            sink,
            actions,
            capture: Rc::default(),
        }
    }

    pub fn deliver(&mut self, cx: &mut AsyncApp, outcome: EditOutcome) {
        if let Some(handle) = self.handle
            && handle
                .update(cx, |view, window, cx| view.on_outcome(outcome, window, cx))
                .is_err()
        {
            self.closed();
        }
    }

    fn closed(&mut self) {
        self.handle = None;
        self.capture.set(false);
    }

    pub fn is_open(&self) -> bool {
        self.handle.is_some()
    }

    pub fn pending(&self, model: &BarModel) -> bool {
        self.requests.pending(model.welcome_requests)
    }

    /// Retains startup and explicit requests until the input desktop is available.
    pub async fn sync(
        &mut self,
        cx: &mut AsyncApp,
        model: &Rc<BarModel>,
        activate: ActivateWindow,
    ) {
        let requested = self
            .requests
            .take(model.welcome_requests, interactive_desktop);
        if let Some(handle) = self.handle {
            if handle.update(cx, |view, _, cx| view.tick(cx)).is_ok() {
                if requested {
                    raise(handle, cx, "Welcome", activate, false);
                }
                return;
            }
            self.closed();
        }
        if !requested {
            return;
        }
        let display = model
            .snapshot
            .monitors
            .iter()
            .find(|monitor| monitor.focused)
            .or_else(|| model.snapshot.monitors.first())
            .map(|monitor| DisplayId::new(monitor.id.0));
        let (config, sink, actions) = (
            Arc::clone(&model.config),
            Rc::clone(&self.sink),
            self.actions.clone(),
        );
        let result = cx
            .update(move |cx: &mut App| {
                let dimensions = fit_to_display(cx, display, WIDTH, HEIGHT);
                cx.open_window(
                    window_options(display, dimensions, cx),
                    move |window, cx| {
                        cx.new(|cx| WelcomeView::new(&config, sink, actions, window, cx))
                    },
                )
            })
            .await;
        match result {
            Ok(handle) => {
                raise(handle, cx, "Welcome", activate, true);
                self.handle = Some(handle);
                self.capture.set(true);
            }
            Err(error) => eprintln!("loom-bar: cannot open the welcome tour: {error}"),
        }
    }
}

pub(super) fn window_options(
    display: Option<DisplayId>,
    dimensions: gpui::Size<gpui::Pixels>,
    cx: &App,
) -> WindowOptions {
    WindowOptions {
        display_id: display,
        window_bounds: Some(WindowBounds::centered(display, dimensions, cx)),
        titlebar: Some(TitlebarOptions {
            title: Some("loomwm".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: false,
        kind: WindowKind::Normal,
        window_background: WindowBackgroundAppearance::Blurred,
        is_movable: true,
        is_resizable: false,
        is_minimizable: true,
        ..Default::default()
    }
}
