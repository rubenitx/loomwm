use std::{cell::RefCell, ops::Range, rc::Rc, sync::mpsc::Sender, time::Instant};

use gpui::{
    App, AsyncApp, Bounds, BoxShadow, Context, DisplayId, ElementInputHandler, EntityInputHandler,
    FocusHandle, Hsla, KeyDownEvent, Pixels, Point, Subscription, UTF16Selection, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div,
    img, point, prelude::*, px, rgb, size,
};
use loom_core::Command;

use crate::{
    BarAction, BarModel,
    palette::{Row, move_selection, ranked, rows},
};

use super::icons::Icons;

const VISIBLE_ROWS: usize = 9;
const ROW_HEIGHT: f32 = 34.0;
const SHADOW_MARGIN: f32 = 16.0;

struct Palette {
    focus: FocusHandle,
    _activation: Subscription,
    opened: Instant,
    activated: bool,
    query: String,
    marked: Option<Range<usize>>,
    selection: Range<usize>,
    rows: Vec<Row>,
    matches: Vec<usize>,
    selected: usize,
    accent: Hsla,
    icons: Rc<RefCell<Icons>>,
    actions: Sender<BarAction>,
}

impl Palette {
    fn new(
        model: &BarModel,
        accent: u32,
        icons: Rc<RefCell<Icons>>,
        actions: Sender<BarAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let activation = cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.activated = true;
            } else if this.activated {
                window.remove_window();
            }
        });
        let rows = rows(model, &model.bindings);
        let matches = ranked(&rows, "");
        Self {
            focus,
            _activation: activation,
            opened: Instant::now(),
            activated: window.is_window_active(),
            query: String::new(),
            marked: None,
            selection: 0..0,
            rows,
            matches,
            selected: 0,
            accent: rgb(accent).into(),
            icons,
            actions,
        }
    }

    fn update_rows(&mut self, model: &BarModel, cx: &mut Context<Self>) {
        let rows = rows(model, &model.bindings);
        if self.rows == rows {
            return;
        }
        let selected = self
            .matches
            .get(self.selected)
            .map(|&index| &self.rows[index].action);
        self.matches = ranked(&rows, &self.query);
        self.selected = self
            .matches
            .iter()
            .position(|&index| Some(&rows[index].action) == selected)
            .unwrap_or(0);
        self.rows = rows;
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "up" | "down" | "tab" => {
                let backward = key.key == "up" || (key.key == "tab" && key.modifiers.shift);
                self.selected = move_selection(self.selected, self.matches.len(), backward);
                cx.notify();
            }
            "enter" if self.marked.is_none() => {
                if let Some(&row) = self.matches.get(self.selected) {
                    self.choose(row, window);
                }
            }
            "escape" => window.remove_window(),
            "a" if key.modifiers.control && !key.modifiers.alt => {
                self.selection = 0..self.query.encode_utf16().count();
                window.notify_text_selection_changed(&self.focus);
                cx.notify();
            }
            "v" if key.modifiers.control && !key.modifiers.alt => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_text_in_range(None, &text, window, cx);
                }
            }
            "backspace" if self.marked.is_none() => {
                let mut range = self.selection.clone();
                if range.is_empty() {
                    let end = self.byte_range(range.clone()).end;
                    if let Some(last) = self.query[..end].chars().next_back() {
                        range.start = range.start.saturating_sub(last.len_utf16());
                    }
                }
                self.replace_text_in_range(Some(range), "", window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn choose(&self, index: usize, window: &mut Window) {
        let action = self.rows[index].action.clone();
        // A toggle from the palette itself closes it through the same handshake as the hotkey.
        if action != BarAction::Run(Command::TogglePalette) {
            window.remove_window();
        }
        let _ = self.actions.send(action);
    }

    fn byte_range(&self, range: Range<usize>) -> Range<usize> {
        let offset = |index| {
            let mut units = 0;
            self.query
                .char_indices()
                .find_map(|(byte, ch)| {
                    let at = units;
                    units += ch.len_utf16();
                    (at >= index).then_some(byte)
                })
                .unwrap_or(self.query.len())
        };
        let start = offset(range.start);
        let end = offset(range.end);
        start..end.max(start)
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let range = self.byte_range(
            range
                .or_else(|| self.marked.clone())
                .unwrap_or_else(|| self.selection.clone()),
        );
        let start = self.query[..range.start].encode_utf16().count();
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        let end = start + text.encode_utf16().count();
        self.query.replace_range(range, &text);
        self.selection = end..end;
        self.matches = ranked(&self.rows, &self.query);
        self.selected = 0;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        start..end
    }
}

impl EntityInputHandler for Palette {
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
        Some(UTF16Selection {
            range: self.selection.clone(),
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
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.replace(range, text, window, cx);
        if let Some(selection) = selection {
            self.selection = (marked.start + selection.start).min(marked.end)
                ..(marked.start + selection.end).min(marked.end);
        }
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

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let entity = cx.entity();
        let muted = rgb(0x8996ad);
        let accent = self.accent;
        let white = Hsla::from(rgb(0xffffff));
        let content_height = f32::from(window.viewport_size().height) - 64.0 - 2.0 * SHADOW_MARGIN;
        let visible = ((content_height / ROW_HEIGHT).floor() as usize).clamp(1, VISIBLE_ROWS);
        let first = self.selected.saturating_sub(visible - 1);
        let query = if self.query.is_empty() {
            "Search windows and commands…"
        } else {
            &self.query
        };
        div().size_full().p(px(SHADOW_MARGIN)).child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .p(px(8.0))
                .id("palette")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key_down))
                .font_family("Segoe UI")
                .text_size(px(14.0))
                .text_color(rgb(0xe5eaf4))
                .rounded(px(14.0))
                .border_1()
                .border_color(white.opacity(0.08))
                .bg(Hsla::from(rgb(0x0f1117)).opacity(0.94))
                .shadow(vec![BoxShadow {
                    color: Hsla::from(rgb(0)).opacity(0.48),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(15.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(42.0))
                        .mb(px(4.0))
                        .px(px(10.0))
                        .gap(px(8.0))
                        .rounded(px(8.0))
                        .bg(white.opacity(0.05))
                        .child(div().text_color(accent).child("⌕"))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(self.query.is_empty(), |el| el.text_color(muted))
                                .when(!self.selection.is_empty(), |el| el.bg(accent.opacity(0.22)))
                                .child(query.to_owned()),
                        )
                        .when(!self.query.is_empty() && self.selection.is_empty(), |el| {
                            el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(accent))
                        })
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
                .when(self.matches.is_empty(), |el| {
                    el.child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .text_color(muted)
                            .child("No matches"),
                    )
                })
                .children(
                    self.matches
                        .iter()
                        .enumerate()
                        .skip(first)
                        .take(visible)
                        .map(|(position, &index)| {
                            let row = &self.rows[index];
                            div()
                                .id(index)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .flex_none()
                                .h(px(ROW_HEIGHT))
                                .px(px(9.0))
                                .rounded(px(7.0))
                                .border_1()
                                .border_color(accent.opacity(if self.selected == position {
                                    0.65
                                } else {
                                    0.0
                                }))
                                .when(self.selected == position, |el| el.bg(accent.opacity(0.14)))
                                .hover(|style| style.bg(white.opacity(0.08)))
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(move |this, _, window, _| {
                                        this.choose(index, window)
                                    }),
                                )
                                .child(
                                    match row
                                        .icon
                                        .as_ref()
                                        .and_then(|path| self.icons.borrow_mut().get(path))
                                    {
                                        Some(image) => {
                                            img(image).size(px(18.0)).flex_none().into_any_element()
                                        }
                                        None => div()
                                            .flex_none()
                                            .w(px(18.0))
                                            .text_center()
                                            .text_color(muted)
                                            .child(if row.icon.is_some() { "◇" } else { "›" })
                                            .into_any_element(),
                                    },
                                )
                                .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                                .child(
                                    div()
                                        .max_w(gpui::relative(0.42))
                                        .truncate()
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child(row.detail.clone()),
                                )
                        }),
                ),
        )
    }
}

pub(super) struct PaletteHost {
    handle: Option<WindowHandle<Palette>>,
    requests: u64,
    accent: u32,
    actions: Sender<BarAction>,
    icons: Rc<RefCell<Icons>>,
}

impl PaletteHost {
    pub fn new(accent: u32, actions: Sender<BarAction>, icons: Rc<RefCell<Icons>>) -> Self {
        Self {
            handle: None,
            requests: 0,
            accent,
            actions,
            icons,
        }
    }

    pub fn is_open(&self) -> bool {
        self.handle.is_some()
    }

    pub async fn sync(&mut self, cx: &mut AsyncApp, model: &Rc<BarModel>, changed: bool) {
        // The UI can coalesce snapshots but must preserve the parity of all toggles.
        let toggle = model.palette_requests.wrapping_sub(self.requests) % 2 == 1;
        self.requests = model.palette_requests;
        if let Some(open) = self.handle {
            let result = open.update(cx, |palette, window, cx| {
                if toggle || (!palette.activated && palette.opened.elapsed().as_secs() >= 1) {
                    window.remove_window();
                    return true;
                }
                if changed {
                    palette.update_rows(model, cx);
                }
                false
            });
            match result {
                Ok(false) => return,
                Ok(true) => {
                    self.handle = None;
                    return;
                }
                Err(_) => self.handle = None,
            }
        }
        if !toggle {
            return;
        }
        let display = model
            .snapshot
            .monitors
            .iter()
            .find(|monitor| monitor.focused)
            .or_else(|| model.snapshot.monitors.first())
            .map(|monitor| DisplayId::new(monitor.id.0));
        let (model, accent, icons, actions) = (
            Rc::clone(model),
            self.accent,
            self.icons.clone(),
            self.actions.clone(),
        );
        let result = cx
            .update(move |cx: &mut App| {
                let dimensions = size(
                    px(560.0 + 2.0 * SHADOW_MARGIN),
                    px(64.0 + VISIBLE_ROWS as f32 * ROW_HEIGHT + 2.0 * SHADOW_MARGIN),
                );
                cx.open_window(
                    WindowOptions {
                        display_id: display,
                        window_bounds: Some(WindowBounds::centered(display, dimensions, cx)),
                        titlebar: None,
                        focus: true,
                        kind: WindowKind::PopUp,
                        window_background: WindowBackgroundAppearance::Transparent,
                        is_movable: false,
                        is_resizable: false,
                        is_minimizable: false,
                        ..Default::default()
                    },
                    move |window, cx| {
                        cx.new(|cx| Palette::new(&model, accent, icons, actions, window, cx))
                    },
                )
            })
            .await;
        match result {
            Ok(open) => {
                let _ = open.update(cx, |palette, window, _| {
                    // The window can have been shown before GPUI registered activation observers.
                    palette.activated = window.is_window_active();
                    if !palette.activated {
                        window.activate_window();
                    }
                });
                self.handle = Some(open);
            }
            Err(err) => eprintln!("loom-bar: cannot open command palette: {err}"),
        }
    }
}
