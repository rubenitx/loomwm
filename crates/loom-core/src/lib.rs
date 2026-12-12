//! Platform-independent layout engine for loomwm.
//!
//! The core idea comes from niri (and OmniWM on macOS): windows live in
//! **columns** laid out on an infinite horizontal **strip**. The monitor is a
//! viewport that scrolls over the strip so the focused column is always fully
//! visible. Nothing here talks to the OS, so every rule is unit-testable.

pub mod command;
mod geometry;
mod strip;
pub mod world;

pub use command::{ColumnDirection, Command, Direction, ParseCommandError, Step, WorkspaceTarget};
pub use geometry::Rect;
pub use strip::{CenterMode, Column, LayoutSettings, Placement, Strip, WindowId};
pub use world::{
    Effects, MonitorId, MonitorInfo, MonitorSnapshot, Snapshot, WorkspaceConfig, WorkspaceSnapshot,
    World,
};
