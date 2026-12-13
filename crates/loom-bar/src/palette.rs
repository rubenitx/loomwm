use std::{collections::BTreeMap, path::PathBuf};

use loom_config::{Binding, Hotkey, Key};
use loom_core::{Command, WorkspaceTarget};

use crate::{BarAction, BarModel};

#[derive(Debug, PartialEq)]
pub(crate) struct Row {
    pub title: String,
    pub detail: String,
    pub icon: Option<PathBuf>,
    pub action: BarAction,
}

pub(crate) fn rows(model: &BarModel, bindings: &[Binding]) -> Vec<Row> {
    let mut rows = Vec::new();
    for workspace in &model.snapshot.workspaces {
        let detail = match &workspace.label {
            Some(label) if !label.is_empty() => format!("{} {label}", workspace.name),
            _ => workspace.name.clone(),
        };
        for &id in workspace
            .columns
            .iter()
            .flatten()
            .chain(&workspace.floating)
        {
            let meta = model.windows.get(&id);
            rows.push(Row {
                title: meta
                    .filter(|meta| !meta.title.is_empty())
                    .map_or_else(|| "Untitled window".into(), |meta| meta.title.clone()),
                detail: detail.clone(),
                icon: Some(meta.map_or_else(PathBuf::new, |meta| meta.process_path.clone())),
                action: BarAction::FocusWindow(id),
            });
        }
    }

    // Parameterized commands with no finite set of arguments (exec, width,
    // resize) appear with the concrete arguments supplied by the config.
    let mut commands = BTreeMap::<String, (Command, Vec<String>)>::new();
    let mut add = |command: Command, hint| {
        let (_, hints) = commands
            .entry(command.to_string())
            .or_insert_with(|| (command, Vec::new()));
        if let Some(hint) = hint
            && !hints.contains(&hint)
        {
            hints.push(hint);
        }
    };
    for binding in bindings {
        add(binding.command.clone(), Some(key_hint(binding.hotkey)));
    }
    for name in [
        "focus left",
        "focus right",
        "focus up",
        "focus down",
        "focus-first",
        "focus-last",
        "move left",
        "move right",
        "move up",
        "move down",
        "move-column first",
        "move-column last",
        "move-column left",
        "move-column right",
        "workspace next",
        "workspace prev",
        "workspace back",
        "move-to-workspace next",
        "move-to-workspace prev",
        "focus-monitor next",
        "focus-monitor prev",
        "move-to-monitor next",
        "move-to-monitor prev",
        "cycle-width next",
        "cycle-width prev",
        "toggle-full-width",
        "toggle-layout",
        "toggle-fullscreen",
        "toggle-floating",
        "balance",
        "center",
        "close",
        "reload",
        "quit",
        "toggle-bar",
        "toggle-palette",
        "toggle-overview",
        "welcome",
        "settings",
        "window-switcher next",
        "window-switcher prev",
        "toggle-dim",
    ] {
        if let Ok(command) = name.parse() {
            add(command, None);
        }
    }
    for workspace in &model.snapshot.workspaces {
        let target = WorkspaceTarget::Named(workspace.name.clone());
        add(Command::Workspace(target.clone()), None);
        add(Command::MoveToWorkspace(target), None);
        if workspace.focused {
            for index in 1..=workspace.columns.len() {
                add(Command::FocusColumn(index), None);
            }
        }
    }
    rows.extend(commands.into_iter().map(|(title, (command, hints))| Row {
        title,
        detail: hints.join(" · "),
        icon: None,
        action: BarAction::Run(command),
    }));
    rows
}

pub(crate) fn ranked(rows: &[Row], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let title = row.title.to_lowercase();
            let detail = row.detail.to_lowercase();
            let process = row
                .icon
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let mut score = 0;
            for token in query.split_whitespace() {
                score += [
                    fuzzy_score(&title, token).map(|score| score + 16),
                    fuzzy_score(&detail, token),
                    fuzzy_score(&process, token),
                ]
                .into_iter()
                .flatten()
                .max()?;
            }
            Some((std::cmp::Reverse(score), index))
        })
        .collect();
    matches.sort_unstable();
    matches.into_iter().map(|(_, index)| index).collect()
}

fn fuzzy_score(text: &str, token: &str) -> Option<usize> {
    if text == token {
        return Some(120);
    }
    if let Some(start) = text.find(token) {
        return Some(90 - start.min(40));
    }
    let mut chars = text.chars();
    let mut skipped = 0;
    for wanted in token.chars() {
        loop {
            if chars.next()? == wanted {
                break;
            }
            skipped += 1;
        }
    }
    Some(40 - skipped.min(39))
}

pub(crate) fn key_hint(hotkey: Hotkey) -> String {
    use Key::*;
    let mods = hotkey.mods;
    let key = match hotkey.key {
        Letter(letter) => letter.to_ascii_uppercase().to_string(),
        Digit(digit) => digit.to_string(),
        Function(number) => format!("F{number}"),
        key => match key {
            Left => "←",
            Right => "→",
            Up => "↑",
            Down => "↓",
            Home => "Home",
            End => "End",
            Enter => "Enter",
            Space => "Space",
            Tab => "Tab",
            Escape => "Esc",
            Backspace => "Backspace",
            Minus => "-",
            Equal => "=",
            Comma => ",",
            Period => ".",
            Backquote => "`",
            Slash => "/",
            Semicolon => ";",
            Quote => "'",
            BracketLeft => "[",
            BracketRight => "]",
            Backslash => "\\",
            PageUp => "Page Up",
            PageDown => "Page Down",
            Letter(_) | Digit(_) | Function(_) => unreachable!(),
        }
        .into(),
    };
    [
        (mods.ctrl, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.shift, "Shift"),
        (mods.win, "Win"),
    ]
    .into_iter()
    .filter_map(|(has, label)| has.then_some(label))
    .chain(std::iter::once(key.as_str()))
    .collect::<Vec<_>>()
    .join("+")
}

pub(crate) fn move_selection(current: usize, count: usize, backward: bool) -> usize {
    match (count, backward) {
        (0, _) => 0,
        (_, true) => current.checked_sub(1).unwrap_or(count - 1),
        (_, false) => (current + 1) % count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WindowMeta;
    use loom_core::{MonitorId, Snapshot, WindowId, WorkspaceSnapshot};

    fn window(id: u64, title: &str, detail: &str, path: &str) -> Row {
        Row {
            title: title.into(),
            detail: detail.into(),
            icon: Some(path.into()),
            action: BarAction::FocusWindow(WindowId(id)),
        }
    }

    #[test]
    fn includes_hidden_tiled_and_floating_windows_with_workspace_labels_and_icons() {
        let model = BarModel {
            snapshot: Snapshot {
                scratchpads: vec![],
                monitors: vec![],
                workspaces: vec![WorkspaceSnapshot {
                    layout: loom_core::LayoutKind::Niri,
                    name: "2".into(),
                    label: Some("Web".into()),
                    monitor: MonitorId(1),
                    active: false,
                    focused: false,
                    columns: vec![vec![WindowId(2)]],
                    floating: vec![WindowId(3)],
                    focused_window: None,
                }],
                focused_window: None,
            },
            palette_requests: 0,
            overview_requests: 0,
            welcome_requests: 0,
            settings_requests: 0,
            config: Default::default(),
            switcher_requests: [0; 2],
            recent_windows: vec![],
            managed_foreground: None,
            bindings: Default::default(),
            windows: [(2, "Browser", "brave.exe"), (3, "Downloads", "brave.exe")]
                .into_iter()
                .map(|(id, title, process_path)| {
                    (
                        WindowId(id),
                        WindowMeta {
                            title: title.into(),
                            process_path: process_path.into(),
                        },
                    )
                })
                .collect(),
        };
        let rows = rows(&model, &[]);
        assert_eq!(
            rows.into_iter().take(2).collect::<Vec<_>>(),
            [
                window(2, "Browser", "2 Web", "brave.exe"),
                window(3, "Downloads", "2 Web", "brave.exe")
            ]
        );
    }

    #[test]
    fn shows_unbound_commands_and_combines_configured_shortcuts() {
        let model = BarModel {
            snapshot: Snapshot {
                scratchpads: vec![],
                monitors: vec![],
                workspaces: vec![],
                focused_window: None,
            },
            windows: Default::default(),
            palette_requests: 0,
            overview_requests: 0,
            welcome_requests: 0,
            settings_requests: 0,
            config: Default::default(),
            switcher_requests: [0; 2],
            recent_windows: vec![],
            managed_foreground: None,
            bindings: Default::default(),
        };
        let command = Command::Exec("example.exe".into());
        let bindings: Vec<_> = ["alt+a", "ctrl+space"]
            .into_iter()
            .map(|name| Binding {
                name: name.into(),
                hotkey: name.parse().unwrap(),
                command: command.clone(),
            })
            .collect();
        let rows = rows(&model, &bindings);
        let exec: Vec<_> = rows
            .iter()
            .filter(|row| row.title == "exec example.exe")
            .collect();
        assert_eq!(exec.len(), 1);
        assert_eq!(exec[0].detail, "Alt+A · Ctrl+Space");
        assert!(
            rows.iter()
                .any(|row| row.title == "focus left" && row.detail.is_empty())
        );
    }

    #[test]
    fn offers_the_welcome_tour_and_settings_as_commands() {
        let model = BarModel {
            snapshot: Snapshot {
                scratchpads: vec![],
                monitors: vec![],
                workspaces: vec![],
                focused_window: None,
            },
            windows: Default::default(),
            palette_requests: 0,
            overview_requests: 0,
            welcome_requests: 0,
            settings_requests: 0,
            config: Default::default(),
            switcher_requests: [0; 2],
            recent_windows: vec![],
            managed_foreground: None,
            bindings: Default::default(),
        };
        let rows = rows(&model, &[]);
        for (title, command) in [
            ("welcome", Command::Welcome),
            ("settings", Command::Settings),
        ] {
            let row = rows.iter().find(|row| row.title == title).unwrap();
            assert_eq!(row.action, BarAction::Run(command));
        }
    }

    #[test]
    fn ranks_case_insensitive_matches_and_keeps_stable_ties() {
        let candidates = [
            window(1, "A distant B", "Work", "notes.exe"),
            window(2, "AB", "Web", "brave.exe"),
            window(3, "aB", "Web", "brave.exe"),
        ];
        assert_eq!(ranked(&candidates, " ab "), vec![1, 2, 0]);
        assert_eq!(ranked(&candidates, "BRAVE web"), vec![1, 2]);
        assert_eq!(ranked(&candidates, "zzz"), Vec::<usize>::new());
        assert_eq!(ranked(&candidates, ""), vec![0, 1, 2]);
    }

    #[test]
    fn shortcut_hints_follow_modifier_order_and_use_readable_keys() {
        for (binding, expected) in [
            ("shift+alt+ctrl+win+left", "Ctrl+Alt+Shift+Win+←"),
            ("ctrl+alt+space", "Ctrl+Alt+Space"),
            ("alt+period", "Alt+."),
            ("f24", "F24"),
        ] {
            assert_eq!(key_hint(binding.parse().unwrap()), expected);
        }
    }

    #[test]
    fn selection_wraps_in_both_directions_and_handles_empty_results() {
        assert_eq!(move_selection(0, 0, true), 0);
        assert_eq!(move_selection(0, 1, false), 0);
        assert_eq!(move_selection(0, 3, true), 2);
        assert_eq!(move_selection(2, 3, false), 0);
        assert_eq!(move_selection(1, 3, true), 0);
        assert_eq!(move_selection(1, 3, false), 2);
    }
}
