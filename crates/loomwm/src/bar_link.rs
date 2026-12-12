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

/// Applies one settings edit to the config file, or returns the message to show the user.
pub fn apply_edit(path: &std::path::Path, edit: &loom_config::ConfigEdit) -> loom_bar::EditOutcome {
    loom_config::ConfigEditor::update_file(path, std::slice::from_ref(edit))
        .map_err(|error| error.to_string())
}

pub fn bar_model(update: loom_win32::daemon::Update) -> BarModel {
    BarModel {
        snapshot: update.snapshot,
        palette_requests: update.palette_requests,
        overview_requests: update.overview_requests,
        welcome_requests: update.welcome_requests,
        settings_requests: update.settings_requests,
        config: update.config,
        switcher_requests: update.switcher_requests,
        recent_windows: update.recent_windows,
        managed_foreground: update.managed_foreground,
        bindings: update.bindings,
        windows: update
            .windows
            .iter()
            .map(|(&id, meta)| {
                (
                    id,
                    WindowMeta {
                        title: meta.title.clone(),
                        process_path: (&meta.process_path).into(),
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
        BarAction::CaptureKeys(capture) => commands.set_key_capture(capture),
        // Edits are applied by the action thread, which owns the config path.
        BarAction::EditConfig(_) => Ok(()),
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
            windows: std::collections::HashMap::from([(
                id,
                loom_win32::daemon::WindowMeta {
                    title: "Notes".into(),
                    process_path: path.into(),
                },
            )])
            .into(),
            palette_requests: 2,
            overview_requests: 3,
            welcome_requests: 6,
            settings_requests: 7,
            config: Default::default(),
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
        assert_eq!((model.welcome_requests, model.settings_requests), (6, 7));
        assert_eq!(*model.config, loom_config::Config::default());
        assert_eq!(model.switcher_requests, [4, 5]);
        assert_eq!(model.recent_windows, [id]);
        assert_eq!(model.managed_foreground, Some(id));
        assert!(std::sync::Arc::ptr_eq(&model.bindings, &bindings));
    }

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(text: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("loomwm-edit-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("config.toml");
            std::fs::write(&path, text).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[test]
    fn a_valid_edit_is_written_and_an_invalid_one_returns_its_error_and_changes_nothing() {
        use loom_config::ConfigEdit;

        let text = "[bar]\naccent = \"#17fff9\" # glow\n";
        let scratch = Scratch::new(text);
        assert_eq!(
            apply_edit(&scratch.0, &ConfigEdit::Accent("#F43888".into())),
            Ok(())
        );
        assert_eq!(
            std::fs::read_to_string(&scratch.0).unwrap(),
            "[bar]\naccent = \"#f43888\" # glow\n"
        );
        let error = apply_edit(&scratch.0, &ConfigEdit::Accent("teal".into())).unwrap_err();
        assert!(error.contains("invalid color"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&scratch.0).unwrap(),
            "[bar]\naccent = \"#f43888\" # glow\n"
        );
        let missing = scratch.0.with_file_name("missing.toml");
        assert!(apply_edit(&missing, &ConfigEdit::WelcomeDone(true)).is_err());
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
