//! Translation between the daemon and the GPUI bar.

use loom_bar::{BarConfig, BarModel, WindowMeta};

const DEFAULT_ACCENT: u32 = 0x17fff9;

/// Parses `#rrggbb` (or `rrggbb`) into `0xRRGGBB`, falling back to the default accent.
pub fn accent_rgb(value: &str) -> u32 {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return DEFAULT_ACCENT;
    }
    u32::from_str_radix(hex, 16).unwrap_or(DEFAULT_ACCENT)
}

pub fn bar_config(config: &loom_config::BarConfig) -> BarConfig {
    BarConfig {
        height: config.height,
        show_labels: config.show_labels,
        hide_empty_workspaces: config.hide_empty_workspaces,
        background_opacity: config.background_opacity,
        accent: accent_rgb(&config.accent),
        show_clock: config.show_clock,
        show_focused_title: config.show_focused_title,
        show_stats: config.show_stats,
    }
}

pub fn bar_model(update: loom_win32::daemon::Update) -> BarModel {
    BarModel {
        snapshot: update.snapshot,
        palette_requests: update.palette_requests,
        overview_requests: update.overview_requests,
        switcher_requests: update.switcher_requests,
        recent_windows: update.recent_windows,
        managed_foreground: update.managed_foreground,
        bindings: update.bindings,
        windows: update
            .windows
            .into_iter()
            .map(|(id, meta)| {
                (
                    id,
                    WindowMeta {
                        title: meta.title,
                        process_path: meta.process_path.into(),
                    },
                )
            })
            .collect(),
    }
}

#[cfg(windows)]
pub fn send_action(
    commands: &loom_win32::daemon::CommandSender,
    action: loom_bar::BarAction,
) -> loom_win32::Result<()> {
    use loom_bar::BarAction;
    use loom_core::{Command, WorkspaceTarget};

    match action {
        BarAction::SwitchWorkspace(name) => {
            commands.send(Command::Workspace(WorkspaceTarget::Named(name)))
        }
        BarAction::FocusWindow(id) => commands.focus_window(id),
        BarAction::Run(command) => commands.send(command),
        BarAction::OverlayVisibility(visible) => commands.set_overlay_visible(visible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_model_carries_overlay_requests_and_configured_bindings() {
        let id = loom_core::WindowId(42);
        let snapshot = loom_core::Snapshot {
            monitors: vec![],
            workspaces: vec![],
            focused_window: Some(id),
            scratchpads: vec![],
        };
        let path = r"C:\Windows\notepad.exe";
        let bindings = std::sync::Arc::from(loom_config::Config::default().keybindings);
        let model = bar_model(loom_win32::daemon::Update {
            snapshot: snapshot.clone(),
            windows: [(
                id,
                loom_win32::daemon::WindowMeta {
                    title: "Notes".into(),
                    process_path: path.into(),
                },
            )]
            .into(),
            palette_requests: 2,
            overview_requests: 3,
            switcher_requests: [4, 5],
            recent_windows: vec![id],
            managed_foreground: Some(id),
            bindings: std::sync::Arc::clone(&bindings),
        });
        assert_eq!(model.snapshot, snapshot);
        assert_eq!(
            model.windows[&id],
            WindowMeta {
                title: "Notes".into(),
                process_path: path.into()
            }
        );
        assert_eq!(model.palette_requests, 2);
        assert_eq!(model.overview_requests, 3);
        assert_eq!(model.switcher_requests, [4, 5]);
        assert_eq!(model.recent_windows, [id]);
        assert_eq!(model.managed_foreground, Some(id));
        assert!(std::sync::Arc::ptr_eq(&model.bindings, &bindings));
    }

    #[test]
    fn accent_accepts_hex_with_or_without_hash() {
        assert_eq!(accent_rgb("#ff8800"), 0xff8800);
        assert_eq!(accent_rgb("00aaff"), 0x00aaff);
    }

    #[test]
    fn invalid_accent_falls_back_to_default() {
        assert_eq!(accent_rgb("teal"), DEFAULT_ACCENT);
        assert_eq!(accent_rgb("#12345"), DEFAULT_ACCENT);
        assert_eq!(accent_rgb("#gggggg"), DEFAULT_ACCENT);
    }

    #[test]
    fn bar_config_carries_every_setting() {
        let config = loom_config::Config::default().bar;
        let bar = bar_config(&config);
        assert_eq!(bar.height, config.height);
        assert_eq!(bar.accent, DEFAULT_ACCENT);
        assert_eq!(bar.show_clock, config.show_clock);
        assert_eq!(bar.background_opacity, config.background_opacity);
    }
}
