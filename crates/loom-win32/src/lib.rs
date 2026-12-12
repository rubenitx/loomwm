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

pub mod daemon;
pub mod protocol;

#[cfg(windows)]
mod imp;

#[cfg(windows)]
pub use imp::{apply, primary_work_area, tileable_windows};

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
