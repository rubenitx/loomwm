//! Version-gated access to Logi Options+ settings.

mod document;
#[cfg(any(windows, test))]
mod shutdown;
mod store;
#[cfg(windows)]
mod win;

pub use store::Settings;
#[cfg(windows)]
pub use win::WindowsAgent;

use std::fmt;
use std::path::PathBuf;

use serde_json::Value;

const APP_VERSION: &str = "3.0.1033036";
const SCHEMA_VERSION: u64 = 26;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unsupported Logi Options+ app version: {0} (expected 3.0.1033036)")]
    AppVersion(String),
    #[error("unsupported Logi Options+ schema version: {0} (expected 26)")]
    SchemaVersion(String),
    #[error("the assignment changed after preview; make a new plan")]
    StalePlan,
    #[error("no exported Logi Options+ Do nothing preset found in the document")]
    NoActionTemplate,
    #[error("unrecognized Logi Options+ document: {0}")]
    Format(&'static str),
    #[error("unknown or unassignable Logi Options+ control")]
    UnknownControl,
    #[error("unsupported keyboard usage or modifier combination")]
    InvalidKeystroke,
    #[error("the preview is for a different settings database")]
    WrongDatabase,
    #[error("the assignment is already set to this action")]
    Unchanged,
    #[error("not a regular backup file in this settings database's backup directory")]
    InvalidBackup,
    #[error("settings verification failed after restarting the agent")]
    Verification,
    #[error("Logi Options+ process: {0}")]
    Process(String),
    #[error("could not restart Logi Options+ after operation failed ({operation}): {restart}")]
    RestartAfterFailure {
        operation: Box<Error>,
        restart: Box<Error>,
    },
    #[error("settings were written; recovery backup: {backup:?}; {cause}")]
    AfterWrite {
        backup: PathBuf,
        #[source]
        cause: Box<Error>,
    },
    #[error("SQLite operation failed: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("invalid settings JSON at line {}, column {}", .0.line(), .0.column())]
    Json(#[from] serde_json::Error),
    #[error("filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
}

/// The Options+ process and its installed version, supplied by the platform adapter.
pub trait Agent {
    fn app_version(&self) -> Result<String, Error>;
    /// Return success only when the agent has exited or was not running.
    fn stop(&self) -> Result<(), Error>;
    /// Ensure the agent is running, starting it if necessary.
    fn start(&self) -> Result<(), Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct Versions {
    pub app: String,
    pub schema: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Keypad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    Button,
    Gesture,
    ThumbWheel,
    Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model_id: String,
    pub kind: DeviceKind,
    pub controls: Vec<Control>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlId {
    pub profile: String,
    pub slot: String,
    pub arm: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    pub id: ControlId,
    pub kind: ControlKind,
    pub assignment: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// USB HID page 0x07 key usage and modifier usages 224–231.
    Keystroke {
        hid: u8,
        modifiers: Vec<u8>,
    },
    System(SystemAction),
    DoNothing,
}

impl Action {
    /// Whether this keyboard usage can be encoded as an Options+ shortcut.
    pub fn supports_hid(hid: u8) -> bool {
        document::key(hid).is_some()
    }

    /// The left/right Ctrl, Shift, Alt and GUI keys, with no repeated modifier.
    pub fn valid_modifiers(modifiers: &[u8]) -> bool {
        let mut used = std::collections::BTreeSet::new();
        modifiers
            .iter()
            .all(|m| (224..=231).contains(m) && used.insert(*m))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemAction {
    MiddleClick,
    Back,
    Forward,
    Copy,
    Paste,
    Cut,
    Undo,
    Redo,
    MinimizeWindow,
}

/// Opaque, database-bound preview. Apply refuses if the assignment has changed since planning.
pub struct Plan {
    db: PathBuf,
    device: String,
    control: ControlId,
    original: Value,
    replacement: Value,
    diff: String,
    reverse_diff: String,
}

impl Plan {
    pub fn diff(&self) -> &str {
        &self.diff
    }

    /// Invert an applied plan. Applying the reverse refuses if the target has changed
    /// and preserves intervening edits to other assignments.
    pub fn reverse(mut self) -> Self {
        std::mem::swap(&mut self.original, &mut self.replacement);
        std::mem::swap(&mut self.diff, &mut self.reverse_diff);
        self
    }
}

impl fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("diff", &self.diff)
            .finish_non_exhaustive()
    }
}
