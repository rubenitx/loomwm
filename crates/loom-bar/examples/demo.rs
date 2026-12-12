#![cfg_attr(windows, windows_subsystem = "windows")]

// Run on a Windows desktop with `cargo run -p loom-bar --example demo`.

#[cfg(windows)]
fn main() {
    use std::{sync::mpsc, thread, time::Duration};

    use loom_bar::{BarAction, BarConfig, BarModel, WindowMeta};
    use loom_core::{Command, Step, WindowId, WorkspaceTarget, World};

    let config = BarConfig::default();
    let mut world = World::new(Default::default(), vec![]);
    let Some(monitor) = primary_monitor() else {
        eprintln!("loom-bar demo: no primary monitor");
        return;
    };
    world.set_monitors(vec![monitor]);
    world.set_reserved_top(config.height);

    let windows = [
        (1, "1", "File Explorer", "explorer.exe"),
        (2, "1", "Notes — Notepad", r"System32\notepad.exe"),
        (3, "3", "Command Prompt", r"System32\cmd.exe"),
        (4, "5", "System configuration", r"System32\msconfig.exe"),
        (5, "5", "Example window without an icon", ""),
    ];
    let windows_dir = std::env::var_os("WINDIR").map_or_else(
        || std::path::PathBuf::from(r"C:\Windows"),
        std::path::PathBuf::from,
    );
    let metadata = windows
        .into_iter()
        .map(|(id, workspace, title, relative_path)| {
            let id = WindowId(id);
            world.add_window(id, Some(workspace));
            let process_path = if relative_path.is_empty() {
                Default::default()
            } else {
                windows_dir.join(relative_path)
            };
            (
                id,
                WindowMeta {
                    title: title.into(),
                    process_path,
                },
            )
        })
        .collect::<std::collections::HashMap<_, _>>();

    let (updates, receiver) = mpsc::channel();
    let (actions, input) = mpsc::channel();
    let feed = thread::spawn(move || {
        let mut palette_requests = 0u64;
        let mut overview_requests = 0u64;
        let mut switcher_requests = [0u64; 2];
        let mut recent_windows = [1, 2, 3, 4, 5].map(WindowId);
        let mut cycle = [1, 2, 3, 4, 5].into_iter().cycle().map(WindowId);
        world.on_focus(cycle.next().unwrap());
        loop {
            let managed_foreground = world.focused_window();
            if let Some(index) = recent_windows
                .iter()
                .position(|&id| Some(id) == managed_foreground)
            {
                recent_windows[..=index].rotate_right(1);
            }
            let model = BarModel {
                snapshot: world.snapshot(),
                windows: metadata.clone(),
                palette_requests,
                overview_requests,
                welcome_requests: 0,
                settings_requests: 0,
                config: Default::default(),
                switcher_requests,
                recent_windows: recent_windows.to_vec(),
                managed_foreground,
                bindings: Default::default(),
            };
            if updates.send(model).is_err() {
                break;
            }
            match input.recv_timeout(Duration::from_secs(2)) {
                Ok(BarAction::FocusWindow(id)) => {
                    world.on_focus(id);
                }
                Ok(BarAction::SwitchWorkspace(name)) => {
                    world.execute(&Command::Workspace(WorkspaceTarget::Named(name)));
                }
                Ok(BarAction::Run(command)) => {
                    let effects = world.execute(&command);
                    if effects.quit {
                        break;
                    }
                    if effects.toggle_palette {
                        palette_requests = palette_requests.wrapping_add(1);
                    }
                    if effects.toggle_overview {
                        overview_requests = overview_requests.wrapping_add(1);
                    }
                    if let Some(step) = effects.window_switcher {
                        let counter = &mut switcher_requests[usize::from(step == Step::Prev)];
                        *counter = counter.wrapping_add(1);
                    }
                }
                Ok(
                    BarAction::OverlayVisibility(_)
                    | BarAction::CaptureKeys(_)
                    | BarAction::AppBarPosition(_, _)
                    | BarAction::EditConfig(_),
                ) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    world.on_focus(cycle.next().unwrap());
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    loom_bar::run(config, receiver, actions);
    let _ = feed.join();
}

#[cfg(windows)]
fn primary_monitor() -> Option<loom_core::MonitorInfo> {
    use loom_core::{MonitorId, MonitorInfo, Rect};
    use windows::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
    };

    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        monitor
    };
    let rect = |rect: RECT| Rect {
        x: rect.left,
        y: rect.top,
        w: rect.right - rect.left,
        h: rect.bottom - rect.top,
    };
    Some(MonitorInfo {
        id: MonitorId(monitor.0 as usize as u64),
        name: "Primary display".into(),
        bounds: rect(info.rcMonitor),
        work_area: rect(info.rcWork),
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("loom-bar only runs on Windows");
    std::process::exit(1);
}
