use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use gpui::{
    App, AsyncApp, Context, DisplayId, Div, FocusHandle, Hsla, KeyDownEvent, Subscription, Window,
    WindowBackgroundAppearance, WindowHandle, WindowKind, WindowOptions, canvas, div, img,
    prelude::*, px, rgb,
};
use loom_core::{MonitorId, Rect, WindowId};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::HMONITOR,
    UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_MENU},
};

use crate::{
    BarAction, BarModel,
    switcher::{KeyGate, Opening, layout, opening, placement, selection, take_steps},
};

use super::{
    icons::Icons,
    kit::{GLASS, GLASS_OPACITY, hsla},
    native::{foreground, glass_frame, logical_window_bounds, monitor_dpi, place, window_handle},
    thumbnails::Thumbnails,
};

const PREVIEW_PAD: i32 = 7;
const FOOTER: i32 = 40;
const PREVIEW_INTERVAL: Duration = Duration::from_millis(350);

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: This reads the async state of one predefined virtual key.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

struct Switcher {
    motion: super::motion::Panel,
    monitor: MonitorId,
    monitor_bounds: Rect,
    hwnd: HWND,
    origin: HWND,
    previous: Option<WindowId>,
    model: Rc<BarModel>,
    ids: Vec<WindowId>,
    selected: usize,
    accent: Hsla,
    icons: Rc<RefCell<Icons>>,
    thumbnails: Rc<RefCell<Thumbnails>>,
    next_preview: Instant,
    focus: FocusHandle,
    _activation: Subscription,
    activated: bool,
    closing: bool,
    keys: Rc<KeyGate>,
    pending: Rc<Cell<Option<WindowId>>>,
}

impl Switcher {
    fn close(&mut self, window: &mut Window, target: Option<WindowId>) {
        if !self.closing {
            self.closing = true;
            self.pending.set(target);
            self.thumbnails.borrow_mut().clear();
            self.motion.close(window);
        }
    }

    fn cancel(&mut self, window: &mut Window) {
        let restore = (!self.hwnd.is_invalid() && foreground() == self.hwnd)
            .then_some(self.previous)
            .flatten();
        self.close(window, restore);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.keys.cancel();
            self.cancel(window);
            cx.stop_propagation();
            window.prevent_default();
        }
    }

    fn tick(
        &mut self,
        model: &Rc<BarModel>,
        steps: [u64; 2],
        changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            return;
        }
        if !model
            .snapshot
            .monitors
            .iter()
            .any(|monitor| monitor.id == self.monitor && monitor.bounds == self.monitor_bounds)
        {
            self.cancel(window);
            return;
        }
        let current = foreground();
        if current == self.hwnd {
            self.activated = true;
        } else if self.activated || current != self.origin {
            self.close(window, None);
            return;
        }
        if held(VK_ESCAPE) {
            self.keys.cancel();
            self.cancel(window);
            return;
        }
        if changed {
            let selected = self.ids.get(self.selected).copied();
            // Preserve session order even if the foreground changes or a new window opens.
            self.ids.retain(|id| model.windows.contains_key(id));
            self.model = model.clone();
            if self.ids.is_empty() {
                self.cancel(window);
                return;
            }
            self.selected = self
                .ids
                .iter()
                .position(|&id| Some(id) == selected)
                .unwrap_or_else(|| self.selected.min(self.ids.len() - 1));
        }
        if let Some(selected) = selection(Some(self.selected), self.ids.len(), steps) {
            self.selected = selected;
        }
        if !held(VK_MENU) {
            self.close(window, self.ids.get(self.selected).copied());
        } else {
            let now = Instant::now();
            let refresh_preview = now >= self.next_preview;
            if refresh_preview {
                self.next_preview = now + PREVIEW_INTERVAL;
            }
            if refresh_preview || changed || steps != [0; 2] {
                cx.notify();
            }
        }
    }

    fn card(&self, id: WindowId, rect: Rect, selected: bool, cx: &mut App) -> Div {
        let meta = self.model.windows.get(&id);
        let icon = meta.and_then(|meta| self.icons.borrow_mut().get(&meta.process_path, cx));
        let workspace = self
            .model
            .snapshot
            .workspaces
            .iter()
            .find(|ws| {
                ws.columns
                    .iter()
                    .flatten()
                    .chain(&ws.floating)
                    .any(|&entry| entry == id)
            })
            .map(|ws| {
                ws.label
                    .as_ref()
                    .filter(|label| !label.is_empty())
                    .map_or_else(|| ws.name.clone(), |label| format!("{} {label}", ws.name))
            });
        div()
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.w as f32))
            .h(px(rect.h as f32))
            .rounded(px(10.0))
            .overflow_hidden()
            .border_1()
            .border_color(if selected {
                self.accent
            } else {
                Hsla::from(rgb(0xffffff)).opacity(0.13)
            })
            .bg(rgb(0x151b26))
            .when(!self.thumbnails.borrow().contains(id), |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .top(px(0.0))
                        .bottom(px(FOOTER as f32))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match icon.clone() {
                            Some(image) => img(image).size(px(32.0)).into_any_element(),
                            None => div()
                                .text_color(rgb(0xa6b1c6))
                                .child("◇")
                                .into_any_element(),
                        }),
                )
            })
            .child(
                div()
                    .absolute()
                    .left(px(PREVIEW_PAD as f32))
                    .right(px(PREVIEW_PAD as f32))
                    .bottom(px(0.0))
                    .h(px(FOOTER as f32))
                    .gap(px(7.0))
                    .flex()
                    .items_center()
                    .child(match icon {
                        Some(image) => img(image).size(px(18.0)).flex_none().into_any_element(),
                        None => div()
                            .size(px(18.0))
                            .flex_none()
                            .text_center()
                            .child("◇")
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(
                                meta.map_or_else(|| "Window".into(), |meta| meta.title.clone()),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(0xa6b1c6))
                                    .child(workspace.unwrap_or_default()),
                            ),
                    ),
            )
    }
}

impl Render for Switcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visibility = self.motion.sample(window, cx);
        let available = f32::from(window.viewport_size().width).round() as i32;
        let cards =
            layout(available, self.ids.len(), self.selected).map_or_else(Vec::new, |strip| {
                let offset = (available - strip.width) / 2;
                strip
                    .indices
                    .clone()
                    .enumerate()
                    .map(|(slot, index)| {
                        let mut rect = strip.card(slot);
                        rect.x += offset;
                        (self.ids[index], rect, self.selected == index)
                    })
                    .collect()
            });
        let previews: Vec<_> = cards
            .iter()
            .map(|&(id, rect, _)| {
                (
                    id,
                    Rect::new(
                        rect.x + PREVIEW_PAD,
                        rect.y + PREVIEW_PAD,
                        rect.w - 2 * PREVIEW_PAD,
                        rect.h - PREVIEW_PAD - FOOTER,
                    ),
                )
            })
            .collect();
        let hwnd = self.hwnd;
        let thumbnails = self.thumbnails.clone();
        let content = div()
            .id("window-switcher")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .relative()
            .font_family("Segoe UI")
            .text_size(px(13.0))
            .text_color(rgb(0xe5eaf4))
            .bg(hsla(GLASS).opacity(GLASS_OPACITY))
            .children(
                cards
                    .into_iter()
                    .map(|(id, rect, selected)| self.card(id, rect, selected, cx)),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        if visibility < 1.0 {
                            thumbnails.borrow_mut().clear();
                            return;
                        }
                        if thumbnails.borrow_mut().sync(
                            hwnd,
                            bounds,
                            window.scale_factor(),
                            &previews,
                        ) {
                            window.request_animation_frame();
                        }
                    },
                )
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size_full(),
            );
        super::motion::panel(window, visibility, content)
    }
}

pub(super) struct SwitcherHost {
    handle: Option<WindowHandle<Switcher>>,
    requests: [u64; 2],
    accent: Hsla,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
    keys: Rc<KeyGate>,
    pending: Rc<Cell<Option<WindowId>>>,
}

impl SwitcherHost {
    pub fn new(accent: u32, actions: Sender<BarAction>, icons: Rc<RefCell<Icons>>) -> Self {
        Self {
            handle: None,
            requests: [0; 2],
            accent: rgb(accent).into(),
            actions,
            icons,
            keys: Rc::default(),
            pending: Rc::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.handle.is_some()
    }

    pub fn needs_tick(&self) -> bool {
        self.is_open() || self.keys.cancelled()
    }

    pub async fn sync(&mut self, cx: &mut AsyncApp, model: &Rc<BarModel>, changed: bool) {
        let steps = take_steps(&mut self.requests, model.switcher_requests);
        let alt = held(VK_MENU);
        let suppressed = self.keys.suppress_request(alt, held(VK_ESCAPE));
        if let Some(open) = self.handle {
            if open
                .update(cx, |view, window, cx| {
                    view.tick(model, steps, changed, window, cx)
                })
                .is_ok()
            {
                return;
            }
            self.handle = None;
            // Let the overlay's HWND go away before the daemon activates the chosen window.
            if let Some(id) = self.pending.take() {
                self.focus(id);
                return;
            }
        }
        if steps == [0; 2] || suppressed {
            return;
        }
        let ids = model.recent_windows.clone();
        let previous = model.managed_foreground;
        let Some(selected) = selection(
            ids.iter().position(|&id| Some(id) == previous),
            ids.len(),
            steps,
        ) else {
            return;
        };
        if !alt {
            self.focus(ids[selected]);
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
        let monitor_id = monitor.id;
        let monitor_bounds = monitor.bounds;
        let native_monitor = HMONITOR(monitor_id.0 as usize as _);
        let Some(rect) = placement(
            monitor_bounds,
            monitor_dpi(native_monitor),
            ids.len(),
            selected,
        ) else {
            return;
        };
        let bounds = logical_window_bounds(native_monitor, rect);
        let origin = foreground();
        let (model, icons, accent, keys, pending) = (
            model.clone(),
            self.icons.clone(),
            self.accent,
            self.keys.clone(),
            self.pending.clone(),
        );
        let result = cx
            .update(move |cx: &mut App| {
                cx.open_window(
                    WindowOptions {
                        display_id: Some(DisplayId::new(monitor_id.0)),
                        window_bounds: Some(bounds),
                        titlebar: None,
                        focus: false,
                        kind: WindowKind::PopUp,
                        window_background: WindowBackgroundAppearance::Blurred,
                        is_movable: false,
                        is_resizable: false,
                        is_minimizable: false,
                        ..Default::default()
                    },
                    move |window, cx| {
                        let hwnd = window_handle(window, "window switcher", monitor_id.0)
                            .unwrap_or_default();
                        cx.new(|cx: &mut Context<Switcher>| {
                            let focus = cx.focus_handle();
                            window.focus(&focus, cx);
                            let activation =
                                cx.observe_window_activation(window, |this, window, _| {
                                    if window.is_window_active() {
                                        this.activated = true;
                                    } else if this.activated {
                                        this.close(window, None);
                                    }
                                });
                            Switcher {
                                motion: Default::default(),
                                monitor: monitor_id,
                                monitor_bounds,
                                hwnd,
                                origin,
                                previous,
                                model,
                                ids,
                                selected,
                                accent,
                                icons,
                                thumbnails: Rc::default(),
                                next_preview: Instant::now() + PREVIEW_INTERVAL,
                                focus,
                                _activation: activation,
                                activated: window.is_window_active(),
                                closing: false,
                                keys,
                                pending,
                            }
                        })
                    },
                )
            })
            .await;
        match result {
            Ok(open) => {
                let hwnd = open.update(cx, |view, _, _| view.hwnd).unwrap_or_default();
                // Move outside the GPUI borrow because SetWindowPos synchronously dispatches WM_SIZE.
                let positioned = if hwnd.is_invalid() {
                    false
                } else {
                    glass_frame(hwnd, true);
                    place(hwnd, rect)
                        .map_err(|error| {
                            eprintln!("loom-bar: cannot position window switcher: {error}");
                        })
                        .is_ok()
                };
                let _ = open.update(cx, |view, window, _| {
                    let current = foreground();
                    let alt = held(VK_MENU);
                    let escape = held(VK_ESCAPE);
                    if escape {
                        view.keys.cancel();
                    }
                    match opening(
                        positioned,
                        current == origin || current == hwnd,
                        alt,
                        escape,
                    ) {
                        Opening::Cancel => view.cancel(window),
                        Opening::Commit => view.close(window, view.ids.get(view.selected).copied()),
                        Opening::Activate if !window.is_window_active() => window.activate_window(),
                        Opening::Activate => {}
                    }
                });
                self.handle = Some(open);
            }
            Err(error) => eprintln!("loom-bar: cannot open window switcher: {error}"),
        }
    }

    fn focus(&self, id: WindowId) {
        let _ = self.actions.send(BarAction::FocusWindow(id));
    }
}
