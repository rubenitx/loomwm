//! Win32 backend for loomwm.
//!
//! Translates between OS windows (`HWND`) and the platform-independent
//! [`loom_core`] model. On non-Windows targets every call reports
//! [`Error::Unsupported`] so the rest of the workspace still builds and tests.

#[cfg(not(windows))]
use loom_core::Placement;
use loom_core::{Rect, WindowId};

/// A top-level window that loomwm can tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedWindow {
    pub id: WindowId,
    pub title: String,
    pub rect: Rect,
}

#[derive(Debug)]
pub enum Error {
    Unsupported,
    Os(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unsupported => f.write_str("loomwm only manages windows on Windows"),
            Error::Os(message) => write!(f, "Win32 error: {message}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(windows)]
mod activity;
pub mod daemon;
#[cfg(windows)]
pub use activity::clock as activity_clock;
pub mod protocol;
#[cfg(any(windows, test))]
pub mod raw_input;

#[cfg(windows)]
mod imp;
#[cfg(windows)]
mod window_process;

#[cfg(windows)]
pub use imp::{apply, primary_work_area, tileable_windows};

/// Brings a window owned by this process to the foreground from its UI thread.
#[cfg(windows)]
pub fn activate_own_window(id: WindowId) -> bool {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, SW_SHOWNOACTIVATE, ShowWindow},
    };

    let window = HWND(id.0 as usize as _);
    if !window_process::is_own(window) {
        return false;
    }
    // SAFETY: The HWND belongs to this process; call outside any UI update borrow.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
    }
    daemon::platform::focus::activate(window, "own window", None)
}

#[cfg(not(windows))]
pub fn tileable_windows() -> Result<Vec<ManagedWindow>> {
    Err(Error::Unsupported)
}

#[cfg(not(windows))]
pub fn primary_work_area() -> Result<Rect> {
    Err(Error::Unsupported)
}

#[cfg(not(windows))]
pub fn apply(_placements: &[Placement]) -> Result<()> {
    Err(Error::Unsupported)
}

/// Shows a warning to the user without blocking the caller (a message box on
/// Windows, stderr elsewhere).
pub fn show_notice(title: &str, text: &str) {
    #[cfg(windows)]
    imp::show_notice(title, text);
    #[cfg(not(windows))]
    eprintln!("{title}: {text}");
}
