pub(crate) mod appbar;
mod charts;
mod clock;
mod edit;
mod farewell;
mod icons;
mod kit;
mod motion;
mod native;
mod overview;
mod palette;
mod settings;
mod settings_preview;
mod stats;
mod switcher;
mod thumbnails;
mod welcome;
mod whatsnew;
mod workspace_motion;

use std::{
    cell::{Cell, RefCell},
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
use loom_config::{BarModule, BarZone};
use loom_core::{Command, MonitorId, bar::top_bar_rect};
use windows::Win32::Foundation::HWND;
use workspace_motion::WorkspaceMotion;

use crate::{
    BarAction, BarConfig, BarModel, UiOptions,
    presentation::{Chip, Icon, chips, focused_app, rgb24},
    stats::{Battery, format_percent},
    updates::{Disconnected, Latest, replace_changed},
};
use clock::local_time;
use edit::{EditSink, Target};
use icons::Icons;
use motion::{QuitFlight, UiMotion};
use native::{PerMonitorDpi, logical_window_bounds, monitor_dpi, nonactivating_window};
use stats::{Sampler, Stats};
use windows::Win32::{Graphics::Gdi::HMONITOR, UI::WindowsAndMessaging::IsWindow};

fn dp(value: f32) -> Rems {
    rems(value / 16.0)
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Readouts {
    clock: Rc<str>,
    date: Rc<str>,
    stats: Stats,
}

struct Bar {
    monitor: MonitorId,
    hwnd: Option<HWND>,
    config: BarConfig,
    model: Rc<BarModel>,
    readouts: Readouts,
    workspace_motion: WorkspaceMotion,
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
            .min_w_0()
            .rounded(dp(self.config.style.radius as f32))
            .border_1()
            .border_color(Hsla::from(rgb(0xffffff)).opacity(0.08))
            .bg(Hsla::from(rgb(0x0f1117)).opacity(self.config.background_opacity.clamp(0.0, 1.0)))
    }

    fn image(&self, icon: &Icon<'_>, scale: f32, cx: &mut App) -> AnyElement {
        let size = dp(self.config.style.icon_size as f32 * scale);
        let image = icon
            .meta
            .and_then(|meta| self.icons.borrow_mut().get(&meta.process_path, cx));
        if let Some(image) = image {
            img(image).size(size).flex_none().into_any_element()
        } else {
            div()
                .flex()
                .size(size)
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
        transition: Option<(Option<&Chip<'_>>, f32)>,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let action = BarAction::SwitchWorkspace(chip.name.to_owned());
        let actions = self.actions.clone();
        let name_text = chip.name_text;
        let slot_width = (self.config.style.icon_size as f32 + 6.0).max(24.0);
        let current_icons = &chip.icons;
        div()
            .id(gpui::SharedString::from(chip.name.to_owned()))
            .relative()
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
            .border_color(accent.opacity(0.0))
            .when(chip.empty && !chip.focused, |el| {
                el.text_color(rgb(0x8996ad))
            })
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
            .when(
                (!name_text.is_empty() || chip.label.is_some()) && !chip.icons.is_empty(),
                |el| {
                    el.child(
                        div()
                            .flex_none()
                            .w(px(1.0))
                            .h(dp(12.0))
                            .bg(Hsla::from(rgb(0xffffff)).opacity(0.12)),
                    )
                },
            )
            .children(chip.icons.iter().map(|icon| {
                let action = BarAction::FocusWindow(icon.id);
                let actions = self.actions.clone();
                let visibility = transition.map_or(1.0, |(old, progress)| {
                    if old.is_some_and(|entry| entry.icons.iter().any(|entry| entry.id == icon.id))
                    {
                        1.0
                    } else {
                        progress
                    }
                });
                div()
                    .id(("window", icon.id.0 as usize))
                    .opacity(visibility)
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(dp(slot_width))
                    .h_full()
                    .justify_center()
                    .rounded(dp(4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(Hsla::from(rgb(0xffffff)).opacity(0.13)))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = actions.send(action.clone());
                    })
                    .child(self.image(icon, 0.8 + visibility * 0.2, cx))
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
            .children(
                transition
                    .into_iter()
                    .flat_map(|(old, progress)| {
                        old.into_iter()
                            .flat_map(|old| &old.icons)
                            .filter_map(move |icon| {
                                (!current_icons.iter().any(|current| current.id == icon.id))
                                    .then_some((icon, 1.0 - progress))
                            })
                    })
                    .map(|(icon, visibility)| {
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .w(dp(slot_width * visibility))
                            .h_full()
                            .opacity(visibility)
                            .child(self.image(icon, 0.8 + visibility * 0.2, cx))
                    }),
            )
            .when(chip.focused, |el| {
                let painted = Rc::clone(&self.workspace_motion.painted);
                let from = self.workspace_motion.highlight();
                el.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let bounds = from.map_or(bounds, |(from, progress)| {
                                workspace_motion::interpolate(from, bounds, progress)
                            });
                            painted.set(Some(bounds));
                            window.paint_quad(gpui::quad(
                                bounds,
                                px(4.0),
                                accent.opacity(0.10),
                                px(1.0),
                                accent,
                                gpui::BorderStyle::default(),
                            ));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }

    fn module(&self, module: BarModule, accent: Hsla, cx: &mut App) -> Option<AnyElement> {
        use BarModule::*;
        let stats = self.readouts.stats;
        let muted = Hsla::from(rgb(0x8996ad));
        let label = |text| div().flex_none().text_color(muted).child(text);
        Some(match module {
            FocusedTitle => {
                let app = focused_app(&self.model, self.monitor)?;
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(dp(6.0))
                    .child(self.image(&app, 1.0, cx))
                    .child(
                        div()
                            .truncate()
                            .child(app.meta.map_or("", |meta| &meta.title).to_owned()),
                    )
                    .into_any_element()
            }
            Workspaces => {
                let visible = chips(&self.model, self.monitor, &self.config);
                if visible.is_empty() {
                    return None;
                }
                let previous = self
                    .workspace_motion
                    .icons()
                    .map(|(model, progress)| (chips(model, self.monitor, &self.config), progress));
                div()
                    .id("workspaces")
                    .flex()
                    .min_w_0()
                    .h_full()
                    .gap(dp(2.0))
                    .py(dp(1.0))
                    .overflow_x_scroll()
                    .children(visible.into_iter().map(|chip| {
                        let transition = previous.as_ref().map(|(before, progress)| {
                            (before.iter().find(|old| old.name == chip.name), *progress)
                        });
                        self.workspace_chip(chip, accent, transition, cx)
                    }))
                    .into_any_element()
            }
            Cpu => stat_readout(label("CPU"), stats.cpu).into_any_element(),
            Ram => stat_readout(label("RAM"), stats.ram).into_any_element(),
            Battery => {
                let battery = stats.battery?;
                stat_readout(
                    battery_glyph(battery, if battery.charging { accent } else { muted }),
                    Some(battery.percent),
                )
                .into_any_element()
            }
            Clock => div()
                .flex_none()
                .child(self.readouts.clock.to_string())
                .into_any_element(),
            Date => div()
                .flex_none()
                .child(self.readouts.date.to_string())
                .into_any_element(),
        })
    }

    fn update(
        &mut self,
        model: Rc<BarModel>,
        readouts: &Readouts,
        config: &BarConfig,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !Rc::ptr_eq(&self.model, &model) || self.readouts != *readouts || self.config != *config
        {
            if self.config.style.blur != config.style.blur {
                window.set_background_appearance(bar_background(config.style.blur));
            }
            if !Rc::ptr_eq(&self.model, &model) {
                self.workspace_motion
                    .update(self.monitor, &self.model, &model, config);
            }
            self.model = model;
            self.readouts = readouts.clone();
            if self.config != *config {
                self.config = config.clone();
            }
            cx.notify();
        }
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
        self.workspace_motion.advance(window);
        // Keep compact heights from clipping the icons and text.
        let height = self.config.height.max(1) as f32;
        window.set_rem_size(px((16.0 * height / 32.0).min(16.0)));
        let [r, g, b] = rgb24(self.config.accent);
        let accent = Hsla::from(rgb(u32::from_be_bytes([0, r, g, b])));
        let actions = self.actions.clone();
        let logo = div()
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
            .child(kit::logo((16.0 * height / 32.0).min(16.0)))
            .into_any_element();
        let modules = self.config.modules();
        let mut logo = Some(logo);
        let motion = cx.global::<UiMotion>();
        let farewell = motion.quit.map(|quit| quit.frame(window));
        let (visibility, y) = if let Some(frame) = &farewell {
            (frame.bar_opacity, -0.36 * height * frame.retract)
        } else if let Some(launch) = motion.launch {
            let progress = launch.progress();
            if progress < 1.0 {
                window.request_animation_frame();
            }
            let visibility = crate::ui::motion::ease((progress - 0.63) / 0.37);
            (visibility, -6.0 * (1.0 - visibility))
        } else {
            (1.0, 0.0)
        };
        let zones = BarZone::ALL.map(|zone| {
            let content: Vec<_> = (if zone == BarZone::Left {
                logo.take()
            } else {
                None
            })
            .into_iter()
            .chain(
                modules
                    .zone(zone)
                    .iter()
                    .filter_map(|&module| self.module(module, accent, cx)),
            )
            .collect();
            let wrapper = div().flex().min_w_0().h_full();
            let wrapper = match zone {
                BarZone::Left => wrapper.flex_1(),
                BarZone::Center => wrapper.max_w(gpui::relative(0.70)),
                BarZone::Right => wrapper.flex_1().justify_end(),
            };
            wrapper
                .when_some(
                    farewell.as_ref().filter(|frame| frame.retract > 0.0),
                    |el, frame| {
                        let pull = height * frame.retract * 1.8;
                        let (x, y) = match zone {
                            BarZone::Left => (pull, 0.0),
                            BarZone::Center => (0.0, -pull * 0.14),
                            BarZone::Right => (-pull, 0.0),
                        };
                        el.relative().left(px(x)).top(px(y))
                    },
                )
                .when(!content.is_empty(), |el| {
                    el.child(self.island().overflow_hidden().children(content))
                })
        });
        let bar = div()
            .size_full()
            .flex()
            .items_center()
            .gap(dp(8.0))
            .px(dp(8.0))
            .py(dp(2.0))
            .font_family("Segoe UI")
            .text_size(dp(self.config.style.font_size as f32))
            .line_height(dp(self.config.style.font_size as f32 + 4.0))
            .text_color(rgb(0xe5eaf4))
            .relative()
            .top(px(y))
            .opacity(visibility)
            .children(zones);
        div().size_full().relative().child(bar).children(
            farewell
                .as_ref()
                .filter(|frame| frame.card_opacity > 0.0 || frame.threads > 0.0)
                .map(|frame| farewell::card(frame, height, accent)),
        )
    }
}

fn bar_background(blur: bool) -> WindowBackgroundAppearance {
    if blur {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Transparent
    }
}

struct HostedBar {
    native: appbar::AppBar,
    view: WindowHandle<Bar>,
}

impl HostedBar {
    fn close(self, cx: &mut AsyncApp) {
        drop(self.native);
        let _ = self.view.update(cx, |_, window, _| window.remove_window());
    }
}

struct Bars {
    windows: HashMap<MonitorId, HostedBar>,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
    wake: Arc<Latest<()>>,
}

impl Bars {
    fn close(&mut self, cx: &mut AsyncApp) {
        for (monitor, bar) in self.windows.drain() {
            bar.close(cx);
            let _ = self.actions.send(BarAction::AppBarPosition(monitor, None));
        }
    }

    fn update_readouts(&self, cx: &mut AsyncApp, readouts: &Readouts) {
        for hosted in self.windows.values() {
            let _ = hosted.view.update(cx, |bar, _, cx| {
                if bar.readouts != *readouts {
                    bar.readouts = readouts.clone();
                    cx.notify();
                }
            });
        }
    }

    async fn sync(
        &mut self,
        cx: &mut AsyncApp,
        model: &Rc<BarModel>,
        readouts: &Readouts,
        config: &BarConfig,
    ) {
        let stale: Vec<_> = self
            .windows
            .iter()
            .filter_map(|(&id, bar)| {
                (bar.native.destroyed()
                    || !model
                        .snapshot
                        .monitors
                        .iter()
                        .enumerate()
                        .any(|(index, monitor)| {
                            monitor.id == id
                                && monitor.bounds.w > 0
                                && config.style.monitor_enabled(index)
                        }))
                .then_some(id)
            })
            .collect();
        for id in stale {
            if let Some(bar) = self.windows.remove(&id) {
                bar.close(cx);
                let _ = self.actions.send(BarAction::AppBarPosition(id, None));
            }
        }
        for (index, monitor) in model.snapshot.monitors.iter().enumerate() {
            if monitor.bounds.w <= 0 || !config.style.monitor_enabled(index) {
                continue;
            }
            let id = monitor.id;
            let native_monitor = HMONITOR(id.0 as usize as _);
            let desired = top_bar_rect(monitor.bounds, config.height, monitor_dpi(native_monitor));
            let bar = match self.windows.entry(id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    log::debug!("appbar opening bar on {id:?}: desired={desired:?}");
                    let bounds = logical_window_bounds(native_monitor, desired);
                    let (model, readouts, actions, icons) = (
                        model.clone(),
                        readouts.clone(),
                        self.actions.clone(),
                        self.icons.clone(),
                    );
                    let config = config.clone();
                    let task = cx.update(|cx| {
                        cx.open_window(
                            WindowOptions {
                                display_id: Some(gpui::DisplayId::new(id.0)),
                                window_bounds: Some(bounds),
                                titlebar: None,
                                focus: false,
                                show: false,
                                kind: WindowKind::PopUp,
                                window_background: bar_background(config.style.blur),
                                is_movable: false,
                                is_resizable: false,
                                is_minimizable: false,
                                ..Default::default()
                            },
                            move |window, cx| {
                                let hwnd = nonactivating_window(window, id.0);
                                cx.new(|_| Bar {
                                    monitor: id,
                                    hwnd,
                                    config,
                                    model,
                                    readouts,
                                    workspace_motion: WorkspaceMotion::default(),
                                    actions,
                                    icons,
                                })
                            },
                        )
                    });
                    let view = match task.await {
                        Ok(view) => view,
                        Err(err) => {
                            log::warn!("cannot open monitor {id:?}: {err}");
                            continue;
                        }
                    };
                    let hwnd = view.update(cx, |bar, _, _| bar.hwnd).ok().flatten();
                    log::debug!("appbar initialized GPUI HWND for {id:?}: {hwnd:?}");
                    let native = hwnd.and_then(|hwnd| appbar::AppBar::new(hwnd, self.wake.clone()));
                    let Some(native) = native else {
                        log::warn!("cannot initialize the bar on monitor {id:?}");
                        let _ = view.update(cx, |_, window, _| window.remove_window());
                        continue;
                    };
                    entry.insert(HostedBar { native, view })
                }
            };
            let updated = bar.view.update(cx, |bar, window, cx| {
                bar.update(model.clone(), readouts, config, window, cx)
            });
            // Native placement can synchronously re-enter GPUI.
            let result = updated
                .ok()
                .map(|()| bar.native.sync(id, monitor.bounds, desired, model));
            match result {
                Some(Ok(Some(bottom))) => {
                    let _ = self.actions.send(BarAction::AppBarPosition(id, bottom));
                }
                Some(Ok(None)) => {}
                result => {
                    if let Some(Err(err)) = result {
                        log::warn!("cannot position bar on monitor {id:?}: {err}");
                    }
                    if let Some(bar) = self.windows.remove(&id) {
                        bar.close(cx);
                        let _ = self.actions.send(BarAction::AppBarPosition(id, None));
                    }
                }
            }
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
        quit_started,
        mut on_quit,
        insights,
        state_path,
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
            log::info!("shutdown: update stream disconnect published to UI");
        }
    });
    let quitting = Arc::new(Latest::<()>::default());
    if let Some(quit_started) = quit_started {
        let wake = Arc::downgrade(&quitting);
        std::thread::spawn(move || {
            if quit_started.recv().is_ok()
                && let Some(wake) = wake.upgrade()
            {
                wake.set(Err(Disconnected));
            }
        });
    }
    let follow_config = config_path.is_some();
    let _dpi = PerMonitorDpi::enter();
    let shutdown_started = Rc::new(Cell::new(None::<Instant>));
    let ui_shutdown_started = Rc::clone(&shutdown_started);
    gpui_platform::application()
        .with_assets(crate::ui::icons::IconAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let callback_started = Rc::clone(&ui_shutdown_started);
            cx.on_app_quit(move |_| {
                let phase = Instant::now();
                if let Some(start) = callback_started.get() {
                    log::info!(
                        "shutdown: GPUI quit callback entered at +{} ms",
                        start.elapsed().as_millis()
                    );
                }
                appbar::shutdown();
                if let Some(notify) = on_quit.take() {
                    notify();
                }
                log::info!(
                    "shutdown: GPUI quit callback {} ms",
                    phase.elapsed().as_millis()
                );
                std::future::ready(())
            })
            .detach();
            cx.set_global(UiMotion::default());
            let timer = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let mut model = None;
                let mut readouts = Readouts::default();
                let mut sampler = Sampler::default();
                let mut next_clock_update = Instant::now();
                let mut next_stats_update = next_clock_update;
                let icons = Rc::new(RefCell::new(Icons::default()));
                let mut bars = Bars {
                    windows: HashMap::new(),
                    actions: actions.clone(),
                    icons: icons.clone(),
                    wake: Arc::default(),
                };
                let mut native_changed = false;
                let mut palette =
                    palette::PaletteHost::new(config.accent, actions.clone(), icons.clone());
                let mut overview =
                    overview::OverviewHost::new(config.accent, actions.clone(), icons.clone());
                let mut switcher =
                    switcher::SwitcherHost::new(config.accent, actions.clone(), icons.clone());
                let sink = Rc::new(EditSink::new(actions.clone()));
                let mut welcome =
                    welcome::WelcomeHost::new(actions.clone(), sink.clone(), open_welcome);
                let landing = Rc::new(std::cell::Cell::new(None));
                let mut settings = settings::SettingsHost::new(
                    actions.clone(),
                    sink.clone(),
                    config_path,
                    insights,
                    Rc::clone(&landing),
                );
                let mut whats_new =
                    whatsnew::WhatsNewHost::new(state_path, actions.clone(), landing);
                let mut capture_renewal = None;
                let mut overlay_visible = false;
                let mut next_model = None;
                let mut launch_pending = true;
                let mut config = config;
                let mut modules = config.modules();
                loop {
                    let bar_changed = next_model.as_ref().is_some_and(|update: &BarModel| {
                        model.as_deref().is_none_or(|current: &BarModel| {
                            current.snapshot != update.snapshot
                                || current.windows != update.windows
                                || current.config.bar != update.config.bar
                        })
                    });
                    let changed = next_model
                        .take()
                        .is_some_and(|update| replace_changed(&mut model, update));
                    if let Some(results) = &edit_results {
                        while let Ok(outcome) = results.try_recv() {
                            match sink.next_target() {
                                Some(Target::Welcome) => welcome.deliver(cx, outcome),
                                Some(Target::Settings(generation)) => {
                                    settings.deliver(cx, generation, outcome)
                                }
                                None => {}
                            }
                        }
                    }
                    if let Some(model) = &model {
                        if changed {
                            cx.update(|cx| {
                                cx.global_mut::<UiMotion>().config =
                                    model.config.animations.clone();
                            });
                            if std::mem::take(&mut launch_pending) && native::interactive_desktop()
                            {
                                motion::launch(cx, model, config.accent).await;
                            }
                        }
                        welcome.sync(cx, model, activate_window).await;
                        settings.sync(cx, model, activate_window).await;
                        let tour = welcome.is_open() || welcome.pending(model);
                        whats_new.sync(cx, model, activate_window, tour).await;
                        let capture = welcome.capture.get() || settings.capture.get();
                        let now = Instant::now();
                        if capture && capture_renewal.is_none_or(|deadline| now >= deadline) {
                            let _ = actions.send(BarAction::CaptureKeys(true));
                            capture_renewal = Some(now + Duration::from_secs(5));
                        } else if !capture && capture_renewal.take().is_some() {
                            let _ = actions.send(BarAction::CaptureKeys(false));
                        }
                        palette.sync(cx, model, changed).await;
                        overview.sync(cx, model, changed).await;
                        switcher.sync(cx, model, changed).await;
                        let visible = palette.is_open()
                            || overview.is_open()
                            || switcher.is_open()
                            || welcome.is_open()
                            || settings.is_open()
                            || whats_new.is_open();
                        if visible != overlay_visible {
                            overlay_visible = visible;
                            let _ = actions.send(BarAction::OverlayVisibility(visible));
                        }
                    }
                    let bar_enabled =
                        show_bar && model.as_ref().is_some_and(|model| model.config.bar.enabled);
                    if changed && bar_changed {
                        log::debug!(
                            "appbar model: enabled={bar_enabled} show_bar={show_bar} monitors={}",
                            model
                                .as_ref()
                                .map_or(0, |model| model.snapshot.monitors.len())
                        );
                    }
                    if follow_config
                        && let Some(model) = &model
                        && config.style != model.config.bar
                    {
                        config = BarConfig::from(&model.config.bar);
                        modules = config.modules();
                        next_clock_update = Instant::now();
                        next_stats_update = next_clock_update;
                    }
                    let has_visible_bar = bar_enabled
                        && model.as_ref().is_some_and(|model| {
                            model
                                .snapshot
                                .monitors
                                .iter()
                                .enumerate()
                                .any(|(i, m)| m.bounds.w > 0 && config.style.monitor_enabled(i))
                        });
                    let clock_visible = modules.contains(BarModule::Clock);
                    let date_visible = modules.contains(BarModule::Date);
                    let clock_needed = has_visible_bar && (clock_visible || date_visible);
                    let stats_needed = has_visible_bar
                        && [BarModule::Cpu, BarModule::Ram, BarModule::Battery]
                            .into_iter()
                            .any(|module| modules.contains(module));
                    let now = Instant::now();
                    let mut readouts_changed = false;
                    if clock_needed && now >= next_clock_update {
                        let (clock, date, delay) = local_time(&config.style, clock_visible);
                        next_clock_update = now + delay;
                        readouts_changed |= (clock_visible && clock != readouts.clock)
                            || (date_visible && date != readouts.date);
                        readouts.clock = clock;
                        readouts.date = date;
                    }
                    if stats_needed && now >= next_stats_update {
                        next_stats_update = now + Duration::from_secs(2);
                        let stats = sampler.sample(
                            modules.contains(BarModule::Cpu),
                            modules.contains(BarModule::Ram),
                            modules.contains(BarModule::Battery),
                        );
                        readouts_changed |= stats != readouts.stats;
                        readouts.stats = stats;
                    }
                    if !bar_enabled {
                        bars.close(cx);
                    } else if (bar_changed || native_changed)
                        && let Some(model) = &model
                    {
                        bars.sync(cx, model, &readouts, &config).await;
                    } else if readouts_changed {
                        bars.update_readouts(cx, &readouts);
                    }
                    native_changed = false;
                    let now = Instant::now();
                    let deadline = [
                        capture_renewal,
                        clock_needed.then_some(next_clock_update),
                        stats_needed.then_some(next_stats_update),
                        (overlay_visible || switcher.needs_tick()).then(|| {
                            now + Duration::from_millis(if switcher.needs_tick() {
                                16
                            } else {
                                100
                            })
                        }),
                        model
                            .as_ref()
                            .is_some_and(|model| {
                                welcome.pending(model)
                                    || settings.pending(model)
                                    || whats_new.pending()
                            })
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
                        if quitting.poll(cx).is_ready() {
                            return Poll::Ready(Err(Disconnected));
                        }
                        if let Poll::Ready(value) = pending.poll(cx) {
                            return Poll::Ready(value);
                        }
                        if bars.wake.poll(cx).is_ready() {
                            native_changed = true;
                            return Poll::Ready(Ok(None));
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
                let start = Instant::now();
                ui_shutdown_started.set(Some(start));
                // ABM_REMOVE talks synchronously to Explorer. Unregister during the
                // farewell without blocking GPUI from drawing or servicing shell messages.
                let appbars_removed = timer.spawn(async {
                    let phase = Instant::now();
                    appbar::shutdown();
                    log::info!(
                        "shutdown: AppBar unregister {} ms",
                        phase.elapsed().as_millis()
                    );
                });
                let exit = cx.update(|cx| {
                    let windows = cx.windows();
                    if windows.is_empty() {
                        return Duration::ZERO;
                    }
                    let quit = QuitFlight::new(start, &cx.global::<UiMotion>().config);
                    cx.global_mut::<UiMotion>().quit = Some(quit);
                    for handle in windows {
                        let _ = handle.update(cx, |_, window, _| {
                            // Do not leave an opaque or blurred native backdrop behind the fade.
                            window
                                .set_background_appearance(WindowBackgroundAppearance::Transparent);
                            window.refresh();
                        });
                    }
                    quit.flight.duration
                });
                let remaining = exit.saturating_sub(start.elapsed());
                if !remaining.is_zero() {
                    timer.timer(remaining).await;
                }
                log::info!("shutdown: UI farewell {} ms", start.elapsed().as_millis());
                appbars_removed.await;

                let phase = Instant::now();
                let handles = cx.update(|cx| {
                    cx.windows()
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, handle)| {
                            handle
                                .update(cx, |_, window, _| {
                                    native::window_handle(window, "closing", index as u64)
                                })
                                .ok()
                                .flatten()
                        })
                        .collect::<Vec<_>>()
                });
                bars.close(cx);
                cx.update(|cx| {
                    for handle in cx.windows() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                });
                log::info!(
                    "shutdown: GPUI window removal submitted in {} ms",
                    phase.elapsed().as_millis()
                );

                // GPUI drops the window from its registry immediately but revokes drag/drop
                // and destroys its HWND in a separate foreground task. Check the actual HWNDs
                // rather than treating an empty foreground task as a destruction barrier.
                // Keep the wait short: on the normal path the process terminates right after
                // and its HWNDs go with it, so a long wait only delays exit (measured 536 ms).
                let phase = Instant::now();
                let deadline = phase + Duration::from_millis(100);
                let mut handles = handles;
                loop {
                    // SAFETY: HWNDs were captured from windows on this UI thread.
                    handles.retain(|hwnd| unsafe { IsWindow(Some(*hwnd)).as_bool() });
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if handles.is_empty() || remaining.is_zero() {
                        break;
                    }
                    timer.timer(remaining.min(Duration::from_millis(10))).await;
                }
                if !handles.is_empty() {
                    log::info!("shutdown: GPUI still owns HWNDs {handles:?} at quit; they end with the process");
                }
                log::info!(
                    "shutdown: native window cleanup {} ms",
                    phase.elapsed().as_millis()
                );
                let phase = Instant::now();
                let disconnected = pending
                    .wait_for_disconnect(timer.timer(Duration::from_millis(1500)))
                    .await;
                if !disconnected {
                    log::warn!("shutdown: update stream did not close in time; quitting UI anyway");
                }
                log::info!(
                    "shutdown: update stream wait {} ms; requesting GPUI quit",
                    phase.elapsed().as_millis()
                );
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    if let Some(start) = shutdown_started.get() {
        log::info!(
            "shutdown: UI loop and teardown {} ms total",
            start.elapsed().as_millis()
        );
    }
}
