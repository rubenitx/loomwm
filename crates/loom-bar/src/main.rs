//! loom-bar: the GPUI status bar (replacement for Zebar).
//!
//! Milestone 0 opens a borderless always-on-top strip at the top of the
//! primary display. Workspace and column indicators come from the window
//! manager over IPC in a later milestone.

#[cfg(windows)]
mod bar {
    use gpui::{
        App, Bounds, Context, Window, WindowBounds, WindowKind, WindowOptions, div, point,
        prelude::*, px, rgb, size,
    };
    use gpui_platform::application;

    const HEIGHT: f32 = 32.0;

    struct Bar;

    impl Render for Bar {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .size_full()
                .items_center()
                .justify_between()
                .px_3()
                .bg(rgb(0x16161e))
                .text_color(rgb(0xc0caf5))
                .text_sm()
                .child(div().child("loomwm"))
                .child(div().text_color(rgb(0x7aa2f7)).child("● ○ ○"))
        }
    }

    pub fn run() {
        application().run(|cx: &mut App| {
            let width = cx
                .primary_display()
                .map_or(px(1920.0), |display| display.bounds().size.width);
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(width, px(HEIGHT)));
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Bar),
            )
            .detach_and_log_err(cx);
        });
    }
}

#[cfg(windows)]
fn main() {
    bar::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("loom-bar only runs on Windows");
    std::process::exit(1);
}
