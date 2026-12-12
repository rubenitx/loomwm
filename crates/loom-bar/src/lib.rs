//! Workspace bar with a channel-based API independent of the window manager thread.

use loom_core::{Snapshot, WindowId};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
};

#[cfg(any(windows, test))]
mod bmp;
#[cfg(any(windows, test))]
mod presentation;
#[cfg(any(windows, test))]
mod stats;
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
    pub snapshot: Snapshot,
    pub windows: HashMap<WindowId, WindowMeta>,
}

/// Display metadata for a window. An empty path means no executable was resolved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowMeta {
    pub title: String,
    pub process_path: PathBuf,
}

/// A request for the window manager, sent without activating the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarAction {
    SwitchWorkspace(String),
    FocusWindow(WindowId),
}

/// Runs the Windows GPUI event loop on this thread until the update channel closes.
/// On other platforms this returns immediately without opening any windows.
pub fn run(config: BarConfig, updates: Receiver<BarModel>, actions: Sender<BarAction>) {
    #[cfg(windows)]
    windows::run(config, updates, actions);
    #[cfg(not(windows))]
    let _ = (config, updates, actions);
}
