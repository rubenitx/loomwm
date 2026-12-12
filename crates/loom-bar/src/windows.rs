mod icons;
mod native;

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
    rc::Rc,
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::Duration,
};

use gpui::{
    AnyElement, App, AsyncApp, Context, Div, Hsla, QuitMode, Rems, Window,
    WindowBackgroundAppearance, WindowHandle, WindowKind, WindowOptions, div, img, prelude::*, px,
    rems, rgb,
};
use loom_core::{MonitorId, Rect};
use windows::Win32::{Foundation::HWND, System::SystemInformation::GetLocalTime};

use crate::{
    BarAction, BarConfig, BarModel,
    presentation::{Chip, Icon, chips, clock, focused_app, rgb24},
};
use icons::Icons;
use native::{PerMonitorDpi, bar_rect, nonactivating_window, place};

fn dp(value: f32) -> Rems {
    rems(value / 16.0)
}

struct Bar {
    monitor: MonitorId,
    hwnd: Option<HWND>,
    rect: Option<Rect>,
    config: BarConfig,
    model: Rc<BarModel>,
    clock: Rc<str>,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
}

impl Bar {
    fn island(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(dp(4.0))
            .px(dp(6.0))
            .h_full()
            .rounded(dp(10.0))
            .border_1()
            .border_color(Hsla::from(rgb(0xffffff)).opacity(0.08))
            .bg(Hsla::from(rgb(0x0f1117)).opacity(self.config.background_opacity.clamp(0.0, 1.0)))
    }

    fn image(&self, icon: &Icon<'_>) -> AnyElement {
        let image = icon
            .meta
            .and_then(|meta| self.icons.borrow_mut().get(&meta.process_path));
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

    fn workspace_chip(&self, chip: Chip<'_>, accent: Hsla) -> impl IntoElement {
        let action = BarAction::SwitchWorkspace(chip.name.to_owned());
        let actions = self.actions.clone();
        let label = chip.label;
        div()
            .id(gpui::SharedString::from(chip.name.to_owned()))
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(3.0))
            .h_full()
            .min_w(dp(22.0))
            .justify_center()
            .px(dp(4.0))
            .rounded(dp(7.0))
            .border_1()
            .border_color(if chip.focused {
                accent
            } else {
                accent.opacity(0.0)
            })
            .when(chip.empty && !chip.focused, |el| {
                el.text_color(rgb(0x8e9aaf))
            })
            .when(chip.focused, |el| el.bg(accent.opacity(0.10)))
            .cursor_pointer()
            .hover(|style| style.bg(Hsla::from(rgb(0xffffff)).opacity(0.10)))
            .on_click(move |_, _, _| {
                let _ = actions.send(action.clone());
            })
            .when(!label.is_empty(), |el| el.child(label.to_owned()))
            .children(chip.icons.iter().map(|icon| {
                let action = BarAction::FocusWindow(icon.id);
                let actions = self.actions.clone();
                div()
                    .id(("window", icon.id.0 as usize))
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .size(dp(22.0))
                    .justify_center()
                    .rounded(dp(4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(Hsla::from(rgb(0xffffff)).opacity(0.13)))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = actions.send(action.clone());
                    })
                    .child(self.image(icon))
                    .when(icon.focused, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom(dp(0.0))
                                .w(dp(10.0))
                                .h(dp(2.0))
                                .rounded_full()
                                .bg(accent),
                        )
                    })
            }))
    }

    fn update(
        &mut self,
        model: Rc<BarModel>,
        clock: Rc<str>,
        rect: Rect,
        cx: &mut Context<Self>,
    ) -> Option<HWND> {
        if !Rc::ptr_eq(&self.model, &model) || self.clock != clock {
            self.model = model;
            self.clock = clock;
            cx.notify();
        }
        // Moving the native window re-enters GPUI's resize handlers, which need
        // the app borrow this call holds: the caller places it afterwards.
        self.hwnd.filter(|_| self.rect != Some(rect))
    }
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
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
            .text_color(rgb(0xe5eaf4))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(focused.map(|app| {
                        self.island().min_w_0().child(self.image(&app)).child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(app.meta.map_or("", |meta| &meta.title).to_owned()),
                        )
                    })),
            )
            .when(!chips.is_empty(), |el| {
                el.child(
                    self.island()
                        .id("workspaces")
                        .min_w_0()
                        .max_w(gpui::relative(0.75))
                        .py(dp(1.0))
                        .overflow_x_scroll()
                        .children(
                            chips
                                .into_iter()
                                .map(|chip| self.workspace_chip(chip, accent)),
                        ),
                )
            })
            .child(div().flex().flex_1().min_w_0().justify_end().h_full().when(
                self.config.show_clock,
                |el| {
                    el.child(
                        self.island()
                            .min_w_0()
                            .child(div().truncate().child(self.clock.as_ref().to_owned())),
                    )
                },
            ))
    }
}

async fn sync_monitors(
    cx: &mut AsyncApp,
    bars: &mut HashMap<MonitorId, WindowHandle<Bar>>,
    model: &Rc<BarModel>,
    time: &Rc<str>,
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
        let rect = bar_rect(monitor, config.height);
        let bar = match bars.entry(monitor.id) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let (id, model, clock, actions, icons) = (
                    monitor.id,
                    model.clone(),
                    time.clone(),
                    actions.clone(),
                    icons.clone(),
                );
                let task = cx.update(|cx| {
                    cx.open_window(
                        WindowOptions {
                            titlebar: None,
                            focus: false,
                            show: false,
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
                            }
                            cx.new(|_| Bar {
                                monitor: id,
                                hwnd,
                                rect: None,
                                config,
                                model,
                                clock,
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
            bar.update(model.clone(), time.clone(), rect, cx)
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

fn local_time() -> Rc<str> {
    let time = unsafe { GetLocalTime() };
    clock(
        time.wHour,
        time.wMinute,
        time.wDayOfWeek,
        time.wMonth,
        time.wDay,
    )
    .into()
}

pub(super) fn run(config: BarConfig, updates: Receiver<BarModel>, actions: Sender<BarAction>) {
    let _dpi = PerMonitorDpi::enter();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let timer = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let mut bars = HashMap::new();
                let mut model = None;
                let mut time: Rc<str> = "".into();
                let icons = Rc::new(RefCell::new(Icons::default()));
                loop {
                    let mut changed = false;
                    // Bound each drain so continuous updates cannot starve the UI.
                    for _ in 0..128 {
                        match updates.try_recv() {
                            Ok(update) => {
                                model = Some(Rc::new(update));
                                changed = true;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                cx.update(|cx| cx.quit());
                                return;
                            }
                        }
                    }
                    if config.show_clock {
                        let now = local_time();
                        if now != time {
                            time = now;
                            changed = true;
                        }
                    }
                    if changed && let Some(model) = &model {
                        sync_monitors(cx, &mut bars, model, &time, config, &actions, &icons).await;
                    }
                    timer.timer(Duration::from_millis(50)).await;
                }
            })
            .detach();
        });
}
