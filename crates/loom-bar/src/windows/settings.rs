//! The settings window (S17): every change is written to `config.toml` at once.

mod customization;

use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AsyncApp, ClickEvent, Context, DisplayId, FocusHandle, FontWeight,
    KeyDownEvent, SharedString, Stateful, Window, WindowControlArea, WindowHandle, div, prelude::*,
    px, svg,
};
use loom_config::{Config, ConfigEdit, Hotkey, Modifiers, TaskbarStyle};
use loom_core::{Command, LayoutKind};
use loom_insights::{Insights, Summary, changelog::Release};

use super::{
    charts,
    edit::{EditSink, Target, Toast, fit_to_display},
    kit::{
        self, Accent, ButtonKind, button, choice, chord, eyebrow, field, heading, muted, swatch,
        toggle_row,
    },
    native::{ActivateWindow, documents_dir, interactive_desktop, open_file, raise},
    settings_preview,
    welcome::window_options,
    whatsnew::release_cards,
};
use crate::{
    BarAction, BarModel, EditOutcome,
    ui::{
        chord as chords, color,
        icons::section_icon_path,
        insights::{self as stats, Range},
        settings::{
            self, Draft, Section, ShortcutRow, filter_shortcuts, remap_edit, remap_rows,
            rule_summary, shortcut_rows, step_double_tap, step_gap, taskbar_tint,
        },
        text::TextInput,
        window_request::WindowRequest,
    },
};

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 700.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Search,
    Accent,
    Border,
    TaskbarColor,
    RemapFrom,
    RemapTo,
}

/// What the window opens with: the statistics to show, the page to start on and the shared
/// "recording a shortcut" flag.
struct Launch {
    insights: Option<Insights>,
    start: Option<Section>,
    capture: Rc<Cell<bool>>,
}

pub(super) struct SettingsView {
    motion: super::motion::Panel,
    focus: FocusHandle,
    section: Section,
    page_motion: Option<(Section, super::motion::Flight)>,
    /// The configuration as the user sees it: the daemon's copy plus edits not yet reloaded.
    config: Config,
    published: Arc<Config>,
    draft: Draft,
    generation: usize,
    sink: Rc<EditSink>,
    actions: Sender<BarAction>,
    config_path: Option<PathBuf>,
    toast: Option<Toast>,
    field: Option<Field>,
    search: TextInput,
    accent_text: TextInput,
    border_text: TextInput,
    tint_text: TextInput,
    remap_from: TextInput,
    remap_to: TextInput,
    recording: Option<Hotkey>,
    record_error: Option<String>,
    capture: Rc<Cell<bool>>,
    version: &'static str,
    monitors: Vec<String>,
    monitor: usize,
    replay: Option<super::motion::Flight>,
    insights: Option<Insights>,
    range: Range,
    summary: Option<(Instant, Range, Summary)>,
    confirm_clear: bool,
    releases: Vec<Release>,
}

impl SettingsView {
    fn new(
        published: Arc<Config>,
        sink: Rc<EditSink>,
        actions: Sender<BarAction>,
        config_path: Option<PathBuf>,
        launch: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut view = Self {
            motion: Default::default(),
            focus,
            section: launch.start.unwrap_or(Section::Appearance),
            page_motion: None,
            config: (*published).clone(),
            published,
            draft: Draft::default(),
            generation: 0,
            sink,
            actions,
            config_path,
            toast: None,
            field: None,
            search: TextInput::default(),
            accent_text: TextInput::default(),
            border_text: TextInput::default(),
            tint_text: TextInput::default(),
            remap_from: TextInput::default(),
            remap_to: TextInput::default(),
            recording: None,
            record_error: None,
            capture: launch.capture,
            version: env!("CARGO_PKG_VERSION"),
            monitors: Vec::new(),
            monitor: 0,
            replay: None,
            insights: launch.insights,
            range: Range::Today,
            summary: None,
            confirm_clear: false,
            releases: loom_insights::changelog::builtin(env!("CARGO_PKG_VERSION")),
        };
        view.refresh_texts();
        view
    }

    /// Switches page with the slide transition; does nothing on the current page.
    fn goto(&mut self, section: Section) {
        if self.section == section {
            return;
        }
        self.set_field(None);
        self.set_recording(None);
        self.confirm_clear = false;
        let duration = super::motion::timing(&self.config.animations, 160);
        self.page_motion = (!duration.is_zero()).then(|| {
            (
                self.section,
                super::motion::Flight {
                    start: Instant::now(),
                    duration,
                },
            )
        });
        self.section = section;
    }

    /// The statistics shown, re-read when the range changed or they are over 10 s old, so the
    /// page stays live without a timer of its own.
    fn refresh_insights(&mut self) {
        let Some(insights) = &self.insights else {
            return;
        };
        let stale = self.summary.as_ref().is_none_or(|(at, range, _)| {
            *range != self.range || at.elapsed() > Duration::from_secs(10)
        });
        if stale {
            self.summary = Some((
                Instant::now(),
                self.range,
                insights.summary(self.range.span()),
            ));
        }
    }

    fn export_report(&mut self, cx: &mut Context<Self>) {
        let Some(insights) = &self.insights else {
            return;
        };
        let (name, text) = insights.report(self.version);
        let outcome = documents_dir()
            .ok_or_else(|| "Windows did not say where your Documents folder is.".to_owned())
            .and_then(|dir| {
                let path = dir.join("loomwm").join(name);
                loom_insights::store::write_atomic(&path, &text)
                    .map_err(|error| format!("Could not write the report: {error}"))
                    .map(|()| path)
            });
        self.toast = Some(match outcome {
            Ok(path) => match open_file(&path) {
                Ok(()) => Toast::notice(format!("Report saved to {}", path.display())),
                Err(_) => Toast::notice(format!(
                    "Report saved to {} (no app is set to open .md files)",
                    path.display()
                )),
            },
            Err(error) => Toast::error(error),
        });
        cx.notify();
    }

    fn clear_insights(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.confirm_clear, true) {
            cx.notify();
            return;
        }
        self.confirm_clear = false;
        let result = self.insights.as_ref().map(Insights::clear);
        self.summary = None;
        self.toast = Some(match result {
            Some(Err(error)) => Toast::error(format!("Could not clear the data file: {error}")),
            _ => Toast::notice("Insights cleared"),
        });
        cx.notify();
    }

    fn accent(&self) -> Accent {
        Accent::new(color::rgb(&self.config.bar.accent))
    }

    /// Texts of the fields that are not being typed in follow the configuration.
    fn refresh_texts(&mut self) {
        let unfocused = |field| self.field != Some(field);
        if unfocused(Field::Accent) {
            self.accent_text = TextInput::new(self.config.bar.accent.clone());
        }
        if unfocused(Field::Border) {
            self.border_text = TextInput::new(self.config.border.color.clone());
        }
        if unfocused(Field::TaskbarColor) {
            self.tint_text = TextInput::new(self.config.taskbar.color.clone());
        }
    }

    /// Follows the daemon's configuration; returns whether it changed.
    pub fn set_published(&mut self, published: &Arc<Config>) -> bool {
        let changed = !Arc::ptr_eq(&self.published, published);
        if changed {
            self.published = Arc::clone(published);
            self.config = self.draft.preview(published);
            self.refresh_texts();
        }
        changed
    }

    fn set_monitors(&mut self, model: &BarModel) -> bool {
        let monitors = &model.snapshot.monitors;
        if self.monitors.len() == monitors.len()
            && self
                .monitors
                .iter()
                .zip(monitors)
                .all(|(name, monitor)| name == &monitor.name)
        {
            return false;
        }
        if self.monitors.is_empty() {
            self.monitor = monitors
                .iter()
                .position(|monitor| monitor.focused)
                .unwrap_or(0);
        }
        self.monitors = monitors
            .iter()
            .map(|monitor| monitor.name.clone())
            .collect();
        self.monitor = self.monitor.min(self.monitors.len().saturating_sub(1));
        true
    }

    /// Previews the edit at once and hands it to the window manager to write.
    fn edit(&mut self, edit: ConfigEdit) {
        self.config.apply_edit(&edit);
        if self
            .sink
            .send(Target::Settings(self.generation), edit.clone())
        {
            self.draft.push(edit);
        } else {
            self.config = self.draft.preview(&self.published);
            self.reject("Could not reach the configuration editor.");
        }
        self.refresh_texts();
    }

    fn run(&self, command: Command) {
        let _ = self.actions.send(BarAction::Run(command));
    }

    pub fn on_outcome(&mut self, outcome: EditOutcome, cx: &mut Context<Self>) {
        self.draft.finish_write(outcome.is_ok());
        self.config = self.draft.preview(&self.published);
        self.refresh_texts();
        self.toast = Some(match outcome {
            Ok(()) => Toast::saved(),
            Err(error) => Toast::error(error),
        });
        cx.notify();
    }

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        if self.toast.as_ref().is_some_and(Toast::expired) {
            self.toast = None;
            cx.notify();
        }
    }

    fn set_recording(&mut self, recording: Option<Hotkey>) {
        self.recording = recording;
        self.record_error = None;
        self.capture.set(recording.is_some());
    }

    fn set_field(&mut self, next: Option<Field>) {
        if let Some(previous) = self.field.filter(|previous| Some(*previous) != next) {
            self.commit(previous);
        }
        self.field = next;
        if let Some(field) = next
            && let Some(input) = self.input_mut(field)
        {
            input.selected = !input.text.is_empty();
        }
    }

    fn input_mut(&mut self, field: Field) -> Option<&mut TextInput> {
        Some(match field {
            Field::Search => &mut self.search,
            Field::Accent => &mut self.accent_text,
            Field::Border => &mut self.border_text,
            Field::TaskbarColor => &mut self.tint_text,
            Field::RemapFrom => &mut self.remap_from,
            Field::RemapTo => &mut self.remap_to,
        })
    }

    /// Writes a colour field when its text is valid; otherwise says why and restores it.
    fn commit(&mut self, field: Field) {
        match field {
            Field::Accent => match color::validate(&self.accent_text.text) {
                Ok(hex) => self.set_accent(&hex),
                Err(error) => self.reject(error),
            },
            Field::Border => match color::validate(&self.border_text.text) {
                Ok(hex) => self.edit(ConfigEdit::BorderColor(hex)),
                Err(error) => self.reject(error),
            },
            Field::TaskbarColor => match taskbar_tint(&self.tint_text.text) {
                Ok(hex) => self.edit(ConfigEdit::TaskbarColor(hex)),
                Err(error) => self.reject(error),
            },
            Field::Search | Field::RemapFrom | Field::RemapTo => {}
        }
        self.field = None;
        self.refresh_texts();
    }

    fn reject(&mut self, message: &'static str) {
        self.toast = Some(Toast::error(message));
    }

    /// A new accent; the border follows it unless it was set to something else.
    fn set_accent(&mut self, hex: &str) {
        let follows = loom_config::normalize_hex_rgb(&self.config.border.color)
            == loom_config::normalize_hex_rgb(&self.config.bar.accent);
        let mut edits = vec![ConfigEdit::Accent(hex.to_owned())];
        if follows {
            edits.push(ConfigEdit::BorderColor(hex.to_owned()));
        }
        self.edit(ConfigEdit::Batch(edits));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        if let Some(old) = self.recording {
            if key == "escape" {
                self.set_recording(None);
            } else {
                let mods = Modifiers {
                    alt: held.alt,
                    ctrl: held.control,
                    shift: held.shift,
                    win: held.platform,
                };
                self.record(old, mods, key);
            }
        } else if let Some(field) = self.field {
            if key == "escape" {
                if let Some(input) = self.input_mut(field) {
                    input.selected = false;
                }
                self.field = None;
                self.refresh_texts();
            } else if key == "enter" {
                self.set_field(None);
            } else {
                let pasted = held
                    .control
                    .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
                    .flatten();
                let typed = event.keystroke.key_char.as_deref();
                if let Some(input) = self.input_mut(field) {
                    input.key(key, typed, held.control || held.alt, pasted.as_deref());
                }
            }
        } else if key == "escape" {
            self.motion.close(window);
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    fn record(&mut self, old: Hotkey, mods: Modifiers, key: &str) {
        let hotkey = match chords::capture(mods, key) {
            Ok(hotkey) => hotkey,
            Err(error) => {
                self.record_error = Some(error.to_string());
                return;
            }
        };
        let Some(command) = loom_config::bound_command(&self.config.keybindings, old).cloned()
        else {
            self.set_recording(None);
            return;
        };
        match settings::rebind(&self.config.keybindings, old, hotkey, &command) {
            Ok(edit) => {
                self.set_recording(None);
                if let Some(edit) = edit {
                    self.edit(edit);
                }
            }
            Err(message) => self.record_error = Some(message),
        }
    }

    fn preview(&self, splash: Option<f32>, cx: &Context<Self>) -> Stateful<gpui::Div> {
        let accent = self.accent();
        let draft_accent = (self.field == Some(Field::Accent))
            .then(|| loom_config::normalize_hex_rgb(&self.accent_text.text))
            .flatten();
        let preview_accent = draft_accent
            .as_deref()
            .map_or(accent, |hex| Accent::new(color::rgb(hex)));
        let follows_accent = loom_config::normalize_hex_rgb(&self.config.border.color)
            == loom_config::normalize_hex_rgb(&self.config.bar.accent);
        let draft_border = if self.field == Some(Field::Border) {
            Some(self.border_text.text.as_str())
        } else if follows_accent {
            draft_accent.as_deref()
        } else {
            None
        };
        let border = settings_preview::preview_border(&self.config, draft_border);
        div()
            .id("preview")
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(11.0))
            .border_1()
            .border_color(kit::white(0.08))
            .bg(kit::hsla(kit::GLASS).opacity(0.85))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .text_size(px(12.0))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Live preview"),
                    )
                    .child(muted("Sample desktop")),
            )
            .when(self.monitors.len() > 1, |el| {
                el.child(div().flex().flex_wrap().gap(px(5.0)).children(
                    self.monitors.iter().enumerate().map(|(index, _)| {
                        button(
                            ("preview-monitor", index),
                            format!("Display {}", index + 1),
                            if self.monitor == index {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Outline
                            },
                            accent,
                            true,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.monitor = index;
                            cx.notify();
                        }))
                    }),
                ))
            })
            .child(settings_preview::desktop(
                &self.config,
                self.monitor,
                preview_accent,
                border,
                splash,
            ))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(11.0))
                    .child(muted(if self.config.animations.enabled {
                        format!("Motion · {:.2}×", self.config.animations.speed)
                    } else {
                        "Motion off".to_owned()
                    }))
                    .child(
                        button(
                            "replay",
                            "Replay motion",
                            ButtonKind::Ghost,
                            accent,
                            self.config.animations.enabled,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let duration = super::motion::timing(&this.config.animations, 700);
                            this.replay = (!duration.is_zero()).then(|| super::motion::Flight {
                                start: Instant::now(),
                                duration,
                            });
                            cx.notify();
                        })),
                    ),
            )
    }

    fn group(legend: &str, body: impl IntoElement) -> gpui::Div {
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

    fn toggle(
        &self,
        cx: &Context<Self>,
        id: &'static str,
        title: &str,
        detail: &str,
        on: bool,
        make: impl Fn(bool) -> ConfigEdit + 'static,
    ) -> Stateful<gpui::Div> {
        toggle_row(id, title, detail, on, self.accent()).on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                this.edit(make(!on));
                cx.notify();
            },
        ))
    }

    fn colors(&self, cx: &Context<Self>, which: Field) -> gpui::Div {
        let accent = self.accent();
        let (title, current, input, prefix) = match which {
            Field::Border => (
                "Focused border",
                &self.config.border.color,
                &self.border_text,
                "border",
            ),
            _ => (
                "Accent colour",
                &self.config.bar.accent,
                &self.accent_text,
                "accent",
            ),
        };
        let current = loom_config::normalize_hex_rgb(current).unwrap_or_default();
        let invalid = color::validate(&input.text).is_err();
        let swatches = div().flex().flex_wrap().gap(px(8.0)).children(
            color::SWATCHES
                .into_iter()
                .enumerate()
                .map(|(index, (_, hex, _))| {
                    swatch(
                        (SharedString::from(prefix), index),
                        hex,
                        current == hex,
                        accent,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            match which {
                                Field::Border => this.edit(ConfigEdit::BorderColor(hex.to_owned())),
                                _ => this.set_accent(hex),
                            }
                            cx.notify();
                        },
                    ))
                }),
        );
        let custom = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(muted("Custom"))
            .child(
                field(
                    SharedString::from(format!("{prefix}-hex")),
                    input,
                    "#F43888",
                    self.field == Some(which),
                    invalid,
                    accent,
                )
                .w(px(150.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_field(Some(which));
                    cx.notify();
                })),
            )
            .child(
                muted(
                    color::swatch_name(&current).map_or("Custom colour".to_owned(), str::to_owned),
                )
                .text_size(px(12.0)),
            );
        Self::group(
            title,
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(swatches)
                .child(custom),
        )
    }

    fn stepper(
        &self,
        cx: &Context<Self>,
        id: &'static str,
        value: String,
        change: impl Fn(&mut Self, i32) + Clone + 'static,
    ) -> gpui::Div {
        let accent = self.accent();
        let minus = change.clone();
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                button((id, 0usize), "−", ButtonKind::Outline, accent, true).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        minus(this, -1);
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .min_w(px(70.0))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
            .child(
                button((id, 1usize), "+", ButtonKind::Outline, accent, true).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        change(this, 1);
                        cx.notify();
                    },
                )),
            )
    }

    fn action_row(
        &self,
        id: &'static str,
        title: &str,
        detail: &str,
        label: &str,
    ) -> Stateful<gpui::Div> {
        let accent = self.accent();
        let row = div()
            .id((id, 99usize))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .min_h(px(60.0))
            .py(px(6.0))
            .border_b_1()
            .border_color(kit::white(0.08))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().child(title.to_owned()))
                    .child(muted(detail.to_owned()).text_size(px(12.0))),
            );
        row.child(button(
            id,
            label.to_owned(),
            ButtonKind::Outline,
            accent,
            true,
        ))
    }

    fn page(&self, section: Section, cx: &Context<Self>) -> AnyElement {
        let accent = self.accent();
        match section {
            Section::General => {
                let path = self
                    .config_path
                    .as_ref()
                    .map_or("No config file in use.".to_owned(), |path| {
                        path.display().to_string()
                    });
                div()
                    .flex()
                    .flex_col()
                    .child(
                        self.action_row(
                            "tour",
                            "Welcome tour",
                            "Walk through the workflow, accent colour and shortcuts again.",
                            "Replay",
                        )
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, _| this.run(Command::Welcome)),
                        ),
                    )
                    .child(
                        self.action_row(
                            "reload",
                            "Reload configuration",
                            "Read config.toml again. Changes made here already reload.",
                            "Reload",
                        )
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, _| this.run(Command::Reload)),
                        ),
                    )
                    .child(
                        self.action_row("open", "Config file", &path, "Open config file")
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.open_config(cx)),
                            ),
                    )
                    .into_any_element()
            }
            Section::Appearance => div()
                .flex()
                .flex_col()
                .gap(px(22.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(self.colors(cx, Field::Accent))
                        .child(self.colors(cx, Field::Border)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(self.toggle(
                            cx,
                            "border",
                            "Focused window border",
                            "Outline the window you are working in.",
                            self.config.border.enabled,
                            ConfigEdit::BorderEnabled,
                        ))
                        .child(self.toggle(
                            cx,
                            "dim",
                            "Dim inactive windows",
                            "Darken the desktop around the focused window.",
                            self.config.dim.enabled,
                            ConfigEdit::DimEnabled,
                        ))
                        .child(self.toggle(
                            cx,
                            "motion",
                            "Animations",
                            "Smooth scrolling and layout changes.",
                            self.config.animations.enabled,
                            ConfigEdit::AnimationsEnabled,
                        ))
                        .child(self.number(
                            cx,
                            "border-width",
                            "Border width",
                            format!("{} px", self.config.border.width),
                            |this, d| {
                                this.edit(ConfigEdit::BorderWidth(
                                    (this.config.border.width + d).clamp(1, 8),
                                ));
                            },
                        ))
                        .child(self.number(
                            cx,
                            "dim-strength",
                            "Dim strength",
                            format!("{:.0}%", self.config.dim.strength * 100.0),
                            |this, d| {
                                let percent = ((this.config.dim.strength * 100.0).round() as i32
                                    + d * 5)
                                    .clamp(0, 100);
                                this.edit(ConfigEdit::DimStrength(percent as f32 / 100.0));
                            },
                        ))
                        .child(self.number(
                            cx,
                            "motion-speed",
                            "Animation speed",
                            format!("{:.2}×", self.config.animations.speed),
                            |this, d| {
                                let quarter = ((this.config.animations.speed * 4.0).round() as i32
                                    + d)
                                    .clamp(2, 8);
                                this.edit(ConfigEdit::AnimationSpeed(quarter as f32 / 4.0));
                            },
                        )),
                )
                .into_any_element(),
            Section::Shortcuts => self.shortcuts(cx).into_any_element(),
            Section::Layout => {
                let current = self.config.layout.default_layout;
                let layouts = div().flex().gap(px(8.0)).children(
                    [
                        (
                            LayoutKind::Niri,
                            "Scrolling columns",
                            "Slide between windows.",
                        ),
                        (LayoutKind::Dwindle, "Dwindle", "Split space into tiles."),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (layout, title, note))| {
                        choice(("layout", index), title, note, current == layout, accent)
                            .flex_1()
                            .child(kit::layout_thumb(
                                layout,
                                current == layout,
                                accent,
                                super::motion::timing(&self.config.animations, 420),
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.edit(ConfigEdit::LayoutDefault(layout));
                                cx.notify();
                            }))
                    }),
                );
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(Self::group("Default layout", layouts))
                    .child(self.number(
                        cx,
                        "inner-gap",
                        "Inner gap",
                        format!("{} px", self.config.layout.gap),
                        |this, direction| {
                            this.edit(ConfigEdit::LayoutGap(step_gap(
                                this.config.layout.gap,
                                direction,
                            )));
                        },
                    ))
                    .child(self.number(
                        cx,
                        "outer-gap",
                        "Outer gap",
                        format!("{} px", self.config.layout.perimeter_gap()),
                        |this, direction| {
                            this.edit(ConfigEdit::LayoutOuterGap(step_gap(
                                this.config.layout.perimeter_gap(),
                                direction,
                            )));
                        },
                    ))
                    .into_any_element()
            }
            Section::Bar => self.bar_page(cx).into_any_element(),
            Section::Input => self.input_page(cx).into_any_element(),
            Section::Taskbar => {
                let current = self.config.taskbar.style;
                let styles = div().flex().gap(px(8.0)).children(
                    [
                        (TaskbarStyle::Normal, "Normal", "Windows default."),
                        (TaskbarStyle::Clear, "Clear", "Fully transparent."),
                        (TaskbarStyle::Blur, "Blur", "Frosted glass."),
                        (TaskbarStyle::Acrylic, "Acrylic", "Tinted frosted glass."),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (style, title, note))| {
                        choice(("taskbar", index), title, note, current == style, accent)
                            .flex_1()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.edit(ConfigEdit::TaskbarStyle(style));
                                cx.notify();
                            }))
                    }),
                );
                let tint = div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        field(
                            "tint",
                            &self.tint_text,
                            "#00000000",
                            self.field == Some(Field::TaskbarColor),
                            taskbar_tint(&self.tint_text.text).is_err(),
                            accent,
                        )
                        .w(px(170.0))
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.set_field(Some(Field::TaskbarColor));
                                cx.notify();
                            },
                        )),
                    )
                    .child(muted("RGBA · used by clear and acrylic").text_size(px(12.0)));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(Self::group("Style", styles))
                    .child(Self::group("Tint", tint))
                    .child(self.toggle(
                        cx,
                        "taskbar-hide",
                        "Auto-hide the taskbar",
                        "loomwm has its own bar; the previous setting returns on exit.",
                        self.config.taskbar.hide,
                        ConfigEdit::TaskbarHide,
                    ))
                    .into_any_element()
            }
            Section::Rules => {
                let rules = &self.config.rules;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(if rules.is_empty() {
                        muted("No rules yet. Add [[rules]] tables to config.toml.")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .children(rules.iter().map(|rule| {
                                let (matches, effects) = rule_summary(rule);
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(14.0))
                                    .min_h(px(48.0))
                                    .border_b_1()
                                    .border_color(kit::white(0.08))
                                    .child(div().min_w_0().truncate().child(matches))
                                    .child(muted(effects).text_size(px(12.5)))
                            }))
                            .into_any_element()
                    })
                    .child(
                        div().flex().child(
                            button(
                                "open-rules",
                                "Open config file",
                                ButtonKind::Outline,
                                accent,
                                true,
                            )
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.open_config(cx)),
                            ),
                        ),
                    )
                    .into_any_element()
            }
            Section::Insights => self.insights_page(cx),
            Section::WhatsNew => release_cards(
                &self.releases,
                self.version,
                accent,
                super::motion::timing(&self.config.animations, 420),
                "changelog",
            )
            .into_any_element(),
            Section::About => div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.0))
                        .child(kit::logo(64.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(20.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("loomwm"),
                                )
                                .child(muted(format!("Version {}", self.version))),
                        ),
                )
                .child(muted("Scrolling tiling for Windows. MIT or Apache-2.0."))
                .child(muted("github.com/rubenitx/loomwm"))
                .child(
                    div().flex().child(
                        button(
                            "about-tour",
                            "Replay the welcome tour",
                            ButtonKind::Outline,
                            accent,
                            true,
                        )
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, _| this.run(Command::Welcome)),
                        ),
                    ),
                )
                .into_any_element(),
        }
    }

    fn insights_page(&self, cx: &Context<Self>) -> AnyElement {
        let accent = self.accent();
        let Some(insights) = &self.insights else {
            return muted("Activity statistics are not available in this session.")
                .into_any_element();
        };
        let duration = super::motion::timing(&self.config.animations, 520);
        let key = self.range as usize;
        let empty = Summary::default();
        let summary = self
            .summary
            .as_ref()
            .map_or(&empty, |(_, _, summary)| summary);
        let enabled = self.config.insights.enabled;
        let ranges = div()
            .flex()
            .gap(px(8.0))
            .children(Range::ALL.into_iter().map(|range| {
                button(
                    ("range", range as usize),
                    range.label(),
                    if range == self.range {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Outline
                    },
                    accent,
                    true,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.range = range;
                    this.confirm_clear = false;
                    cx.notify();
                }))
            }));
        let headline = stats::headline(summary);
        let cards = div().flex().gap(px(12.0)).children(
            headline
                .into_iter()
                .enumerate()
                .map(|(index, (label, value))| {
                    charts::stat_card(
                        &label,
                        value,
                        (index == 0).then_some(accent),
                        duration,
                        index,
                    )
                })
                .chain([charts::stat_card(
                    "Busiest hour",
                    stats::busiest(summary),
                    None,
                    duration,
                    3,
                )]),
        );
        let apps = stats::time_rows(&summary.apps, 6, stats::app_label);
        let workspaces =
            stats::time_rows(&summary.workspaces, 6, |name| format!("Workspace {name}"));
        let commands = stats::count_rows(&summary.commands, 6);
        let line = stats::sparkline(&summary.switches_by_hour);
        let hour = insights.now().hour();
        let mut page = div().flex().flex_col().gap(px(14.0)).child(ranges);
        if !enabled {
            page = page.child(
                div()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(kit::text_color(kit::WARNING))
                    .child("Insights are off: nothing new is being recorded. Turn it on below."),
            );
        }
        page = page.child(cards);
        if self.range == Range::Week {
            page = page.child(charts::card(
                "Focused time per day",
                charts::day_columns(&stats::day_bars(&summary.days), accent, duration, key),
            ));
        }
        page = page
            .child(charts::card(
                "Top apps",
                charts::ranked_bars(&apps, accent, duration, "apps", key, "No focused time yet."),
            ))
            .child(charts::card(
                "Time per workspace",
                charts::ranked_bars(
                    &workspaces,
                    accent,
                    duration,
                    "workspaces",
                    key,
                    "No focused time yet.",
                ),
            ))
            .child(charts::card(
                "Window switches per hour",
                charts::hour_sparkline(&line, hour, accent, duration, key),
            ))
            .child(charts::card(
                "Most used commands",
                charts::ranked_bars(
                    &commands,
                    accent,
                    duration,
                    "commands",
                    key,
                    "No commands yet.",
                ),
            ));
        page.child(self.toggle(
            cx,
            "insights-on",
            "Collect activity statistics",
            "Only app names, counts and durations, kept on this computer for 30 days. Never window titles or keystrokes.",
            enabled,
            ConfigEdit::InsightsEnabled,
        ))
        .child(
            self.action_row(
                "export",
                "Export report",
                "Writes a Markdown report to Documents\\loomwm and opens it.",
                "Export report",
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.export_report(cx))),
        )
        .child(
            self.action_row(
                "clear",
                "Clear data",
                "Deletes every recorded day from this computer.",
                if self.confirm_clear { "Click again to clear" } else { "Clear data" },
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_insights(cx))),
        )
        .into_any_element()
    }

    fn open_config(&mut self, cx: &mut Context<Self>) {
        let outcome = match &self.config_path {
            Some(path) => open_file(path),
            None => Err("No config file is in use.".to_owned()),
        };
        if let Err(error) = outcome {
            self.toast = Some(Toast::error(error));
        }
        cx.notify();
    }

    fn input_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let input = &self.config.input;
        let remaps = remap_rows(&self.config);
        let rows = remaps.into_iter().enumerate().map(|(index, (from, to))| {
            let clear = ConfigEdit::ClearRemap(from.clone());
            div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(44.0))
                .border_b_1()
                .border_color(kit::white(0.08))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(kit::keycap(from))
                        .child(muted("→"))
                        .child(kit::keycap(to)),
                )
                .child(
                    button(("unmap", index), "Remove", ButtonKind::Ghost, accent, true).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.edit(clear.clone());
                            cx.notify();
                        }),
                    ),
                )
        });
        let add = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                field(
                    "remap-from",
                    &self.remap_from,
                    "capslock",
                    self.field == Some(Field::RemapFrom),
                    false,
                    accent,
                )
                .w(px(150.0))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.set_field(Some(Field::RemapFrom));
                    cx.notify();
                })),
            )
            .child(muted("→"))
            .child(
                field(
                    "remap-to",
                    &self.remap_to,
                    "ctrl",
                    self.field == Some(Field::RemapTo),
                    false,
                    accent,
                )
                .w(px(150.0))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.set_field(Some(Field::RemapTo));
                    cx.notify();
                })),
            )
            .child(
                button("remap-add", "Add remap", ButtonKind::Outline, accent, true).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        match remap_edit(&this.remap_from.text, &this.remap_to.text) {
                            Ok(edit) => {
                                this.edit(edit);
                                this.remap_from = TextInput::default();
                                this.remap_to = TextInput::default();
                                this.field = None;
                            }
                            Err(message) => this.reject(message),
                        }
                        cx.notify();
                    }),
                ),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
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
                            let ms = step_double_tap(this.config.input.double_tap_ms, direction);
                            this.edit(ConfigEdit::DoubleTapMs(ms));
                        },
                    ))
                    .child(
                        muted("Bind \"double-ctrl\" and friends in [keybindings].")
                            .text_size(px(12.0)),
                    ),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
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
                    )),
            )
            .child(Self::group(
                "Key remaps",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(div().flex().flex_col().children(rows))
                    .child(add)
                    .child(
                        muted("Elevated apps do not see remaps unless loomwm runs elevated too.")
                            .text_size(px(12.0)),
                    ),
            ))
    }

    fn shortcuts(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let rows = shortcut_rows(&self.config.keybindings);
        let shown = filter_shortcuts(&rows, &self.search.text);
        let search = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                field(
                    "search",
                    &self.search,
                    "Search actions or keys",
                    self.field == Some(Field::Search),
                    false,
                    accent,
                )
                .flex_1()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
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
        let list = if shown.is_empty() {
            div()
                .py(px(24.0))
                .child(heading(
                    format!("No matches for “{}”", self.search.text.trim()),
                    18.0,
                ))
                .child(muted("Search an action or key, or clear the search."))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .children(
                    shown
                        .into_iter()
                        .map(|index| self.shortcut_row(cx, index, &rows[index])),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(search)
            .child(list)
    }

    fn shortcut_row(&self, cx: &Context<Self>, index: usize, row: &ShortcutRow) -> gpui::Div {
        let accent = self.accent();
        let hotkey = row.hotkey;
        let listening = self.recording == Some(hotkey);
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .py(px(9.0))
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
                            .child(div().child(row.title.clone()))
                            .child(muted(row.group).text_size(px(12.0))),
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
                        .when(!listening, |el| el.child(chord(&row.caps)))
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.set_field(None);
                                this.set_recording(
                                    (this.recording != Some(hotkey)).then_some(hotkey),
                                );
                                cx.notify();
                            },
                        )),
                    ),
            )
            .when(listening, |el| {
                el.child(muted("Press new keys together. Esc cancels.").text_size(px(12.5)))
            })
            .when_some(
                self.record_error.clone().filter(|_| listening),
                |el, error| {
                    el.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(kit::text_color(kit::WARNING))
                            .child(error),
                    )
                },
            )
    }

    fn rail(&self, cx: &Context<Self>) -> gpui::Div {
        let accent = self.accent();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(210.0))
            .gap(px(4.0))
            .p(px(14.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(kit::white(0.08))
            .bg(kit::hsla(kit::GLASS).opacity(0.8))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(10.0))
                    .child("Settings"),
            )
            .children(
                Section::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, section)| {
                        let current = section == self.section;
                        div()
                            .id(("section", index))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .h(px(40.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .border_l_2()
                            .border_color(if current {
                                accent.color
                            } else {
                                kit::white(0.0)
                            })
                            .when(current, |el| el.bg(kit::white(0.06)))
                            .when(current, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .hover(|style| style.bg(kit::white(0.05)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.goto(section);
                                cx.notify();
                            }))
                            .child(
                                svg()
                                    .path(section_icon_path(section))
                                    .size(px(18.0))
                                    .flex_none()
                                    .text_color(if current {
                                        accent.color
                                    } else {
                                        kit::text_color(kit::MUTED)
                                    }),
                            )
                            .child(section.label())
                    }),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visibility = self.motion.sample(window, cx);
        if self.section == Section::Insights {
            self.refresh_insights();
        }
        let compact = f32::from(window.viewport_size().width) < 1000.0;
        let accent = self.accent();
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
                    .child("Settings"),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                button("close", "Close", ButtonKind::Ghost, accent, true)
                    .child(kit::keycap("Esc"))
                    .on_click(cx.listener(|this, _, window, _| this.motion.close(window))),
            );
        if visibility == 0.0 {
            self.page_motion = None;
            self.replay = None;
        }
        let slide = self.page_motion.and_then(|(old, flight)| {
            let progress = flight.progress();
            if progress < 1.0 {
                window.request_animation_frame();
                Some((old, crate::ui::motion::ease(progress)))
            } else {
                None
            }
        });
        if slide.is_none() {
            self.page_motion = None;
        }
        let page_contents = |section: Section| {
            let (title, lead) = section.heading();
            div()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .mb(px(22.0))
                        .child(eyebrow(section.label(), accent))
                        .child(heading(title, 34.0))
                        .child(muted(lead)),
                )
                .child(self.page(section, cx))
        };
        let progress = slide.map_or(1.0, |(_, progress)| progress);
        let main = div()
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .children(slide.map(|(old, _)| {
                div()
                    .id("outgoing-page")
                    .absolute()
                    .inset_0()
                    .left(px(-8.0 * progress))
                    .overflow_hidden()
                    .opacity(1.0 - progress)
                    .child(page_contents(old))
            }))
            .child(
                div()
                    .id("page")
                    .size_full()
                    .relative()
                    .left(px(8.0 * (1.0 - progress)))
                    .opacity(progress)
                    .overflow_y_scroll()
                    .pr(px(6.0))
                    .child(page_contents(self.section)),
            );
        let splash = self
            .replay
            .map(super::motion::Flight::progress)
            .filter(|p| *p < 1.0);
        if splash.is_some() && self.config.animations.enabled {
            window.request_animation_frame();
        } else {
            self.replay = None;
        }
        let preview = self.preview(splash.filter(|_| self.replay.is_some()), cx);
        let panel = div().flex().flex_1().min_w_0().min_h_0().gap(px(16.0));
        let panel = if compact {
            panel.flex_col().child(preview).child(main)
        } else {
            panel.child(main).child(preview.w(px(365.0)).self_start())
        };
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(16.0))
            .p(px(18.0))
            .child(self.rail(cx))
            .child(panel);
        let content = div()
            .size_full()
            .id("settings")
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

pub(super) struct SettingsHost {
    handle: Option<WindowHandle<SettingsView>>,
    generation: usize,
    requests: WindowRequest,
    sink: Rc<EditSink>,
    actions: Sender<BarAction>,
    config_path: Option<PathBuf>,
    insights: Option<Insights>,
    /// A page to open on, set by whoever asks for the window (the "What's new" panel).
    landing: Rc<Cell<Option<Section>>>,
    /// Set while a shortcut is being recorded, so the daemon releases its hotkeys.
    pub capture: Rc<Cell<bool>>,
}

impl SettingsHost {
    pub fn new(
        actions: Sender<BarAction>,
        sink: Rc<EditSink>,
        config_path: Option<PathBuf>,
        insights: Option<Insights>,
        landing: Rc<Cell<Option<Section>>>,
    ) -> Self {
        Self {
            handle: None,
            generation: 0,
            requests: WindowRequest::default(),
            sink,
            actions,
            config_path,
            insights,
            landing,
            capture: Rc::default(),
        }
    }

    pub fn deliver(&mut self, cx: &mut AsyncApp, generation: usize, outcome: EditOutcome) {
        if self.generation == generation
            && let Some(handle) = self.handle
            && handle
                .update(cx, |view, _, cx| view.on_outcome(outcome, cx))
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
        self.requests.pending(model.settings_requests)
    }

    pub async fn sync(
        &mut self,
        cx: &mut AsyncApp,
        model: &Rc<BarModel>,
        activate: ActivateWindow,
    ) {
        let requested = self
            .requests
            .take(model.settings_requests, interactive_desktop);
        if let Some(handle) = self.handle {
            let landing = requested.then(|| self.landing.take()).flatten();
            let alive = handle.update(cx, |view, _, cx| {
                if let Some(section) = landing {
                    view.goto(section);
                    cx.notify();
                }
                if view.set_published(&model.config) | view.set_monitors(model) {
                    cx.notify();
                }
                view.tick(cx);
            });
            if alive.is_ok() {
                if requested {
                    raise(handle, cx, "Settings", activate, false);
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
        let launch = Launch {
            insights: self.insights.clone(),
            start: self.landing.take(),
            capture: Rc::clone(&self.capture),
        };
        let (config, sink, actions, path) = (
            Arc::clone(&model.config),
            Rc::clone(&self.sink),
            self.actions.clone(),
            self.config_path.clone(),
        );
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let preview_model = Rc::clone(model);
        let result = cx
            .update(move |cx: &mut App| {
                let dimensions = fit_to_display(cx, display, WIDTH, HEIGHT);
                cx.open_window(
                    window_options(display, dimensions, cx),
                    move |window, cx| {
                        cx.new(|cx| {
                            let mut view =
                                SettingsView::new(config, sink, actions, path, launch, window, cx);
                            view.generation = generation;
                            view.set_monitors(&preview_model);
                            view
                        })
                    },
                )
            })
            .await;
        match result {
            Ok(handle) => {
                raise(handle, cx, "Settings", activate, true);
                self.handle = Some(handle);
            }
            Err(error) => eprintln!("loom-bar: cannot open settings: {error}"),
        }
    }
}
