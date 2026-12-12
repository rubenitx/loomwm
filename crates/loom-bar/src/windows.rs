mod clock;
mod edit;
mod icons;
mod kit;
mod native;
mod overview;
mod palette;
mod settings;
mod stats;
mod switcher;
mod thumbnails;
mod welcome;

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
    future::{Future, poll_fn},
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, Sender},
    },
    task::Poll,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AsyncApp, Context, Div, Hsla, QuitMode, Rems, Window,
    WindowBackgroundAppearance, WindowHandle, WindowKind, WindowOptions, div, img, prelude::*, px,
    rems, rgb,
};
use loom_core::{Command, MonitorId, Rect};
use windows::Win32::Foundation::HWND;

use crate::{
    BarAction, BarConfig, BarModel, UiOptions,
    presentation::{Chip, Icon, chips, focused_app, rgb24},
    stats::{Battery, format_percent},
    updates::{Disconnected, Latest, replace_changed},
};
use clock::local_time;
use edit::{EditSink, Target};
use icons::Icons;
use native::{BarPlacement, PerMonitorDpi, nonactivating_window, place};
use stats::{Sampler, Stats};

fn dp(value: f32) -> Rems {
    rems(value / 16.0)
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Readouts {
    clock: Rc<str>,
    stats: Stats,
}

struct Bar {
    monitor: MonitorId,
    hwnd: Option<HWND>,
    rect: Option<Rect>,
    config: BarConfig,
    model: Rc<BarModel>,
    readouts: Readouts,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
}

impl Bar {
    fn island(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(dp(6.0))
            .px(dp(8.0))
            .h_full()
            .rounded(dp(10.0))
            .border_1()
            .border_color(Hsla::from(rgb(0xffffff)).opacity(0.08))
            .bg(Hsla::from(rgb(0x0f1117)).opacity(self.config.background_opacity.clamp(0.0, 1.0)))
    }

    fn image(&self, icon: &Icon<'_>, cx: &mut App) -> AnyElement {
        let image = icon
            .meta
            .and_then(|meta| self.icons.borrow_mut().get(&meta.process_path, cx));
        if let Some(image) = image {
            img(image).size(dp(18.0)).flex_none().into_any_element()
        } else {
            div()
                .flex()
                .size(dp(18.0))
                .flex_none()
                .items_center()
                .justify_center()
                .text_color(rgb(0x8e9aaf))
                .child("◇")
                .into_any_element()
        }
    }

    fn workspace_chip(
        &self,
        chip: Chip<'_>,
        accent: Hsla,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let action = BarAction::SwitchWorkspace(chip.name.to_owned());
        let actions = self.actions.clone();
        let name_text = chip.name_text;
        div()
            .id(gpui::SharedString::from(chip.name.to_owned()))
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(4.0))
            .h_full()
            .min_w(dp(24.0))
            .justify_center()
            .px(dp(4.0))
            .rounded(dp(4.0))
            .border_1()
            .border_color(if chip.focused {
                accent
            } else {
                accent.opacity(0.0)
            })
            .when(chip.empty && !chip.focused, |el| {
                el.text_color(rgb(0x8996ad))
            })
            .when(chip.focused, |el| el.bg(accent.opacity(0.10)))
            .cursor_pointer()
            .hover(|style| {
                style.bg(if chip.focused {
                    accent.opacity(0.16)
                } else {
                    Hsla::from(rgb(0xffffff)).opacity(0.10)
                })
            })
            .on_click(move |_, _, _| {
                let _ = actions.send(action.clone());
            })
            .when(!name_text.is_empty(), |el| {
                el.child(div().child(name_text.to_owned()))
            })
            .children(chip.label.map(|label| {
                let color = if chip.empty && !chip.focused {
                    0x748197
                } else {
                    0xa6b1c6
                };
                div().text_color(rgb(color)).child(label.to_owned())
            }))
            .when(!name_text.is_empty() && !chip.icons.is_empty(), |el| {
                el.child(
                    div()
                        .flex_none()
                        .w(px(1.0))
                        .h(dp(12.0))
                        .bg(Hsla::from(rgb(0xffffff)).opacity(0.12)),
                )
            })
            .children(chip.icons.iter().map(|icon| {
                let action = BarAction::FocusWindow(icon.id);
                let actions = self.actions.clone();
                div()
                    .id(("window", icon.id.0 as usize))
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .size(dp(24.0))
                    .justify_center()
                    .rounded(dp(4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(Hsla::from(rgb(0xffffff)).opacity(0.13)))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = actions.send(action.clone());
                    })
                    .child(self.image(icon, cx))
                    .when(icon.focused, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom(dp(0.0))
                                .left(dp(6.0))
                                .w(dp(12.0))
                                .h(dp(2.0))
                                .rounded_full()
                                .bg(accent),
                        )
                    })
            }))
    }

    fn stats_section(&self, accent: Hsla) -> Div {
        let stats = self.readouts.stats;
        let muted = Hsla::from(rgb(0x8996ad));
        let label = |text| div().flex_none().text_color(muted).child(text);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(8.0))
            .child(stat_readout(label("CPU"), stats.cpu))
            .child(stat_readout(label("RAM"), stats.ram))
            .children(stats.battery.map(|battery| {
                let color = if battery.charging { accent } else { muted };
                stat_readout(battery_glyph(battery, color), Some(battery.percent))
            }))
    }

    fn right_island(&self, accent: Hsla) -> Div {
        self.island()
            .min_w_0()
            .when(self.config.show_stats, |el| {
                el.child(self.stats_section(accent))
            })
            .when(self.config.show_stats && self.config.show_clock, |el| {
                el.child(
                    div()
                        .flex_none()
                        .w(px(1.0))
                        .h(dp(12.0))
                        .bg(Hsla::from(rgb(0xffffff)).opacity(0.12)),
                )
            })
            .when(self.config.show_clock, |el| {
                el.child(
                    div()
                        .truncate()
                        .child(self.readouts.clock.as_ref().to_owned()),
                )
            })
    }

    fn update(
        &mut self,
        model: Rc<BarModel>,
        readouts: &Readouts,
        rect: Rect,
        cx: &mut Context<Self>,
    ) -> Option<HWND> {
        if !Rc::ptr_eq(&self.model, &model) || self.readouts != *readouts {
            self.model = model;
            self.readouts = readouts.clone();
            cx.notify();
        }
        // Moving the native window re-enters GPUI's resize handlers, which need
        // the app borrow this call holds: the caller places it afterwards.
        self.hwnd.filter(|_| self.rect != Some(rect))
    }
}

fn battery_glyph(battery: Battery, color: Hsla) -> Div {
    let body = div()
        .flex()
        .items_center()
        .w(dp(13.0))
        .h(dp(8.0))
        .rounded(dp(2.0))
        .border_1()
        .border_color(color);
    let body = if battery.charging {
        body.justify_center()
            .font_family("Segoe UI Symbol")
            .text_color(color)
            .text_size(dp(9.0))
            .child("ϟ")
    } else {
        body.px(dp(1.0)).child(
            div()
                .w(gpui::relative(f32::from(battery.percent) / 100.0))
                .h(dp(4.0))
                .bg(color),
        )
    };
    div()
        .flex()
        .items_center()
        .child(body)
        .child(div().w(dp(2.0)).h(dp(4.0)).bg(color))
}

fn stat_readout(glyph: Div, percent: Option<u8>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(dp(4.0))
        .child(glyph)
        .child(
            div()
                .min_w(dp(31.0))
                .text_right()
                .child(format_percent(percent)),
        )
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The layout reserves a physical height. Fit the content at high DPI
        // or with compact heights instead of clipping the icons and text.
        let height = self.config.height.max(1) as f32 / window.scale_factor();
        window.set_rem_size(px((16.0 * height / 32.0).min(16.0)));
        let [r, g, b] = rgb24(self.config.accent);
        let accent = Hsla::from(rgb(u32::from_be_bytes([0, r, g, b])));
        let chips = chips(&self.model, self.monitor, self.config);
        let focused = self
            .config
            .show_focused_title
            .then(|| focused_app(&self.model, self.monitor))
            .flatten();
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(dp(8.0))
            .px(dp(8.0))
            .py(dp(2.0))
            .font_family("Segoe UI")
            .text_size(dp(12.0))
            .line_height(dp(16.0))
            .text_color(rgb(0xe5eaf4))
            .child(div().flex().flex_1().min_w_0().h_full().child({
                let actions = self.actions.clone();
                // The logo opens the settings window.
                let island = self.island().min_w_0().child(
                    div()
                        .id("logo")
                        .flex()
                        .flex_none()
                        .items_center()
                        .p(dp(2.0))
                        .rounded(dp(4.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(Hsla::from(rgb(0xffffff)).opacity(0.13)))
                        .on_click(move |_, _, _| {
                            let _ = actions.send(BarAction::Run(Command::Settings));
                        })
                        .child(kit::logo(16.0)),
                );
                match focused {
                    Some(app) => island.child(self.image(&app, cx)).child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(app.meta.map_or("", |meta| &meta.title).to_owned()),
                    ),
                    None => island,
                }
            }))
            .when(!chips.is_empty(), |el| {
                el.child(
                    self.island()
                        .id("workspaces")
                        .min_w_0()
                        .max_w(gpui::relative(0.75))
                        .gap(dp(2.0))
                        .px(dp(3.0))
                        .py(dp(1.0))
                        .overflow_x_scroll()
                        .children(
                            chips
                                .into_iter()
                                .map(|chip| self.workspace_chip(chip, accent, cx)),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .when(!self.config.show_stats, |el| el.min_w_0())
                    .justify_end()
                    .h_full()
                    .when(self.config.show_stats || self.config.show_clock, |el| {
                        el.child(self.right_island(accent))
                    }),
            )
    }
}

async fn sync_monitors(
    cx: &mut AsyncApp,
    bars: &mut HashMap<MonitorId, WindowHandle<Bar>>,
    model: &Rc<BarModel>,
    readouts: &Readouts,
    config: BarConfig,
    actions: &Sender<BarAction>,
    icons: &Rc<RefCell<Icons>>,
) {
    bars.retain(|id, bar| {
        if model
            .snapshot
            .monitors
            .iter()
            .any(|monitor| monitor.id == *id && monitor.work_area.w > 0)
        {
            true
        } else {
            let _ = bar.update(cx, |_, window, _| window.remove_window());
            false
        }
    });
    for monitor in &model.snapshot.monitors {
        if monitor.work_area.w <= 0 {
            continue;
        }
        let placement = BarPlacement::new(monitor, config.height);
        let rect = placement.rect;
        let bar = match bars.entry(monitor.id) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let (id, model, readouts, actions, icons) = (
                    monitor.id,
                    model.clone(),
                    readouts.clone(),
                    actions.clone(),
                    icons.clone(),
                );
                let task = cx.update(|cx| {
                    cx.open_window(
                        WindowOptions {
                            // Initialize GPUI's drawable on the target display, rather
                            // than showing a default primary-monitor window via Win32.
                            display_id: Some(placement.display),
                            window_bounds: Some(placement.window_bounds()),
                            titlebar: None,
                            focus: false,
                            show: true,
                            kind: WindowKind::PopUp,
                            window_background: WindowBackgroundAppearance::Transparent,
                            is_movable: false,
                            is_resizable: false,
                            is_minimizable: false,
                            ..Default::default()
                        },
                        move |window, cx| {
                            let hwnd = nonactivating_window(window, id.0);
                            if hwnd.is_none() {
                                eprintln!("loom-bar: cannot make monitor {id:?} non-activating");
                                window.remove_window();
                            }
                            cx.new(|_| Bar {
                                monitor: id,
                                hwnd,
                                rect: None,
                                config,
                                model,
                                readouts,
                                actions,
                                icons,
                            })
                        },
                    )
                });
                match task.await {
                    Ok(bar) => *entry.insert(bar),
                    Err(err) => {
                        eprintln!("loom-bar: cannot open monitor {id:?}: {err}");
                        continue;
                    }
                }
            }
        };
        let pending = bar.update(cx, |bar, _, cx| {
            bar.update(model.clone(), readouts, rect, cx)
        });
        let Ok(pending) = pending else {
            bars.remove(&monitor.id);
            continue;
        };
        let Some(hwnd) = pending else { continue };
        let placed = match place(hwnd, rect) {
            Ok(()) => true,
            Err(err) => {
                eprintln!("loom-bar: cannot position monitor {:?}: {err}", monitor.id);
                false
            }
        };
        let done = bar.update(cx, |bar, window, _| {
            if placed {
                bar.rect = Some(rect);
            } else {
                window.remove_window();
            }
        });
        if done.is_err() || !placed {
            bars.remove(&monitor.id);
        }
    }
}

pub(super) fn run(
    config: BarConfig,
    options: UiOptions,
    updates: Receiver<BarModel>,
    actions: Sender<BarAction>,
) {
    let UiOptions {
        show_bar,
        open_welcome,
        activate_window,
        config_path,
        edit_results,
        mut on_quit,
    } = options;
    let pending = Arc::new(Latest::default());
    let feed = Arc::downgrade(&pending);
    std::thread::spawn(move || {
        for update in updates {
            let Some(feed) = feed.upgrade() else { return };
            feed.set(Ok(Some(update)));
        }
        if let Some(feed) = feed.upgrade() {
            feed.set(Err(Disconnected));
        }
    });
    let _dpi = PerMonitorDpi::enter();
    gpui_platform::application()
        .with_assets(crate::ui::icons::IconAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            if on_quit.is_some() {
                cx.on_app_quit(move |_| {
                    if let Some(notify) = on_quit.take() {
                        notify();
                    }
                    std::future::ready(())
                })
                .detach();
            }
            let timer = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let mut bars = HashMap::new();
                let mut model = None;
                let mut readouts = Readouts::default();
                let mut sampler = Sampler::default();
                let mut next_clock_update = Instant::now();
                let mut next_stats_update = next_clock_update;
                let icons = Rc::new(RefCell::new(Icons::default()));
                let mut palette =
                    palette::PaletteHost::new(config.accent, actions.clone(), icons.clone());
                let mut overview =
                    overview::OverviewHost::new(config.accent, actions.clone(), icons.clone());
                let mut switcher =
                    switcher::SwitcherHost::new(config.accent, actions.clone(), icons.clone());
                let sink = Rc::new(EditSink::new(actions.clone()));
                let mut welcome =
                    welcome::WelcomeHost::new(actions.clone(), sink.clone(), open_welcome);
                let mut settings =
                    settings::SettingsHost::new(actions.clone(), sink.clone(), config_path);
                let mut capturing = false;
                let mut overlay_visible = false;
                let mut next_model = None;
                loop {
                    let mut bar_changed = next_model.as_ref().is_some_and(|update: &BarModel| {
                        model.as_deref().is_none_or(|current: &BarModel| {
                            current.snapshot != update.snapshot || current.windows != update.windows
                        })
                    });
                    let changed = next_model
                        .take()
                        .is_some_and(|update| replace_changed(&mut model, update));
                    if let Some(results) = &edit_results {
                        while let Ok(outcome) = results.try_recv() {
                            match sink.next_target() {
                                Some(Target::Welcome) => welcome.deliver(cx, outcome),
                                Some(Target::Settings) => settings.deliver(cx, outcome),
                                None => {}
                            }
                        }
                    }
                    if let Some(model) = &model {
                        welcome.sync(cx, model, activate_window).await;
                        settings.sync(cx, model, activate_window).await;
                        let capture = welcome.capture.get() || settings.capture.get();
                        if capture != capturing {
                            capturing = capture;
                            let _ = actions.send(BarAction::CaptureKeys(capture));
                        }
                        palette.sync(cx, model, changed).await;
                        overview.sync(cx, model, changed).await;
                        switcher.sync(cx, model, changed).await;
                        let visible = palette.is_open()
                            || overview.is_open()
                            || switcher.is_open()
                            || welcome.is_open()
                            || settings.is_open();
                        if visible != overlay_visible {
                            overlay_visible = visible;
                            let _ = actions.send(BarAction::OverlayVisibility(visible));
                        }
                    }
                    let now = Instant::now();
                    if show_bar && config.show_clock && now >= next_clock_update {
                        let (clock, delay) = local_time();
                        next_clock_update = now + delay;
                        bar_changed |= clock != readouts.clock;
                        readouts.clock = clock;
                    }
                    if show_bar && config.show_stats && now >= next_stats_update {
                        next_stats_update = now + Duration::from_secs(2);
                        let stats = sampler.sample();
                        bar_changed |= stats != readouts.stats;
                        readouts.stats = stats;
                    }
                    if show_bar
                        && bar_changed
                        && let Some(model) = &model
                    {
                        sync_monitors(cx, &mut bars, model, &readouts, config, &actions, &icons)
                            .await;
                    }
                    let now = Instant::now();
                    let deadline = [
                        (show_bar && config.show_clock).then_some(next_clock_update),
                        (show_bar && config.show_stats).then_some(next_stats_update),
                        (overlay_visible || switcher.needs_tick()).then(|| {
                            now + Duration::from_millis(if switcher.needs_tick() {
                                16
                            } else {
                                100
                            })
                        }),
                        model
                            .as_ref()
                            .is_some_and(|model| welcome.pending(model) || settings.pending(model))
                            .then(|| now + Duration::from_secs(1)),
                    ]
                    .into_iter()
                    .flatten()
                    .min();
                    let mut tick = std::pin::pin!(
                        deadline
                            .map(|deadline| timer.timer(deadline.saturating_duration_since(now)))
                    );
                    let update = poll_fn(|cx| {
                        if let Poll::Ready(value) = pending.poll(cx) {
                            return Poll::Ready(value);
                        }
                        if tick
                            .as_mut()
                            .as_pin_mut()
                            .is_some_and(|tick| tick.poll(cx).is_ready())
                        {
                            return Poll::Ready(Ok(None));
                        }
                        Poll::Pending
                    })
                    .await;
                    match update {
                        Ok(update) => next_model = update,
                        Err(_) => break,
                    }
                }
                cx.update(|cx| {
                    for handle in cx.windows() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                });
                // Keep pumping native messages so GPUI's deferred HWND destruction runs
                // on the owning thread before ending its message loop.
                timer.timer(Duration::from_millis(40)).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
