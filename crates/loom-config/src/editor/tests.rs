use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

use super::*;
use crate::{DEFAULT_TOML, DoubleTapModifier, Remap};

const COMMENTED: &str = "\
# my config
[layout]
gap = 16   # breathing room
default = \"niri\" # or dwindle

[bar]
accent = \"#17fff9\"   # the glow
show_clock = true

[keybindings]
# navigation
\"alt+left\" = \"focus left\" # go left
\"Shift+Alt+Q\" = \"close\"
";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "loom-config-editor-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, text: &str) -> PathBuf {
        let path = self.0.join("config.toml");
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn edited(text: &str, edit: &ConfigEdit) -> Config {
    let mut editor = ConfigEditor::parse(text).unwrap();
    editor.apply(edit).unwrap();
    editor.text().parse().unwrap()
}

fn hotkey(text: &str) -> Hotkey {
    text.parse().unwrap()
}

#[test]
fn comments_and_formatting_survive_an_edit() {
    let mut editor = ConfigEditor::parse(COMMENTED).unwrap();
    editor.apply(&ConfigEdit::LayoutGap(24)).unwrap();
    editor.apply(&ConfigEdit::Accent("#F43888".into())).unwrap();
    assert_eq!(
        editor.text(),
        COMMENTED
            .replace("gap = 16   # breathing room", "gap = 24   # breathing room")
            .replace(
                "accent = \"#17fff9\"   # the glow",
                "accent = \"#f43888\"   # the glow"
            )
    );
}

#[test]
fn editing_the_embedded_default_changes_only_the_edited_line() {
    let mut editor = ConfigEditor::parse(DEFAULT_TOML).unwrap();
    editor
        .apply(&ConfigEdit::Bar(BarToggle::ShowStats, false))
        .unwrap();
    let before: Vec<_> = DEFAULT_TOML.lines().collect();
    let after = editor.text();
    let after: Vec<_> = after.lines().collect();
    assert_eq!(before.len(), after.len());
    let changed: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
    assert_eq!(
        changed,
        [(
            &"show_stats = true # CPU, RAM and battery",
            &"show_stats = false # CPU, RAM and battery"
        )]
    );
}

#[test]
fn every_edit_is_written_and_mirrored_by_apply_edit() {
    let edits = [
        ConfigEdit::Accent("#AE9BFF".into()),
        ConfigEdit::BorderColor("87e6b4".into()),
        ConfigEdit::BorderEnabled(false),
        ConfigEdit::Bar(BarToggle::Enabled, false),
        ConfigEdit::Bar(BarToggle::ShowLabels, false),
        ConfigEdit::Bar(BarToggle::HideEmptyWorkspaces, true),
        ConfigEdit::Bar(BarToggle::ShowClock, false),
        ConfigEdit::Bar(BarToggle::ShowFocusedTitle, false),
        ConfigEdit::Bar(BarToggle::ShowStats, false),
        ConfigEdit::LayoutDefault(LayoutKind::Dwindle),
        ConfigEdit::LayoutGap(0),
        ConfigEdit::LayoutOuterGap(27),
        ConfigEdit::BarModuleLayout(crate::BarModules([
            vec![crate::BarModule::Date],
            vec![],
            vec![crate::BarModule::FocusedTitle, crate::BarModule::Cpu],
        ])),
        ConfigEdit::BarHiddenMonitors(vec![0, 3]),
        ConfigEdit::BarHeight(54),
        ConfigEdit::BarRadius(15),
        ConfigEdit::BarOpacity(0.7),
        ConfigEdit::BarBlur(true),
        ConfigEdit::BarFontSize(14),
        ConfigEdit::BarIconSize(20),
        ConfigEdit::WorkspaceLabelMode(crate::WorkspaceLabel::Name),
        ConfigEdit::BarIcons(false),
        ConfigEdit::BarMaxIcons(Some(3)),
        ConfigEdit::BarMaxIcons(None),
        ConfigEdit::BarClockFormat(crate::ClockFormat::Hour12),
        ConfigEdit::BarClockSeconds(true),
        ConfigEdit::BarDateFormat(crate::DateFormat::Iso),
        ConfigEdit::BorderWidth(5),
        ConfigEdit::DimStrength(0.4),
        ConfigEdit::AnimationSpeed(1.75),
        ConfigEdit::AnimationsEnabled(false),
        ConfigEdit::DimEnabled(true),
        ConfigEdit::DoubleTapMs(450),
        ConfigEdit::InvertWheel(true),
        ConfigEdit::InvertHorizontalWheel(true),
        ConfigEdit::SetRemap {
            from: "capslock".into(),
            to: "ctrl".into(),
        },
        ConfigEdit::TaskbarStyle(TaskbarStyle::Acrylic),
        ConfigEdit::TaskbarColor("#11223344".into()),
        ConfigEdit::TaskbarHide(true),
        ConfigEdit::SetKeybinding {
            hotkey: hotkey("ctrl+alt+p"),
            command: Command::TogglePalette,
        },
        ConfigEdit::SetKeybinding {
            hotkey: hotkey("alt+1"),
            command: Command::Settings,
        },
        ConfigEdit::UnsetKeybinding(hotkey("alt+shift+q")),
        ConfigEdit::WelcomeDone(true),
        ConfigEdit::InsightsEnabled(false),
        ConfigEdit::Batch(vec![
            ConfigEdit::LayoutGap(8),
            ConfigEdit::WelcomeDone(true),
        ]),
    ];
    for base in [DEFAULT_TOML, "", COMMENTED] {
        for edit in &edits {
            let mut mirrored: Config = base.parse().unwrap();
            mirrored.apply_edit(edit);
            let written = edited(base, edit);
            assert_eq!(written, mirrored, "{edit:?} on {base:?}");
        }
    }
}

#[test]
fn edits_land_in_the_expected_settings() {
    let config = edited(DEFAULT_TOML, &ConfigEdit::Accent("#F43888".into()));
    assert_eq!(config.bar.accent, "#f43888");
    let config = edited(
        DEFAULT_TOML,
        &ConfigEdit::LayoutDefault(LayoutKind::Dwindle),
    );
    assert_eq!(config.layout.default_layout, LayoutKind::Dwindle);
    let config = edited("", &ConfigEdit::TaskbarStyle(TaskbarStyle::Blur));
    assert_eq!(config.taskbar.style, TaskbarStyle::Blur);
    let config = edited("", &ConfigEdit::DoubleTapMs(450));
    assert_eq!(config.input.double_tap_ms, 450);
    let config = edited("", &ConfigEdit::WelcomeDone(true));
    assert!(config.welcome.done);
    assert!(!Config::default().welcome.done);
    assert!(!DEFAULT_TOML.parse::<Config>().unwrap().welcome.done);
    let config = edited(DEFAULT_TOML, &ConfigEdit::InsightsEnabled(false));
    assert!(!config.insights.enabled);
    assert!(
        edited("", &ConfigEdit::InsightsEnabled(true))
            .insights
            .enabled
    );
}

#[test]
fn remaps_are_set_replaced_and_cleared_by_meaning() {
    let text = "[input.remap]\n\"ctrl\" = \"f13\" # old\n";
    let config = edited(
        text,
        &ConfigEdit::SetRemap {
            from: "LCtrl".into(),
            to: "capslock".into(),
        },
    );
    assert_eq!(
        config.input.remap,
        [Remap {
            from: "lctrl".parse().unwrap(),
            to: "capslock".parse().unwrap(),
            tap: None,
        }]
    );
    let mut editor = ConfigEditor::parse(text).unwrap();
    editor
        .apply(&ConfigEdit::ClearRemap("lctrl".into()))
        .unwrap();
    assert!(
        editor
            .text()
            .parse::<Config>()
            .unwrap()
            .input
            .remap
            .is_empty()
    );
}

#[test]
fn legacy_and_dual_role_remaps_survive_an_unrelated_edit() {
    let source = "[input.remap]\nCapsLock = { tap = \"escape\", hold = \"ctrl\" }\nrctrl = \"f13\" # keep this\n";
    let config: Config = source.parse().unwrap();
    let mut editor = ConfigEditor::parse(source).unwrap();
    editor.apply(&ConfigEdit::InvertWheel(true)).unwrap();
    let saved = editor.text();
    assert!(saved.contains("rctrl = \"f13\" # keep this"));
    assert_eq!(
        saved.parse::<Config>().unwrap().input.remap,
        config.input.remap
    );
}

#[test]
fn keybindings_are_set_rebound_and_unset_by_hotkey_meaning() {
    let mut editor = ConfigEditor::parse(COMMENTED).unwrap();
    editor
        .apply(&ConfigEdit::SetKeybinding {
            hotkey: hotkey("alt+shift+q"),
            command: Command::Quit,
        })
        .unwrap();
    editor
        .apply(&ConfigEdit::SetKeybinding {
            hotkey: hotkey("ctrl+alt+space"),
            command: Command::TogglePalette,
        })
        .unwrap();
    let text = editor.text();
    assert!(text.contains("\"Shift+Alt+Q\" = \"quit\""), "{text}");
    assert!(text.contains("\"alt+left\" = \"focus left\" # go left"));
    assert!(text.contains("\"ctrl+alt+space\" = \"toggle-palette\""));
    editor
        .apply(&ConfigEdit::UnsetKeybinding(hotkey("alt+left")))
        .unwrap();
    let config: Config = editor.text().parse().unwrap();
    assert_eq!(config.keybindings.len(), 2);
    assert_eq!(bound_command(&config.keybindings, hotkey("alt+left")), None);
}

#[test]
fn a_missing_keybindings_table_keeps_the_defaults_when_one_is_added() {
    let defaults = Config::default().keybindings;
    let config = edited(
        "[bar]\nshow_clock = false\n",
        &ConfigEdit::SetKeybinding {
            hotkey: hotkey("alt+shift+p"),
            command: Command::Settings,
        },
    );
    assert_eq!(config.keybindings.len(), defaults.len() + 1);
    assert_eq!(
        bound_command(&config.keybindings, hotkey("alt+1")),
        Some(&"workspace 1".parse().unwrap())
    );
    assert!(!config.bar.show_clock);

    let config = edited("", &ConfigEdit::UnsetKeybinding(hotkey("alt+1")));
    assert_eq!(config.keybindings.len(), defaults.len() - 1);
}

#[test]
fn bound_command_reports_the_command_a_hotkey_already_runs() {
    let bindings = Config::default().keybindings;
    assert_eq!(
        bound_command(&bindings, hotkey("Alt+Shift+1")),
        Some(&"move-to-workspace 1".parse().unwrap())
    );
    assert_eq!(bound_command(&bindings, hotkey("ctrl+shift+f12")), None);
    assert_eq!(bound_command(&[], hotkey("alt+1")), None);
}

#[test]
fn invalid_edits_are_rejected_and_leave_the_file_untouched() {
    let scratch = Scratch::new();
    let path = scratch.file(COMMENTED);
    for (edit, message) in [
        (ConfigEdit::Accent("teal".into()), "invalid color \"teal\""),
        (ConfigEdit::BorderColor("#12".into()), "invalid color"),
        (ConfigEdit::LayoutGap(500), "invalid layout.gap: 500"),
        (
            ConfigEdit::LayoutOuterGap(201),
            "invalid layout.outer_gap: 201 (expected 0..=200)",
        ),
        (
            ConfigEdit::BarModuleLayout(crate::BarModules([
                vec![crate::BarModule::Clock],
                vec![],
                vec![crate::BarModule::Clock],
            ])),
            "duplicate module \"clock\" in bar.right",
        ),
        (
            ConfigEdit::BarHiddenMonitors(vec![2, 2]),
            "duplicate monitor index 2 in bar.hidden_monitors",
        ),
        (
            ConfigEdit::BarHeight(0),
            "invalid bar.height: 0 (expected 16..=96)",
        ),
        (
            ConfigEdit::BarRadius(33),
            "invalid bar.radius: 33 (expected 0..=32)",
        ),
        (
            ConfigEdit::BarOpacity(1.5),
            "invalid bar.background_opacity: 1.5 (expected 0..=1)",
        ),
        (
            ConfigEdit::BarFontSize(7),
            "invalid bar.font_size: 7 (expected 8..=24)",
        ),
        (
            ConfigEdit::BarIconSize(25),
            "invalid bar.icon_size: 25 (expected 8..=24)",
        ),
        (
            ConfigEdit::BarMaxIcons(Some(17)),
            "invalid bar.max_icons: 17 (expected 0..=16)",
        ),
        (
            ConfigEdit::BorderWidth(9),
            "invalid border.width: 9 (expected 1..=8)",
        ),
        (
            ConfigEdit::DimStrength(2.0),
            "invalid dim.strength: 2 (expected 0..=1)",
        ),
        (
            ConfigEdit::AnimationSpeed(3.0),
            "invalid animations.speed: 3 (expected 0.5..=2)",
        ),
        (ConfigEdit::DoubleTapMs(5), "invalid input.double_tap_ms: 5"),
        (
            ConfigEdit::SetRemap {
                from: "nope".into(),
                to: "ctrl".into(),
            },
            "invalid key name: \"nope\"",
        ),
        (
            ConfigEdit::TaskbarColor("blue".into()),
            "invalid taskbar color",
        ),
        (
            ConfigEdit::Batch(vec![
                ConfigEdit::LayoutGap(4),
                ConfigEdit::Accent("nope".into()),
            ]),
            "invalid color",
        ),
    ] {
        let error = ConfigEditor::update_file(&path, std::slice::from_ref(&edit)).unwrap_err();
        assert!(error.to_string().contains(message), "{edit:?}: {error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), COMMENTED, "{edit:?}");
    }

    let mut editor = ConfigEditor::parse(COMMENTED).unwrap();
    assert!(editor.apply(&ConfigEdit::LayoutGap(999)).is_err());
    assert_eq!(editor.text(), COMMENTED);
}

#[test]
fn an_inline_table_cannot_be_edited_and_says_so() {
    let mut editor = ConfigEditor::parse("bar = { show_clock = false }\n").unwrap();
    let error = editor
        .apply(&ConfigEdit::Bar(BarToggle::ShowStats, false))
        .unwrap_err();
    assert!(error.to_string().contains("[bar] must be a regular table"));
}

#[test]
fn saving_replaces_the_file_atomically_and_leaves_no_temporary_files() {
    let scratch = Scratch::new();
    let path = scratch.file(COMMENTED);
    ConfigEditor::update_file(
        &path,
        &[ConfigEdit::WelcomeDone(true), ConfigEdit::LayoutGap(20)],
    )
    .unwrap();
    let config = Config::load(&path).unwrap();
    assert!(config.welcome.done);
    assert_eq!(config.layout.gap, 20);
    let entries: Vec<_> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["config.toml"]);

    assert!(ConfigEditor::update_file(scratch.0.join("missing.toml"), &[]).is_err());
}

#[test]
fn hotkeys_display_canonically_and_parse_back() {
    for (input, shown) in [
        ("shift+alt+ctrl+win+left", "ctrl+alt+shift+win+left"),
        ("Alt+1", "alt+1"),
        ("ctrl+alt+Space", "ctrl+alt+space"),
        ("f13", "f13"),
        ("alt+bracketleft", "alt+bracketleft"),
    ] {
        let parsed = hotkey(input);
        assert_eq!(parsed.to_string(), shown);
        assert_eq!(hotkey(shown), parsed);
    }
    assert_eq!(DoubleTapModifier::ALL.len(), 4);
}

#[test]
fn hex_colors_normalize_to_lowercase_rrggbb() {
    for (input, expected) in [
        ("#F43888", Some("#f43888")),
        ("f43888", Some("#f43888")),
        (" #ABC ", Some("#aabbcc")),
        ("#12345", None),
        ("#gggggg", None),
        ("", None),
        ("#17fff9ff", None),
    ] {
        assert_eq!(normalize_hex_rgb(input).as_deref(), expected, "{input:?}");
    }
}

#[cfg(unix)]
#[test]
fn saving_through_a_symlink_updates_the_target_and_keeps_the_link() {
    let scratch = Scratch::new();
    let target = scratch.file("[layout]\ngap = 4\n");
    let link = target.with_file_name("link.toml");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    ConfigEditor::update_file(&link, &[ConfigEdit::LayoutGap(9)]).unwrap();
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(fs::read_to_string(&target).unwrap().contains("gap = 9"));
}

#[cfg(unix)]
#[test]
fn saving_keeps_the_file_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new();
    let path = scratch.file("[layout]\ngap = 4\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    ConfigEditor::update_file(&path, &[ConfigEdit::LayoutGap(9)]).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn mouse_button_key_chord_and_command_round_trip() {
    let scratch = Scratch::new();
    let path = scratch.file(COMMENTED);
    for action in [
        MouseAction::parse_key("escape").unwrap(),
        MouseAction::parse_key("ctrl+tab").unwrap(),
        MouseAction::Command("focus left".parse().unwrap()),
    ] {
        ConfigEditor::update_file(
            &path,
            &[ConfigEdit::SetMouseButton(
                MouseButton::X1,
                Some(action.clone()),
            )],
        )
        .unwrap();
        let actual: Config = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(
            actual.input.mouse_buttons.get(&MouseButton::X1),
            Some(&action)
        );
    }
}

#[test]
fn exec_mouse_button_edit_is_rejected_without_replacing_the_previous_binding() {
    let original = "[input.mouse_buttons]\nx1 = { key = 'escape' }\n";
    let edit = ConfigEdit::SetMouseButton(
        MouseButton::X1,
        Some(MouseAction::Command("exec calc.exe".parse().unwrap())),
    );
    let scratch = Scratch::new();
    let path = scratch.file(original);
    let error = ConfigEditor::update_file(&path, std::slice::from_ref(&edit)).unwrap_err();
    assert_eq!(error.to_string(), "exec cannot be bound to a mouse button");
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    let mut config: Config = original.parse().unwrap();
    let before = config.input.clone();
    config.apply_edit(&edit);
    assert_eq!(config.input, before);
}
