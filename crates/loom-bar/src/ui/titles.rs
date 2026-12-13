//! Human names for commands.

use loom_core::{ColumnDirection, Command, Direction, Step, WorkspaceTarget};

fn direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

fn step(step: Step, next: &'static str, previous: &'static str) -> &'static str {
    match step {
        Step::Next => next,
        Step::Prev => previous,
    }
}

pub(crate) fn command_title(command: &Command) -> String {
    use Command::*;
    match command {
        Focus(d) => format!("Focus {}", direction(*d)),
        Move(d) => format!("Move window {}", direction(*d)),
        FocusFirst => "Focus first column".into(),
        FocusLast => "Focus last column".into(),
        FocusColumn(n) => format!("Focus column {n}"),
        MoveColumn(d) => match d {
            ColumnDirection::Left => "Move column left".into(),
            ColumnDirection::Right => "Move column right".into(),
            ColumnDirection::First => "Move column to the start".into(),
            ColumnDirection::Last => "Move column to the end".into(),
        },
        Workspace(WorkspaceTarget::Named(name)) => format!("Switch to workspace {name}"),
        Workspace(WorkspaceTarget::Relative(s)) => {
            step(*s, "Next workspace", "Previous workspace").into()
        }
        WorkspaceBack => "Previous workspace".into(),
        MoveToWorkspace(WorkspaceTarget::Named(name)) => {
            format!("Move window to workspace {name}")
        }
        MoveToWorkspace(WorkspaceTarget::Relative(s)) => step(
            *s,
            "Move window to next workspace",
            "Move window to previous workspace",
        )
        .into(),
        FocusMonitor(s) => step(*s, "Focus next monitor", "Focus previous monitor").into(),
        MoveToMonitor(s) => step(
            *s,
            "Move window to next monitor",
            "Move window to previous monitor",
        )
        .into(),
        CycleWidth(s) => step(*s, "Cycle width forward", "Cycle width back").into(),
        SetWidth(width) => format!("Set width to {}%", (width * 100.0).round()),
        Resize(delta) if *delta < 0.0 => "Narrow column".into(),
        Resize(_) => "Widen column".into(),
        ToggleFullWidth => "Toggle full width".into(),
        ToggleLayout => "Toggle layout".into(),
        ToggleFullscreen => "Toggle fullscreen".into(),
        ToggleFloating => "Toggle floating".into(),
        Scratchpad(slot) => format!("Show scratchpad {slot}"),
        ScratchpadAssign(slot) => format!("Assign scratchpad {slot}"),
        ToggleQuake => "Toggle quake terminal".into(),
        Balance => "Balance columns".into(),
        Center => "Center column".into(),
        Close => "Close window".into(),
        Reload => "Reload config".into(),
        Quit => "Quit loomwm".into(),
        ToggleBar => "Toggle bar".into(),
        TogglePalette => "Open command palette".into(),
        ToggleOverview => "Open overview".into(),
        Welcome => "Open welcome tour".into(),
        Settings => "Open settings".into(),
        WindowSwitcher(s) => step(*s, "Next recent window", "Previous recent window").into(),
        ToggleDim => "Toggle dimming".into(),
        Exec(command_line) => format!("Run {command_line}"),
    }
}

/// The group a command is listed under in the shortcut list.
pub(crate) fn command_group(command: &Command) -> &'static str {
    use Command::*;
    match command {
        Focus(_) | Move(_) | FocusFirst | FocusLast | FocusColumn(_) | MoveColumn(_) | Close => {
            "Windows"
        }
        Workspace(_) | WorkspaceBack | MoveToWorkspace(_) | FocusMonitor(_) | MoveToMonitor(_) => {
            "Workspaces"
        }
        CycleWidth(_) | SetWidth(_) | Resize(_) | ToggleFullWidth | ToggleLayout
        | ToggleFullscreen | ToggleFloating | Balance | Center => "Layout",
        _ => "Tools",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(text: &str) -> String {
        command_title(&text.parse().unwrap())
    }

    #[test]
    fn common_commands_read_as_actions() {
        for (command, expected) in [
            ("focus left", "Focus left"),
            ("move right", "Move window right"),
            ("workspace 3", "Switch to workspace 3"),
            ("workspace back", "Previous workspace"),
            ("move-to-workspace next", "Move window to next workspace"),
            ("toggle-palette", "Open command palette"),
            ("welcome", "Open welcome tour"),
            ("settings", "Open settings"),
            ("resize -0.05", "Narrow column"),
            ("resize +0.05", "Widen column"),
            ("set-width 0.5", "Set width to 50%"),
            ("exec wezterm", "Run wezterm"),
        ] {
            assert_eq!(title(command), expected);
        }
    }

    #[test]
    fn every_command_has_a_group() {
        assert_eq!(command_group(&"focus left".parse().unwrap()), "Windows");
        assert_eq!(command_group(&"workspace 2".parse().unwrap()), "Workspaces");
        assert_eq!(command_group(&"toggle-layout".parse().unwrap()), "Layout");
        assert_eq!(command_group(&"toggle-palette".parse().unwrap()), "Tools");
    }
}
