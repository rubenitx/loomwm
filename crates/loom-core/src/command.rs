//! Text commands shared by key bindings and backend clients.

use std::{fmt, str::FromStr};

/// A direction for window focus or movement within a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A destination for moving a whole column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnDirection {
    Left,
    Right,
    First,
    Last,
}

/// A relative step in an ordered list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Prev,
}

/// A named workspace or a relative step on the focused monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceTarget {
    Named(String),
    Relative(Step),
}

/// A platform-independent command. Backend actions are returned as effects.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Focus(Direction),
    Move(Direction),
    FocusFirst,
    FocusLast,
    /// A one-based column index.
    FocusColumn(usize),
    MoveColumn(ColumnDirection),
    Workspace(WorkspaceTarget),
    WorkspaceBack,
    MoveToWorkspace(WorkspaceTarget),
    FocusMonitor(Step),
    MoveToMonitor(Step),
    CycleWidth(Step),
    SetWidth(f32),
    Resize(f32),
    ToggleFullWidth,
    ToggleLayout,
    ToggleFullscreen,
    ToggleFloating,
    Scratchpad(u8),
    ScratchpadAssign(u8),
    ToggleQuake,
    Balance,
    Center,
    Close,
    Reload,
    Quit,
    ToggleBar,
    TogglePalette,
    ToggleOverview,
    /// Open the first-run tour.
    Welcome,
    /// Open the settings window.
    Settings,
    WindowSwitcher(Step),
    ToggleDim,
    Exec(String),
}

/// A malformed command, with the original input included in its display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseCommandError(String);

impl fmt::Display for ParseCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid command: {:?}", self.0)
    }
}

impl std::error::Error for ParseCommandError {}

impl FromStr for Command {
    type Err = ParseCommandError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        parse(input.trim()).ok_or_else(|| ParseCommandError(input.into()))
    }
}

fn parse(input: &str) -> Option<Command> {
    use Command::*;

    let (verb, arg) = input
        .split_once(char::is_whitespace)
        .map_or((input, ""), |(verb, arg)| (verb, arg.trim_start()));
    Some(match (verb, arg) {
        ("focus", "left") => Focus(Direction::Left),
        ("focus", "right") => Focus(Direction::Right),
        ("focus", "up") => Focus(Direction::Up),
        ("focus", "down") => Focus(Direction::Down),
        ("move", "left") => Move(Direction::Left),
        ("move", "right") => Move(Direction::Right),
        ("move", "up") => Move(Direction::Up),
        ("move", "down") => Move(Direction::Down),
        ("focus-first", "") => FocusFirst,
        ("focus-last", "") => FocusLast,
        ("focus-column", index) => FocusColumn(index.parse().ok()?),
        ("move-column", "left") => MoveColumn(ColumnDirection::Left),
        ("move-column", "right") => MoveColumn(ColumnDirection::Right),
        ("move-column", "first") => MoveColumn(ColumnDirection::First),
        ("move-column", "last") => MoveColumn(ColumnDirection::Last),
        ("workspace", "back") => WorkspaceBack,
        ("workspace", target) if !target.is_empty() => Workspace(workspace_target(target)),
        ("move-to-workspace", target) if !target.is_empty() => {
            MoveToWorkspace(workspace_target(target))
        }
        ("focus-monitor", step) => FocusMonitor(parse_step(step)?),
        ("move-to-monitor", step) => MoveToMonitor(parse_step(step)?),
        ("cycle-width", step) => CycleWidth(parse_step(step)?),
        ("set-width", width) => {
            let width = width.parse().ok()?;
            if !(0.1..=1.0).contains(&width) {
                return None;
            }
            SetWidth(width)
        }
        ("resize", delta) if delta.starts_with(['+', '-']) => {
            let delta: f32 = delta.parse().ok()?;
            if !delta.is_finite() {
                return None;
            }
            Resize(delta)
        }
        ("toggle-full-width", "") => ToggleFullWidth,
        ("toggle-layout", "") => ToggleLayout,
        ("toggle-fullscreen", "") => ToggleFullscreen,
        ("toggle-floating", "") => ToggleFloating,
        ("scratchpad", slot) => Scratchpad(parse_scratchpad(slot)?),
        ("scratchpad-assign", slot) => ScratchpadAssign(parse_scratchpad(slot)?),
        ("toggle-quake", "") => ToggleQuake,
        ("balance", "") => Balance,
        ("center", "") => Center,
        ("close", "") => Close,
        ("reload", "") => Reload,
        ("quit", "") => Quit,
        ("toggle-bar", "") => ToggleBar,
        ("toggle-palette", "") => TogglePalette,
        ("toggle-overview", "") => ToggleOverview,
        ("welcome", "") => Welcome,
        ("settings", "") => Settings,
        ("window-switcher", step) => WindowSwitcher(parse_step(step)?),
        ("toggle-dim", "") => ToggleDim,
        ("exec", command_line) if !command_line.is_empty() => Exec(command_line.into()),
        _ => return None,
    })
}

pub const SCRATCHPAD_SLOTS: u8 = 10;

fn parse_scratchpad(arg: &str) -> Option<u8> {
    let slot = arg.parse().ok()?;
    (1..=SCRATCHPAD_SLOTS).contains(&slot).then_some(slot)
}

fn parse_step(arg: &str) -> Option<Step> {
    match arg {
        "next" => Some(Step::Next),
        "prev" => Some(Step::Prev),
        _ => None,
    }
}

fn workspace_target(arg: &str) -> WorkspaceTarget {
    match parse_step(arg) {
        Some(step) => WorkspaceTarget::Relative(step),
        None => WorkspaceTarget::Named(arg.into()),
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Command::*;

        match self {
            Focus(direction) => write!(f, "focus {}", direction.as_str()),
            Move(direction) => write!(f, "move {}", direction.as_str()),
            FocusFirst => f.write_str("focus-first"),
            FocusLast => f.write_str("focus-last"),
            FocusColumn(index) => write!(f, "focus-column {index}"),
            MoveColumn(direction) => write!(f, "move-column {}", direction.as_str()),
            Workspace(target) => write!(f, "workspace {}", target.as_str()),
            WorkspaceBack => f.write_str("workspace back"),
            MoveToWorkspace(target) => write!(f, "move-to-workspace {}", target.as_str()),
            FocusMonitor(step) => write!(f, "focus-monitor {}", step.as_str()),
            MoveToMonitor(step) => write!(f, "move-to-monitor {}", step.as_str()),
            CycleWidth(step) => write!(f, "cycle-width {}", step.as_str()),
            SetWidth(width) => write!(f, "set-width {width}"),
            Resize(delta) => write!(f, "resize {delta:+}"),
            ToggleFullWidth => f.write_str("toggle-full-width"),
            ToggleLayout => f.write_str("toggle-layout"),
            ToggleFullscreen => f.write_str("toggle-fullscreen"),
            ToggleFloating => f.write_str("toggle-floating"),
            Scratchpad(slot) => write!(f, "scratchpad {slot}"),
            ScratchpadAssign(slot) => write!(f, "scratchpad-assign {slot}"),
            ToggleQuake => f.write_str("toggle-quake"),
            Balance => f.write_str("balance"),
            Center => f.write_str("center"),
            Close => f.write_str("close"),
            Reload => f.write_str("reload"),
            Quit => f.write_str("quit"),
            ToggleBar => f.write_str("toggle-bar"),
            TogglePalette => f.write_str("toggle-palette"),
            ToggleOverview => f.write_str("toggle-overview"),
            Welcome => f.write_str("welcome"),
            Settings => f.write_str("settings"),
            WindowSwitcher(step) => write!(f, "window-switcher {}", step.as_str()),
            ToggleDim => f.write_str("toggle-dim"),
            Exec(command_line) => write!(f, "exec {command_line}"),
        }
    }
}

impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

impl ColumnDirection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::First => "first",
            Self::Last => "last",
        }
    }
}

impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Prev => "prev",
        }
    }
}

impl WorkspaceTarget {
    fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Relative(step) => step.as_str(),
        }
    }
}
