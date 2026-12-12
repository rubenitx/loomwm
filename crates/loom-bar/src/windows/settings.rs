//! The settings window (S17): every change is written to `config.toml` at once.

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc, sync::mpsc::Sender};

use gpui::{
    AnyElement, App, AsyncApp, ClickEvent, Context, DisplayId, FocusHandle, FontWeight,
    KeyDownEvent, SharedString, Stateful, Window, WindowControlArea, WindowHandle, div, prelude::*,
    px,
};
use loom_config::{BarToggle, Config, ConfigEdit, Hotkey, Modifiers, TaskbarStyle};
use loom_core::{Command, LayoutKind};

use super::{
    edit::{EditSink, Target, Toast, fit_to_display},
    kit::{
        self, Accent, ButtonKind, Mock, button, choice, chord, eyebrow, field, heading, muted,
        swatch, toggle_row,
    },
    native::{ActivateWindow, interactive_desktop, open_file, raise},
    welcome::window_options,
};
use crate::{
    BarAction, BarModel, EditOutcome,
    ui::{
        chord as chords, color,
        settings::{
            self, Section, ShortcutRow, filter_shortcuts, remap_edit, remap_rows, rule_summary,
            shortcut_rows, step_double_tap, step_gap, taskbar_tint,
        },
        text::TextInput,
        welcome::{App as MockApp, Practice},
        window_request::WindowRequest,
    },
};

const WIDTH: f32 = 1060.0;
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

pub(super) struct SettingsView {
    focus: FocusHandle,
    section: Section,
    /// The configuration as the user sees it: the daemon's copy plus edits not yet reloaded.
    config: Config,
    published: Arc<Config>,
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
}

impl SettingsView {
    fn new(
        published: Arc<Config>,
        sink: Rc<EditSink>,
        actions: Sender<BarAction>,
        config_path: Option<PathBuf>,
        capture: Rc<Cell<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut view = Self {
            focus,
            section: Section::Appearance,
            config: (*published).clone(),
            published,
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
            capture,
            version: env!("CARGO_PKG_VERSION"),
        };
        view.refresh_texts();
        view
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
            self.config = (**published).clone();
            self.refresh_texts();
        }
        changed
    }

    /// Previews the edit at once and hands it to the window manager to write.
    fn edit(&mut self, edit: ConfigEdit) {
        self.config.apply_edit(&edit);
        self.sink.send(Target::Settings, edit);
        self.refresh_texts();
    }

    fn run(&self, command: Command) {
        let _ = self.actions.send(BarAction::Run(command));
    }

    pub fn on_outcome(&mut self, outcome: EditOutcome, cx: &mut Context<Self>) {
        match outcome {
            Ok(()) => self.toast = Some(Toast::saved()),
            Err(error) => {
                // The file was not changed: show what is really saved.
                self.config = (*self.published).clone();
                self.refresh_texts();
                self.toast = Some(Toast::error(error));
            }
        }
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
            window.remove_window();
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

    fn mock(&self) -> Mock<'static> {
        const WINDOWS: [MockApp; 3] = [MockApp::Web, MockApp::Editor, MockApp::Term];
        let accent = color::rgb(&self.config.bar.accent);
        Mock {
            layout: self.config.layout.default_layout,
            accent,
            border: if self.config.border.enabled {
                color::rgb(&self.config.border.color)
            } else {
                0x3a3d52
            },
            title: self.config.bar.show_focused_title,
            stats: self.config.bar.show_stats,
            clock: self.config.bar.show_clock,
            dim: self.config.dim.enabled,
            workspace: 1,
            windows: &WINDOWS,
            focused: Practice::default().focused(),
            overlay: false,
        }
    }

    fn preview(&self, tag: &str, note: &str) -> Stateful<gpui::Div> {
        div()
            .id("preview")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(18.0))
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
                            .child("Live preview"),
                    )
                    .child(muted(tag.to_owned())),
            )
            .child(kit::mock_desktop(&self.mock()))
            .child(muted(note.to_owned()).text_size(px(12.0)))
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

    fn page(&self, cx: &Context<Self>) -> AnyElement {
        let accent = self.accent();
        match self.section {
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
                .child(self.preview("Bar and border", "Focused window"))
                .child(
                    div()
                        .flex()
                        .gap(px(40.0))
                        .child(div().flex_1().child(self.colors(cx, Field::Accent)))
                        .child(div().flex_1().child(self.colors(cx, Field::Border))),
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
                            "Strength 5%. Off by default.",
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
                            .child(kit::layout_thumb(layout, current == layout, accent))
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
                    .child(self.preview(
                        "Default layout",
                        "Workspaces can override it in config.toml",
                    ))
                    .child(Self::group("Default layout", layouts))
                    .child(Self::group(
                        "Gap between windows",
                        self.stepper(
                            cx,
                            "gap",
                            format!("{} px", self.config.layout.gap),
                            |this, direction| {
                                let gap = step_gap(this.config.layout.gap, direction);
                                this.edit(ConfigEdit::LayoutGap(gap));
                            },
                        ),
                    ))
                    .into_any_element()
            }
            Section::Bar => {
                let bar = &self.config.bar;
                let toggles = [
                    (
                        "bar-on",
                        "Show the bar",
                        "One bar on top of every monitor.",
                        bar.enabled,
                        BarToggle::Enabled,
                    ),
                    (
                        "bar-title",
                        "Focused window title",
                        "Left island: app icon and title.",
                        bar.show_focused_title,
                        BarToggle::ShowFocusedTitle,
                    ),
                    (
                        "bar-stats",
                        "System stats",
                        "CPU, RAM and battery, every 2 seconds.",
                        bar.show_stats,
                        BarToggle::ShowStats,
                    ),
                    (
                        "bar-clock",
                        "Clock and date",
                        "Follows your Windows language.",
                        bar.show_clock,
                        BarToggle::ShowClock,
                    ),
                    (
                        "bar-labels",
                        "Workspace labels",
                        "Names beside the workspace numbers.",
                        bar.show_labels,
                        BarToggle::ShowLabels,
                    ),
                    (
                        "bar-hide",
                        "Hide empty workspaces",
                        "Only show workspaces that have windows.",
                        bar.hide_empty_workspaces,
                        BarToggle::HideEmptyWorkspaces,
                    ),
                ];
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(self.preview("Top of every monitor", "Bar islands"))
                    .child(div().flex().flex_col().children(toggles.into_iter().map(
                        |(id, title, detail, on, which)| {
                            self.toggle(cx, id, title, detail, on, move |value| {
                                ConfigEdit::Bar(which, value)
                            })
                        },
                    )))
                    .into_any_element()
            }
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
                            .when(current, |el| {
                                el.bg(kit::white(0.06))
                                    .border_l_2()
                                    .border_color(accent.color)
                            })
                            .when(current, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .hover(|style| style.bg(kit::white(0.05)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_field(None);
                                this.set_recording(None);
                                this.section = section;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w(px(18.0))
                                    .font_family("Segoe UI Symbol")
                                    .text_color(if current {
                                        accent.color
                                    } else {
                                        kit::text_color(kit::MUTED)
                                    })
                                    .child(icon(section)),
                            )
                            .child(section.label())
                    }),
            )
    }
}

fn icon(section: Section) -> &'static str {
    match section {
        Section::General => "⚙",
        Section::Appearance => "◐",
        Section::Shortcuts => "⌨",
        Section::Layout => "▦",
        Section::Bar => "▬",
        Section::Input => "⇄",
        Section::Taskbar => "▁",
        Section::Rules => "≡",
        Section::About => "ⓘ",
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = self.accent();
        let (title, lead) = self.section.heading();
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
                    .on_click(|_, window, _| window.remove_window()),
            );
        let main = div()
            .id("page")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .pr(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .mb(px(22.0))
                    .child(eyebrow(self.section.label(), accent))
                    .child(heading(title, 34.0))
                    .child(muted(lead)),
            )
            .child(self.page(cx));
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(36.0))
            .p(px(28.0))
            .child(self.rail(cx))
            .child(main);
        div()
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
            ))
    }
}

pub(super) struct SettingsHost {
    handle: Option<WindowHandle<SettingsView>>,
    requests: WindowRequest,
    sink: Rc<EditSink>,
    actions: Sender<BarAction>,
    config_path: Option<PathBuf>,
    /// Set while a shortcut is being recorded, so the daemon releases its hotkeys.
    pub capture: Rc<Cell<bool>>,
}

impl SettingsHost {
    pub fn new(
        actions: Sender<BarAction>,
        sink: Rc<EditSink>,
        config_path: Option<PathBuf>,
    ) -> Self {
        Self {
            handle: None,
            requests: WindowRequest::default(),
            sink,
            actions,
            config_path,
            capture: Rc::default(),
        }
    }

    pub fn deliver(&mut self, cx: &mut AsyncApp, outcome: EditOutcome) {
        if let Some(handle) = self.handle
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
            let alive = handle.update(cx, |view, _, cx| {
                if view.set_published(&model.config) {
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
        let (config, sink, actions, path, capture) = (
            Arc::clone(&model.config),
            Rc::clone(&self.sink),
            self.actions.clone(),
            self.config_path.clone(),
            Rc::clone(&self.capture),
        );
        let result = cx
            .update(move |cx: &mut App| {
                let dimensions = fit_to_display(cx, display, WIDTH, HEIGHT);
                cx.open_window(
                    window_options(display, dimensions, cx),
                    move |window, cx| {
                        cx.new(|cx| {
                            SettingsView::new(config, sink, actions, path, capture, window, cx)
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
