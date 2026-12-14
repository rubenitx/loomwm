//! Dedicated Win32 window-manager thread and its cross-thread interface.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc::Receiver},
};

use loom_config::{Binding, Config};
use loom_core::{Command, MonitorId, Snapshot, WindowId};

use crate::Result;

#[cfg(any(windows, test))]
mod animation;
#[cfg(any(windows, test))]
mod capture;
#[cfg(any(windows, test))]
mod decisions;
#[cfg(any(windows, test))]
mod input;
#[cfg(windows)]
pub(crate) mod platform;
#[cfg(any(windows, test))]
mod shutdown;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WindowMeta {
    pub title: String,
    /// Full executable path, or an empty string if Windows denied access.
    pub process_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub snapshot: Snapshot,
    pub windows: Arc<HashMap<WindowId, WindowMeta>>,
    pub palette_requests: u64,
    pub overview_requests: u64,
    /// Cumulative requests to open the welcome tour and the settings window.
    pub welcome_requests: u64,
    pub settings_requests: u64,
    /// The live configuration, replaced only when a reload or toggle changes it.
    pub config: Arc<Config>,
    /// Cumulative next and previous switcher requests, respectively.
    pub switcher_requests: [u64; 2],
    pub recent_windows: Vec<WindowId>,
    pub managed_foreground: Option<WindowId>,
    pub bindings: Arc<[Binding]>,
}

/// Owns the daemon; dropping it requests shutdown and waits for restoration.
pub struct DaemonHandle {
    #[cfg(windows)]
    inner: platform::Handle,
}

impl DaemonHandle {
    /// Subscribe to updates, starting with the latest snapshot. Disconnects on shutdown.
    pub fn updates(&self) -> Receiver<Update> {
        #[cfg(windows)]
        return self.inner.updates();
        #[cfg(not(windows))]
        std::sync::mpsc::channel().1
    }

    /// Receive one notification when restoration begins, even if shutdown already began.
    pub fn quit_started(&self) -> Receiver<()> {
        #[cfg(windows)]
        return self.inner.quit_started();
        #[cfg(not(windows))]
        std::sync::mpsc::channel().1
    }

    /// Receive one notification after managed-window restoration is submitted to Windows.
    /// A late subscriber is notified too; foreign windows may still be processing queued moves.
    pub fn restoration(&self) -> Receiver<()> {
        #[cfg(windows)]
        return self.inner.restoration();
        #[cfg(not(windows))]
        std::sync::mpsc::channel().1
    }

    /// Receive one notification after teardown has released the WM thread's resources.
    pub fn shutdown_completion(&self) -> Receiver<()> {
        #[cfg(windows)]
        return self.inner.shutdown_completion();
        #[cfg(not(windows))]
        std::sync::mpsc::channel().1
    }

    /// Enqueue a command without waiting for it to execute.
    pub fn send(&self, command: Command) -> Result<()> {
        self.sender().send(command)
    }

    /// Show the window's workspace and activate the specified window.
    pub fn focus_window(&self, window: WindowId) -> Result<()> {
        self.sender().focus_window(window)
    }

    pub fn sender(&self) -> CommandSender {
        CommandSender {
            #[cfg(windows)]
            inner: self.inner.sender(),
        }
    }

    /// Wait for restoration and teardown, detaching the daemon on timeout.
    #[cfg(windows)]
    pub fn join_timeout(self, timeout: std::time::Duration) -> Result<()> {
        self.inner.join_timeout(timeout)
    }

    /// Wait for the daemon to exit and for window restoration to finish.
    pub fn join(self) -> Result<()> {
        #[cfg(windows)]
        return self.inner.join();
        #[cfg(not(windows))]
        Err(crate::Error::Unsupported)
    }
}

/// A clonable command endpoint that does not own the WM thread.
#[derive(Clone)]
pub struct CommandSender {
    #[cfg(windows)]
    inner: platform::Sender,
}

impl CommandSender {
    /// Report whether a local UI overlay is visible, without changing focus.
    pub fn set_overlay_visible(&self, visible: bool) -> Result<()> {
        #[cfg(windows)]
        return self
            .inner
            .post(platform::Request::OverlayVisibility(visible));
        #[cfg(not(windows))]
        {
            let _ = visible;
            Err(crate::Error::Unsupported)
        }
    }

    /// Start or renew a short capture lease, releasing all global hotkeys (including Quit)
    /// so the UI can record them. Pass `false` to end it immediately.
    pub fn set_key_capture(&self, capture: bool) -> Result<()> {
        #[cfg(windows)]
        return self.inner.post(platform::Request::CaptureKeys(capture));
        #[cfg(not(windows))]
        {
            let _ = capture;
            Err(crate::Error::Unsupported)
        }
    }

    /// Release capture immediately when the local UI's action stream disconnects.
    #[cfg(windows)]
    pub fn key_capture_disconnected(&self) -> Result<()> {
        self.inner.post(platform::Request::CaptureDisconnected)
    }

    /// Re-read the work area after the UI changes its AppBar registration.
    pub fn set_appbar_position(&self, monitor: MonitorId, bottom: Option<i32>) -> Result<()> {
        #[cfg(windows)]
        return self
            .inner
            .post(platform::Request::AppBarPosition(monitor, bottom));
        #[cfg(not(windows))]
        {
            let _ = (monitor, bottom);
            Err(crate::Error::Unsupported)
        }
    }

    pub fn send(&self, command: Command) -> Result<()> {
        #[cfg(windows)]
        return self.inner.post(platform::Request::Command(command));
        #[cfg(not(windows))]
        {
            let _ = command;
            Err(crate::Error::Unsupported)
        }
    }

    pub fn focus_window(&self, window: WindowId) -> Result<()> {
        #[cfg(windows)]
        return self
            .inner
            .post(platform::Request::Focus(window, platform::focus::tick()));
        #[cfg(not(windows))]
        {
            let _ = window;
            Err(crate::Error::Unsupported)
        }
    }
}

/// Start the daemon and wait for startup to succeed. Reload uses the default config path.
pub fn spawn(config: Config) -> Result<DaemonHandle> {
    spawn_with_config_path(config, Config::default_path(), false)
}

/// Start with an explicit reload source and an optional bar override.
pub fn spawn_with_config_path(
    config: Config,
    reload_path: Option<PathBuf>,
    no_bar: bool,
) -> Result<DaemonHandle> {
    spawn_with_insights(config, reload_path, no_bar, None)
}

/// Like [`spawn_with_config_path`], recording activity statistics into `insights`.
pub fn spawn_with_insights(
    config: Config,
    reload_path: Option<PathBuf>,
    no_bar: bool,
    insights: Option<loom_insights::Insights>,
) -> Result<DaemonHandle> {
    #[cfg(windows)]
    return platform::spawn(config, reload_path, no_bar, insights)
        .map(|inner| DaemonHandle { inner });
    #[cfg(not(windows))]
    {
        let _ = (config, reload_path, no_bar, insights);
        Err(crate::Error::Unsupported)
    }
}

#[cfg(all(test, not(windows)))]
#[test]
fn daemon_is_unsupported_without_win32() {
    assert!(matches!(
        spawn(Config::default()),
        Err(crate::Error::Unsupported)
    ));
}
