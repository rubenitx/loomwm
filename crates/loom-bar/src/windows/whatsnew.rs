//! "What's new": the release cards shared by Settings, and the panel shown once after an update.

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::mpsc::Sender, time::Duration};

use gpui::{
    Animation, AnimationExt, AsyncApp, ClickEvent, Context, DisplayId, FocusHandle, FontWeight,
    KeyDownEvent, Window, WindowHandle, div, ease_out_quint, prelude::*, px,
};
use loom_config::AnimationsConfig;
use loom_core::Command;
use loom_insights::{State, changelog::Release};

use super::{
    edit::fit_to_display,
    kit::{self, Accent, ButtonKind, button, eyebrow, heading, muted},
    motion::{Panel, timing},
    native::{ActivateWindow, interactive_desktop, raise},
    welcome::window_options,
};
use crate::{
    BarAction, BarModel,
    ui::{color, motion::stagger, settings::Section},
};

const WIDTH: f32 = 600.0;
const HEIGHT: f32 = 680.0;

/// One card per release, newest first, entering one after the other. `scope` keeps the
/// animations of different places apart.
pub(super) fn release_cards(
    releases: &[Release],
    current: &str,
    accent: Accent,
    duration: Duration,
    scope: &'static str,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .children(releases.iter().enumerate().map(|(index, release)| {
            let card = release_card(release, current, accent);
            if duration.is_zero() {
                card.into_any_element()
            } else {
                card.with_animation(
                    (scope, index),
                    Animation::new(duration + Duration::from_millis(60 * index.min(6) as u64))
                        .with_easing(ease_out_quint()),
                    move |el, t| {
                        let p = stagger(t, index);
                        el.opacity(p).mt(px(10.0 * (1.0 - p)))
                    },
                )
                .into_any_element()
            }
        }))
}

fn release_card(release: &Release, current: &str, accent: Accent) -> gpui::Div {
    let is_current = release.version == current;
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(16.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(if is_current {
            accent.color.opacity(0.55)
        } else {
            kit::white(0.08)
        })
        .bg(kit::hsla(kit::GLASS).opacity(0.62))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(19.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Version {}", release.version)),
                )
                .when(is_current, |el| {
                    el.child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(accent.color)
                            .text_color(accent.ink)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .child("CURRENT"),
                    )
                })
                .child(div().flex_1())
                .children(
                    release
                        .date
                        .clone()
                        .map(|date| muted(date).text_size(px(12.0))),
                ),
        )
        .children(
            release
                .groups
                .iter()
                .filter(|g| !g.items.is_empty())
                .map(|group| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(kit::text_color(kit::MUTED))
                                .child(group.title.to_uppercase()),
                        )
                        .children(group.items.iter().map(|item| {
                            div()
                                .flex()
                                .items_start()
                                .gap(px(9.0))
                                .child(
                                    div()
                                        .flex_none()
                                        .mt(px(7.0))
                                        .size(px(5.0))
                                        .rounded_full()
                                        .bg(accent.color),
                                )
                                .child(div().flex_1().min_w_0().child(item.clone()))
                        }))
                }),
        )
}

struct WhatsNewView {
    motion: Panel,
    focus: FocusHandle,
    releases: Vec<Release>,
    current: &'static str,
    from: String,
    accent: Accent,
    animations: AnimationsConfig,
    actions: Sender<BarAction>,
    landing: Rc<Cell<Option<Section>>>,
}

impl WhatsNewView {
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, _: &mut Context<Self>) {
        if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
            self.motion.close(window);
        }
    }
}

impl Render for WhatsNewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visibility = self.motion.sample(window, cx);
        let accent = self.accent;
        let duration = timing(&self.animations, 420);
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .px(px(22.0))
            .py(px(18.0))
            .border_b_1()
            .border_color(kit::white(0.08))
            .child(kit::logo(34.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(eyebrow("What's new", accent))
                    .child(heading(format!("loomwm {}", self.current), 24.0)),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(gpui::WindowControlArea::Drag),
            )
            .child(muted(format!("Updated from {}", self.from)).text_size(px(12.0)));
        let list = div()
            .id("whats-new-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(20.0))
            .child(release_cards(
                &self.releases,
                self.current,
                accent,
                duration,
                "popup",
            ));
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(px(10.0))
            .px(px(22.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(kit::white(0.08))
            .child(
                button(
                    "everything",
                    "See everything in Settings",
                    ButtonKind::Ghost,
                    accent,
                    true,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, _| {
                    this.landing.set(Some(Section::WhatsNew));
                    let _ = this.actions.send(BarAction::Run(Command::Settings));
                    this.motion.close(window);
                })),
            )
            .child(
                button("got-it", "Got it", ButtonKind::Primary, accent, true)
                    .child(kit::keycap("Enter"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, _| {
                        this.motion.close(window);
                    })),
            );
        let content = div()
            .size_full()
            .id("whats-new")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(kit::shell(
                accent,
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(list)
                    .child(footer),
            ));
        super::motion::panel(window, visibility, content)
    }
}

/// Opens the panel once when the version changed, and remembers that it was shown.
pub(super) struct WhatsNewHost {
    handle: Option<WindowHandle<WhatsNewView>>,
    decided: bool,
    state_path: Option<PathBuf>,
    actions: Sender<BarAction>,
    landing: Rc<Cell<Option<Section>>>,
}

impl WhatsNewHost {
    pub fn new(
        state_path: Option<PathBuf>,
        actions: Sender<BarAction>,
        landing: Rc<Cell<Option<Section>>>,
    ) -> Self {
        Self {
            handle: None,
            decided: false,
            state_path,
            actions,
            landing,
        }
    }

    pub fn is_open(&self) -> bool {
        self.handle.is_some()
    }

    /// Whether the once-per-update check is still waiting for a quiet desktop.
    pub fn pending(&self) -> bool {
        !self.decided && self.state_path.is_some()
    }

    /// `blocked` holds the panel back while the welcome tour is, or is about to be, on screen.
    pub async fn sync(
        &mut self,
        cx: &mut AsyncApp,
        model: &BarModel,
        activate: ActivateWindow,
        blocked: bool,
    ) {
        if let Some(handle) = self.handle
            && handle.update(cx, |_, _, _| ()).is_err()
        {
            self.handle = None;
        }
        if self.decided || blocked || !interactive_desktop() {
            return;
        }
        self.decided = true;
        let Some(path) = self.state_path.clone() else {
            return;
        };
        let current = env!("CARGO_PKG_VERSION");
        let stored = State::load(&path);
        let seen = loom_insights::changelog::last_seen(
            stored.last_seen_version.as_deref(),
            model.config.welcome.done,
        );
        let releases = loom_insights::changelog::builtin(current);
        let news: Vec<Release> =
            loom_insights::changelog::since(&releases, seen.as_deref(), current)
                .into_iter()
                .cloned()
                .collect();
        if stored.last_seen_version.as_deref() != Some(current)
            && let Err(error) = (State {
                last_seen_version: Some(current.to_owned()),
            })
            .save(&path)
        {
            log::warn!("could not remember the announced version: {error}");
        }
        let Some(from) = seen.filter(|_| !news.is_empty()) else {
            return;
        };
        let display = model
            .snapshot
            .monitors
            .iter()
            .find(|monitor| monitor.focused)
            .or_else(|| model.snapshot.monitors.first())
            .map(|monitor| DisplayId::new(monitor.id.0));
        let (animations, actions, landing) = (
            model.config.animations.clone(),
            self.actions.clone(),
            Rc::clone(&self.landing),
        );
        let accent = Accent::new(color::rgb(&model.config.bar.accent));
        let from = if from == "0.0.0" {
            "an earlier version".to_owned()
        } else {
            from
        };
        let result = cx
            .update(move |cx| {
                let dimensions = fit_to_display(cx, display, WIDTH, HEIGHT);
                cx.open_window(
                    window_options(display, dimensions, cx),
                    move |window, cx| {
                        let focus = cx.focus_handle();
                        window.focus(&focus, cx);
                        cx.new(|_| WhatsNewView {
                            motion: Panel::default(),
                            focus,
                            releases: news,
                            current,
                            from,
                            accent,
                            animations,
                            actions,
                            landing,
                        })
                    },
                )
            })
            .await;
        match result {
            Ok(handle) => {
                raise(handle, cx, "What's new", activate, true);
                self.handle = Some(handle);
            }
            Err(error) => log::warn!("cannot open What's new: {error}"),
        }
    }
}
