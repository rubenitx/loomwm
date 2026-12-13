use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use loom_config::{
    BarModule, BarToggle, BarZone, ClockFormat, ConfigEdit, DateFormat, WorkspaceLabel,
};

use super::{ButtonKind, SettingsView, button, muted};

impl SettingsView {
    pub(super) fn number(
        &self,
        cx: &Context<Self>,
        id: &'static str,
        title: &'static str,
        value: String,
        change: impl Fn(&mut Self, i32) + Clone + 'static,
    ) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(div().child(title))
            .child(self.stepper(cx, id, value, change))
    }

    fn option_row<T: Copy + PartialEq + 'static>(
        &self,
        cx: &Context<Self>,
        caption: &'static str,
        id: &'static str,
        current: T,
        choices: impl IntoIterator<Item = (T, &'static str)>,
        edit: impl Fn(T) -> ConfigEdit + Copy + 'static,
    ) -> Div {
        div().flex().flex_col().gap(px(6.0)).child(caption).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.0))
                .children(
                    choices
                        .into_iter()
                        .enumerate()
                        .map(|(index, (value, label))| {
                            button(
                                (id, index),
                                label,
                                if current == value {
                                    ButtonKind::Primary
                                } else {
                                    ButtonKind::Outline
                                },
                                self.accent(),
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.edit(edit(value));
                                    cx.notify();
                                },
                            ))
                        }),
                ),
        )
    }

    pub(super) fn bar_page(&self, cx: &Context<Self>) -> Div {
        let bar = &self.config.bar;
        let modules = bar.modules();
        let layout = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(BarZone::ALL.map(|zone| {
                let items = modules.zone(zone);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(muted(zone.key().to_uppercase()))
                    .when(items.is_empty(), |el| {
                        el.child(muted("No modules in this island"))
                    })
                    .children(items.iter().copied().enumerate().map(|(i, module)| {
                        self.module_row(cx, module, Some((zone, i, items.len())))
                    }))
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(muted("HIDDEN"))
                    .children(
                        BarModule::ALL
                            .iter()
                            .copied()
                            .filter(|&module| !modules.contains(module))
                            .map(|module| self.module_row(cx, module, None)),
                    ),
            );
        let monitors = self.monitors.iter().enumerate().map(|(index, name)| {
            let on = !bar.hidden_monitors.contains(&index);
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .items_center()
                .gap(px(6.0))
                .child(div().child(name.clone()))
                .child(
                    button(
                        ("display-bar", index),
                        if on { "On" } else { "Off" },
                        if on {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Outline
                        },
                        self.accent(),
                        true,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut hidden = this.config.bar.hidden_monitors.clone();
                        if on {
                            hidden.push(index);
                            hidden.sort_unstable();
                        } else {
                            hidden.retain(|&item| item != index);
                        }
                        this.monitor = index;
                        this.edit(ConfigEdit::BarHiddenMonitors(hidden));
                        cx.notify();
                    })),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(Self::group(
                "Displays",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.toggle(
                        cx,
                        "bar-on",
                        "Show the bar",
                        "Applies across all displays.",
                        bar.enabled,
                        |on| ConfigEdit::Bar(BarToggle::Enabled, on),
                    ))
                    .children(monitors),
            ))
            .child(Self::group(
                "Modules",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(muted(
                        "L / C / R moves a module. Use ↑ and ↓ to change its order.",
                    ))
                    .child(layout),
            ))
            .child(Self::group(
                "Islands",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.number(
                        cx,
                        "bar-height",
                        "Height",
                        format!("{} px", bar.height),
                        |this, d| {
                            this.edit(ConfigEdit::BarHeight(
                                (this.config.bar.height + 2 * d).clamp(16, 96),
                            ))
                        },
                    ))
                    .child(self.number(
                        cx,
                        "bar-radius",
                        "Corner radius",
                        format!("{} px", bar.radius),
                        |this, d| {
                            this.edit(ConfigEdit::BarRadius(
                                (this.config.bar.radius + d).clamp(0, 32),
                            ))
                        },
                    ))
                    .child(self.number(
                        cx,
                        "bar-opacity",
                        "Island opacity",
                        format!("{:.0}%", bar.background_opacity * 100.0),
                        |this, d| {
                            let percent = ((this.config.bar.background_opacity * 100.0).round()
                                as i32
                                + 5 * d)
                                .clamp(0, 100);
                            this.edit(ConfigEdit::BarOpacity(percent as f32 / 100.0));
                        },
                    ))
                    .child(self.toggle(
                        cx,
                        "bar-blur",
                        "Blur",
                        "Frost the desktop behind the bar.",
                        bar.blur,
                        ConfigEdit::BarBlur,
                    ))
                    .child(self.number(
                        cx,
                        "bar-font",
                        "Font size",
                        format!("{} px", bar.font_size),
                        |this, d| {
                            this.edit(ConfigEdit::BarFontSize(
                                (this.config.bar.font_size + d).clamp(8, 24),
                            ))
                        },
                    ))
                    .child(self.number(
                        cx,
                        "bar-icon",
                        "Icon size",
                        format!("{} px", bar.icon_size),
                        |this, d| {
                            this.edit(ConfigEdit::BarIconSize(
                                (this.config.bar.icon_size + d).clamp(8, 24),
                            ))
                        },
                    )),
            ))
            .child(Self::group(
                "Workspace chips",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.toggle(
                        cx,
                        "bar-labels",
                        "Show labels",
                        "Display a number, a name or both.",
                        bar.show_labels,
                        |on| ConfigEdit::Bar(BarToggle::ShowLabels, on),
                    ))
                    .child(self.option_row(
                        cx,
                        "Label style",
                        "chip-label",
                        bar.workspace_label,
                        [
                            (WorkspaceLabel::Number, "Number"),
                            (WorkspaceLabel::Name, "Name"),
                            (WorkspaceLabel::Both, "Both"),
                        ],
                        ConfigEdit::WorkspaceLabelMode,
                    ))
                    .child(self.toggle(
                        cx,
                        "bar-empty",
                        "Show empty workspaces",
                        "Keep unoccupied workspaces in the bar.",
                        !bar.hide_empty_workspaces,
                        |on| ConfigEdit::Bar(BarToggle::HideEmptyWorkspaces, !on),
                    ))
                    .child(self.toggle(
                        cx,
                        "bar-icons",
                        "Show app icons",
                        "Click an app icon to focus its window.",
                        bar.show_app_icons,
                        ConfigEdit::BarIcons,
                    ))
                    .child(
                        self.number(
                            cx,
                            "bar-max-icons",
                            "Icons per chip",
                            bar.max_icons
                                .map_or_else(|| "No limit".to_owned(), |n| n.to_string()),
                            |this, d| {
                                let limit = (this.config.bar.max_icons.unwrap_or(17) as i32 + d)
                                    .clamp(0, 17)
                                    as usize;
                                this.edit(ConfigEdit::BarMaxIcons((limit < 17).then_some(limit)));
                            },
                        ),
                    ),
            ))
            .child(Self::group(
                "Clock & date",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.option_row(
                        cx,
                        "Time format",
                        "clock-format",
                        bar.clock_format,
                        [
                            (ClockFormat::Locale, "System"),
                            (ClockFormat::Hour24, "24-hour"),
                            (ClockFormat::Hour12, "12-hour"),
                        ],
                        ConfigEdit::BarClockFormat,
                    ))
                    .child(self.toggle(
                        cx,
                        "clock-seconds",
                        "Show seconds",
                        "Ticks every second only when the clock is visible.",
                        bar.clock_seconds,
                        ConfigEdit::BarClockSeconds,
                    ))
                    .child(self.option_row(
                        cx,
                        "Date format",
                        "date-format",
                        bar.date_format,
                        [
                            (DateFormat::Short, "Short"),
                            (DateFormat::Long, "Long"),
                            (DateFormat::Iso, "ISO"),
                        ],
                        ConfigEdit::BarDateFormat,
                    )),
            ))
    }

    fn module_row(
        &self,
        cx: &Context<Self>,
        module: BarModule,
        current: Option<(BarZone, usize, usize)>,
    ) -> Div {
        let title = match module {
            BarModule::FocusedTitle => "Focused title",
            BarModule::Workspaces => "Workspaces",
            BarModule::Cpu => "CPU",
            BarModule::Ram => "RAM",
            BarModule::Battery => "Battery",
            BarModule::Clock => "Clock",
            BarModule::Date => "Date",
        };
        let button_for = |slot: usize, label: &'static str, enabled, destination| {
            button(
                (module.as_str(), slot),
                label,
                ButtonKind::Ghost,
                self.accent(),
                enabled,
            )
            .px(px(5.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                if enabled {
                    let mut modules = this.config.bar.modules();
                    modules.place(module, destination);
                    this.edit(ConfigEdit::BarModuleLayout(modules));
                    cx.notify();
                }
            }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(2.0))
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(
                div().flex().items_center().children(
                    [
                        current.map(|(zone, i, _)| {
                            button_for(0, "↑", i > 0, Some((zone, i.saturating_sub(1))))
                        }),
                        current.map(|(zone, i, len)| {
                            button_for(1, "↓", i + 1 < len, Some((zone, i + 1)))
                        }),
                        Some(button_for(
                            2,
                            "L",
                            current.is_none_or(|(z, _, _)| z != BarZone::Left),
                            Some((BarZone::Left, usize::MAX)),
                        )),
                        Some(button_for(
                            3,
                            "C",
                            current.is_none_or(|(z, _, _)| z != BarZone::Center),
                            Some((BarZone::Center, usize::MAX)),
                        )),
                        Some(button_for(
                            4,
                            "R",
                            current.is_none_or(|(z, _, _)| z != BarZone::Right),
                            Some((BarZone::Right, usize::MAX)),
                        )),
                        current.map(|_| button_for(5, "Off", true, None)),
                    ]
                    .into_iter()
                    .flatten(),
                ),
            )
    }
}
