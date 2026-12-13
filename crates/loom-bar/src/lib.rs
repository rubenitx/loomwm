//! Workspace bar with a channel-based API independent of the window manager thread.

use loom_config::{Binding, Config, ConfigEdit};
use loom_core::{Command, MonitorId, Snapshot, WindowId};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender},
    },
};

#[cfg(any(windows, test))]
mod appbar_position;
#[cfg(any(windows, test))]
mod bmp;
#[cfg(all(test, not(windows)))]
#[path = "windows/farewell.rs"]
mod farewell;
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
#[cfg(any(windows, test))]
mod ui;
#[cfg(any(windows, test))]
mod updates;
#[cfg(windows)]
mod windows;

/// Appearance and visibility settings for the workspace bar.
#[derive(Clone, Debug, PartialEq)]
pub struct BarConfig {
    /// Height at 96 DPI, scaled to physical pixels on each monitor.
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
    pub style: loom_config::BarConfig,
}

impl From<&loom_config::BarConfig> for BarConfig {
    fn from(config: &loom_config::BarConfig) -> Self {
        let hex = config.accent.trim().trim_start_matches('#');
        Self {
            height: config.height,
            show_labels: config.show_labels,
            hide_empty_workspaces: config.hide_empty_workspaces,
            background_opacity: config.background_opacity,
            accent: (hex.len() == 6)
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
                .unwrap_or(0x17fff9),
            show_clock: config.show_clock,
            show_focused_title: config.show_focused_title,
            style: config.clone(),
            show_stats: config.show_stats,
        }
    }
}

#[cfg(any(windows, test))]
impl BarConfig {
    fn modules(&self) -> loom_config::BarModules {
        if self.style.show_focused_title == self.show_focused_title
            && self.style.show_stats == self.show_stats
            && self.style.show_clock == self.show_clock
        {
            return self.style.modules();
        }
        loom_config::BarConfig {
            show_focused_title: self.show_focused_title,
            show_stats: self.show_stats,
            show_clock: self.show_clock,
            ..self.style.clone()
        }
        .modules()
    }
}

impl Default for BarConfig {
    fn default() -> Self {
        Self::from(&loom_config::BarConfig::default())
    }
}

/// A complete update from the window manager.
#[derive(Clone, Debug, PartialEq)]
pub struct BarModel {
    /// Current monitor, workspace and layout state.
    pub snapshot: Snapshot,
    /// Display metadata keyed by managed window.
    pub windows: HashMap<WindowId, WindowMeta>,
    /// Cumulative toggle requests; ordinary updates leave this unchanged.
    pub palette_requests: u64,
    /// Cumulative Overview toggle requests.
    pub overview_requests: u64,
    /// Cumulative requests to open the welcome tour and the settings window.
    pub welcome_requests: u64,
    pub settings_requests: u64,
    /// The live configuration the settings window shows.
    pub config: Arc<Config>,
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
    /// Physical bottom edge reserved by the shell, or no active AppBar reservation.
    AppBarPosition(MonitorId, Option<i32>),
    /// While `true`, release non-quit global hotkeys so the UI can read shortcut chords.
    CaptureKeys(bool),
    /// Change the configuration file. The window manager validates and writes it, reloads, and
    /// answers on [`UiOptions::edit_results`], one outcome per edit in the order sent.
    EditConfig(ConfigEdit),
}

/// The result of one [`BarAction::EditConfig`]: `Err` carries the message to show the user.
pub type EditOutcome = Result<(), String>;

/// How the welcome tour and settings window talk to the host.
pub struct UiOptions {
    /// Allow the config to open bar windows (the palette and overlays work either way).
    pub show_bar: bool,
    /// Open the welcome tour after the first update, once the desktop is interactive.
    pub open_welcome: bool,
    /// Optional native foreground activation supplied by the window manager.
    pub activate_window: Option<fn(WindowId) -> bool>,
    /// Where the configuration lives, for "Open config file".
    pub config_path: Option<PathBuf>,
    /// Answers to [`BarAction::EditConfig`].
    pub edit_results: Option<Receiver<EditOutcome>>,
    /// Start the exit animation as soon as the host begins restoration.
    pub quit_started: Option<Receiver<()>>,
    /// Notify the host before GPUI tears down, including on Windows session end.
    pub on_quit: Option<Box<dyn FnOnce()>>,
    /// The activity statistics the Insights page shows; `None` hides their data.
    pub insights: Option<loom_insights::Insights>,
    /// Where the last announced version is kept, for the "What's new" panel.
    pub state_path: Option<PathBuf>,
}

impl Default for UiOptions {
    fn default() -> Self {
        Self {
            show_bar: true,
            open_welcome: false,
            activate_window: None,
            config_path: None,
            edit_results: None,
            quit_started: None,
            on_quit: None,
            insights: None,
            state_path: None,
        }
    }
}

/// Runs the Windows GPUI event loop on this thread until the update channel closes.
/// On other platforms this returns immediately without opening any windows.
pub fn run(config: BarConfig, updates: Receiver<BarModel>, actions: Sender<BarAction>) {
    run_with_bar_visibility(config, true, updates, actions);
}

/// Releases native work-area reservations before a forced process exit.
#[cfg(windows)]
pub fn shutdown_appbars() {
    windows::appbar::shutdown();
}

/// Runs the palette, Overview and switcher even when the workspace bar windows are disabled.
pub fn run_with_bar_visibility(
    config: BarConfig,
    show_bar: bool,
    updates: Receiver<BarModel>,
    actions: Sender<BarAction>,
) {
    let options = UiOptions {
        show_bar,
        ..UiOptions::default()
    };
    run_with_options(config, options, updates, actions);
}

/// Runs every window of the UI: bar, palette, overlays, welcome tour and settings.
pub fn run_with_options(
    config: BarConfig,
    options: UiOptions,
    updates: Receiver<BarModel>,
    actions: Sender<BarAction>,
) {
    #[cfg(windows)]
    windows::run(config, options, updates, actions);
    #[cfg(not(windows))]
    let _ = (config, options, updates, actions);
}
