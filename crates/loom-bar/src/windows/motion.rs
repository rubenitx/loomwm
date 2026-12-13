use std::time::{Duration, Instant};

use gpui::{
    App, AsyncApp, Div, Global, Hsla, IntoElement, Render, Window, WindowHandle, div, prelude::*,
    px,
};
use loom_config::AnimationsConfig;
use windows::{
    Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
    core::BOOL,
};

use crate::ui::motion::{duration, ease, splash_opacity};

use super::kit;

pub(super) fn system_allows_motion() -> bool {
    let mut enabled = BOOL(0);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes exactly one BOOL.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && enabled.as_bool()
}

pub(super) fn timing(config: &AnimationsConfig, ms: u64) -> Duration {
    let enabled = config.enabled && config.duration_ms != 0;
    duration(enabled, enabled && system_allows_motion(), config.speed, ms)
}

pub(super) fn quit_timing(config: &AnimationsConfig) -> Duration {
    let enabled = config.enabled && config.duration_ms != 0;
    crate::ui::motion::quit_duration(enabled, enabled && system_allows_motion(), config.speed)
}

/// How long the exit of a panel lasts, at most, before its window is removed regardless of frames.
pub(super) const CLOSE_DEADLINE: Duration = Duration::from_millis(400);

/// Enqueue window removal after the current render callback returns.
fn remove_after_frame(window: &Window, cx: &App) {
    // GPUI looks up the window again to finish the current frame. Removing it in
    // render invalidates that lookup; enqueue removal on the UI executor instead.
    window
        .spawn(cx, async |cx| {
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
}

/// Removes the window after [`CLOSE_DEADLINE`], even when it never renders again.
/// Removing an already closed window is a no-op.
pub(super) fn remove_after_deadline<V: Render + 'static>(cx: &AsyncApp, handle: WindowHandle<V>) {
    let executor = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        executor.timer(CLOSE_DEADLINE).await;
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    })
    .detach();
}

#[derive(Clone, Copy)]
pub(super) struct Flight {
    pub start: Instant,
    pub duration: Duration,
}

impl Flight {
    pub fn progress(self) -> f32 {
        if self.duration.is_zero() {
            1.0
        } else {
            (self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32()).min(1.0)
        }
    }
}

#[derive(Default)]
pub(super) struct UiMotion {
    pub config: AnimationsConfig,
    pub quit: Option<Flight>,
    pub launch: Option<Flight>,
}

impl Global for UiMotion {}

#[derive(Default)]
pub(super) struct Panel {
    enter: Option<Flight>,
    close: Option<Flight>,
    rendered: bool,
    removal_queued: bool,
    exit: Duration,
}

impl Panel {
    pub fn close(&mut self, window: &mut Window) {
        if self.close.is_some() {
            return;
        }
        if self.exit.is_zero() {
            window.remove_window();
        } else {
            self.close = Some(Flight {
                start: Instant::now(),
                duration: self.exit,
            });
            window.refresh();
        }
    }

    pub fn sample(&mut self, window: &mut Window, cx: &App) -> f32 {
        if self.removal_queued {
            return 0.0;
        }
        let global = cx.global::<UiMotion>();
        if !self.rendered {
            let motion = timing(&global.config, 160);
            self.exit = motion;
            self.enter = Some(Flight {
                start: Instant::now(),
                duration: motion,
            });
            self.rendered = true;
        }
        if self.close.is_none() && self.enter.is_none() {
            self.exit = timing(&global.config, 160);
        }
        if let Some(close) = global.quit.or(self.close) {
            let p = close.progress();
            if p < 1.0 {
                window.request_animation_frame();
            } else if global.quit.is_none() {
                self.removal_queued = true;
                remove_after_frame(window, cx);
            }
            return 1.0 - ease(p);
        }
        if let Some(flight) = self.enter {
            let p = flight.progress();
            if p < 1.0 {
                window.request_animation_frame();
                return ease(p);
            }
            self.enter = None;
        }
        1.0
    }
}

pub(super) fn panel(window: &Window, visibility: f32, content: impl IntoElement) -> Div {
    let size = window.viewport_size();
    let inset = 0.02 * (1.0 - visibility);
    let x = f32::from(size.width) * inset;
    let y = f32::from(size.height) * inset;
    let rise = 3.0 * (1.0 - visibility);
    div()
        .size_full()
        .opacity(visibility)
        .px(px(x))
        .pt(px((y - rise).max(0.0)))
        .pb(px(y + rise))
        .child(content)
}

pub(super) fn window_panel(visibility: f32, content: impl IntoElement) -> Div {
    div()
        .size_full()
        .bg(kit::hsla(kit::GLASS))
        .child(div().size_full().opacity(visibility).child(content))
}

pub(super) fn splash(accent: Hsla, progress: f32) -> Div {
    let size = 56.0;
    div()
        .size_full()
        .rounded(px(18.0))
        .border_1()
        .border_color(accent.opacity(0.35))
        .bg(kit::hsla(kit::GLASS).opacity(0.94))
        .opacity(splash_opacity(progress))
        .font_family("Segoe UI")
        .text_color(kit::white(0.94))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(9.0))
        .child(kit::animated_logo(size, accent, progress))
        .child(kit::heading("loomwm", 22.0))
}

pub(super) async fn launch(cx: &gpui::AsyncApp, model: &crate::BarModel, accent: u32) {
    let duration = timing(&model.config.animations, 700);
    if duration.is_zero() {
        return;
    }
    let Some(monitor) = model
        .snapshot
        .monitors
        .iter()
        .find(|monitor| monitor.focused)
        .or_else(|| model.snapshot.monitors.first())
    else {
        return;
    };
    let display = Some(gpui::DisplayId::new(monitor.id.0));
    let flight = Flight {
        start: Instant::now(),
        duration,
    };
    let task = cx.update(|cx| {
        cx.open_window(
            gpui::WindowOptions {
                display_id: display,
                window_bounds: Some(gpui::WindowBounds::centered(
                    display,
                    gpui::size(px(242.0), px(142.0)),
                    cx,
                )),
                focus: false,
                kind: gpui::WindowKind::PopUp,
                titlebar: None,
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|_| Splash {
                    flight,
                    accent: kit::hsla(accent),
                })
            },
        )
    });
    if task.await.is_ok() {
        cx.update(|cx| cx.global_mut::<UiMotion>().launch = Some(flight));
    }
}

pub(super) struct Splash {
    pub flight: Flight,
    pub accent: Hsla,
}

impl gpui::Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let p = self.flight.progress();
        if p < 1.0 {
            window.request_animation_frame();
        } else {
            remove_after_frame(window, cx);
        }
        splash(self.accent, p)
    }
}
