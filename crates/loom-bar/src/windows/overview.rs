use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use gpui::{
    App, AsyncApp, Bounds, Context, DisplayId, ElementInputHandler, EntityInputHandler,
    FocusHandle, Hsla, KeyDownEvent, Pixels, Point, Subscription, UTF16Selection, Window,
    WindowBackgroundAppearance, WindowHandle, WindowKind, WindowOptions, canvas, div, img,
    prelude::*, px, rgb,
};
use loom_core::{Direction, MonitorId, Rect, WindowId};
use windows::Win32::Foundation::HWND;

use crate::{
    BarAction, BarModel,
    overview::{AfterClose, Grid, after_close, grid, spatial},
    palette::move_selection,
};

use super::{
    icons::Icons,
    kit::{GLASS, GLASS_OPACITY, hsla},
    native::{foreground, glass_frame, overlay_bounds, place, window_handle},
    thumbnails::Thumbnails,
};

const HEADER: i32 = 64;
const PREVIEW_PAD: i32 = 8;
const FOOTER: i32 = 30;

struct Overview {
    motion: super::motion::Panel,
    monitor: MonitorId,
    monitor_bounds: Rect,
    hwnd: Option<HWND>,
    focus: FocusHandle,
    _activation: Subscription,
    opened: Instant,
    last_preview_refresh: Instant,
    activated: bool,
    closing: bool,
    query: String,
    marked: Option<Range<usize>>,
    model: Rc<BarModel>,
    grid: Grid,
    selected: Option<WindowId>,
    scroll: i32,
    viewport: [i32; 2],
    reveal: bool,
    accent: Hsla,
    icons: Rc<RefCell<Icons>>,
    thumbnails: Rc<RefCell<Thumbnails>>,
    previous: Option<WindowId>,
    pending_focus: Rc<Cell<Option<WindowId>>>,
}

impl Overview {
    fn set_model(&mut self, model: Rc<BarModel>, cx: &mut Context<Self>) {
        self.model = model;
        let grid = grid(&self.model, self.monitor, self.viewport, &self.query);
        if self.grid != grid {
            self.apply_grid(grid);
        }
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.relayout();
        cx.notify();
    }

    fn relayout(&mut self) {
        self.apply_grid(grid(&self.model, self.monitor, self.viewport, &self.query));
    }

    fn apply_grid(&mut self, grid: Grid) {
        self.grid = grid;
        if !self
            .grid
            .cards
            .iter()
            .any(|&(id, _)| Some(id) == self.selected)
        {
            self.selected = self.grid.selected;
        }
        self.reveal = true;
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self
            .scroll
            .clamp(0, (self.grid.height - self.viewport[1]).max(0));
    }

    fn close(&mut self, target: Option<WindowId>, window: &mut Window) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.thumbnails.borrow_mut().clear();
        self.pending_focus.set(target);
        self.motion.close(window);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let direction = match key.key.as_str() {
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => None,
        };
        if let Some(direction) = direction {
            if let Some(next) = self
                .selected
                .and_then(|id| spatial(&self.grid.cards, id, direction))
            {
                self.selected = Some(next);
                self.reveal = true;
                cx.notify();
            }
        } else {
            match key.key.as_str() {
                "tab" => {
                    if let Some(index) = self
                        .grid
                        .cards
                        .iter()
                        .position(|&(id, _)| Some(id) == self.selected)
                    {
                        self.selected = Some(
                            self.grid.cards
                                [move_selection(index, self.grid.cards.len(), key.modifiers.shift)]
                            .0,
                        );
                        self.reveal = true;
                        cx.notify();
                    }
                }
                "enter" if self.marked.is_none() => {
                    if self.selected.is_some() {
                        self.close(self.selected, window);
                    }
                }
                "escape" => self.close(self.previous, window),
                "backspace" if self.marked.is_none() => {
                    if self.query.pop().is_some() {
                        window.notify_text_input_changed(&self.focus);
                        self.rebuild(cx);
                    }
                }
                _ => return,
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn byte_range(&self, range: Range<usize>) -> Range<usize> {
        let byte = |index| {
            let mut offset = 0;
            for (byte, ch) in self.query.char_indices() {
                if offset >= index {
                    return byte;
                }
                offset += ch.len_utf16();
            }
            self.query.len()
        };
        let start = byte(range.start);
        start..byte(range.end).max(start)
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let end = self.query.encode_utf16().count();
        let bytes = self.byte_range(range.or_else(|| self.marked.clone()).unwrap_or(end..end));
        let start = self.query[..bytes.start].encode_utf16().count();
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        self.query.replace_range(bytes, &text);
        window.notify_text_input_changed(&self.focus);
        self.rebuild(cx);
        start..start + text.encode_utf16().count()
    }

    fn card(&self, id: WindowId, rect: Rect, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let meta = self.model.windows.get(&id);
        let icon = meta.and_then(|meta| self.icons.borrow_mut().get(&meta.process_path, cx));
        let fallback = !self.thumbnails.borrow().contains(id);
        let accent = self.accent;
        let selected = Some(id) == self.selected;
        let tile = Hsla::from(rgb(0x151b26));
        div()
            .id(("overview-window", id.0 as usize))
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.w as f32))
            .h(px(rect.h as f32))
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(if selected {
                accent
            } else {
                Hsla::from(rgb(0xffffff)).opacity(0.13)
            })
            .bg(tile)
            .cursor_pointer()
            .hover(move |el| el.border_color(accent).bg(accent.opacity(0.17)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close(Some(id), window);
            }))
            .when(fallback, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(PREVIEW_PAD as f32))
                        .left(px(0.0))
                        .right(px(0.0))
                        .bottom(px(FOOTER as f32))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match icon.clone() {
                            Some(image) => img(image).size(px(34.0)).into_any_element(),
                            None => div()
                                .text_size(px(26.0))
                                .text_color(rgb(0xa6b1c6))
                                .child("◇")
                                .into_any_element(),
                        }),
                )
            })
            .child(
                div()
                    .absolute()
                    .bottom(px(0.0))
                    .left(px(PREVIEW_PAD as f32))
                    .right(px(PREVIEW_PAD as f32))
                    .h(px(FOOTER as f32))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(match icon {
                        Some(image) => img(image).size(px(19.0)).flex_none().into_any_element(),
                        None => div()
                            .size(px(19.0))
                            .flex_none()
                            .text_center()
                            .child("◇")
                            .into_any_element(),
                    })
                    .child(
                        div().flex_1().min_w_0().truncate().child(
                            meta.filter(|meta| !meta.title.is_empty())
                                .map_or("Untitled window", |meta| &meta.title)
                                .to_owned(),
                        ),
                    ),
            )
    }
}

impl EntityInputHandler for Overview {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.byte_range(range);
        let start = self.query[..bytes.start].encode_utf16().count();
        let text = &self.query[bytes];
        *adjusted = Some(start..start + text.encode_utf16().count());
        Some(text.into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.query.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone()
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text, window, cx);
        self.marked = None;
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.replace(range, text, window, cx);
        self.marked = (!marked.is_empty()).then_some(marked);
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visibility = self.motion.sample(window, cx);
        let size = window.viewport_size();
        let viewport = [
            f32::from(size.width) as i32,
            (f32::from(size.height) as i32 - HEADER).max(0),
        ];
        if self.viewport != viewport {
            self.viewport = viewport;
            self.relayout();
        }
        if self.reveal
            && let Some(&(_, rect)) = self
                .grid
                .cards
                .iter()
                .find(|&&(id, _)| Some(id) == self.selected)
        {
            self.scroll = self.scroll.max(rect.bottom() - viewport[1]).min(rect.y);
        }
        self.reveal = false;
        self.clamp_scroll();
        let clip = Rect::new(0, 0, viewport[0], viewport[1]);
        let cards: Vec<_> = self
            .grid
            .cards
            .iter()
            .filter_map(|&(id, mut rect)| {
                rect.y -= self.scroll;
                rect.intersects(&clip).then_some((id, rect))
            })
            .collect();
        let previews: Vec<_> = cards
            .iter()
            .map(|&(id, rect)| {
                (
                    id,
                    Rect::new(
                        rect.x + PREVIEW_PAD,
                        rect.y + PREVIEW_PAD,
                        rect.w - PREVIEW_PAD * 2,
                        rect.h - PREVIEW_PAD - FOOTER,
                    ),
                )
            })
            .filter(|&(_, rect)| rect.intersects(&clip))
            .collect();
        let (focus, entity) = (self.focus.clone(), cx.entity());
        let (hwnd, thumbnails) = (self.hwnd, Rc::clone(&self.thumbnails));
        let muted = rgb(0xa6b1c6);
        let content = div()
            .id("overview")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(14.0))
            .text_color(rgb(0xe5eaf4))
            .bg(hsla(GLASS).opacity(GLASS_OPACITY))
            .on_click(cx.listener(|this, _, window, _| this.close(this.previous, window)))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(px(HEADER as f32))
                    .px(px(24.0))
                    .gap(px(22.0))
                    .flex()
                    .items_center()
                    .child(div().text_size(px(20.0)).child("Overview"))
                    .child(div().flex_1().truncate().text_color(muted).child(
                        if self.query.is_empty() {
                            "Type to filter by title or app…".into()
                        } else {
                            self.query.clone()
                        },
                    ))
                    .when(!self.query.is_empty(), |header| {
                        header.child(
                            div()
                                .id("overview-clear-search")
                                .flex_none()
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .text_color(muted)
                                .cursor_pointer()
                                .hover(|el| el.bg(rgb(0x151b26)))
                                .child("Clear search")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    let end = this.query.encode_utf16().count();
                                    this.replace_text_in_range(Some(0..end), "", window, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .text_color(muted)
                            .child("↑↓←→ / Tab  Select     Enter  Focus     Esc  Close"),
                    )
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, cx| {
                                window.handle_input(
                                    &focus,
                                    ElementInputHandler::new(bounds, entity),
                                    cx,
                                );
                            },
                        )
                        .absolute()
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .id("overview-workspaces")
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                        this.scroll -=
                            f32::from(event.delta.pixel_delta(px(30.0)).y).round() as i32;
                        this.clamp_scroll();
                        cx.notify();
                    }))
                    .children(self.grid.sections.iter().filter_map(|section| {
                        let y = section.y - self.scroll;
                        (y > -29 && y < viewport[1]).then(|| {
                            div()
                                .absolute()
                                .left(px(24.0))
                                .top(px(y as f32))
                                .text_color(muted)
                                .child(section.name.clone())
                        })
                    }))
                    .children(cards.into_iter().map(|(id, rect)| self.card(id, rect, cx)))
                    .when(self.grid.no_matches, |workspace| {
                        workspace.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .child("No windows match your search"),
                        )
                    })
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                if visibility < 1.0 {
                                    thumbnails.borrow_mut().clear();
                                    return;
                                }
                                if let Some(hwnd) = hwnd
                                    && thumbnails.borrow_mut().sync(
                                        hwnd,
                                        bounds,
                                        window.scale_factor(),
                                        &previews,
                                    )
                                {
                                    window.request_animation_frame();
                                }
                            },
                        )
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .size_full(),
                    ),
            );
        super::motion::panel(window, visibility, content)
    }
}

pub(super) struct OverviewHost {
    handle: Option<WindowHandle<Overview>>,
    requests: u64,
    accent: u32,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
    pending_focus: Rc<Cell<Option<WindowId>>>,
}

impl OverviewHost {
    pub fn new(accent: u32, actions: Sender<BarAction>, icons: Rc<RefCell<Icons>>) -> Self {
        Self {
            handle: None,
            requests: 0,
            accent,
            actions,
            icons,
            pending_focus: Rc::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.handle.is_some()
    }

    pub async fn sync(&mut self, cx: &mut AsyncApp, model: &Rc<BarModel>, changed: bool) {
        let toggle = model.overview_requests.wrapping_sub(self.requests) % 2 == 1;
        if let Some(open) = self.handle {
            let result = open.update(cx, |this, window, cx| {
                if this.closing {
                    // A toggle arriving while the HWND closes belongs to the next popup.
                    return false;
                }
                let monitor_unchanged = model.snapshot.monitors.iter().any(|monitor| {
                    monitor.id == this.monitor && monitor.bounds == this.monitor_bounds
                });
                if toggle
                    || !monitor_unchanged
                    || (!this.activated && this.opened.elapsed().as_secs() >= 1)
                {
                    this.close(this.previous, window);
                } else if changed {
                    this.set_model(model.clone(), cx);
                } else if this.last_preview_refresh.elapsed() >= Duration::from_millis(500) {
                    // DWM updates the contents itself; recheck source sizes and failed registrations.
                    this.last_preview_refresh = Instant::now();
                    cx.notify();
                }
                true
            });
            if let Ok(consume) = result {
                if toggle {
                    super::motion::remove_after_deadline(cx, open);
                }
                if consume {
                    self.requests = model.overview_requests;
                }
                return;
            }
            self.handle = None;
        }
        // Avoid racing popup shutdown with activation, or focusing an old selection
        // just as a new Overview opens.
        let action = after_close(
            self.requests,
            model.overview_requests,
            self.pending_focus.take(),
        );
        self.requests = model.overview_requests;
        match action {
            AfterClose::Idle => return,
            AfterClose::Focus(id) => {
                let _ = self.actions.send(BarAction::FocusWindow(id));
                return;
            }
            AfterClose::Reopen => {}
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
        let (id, rect, bounds) = (monitor.id, monitor.bounds, overlay_bounds(monitor));
        let origin = foreground();
        let previous = WindowId(origin.0 as usize as u64);
        let previous = model.windows.contains_key(&previous).then_some(previous);
        let model = model.clone();
        let accent = rgb(self.accent).into();
        let icons = self.icons.clone();
        let pending_focus = self.pending_focus.clone();
        let query = String::new();
        let first = grid(&model, id, [0; 2], &query);
        let selected = first.selected;
        let result = cx
            .update(move |cx: &mut App| {
                cx.open_window(
                    WindowOptions {
                        display_id: Some(DisplayId::new(id.0)),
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
                        let hwnd = window_handle(window, "overview", id.0);
                        cx.new(|cx: &mut Context<Overview>| {
                            let focus = cx.focus_handle();
                            window.focus(&focus, cx);
                            let activation =
                                cx.observe_window_activation(window, |this, window, _| {
                                    if window.is_window_active() {
                                        this.activated = true;
                                    } else if this.activated {
                                        // Another app already has focus; don't take it back.
                                        this.close(None, window);
                                    }
                                });
                            Overview {
                                motion: Default::default(),
                                monitor: id,
                                monitor_bounds: rect,
                                hwnd,
                                focus,
                                _activation: activation,
                                opened: Instant::now(),
                                last_preview_refresh: Instant::now(),
                                activated: window.is_window_active(),
                                closing: false,
                                query,
                                marked: None,
                                model,
                                grid: first,
                                selected,
                                scroll: 0,
                                viewport: [0; 2],
                                reveal: true,
                                accent,
                                icons,
                                thumbnails: Rc::default(),
                                previous,
                                pending_focus,
                            }
                        })
                    },
                )
            })
            .await;
        match result {
            Ok(open) => {
                // Place outside the app borrow: SetWindowPos synchronously re-enters GPUI.
                let hwnd = open.update(cx, |view, _, _| view.hwnd).ok().flatten();
                let positioned = hwnd.is_some_and(|hwnd| {
                    glass_frame(hwnd, false);
                    place(hwnd, rect)
                        .map_err(|error| {
                            eprintln!("loom-bar: cannot position Overview: {error}");
                        })
                        .is_ok()
                });
                let _ = open.update(cx, |view, window, _| {
                    let current = foreground();
                    if !positioned || (current != origin && Some(current) != hwnd) {
                        view.close(None, window);
                    } else if !window.is_window_active() {
                        window.activate_window();
                    }
                });
                self.handle = Some(open);
            }
            Err(error) => eprintln!("loom-bar: cannot open Overview: {error}"),
        }
    }
}
