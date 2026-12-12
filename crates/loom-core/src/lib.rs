//! Platform-independent layout engine for loomwm.
//!
//! The core idea comes from niri (and OmniWM on macOS): windows live in
//! **columns** laid out on an infinite horizontal **strip**. The monitor is a
//! viewport that scrolls over the strip so the focused column is always fully
//! visible. Workspaces can instead use a Dwindle binary split tree. Neither
//! layout talks to the OS.

pub mod bar;
pub mod command;
mod dwindle;
mod geometry;
mod strip;
pub mod world;

pub use command::{
    ColumnDirection, Command, Direction, ParseCommandError, SCRATCHPAD_SLOTS, Step, WorkspaceTarget,
};
pub use dwindle::LayoutKind;
pub use geometry::Rect;
pub use strip::{CenterMode, Column, LayoutSettings, Placement, Strip, WindowId};
pub use world::{
    Effects, FloatingMode, MonitorId, MonitorInfo, MonitorSnapshot, ScratchpadSnapshot, Snapshot,
    WorkspaceConfig, WorkspaceSnapshot, World,
};
