//! Workspace bar with a channel-based API independent of the window manager thread.

use loom_config::Binding;
use loom_core::{Command, Snapshot, WindowId};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender},
    },
};

#[cfg(any(windows, test))]
mod bmp;
#[cfg(any(windows, test))]
mod overview;
#[cfg(any(windows, test))]
mod palette;
#[cfg(any(windows, test))]
mod presentation;
#[cfg(any(windows, test))]
mod stats;
#[cfg(any(windows, test))]
mod switcher;
#[cfg(windows)]
mod windows;

/// Appearance and visibility settings for the workspace bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarConfig {
    /// Height in physical pixels, matching the space reserved by the window manager.
    pub height: i32,
    pub show_labels: bool,
    pub hide_empty_workspaces: bool,
    pub background_opacity: f32,
    /// Accent as `0xRRGGBB`.
    pub accent: u32,
    /// Show system utilization and battery status in the right island.
    pub show_stats: bool,
    pub show_clock: bool,
    pub show_focused_title: bool,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            height: 32,
            show_labels: true,
            hide_empty_workspaces: false,
            background_opacity: 0.91,
            accent: 0x17fff9,
            show_stats: true,
            show_clock: true,
            show_focused_title: true,
        }
    }
}

/// A complete update from the window manager.
#[derive(Clone, Debug)]
pub struct BarModel {
    /// Current monitor, workspace and layout state.
    pub snapshot: Snapshot,
    /// Display metadata keyed by managed window.
    pub windows: HashMap<WindowId, WindowMeta>,
    /// Cumulative toggle requests; ordinary updates leave this unchanged.
    pub palette_requests: u64,
    /// Cumulative Overview toggle requests.
    pub overview_requests: u64,
    /// Cumulative next and previous switcher requests, respectively.
    pub switcher_requests: [u64; 2],
    /// Switcher candidates in most-recently-focused order.
    pub recent_windows: Vec<WindowId>,
    /// Actual OS foreground window, if the daemon manages it.
    pub managed_foreground: Option<WindowId>,
    /// Configured bindings shared across updates until a settings change.
    pub bindings: Arc<[Binding]>,
}

/// Display metadata for a window. An empty path means no executable was resolved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowMeta {
    pub title: String,
    pub process_path: PathBuf,
}

/// A request for the window manager, sent without activating the bar.
#[derive(Clone, Debug, PartialEq)]
pub enum BarAction {
    SwitchWorkspace(String),
    FocusWindow(WindowId),
    Run(Command),
    OverlayVisibility(bool),
}

/// Runs the Windows GPUI event loop on this thread until the update channel closes.
/// On other platforms this returns immediately without opening any windows.
pub fn run(config: BarConfig, updates: Receiver<BarModel>, actions: Sender<BarAction>) {
    run_with_bar_visibility(config, true, updates, actions);
}

/// Runs the palette, Overview and switcher even when the workspace bar windows are disabled.
pub fn run_with_bar_visibility(
    config: BarConfig,
    show_bar: bool,
    updates: Receiver<BarModel>,
    actions: Sender<BarAction>,
) {
    #[cfg(windows)]
    windows::run(config, show_bar, updates, actions);
    #[cfg(not(windows))]
    let _ = (config, show_bar, updates, actions);
}
