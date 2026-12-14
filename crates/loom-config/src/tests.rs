use super::*;

#[test]
fn configures_scratchpad_labels_and_opt_in_quake() {
    let defaults = Config::default();
    assert!(defaults.scratchpads.labels.is_empty());
    assert!(defaults.quake.command.is_empty());
    assert_eq!(defaults.quake.height, 0.45);
    assert!(!defaults.keybindings.iter().any(|binding| {
        matches!(
            binding.command,
            Command::Scratchpad(_) | Command::ScratchpadAssign(_)
        )
    }));

    let custom: Config = r#"
        [scratchpads]
        labels = { "1" = "Notes", "10" = "Music" }
        [quake]
        command = "wezterm-gui.exe"
        height = 1.0
        [keybindings]
        "ctrl+shift+1" = "scratchpad 1"
    "#
    .parse()
    .unwrap();
    assert_eq!(
        custom.scratchpads.labels,
        [(1, "Notes".into()), (10, "Music".into())].into()
    );
    assert_eq!(custom.quake.command, "wezterm-gui.exe");
    assert_eq!(custom.quake.height, 1.0);
    assert_eq!(custom.keybindings.len(), 1);
    assert_eq!(custom.keybindings[0].command, Command::Scratchpad(1));

    for slot in ["0", "11", "foo"] {
        let config = format!("[scratchpads]\nlabels = {{ {slot:?} = \"Notes\" }}");
        assert_eq!(
            config.parse::<Config>().unwrap_err().to_string(),
            format!("invalid scratchpad label slot: {slot:?} (expected 1..=10)")
        );
    }
    for (input, message) in [("0.0", "0"), ("1.1", "1.1"), ("nan", "NaN")] {
        assert_eq!(
            format!("[quake]\nheight = {input}")
                .parse::<Config>()
                .unwrap_err()
                .to_string(),
            format!("invalid quake.height: {message} (expected 0 < height <= 1)")
        );
    }
}

#[test]
fn parses_opt_in_dimming_with_the_default_strength() {
    let default = "".parse::<Config>().unwrap().dim;
    assert!(!default.enabled);
    assert_eq!(default.strength, 0.05);
    let partial = "[dim]\nenabled = true".parse::<Config>().unwrap().dim;
    assert!(partial.enabled);
    assert_eq!(partial.strength, 0.05);
    let custom = "[dim]\nstrength = 0.4".parse::<Config>().unwrap().dim;
    assert!(!custom.enabled);
    assert_eq!(custom.strength, 0.4);
}

#[test]
fn launcher_windows_are_ignored_even_with_an_existing_config() {
    for config in [Config::default(), "[bar]\nenabled = false".parse().unwrap()] {
        for executable in [
            "Raycast.exe",
            "PowerToys.PowerLauncher.exe",
            "Microsoft.CmdPal.UI.exe",
            "Flow.Launcher.exe",
            "keypirinha.exe",
            "Listary.exe",
            "SearchHost.exe",
            "SearchApp.exe",
            "SearchUI.exe",
            "StartMenuExperienceHost.exe",
        ] {
            let path = format!(r"C:\Program Files\{executable}");
            assert_eq!(
                config.match_rules(&path, "", "").ignore,
                Some(true),
                "{path}"
            );
        }
        assert_eq!(config.match_rules("Explorer.exe", "", "").ignore, None);
    }
}

#[test]
fn documented_file_matches_defaults_and_has_every_binding() {
    let parsed = Config::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("default.toml")).unwrap();
    assert_eq!(parsed.rules, default_rules());
    assert_eq!(
        Config {
            rules: Vec::new(),
            ..parsed.clone()
        },
        Config::default()
    );
    let expected = [
        ("alt+1", "workspace 1"),
        ("alt+shift+1", "move-to-workspace 1"),
        ("ctrl+alt+1", "focus-column 1"),
        ("alt+2", "workspace 2"),
        ("alt+shift+2", "move-to-workspace 2"),
        ("ctrl+alt+2", "focus-column 2"),
        ("alt+3", "workspace 3"),
        ("alt+shift+3", "move-to-workspace 3"),
        ("ctrl+alt+3", "focus-column 3"),
        ("alt+4", "workspace 4"),
        ("alt+shift+4", "move-to-workspace 4"),
        ("ctrl+alt+4", "focus-column 4"),
        ("alt+5", "workspace 5"),
        ("alt+shift+5", "move-to-workspace 5"),
        ("ctrl+alt+5", "focus-column 5"),
        ("alt+6", "workspace 6"),
        ("alt+shift+6", "move-to-workspace 6"),
        ("ctrl+alt+6", "focus-column 6"),
        ("alt+7", "workspace 7"),
        ("alt+shift+7", "move-to-workspace 7"),
        ("ctrl+alt+7", "focus-column 7"),
        ("alt+8", "workspace 8"),
        ("alt+shift+8", "move-to-workspace 8"),
        ("ctrl+alt+8", "focus-column 8"),
        ("alt+9", "workspace 9"),
        ("alt+shift+9", "move-to-workspace 9"),
        ("ctrl+alt+9", "focus-column 9"),
        ("alt+left", "focus left"),
        ("alt+shift+left", "move left"),
        ("alt+right", "focus right"),
        ("alt+shift+right", "move right"),
        ("alt+up", "focus up"),
        ("alt+shift+up", "move up"),
        ("alt+down", "focus down"),
        ("alt+shift+down", "move down"),
        ("alt+home", "focus-first"),
        ("alt+end", "focus-last"),
        ("ctrl+alt+shift+left", "move-column left"),
        ("ctrl+alt+shift+right", "move-column right"),
        ("ctrl+alt+home", "move-column first"),
        ("ctrl+alt+end", "move-column last"),
        ("alt+period", "cycle-width next"),
        ("alt+comma", "cycle-width prev"),
        ("alt+minus", "resize -0.05"),
        ("alt+equal", "resize +0.05"),
        ("alt+shift+f", "toggle-full-width"),
        ("alt+enter", "toggle-fullscreen"),
        ("alt+shift+space", "toggle-floating"),
        ("alt+shift+b", "balance"),
        ("alt+c", "center"),
        ("ctrl+alt+z", "workspace back"),
        ("ctrl+alt+shift+up", "move-to-workspace prev"),
        ("ctrl+alt+shift+down", "move-to-workspace next"),
        ("ctrl+win+tab", "focus-monitor next"),
        ("alt+shift+q", "close"),
        ("alt+shift+r", "reload"),
        ("alt+shift+e", "quit"),
        ("ctrl+alt+space", "toggle-palette"),
        ("alt+shift+o", "toggle-overview"),
        ("alt+shift+l", "toggle-layout"),
        ("alt+backquote", "window-switcher next"),
        ("ctrl+alt+backquote", "toggle-quake"),
        ("alt+shift+backquote", "window-switcher prev"),
    ];
    assert_eq!(parsed.keybindings.len(), expected.len());
    for (key, command) in expected {
        assert!(
            parsed
                .keybindings
                .iter()
                .any(|binding| binding.hotkey == key.parse().unwrap()
                    && binding.command == command.parse().unwrap()),
            "{key}"
        );
    }
    assert_eq!(
        parsed
            .workspaces
            .iter()
            .map(|w| (w.name.clone(), w.monitor))
            .collect::<Vec<_>>(),
        (1..=9).map(|i| (i.to_string(), None)).collect::<Vec<_>>()
    );
    assert_eq!(parsed.layout, LayoutSettings::default());
    assert_eq!(
        parsed.bar,
        BarConfig {
            enabled: true,
            height: 32,
            show_labels: true,
            hide_empty_workspaces: false,
            background_opacity: 0.91,
            accent: "#17fff9".into(),
            show_clock: true,
            show_focused_title: true,
            show_stats: true,
            ..BarConfig::default()
        }
    );
    assert_eq!(
        parsed.border,
        BorderConfig {
            enabled: true,
            color: "#17fff9".into(),
            width: 1,
        }
    );
}

#[test]
fn workspace_labels_are_optional_and_commands_keep_using_names() {
    use loom_core::{MonitorId, MonitorInfo, Rect, World};

    let config = Config::from_str(
        "[[workspaces]]\nname = \"1\"\nlabel = \"Web\"\n[[workspaces]]\nname = \"2\"",
    )
    .unwrap();
    let mut world = World::new(config.layout, config.workspaces);
    let bounds = Rect::new(0, 0, 1920, 1080);
    world.set_monitors(vec![MonitorInfo {
        id: MonitorId(10),
        name: "primary".into(),
        bounds,
        work_area: bounds,
    }]);
    let snapshot = world.snapshot();
    assert_eq!(snapshot.workspaces[0].label.as_deref(), Some("Web"));
    assert_eq!(snapshot.workspaces[1].label, None);
    world.execute(&"workspace 2".parse().unwrap());
    world.execute(&"workspace Web".parse().unwrap());
    assert_eq!(world.snapshot().monitors[0].active_workspace, "2");
    world.execute(&"workspace 1".parse().unwrap());
    assert_eq!(world.snapshot().monitors[0].active_workspace, "1");
}

#[test]
fn partial_sections_override_only_specified_values() {
    assert_eq!("".parse::<Config>().unwrap(), Config::default());
    let parsed = Config::from_str(
        r#"
        [layout]
        gap = 24
        default_width = 0.6
        width_presets = [0.2, 0.6, 0.8]
        single_window_fill = false
        center = "on-overflow"
        [bar]
        enabled = false
        [border]
        enabled = false
        [[workspaces]]
        name = "coding"
        monitor = 1
        [keybindings]
        "alt+shift+1" = "move-to-workspace 1"
    "#,
    )
    .unwrap();
    assert_eq!(
        parsed.layout,
        LayoutSettings {
            default_layout: loom_core::LayoutKind::Niri,
            gap: 24,
            outer_gap: None,
            default_width: 0.6,
            width_presets: vec![0.2, 0.6, 0.8],
            single_window_fill: false,
            center: CenterMode::OnOverflow
        }
    );
    assert_eq!(
        Config::from_str("[layout]\ncenter = \"always\"")
            .unwrap()
            .layout
            .center,
        CenterMode::Always
    );
    assert!(!parsed.bar.enabled);
    assert!(parsed.bar.show_clock);
    assert!(!parsed.border.enabled);
    assert_eq!(parsed.border.color, "#17fff9");
    assert_eq!(
        parsed.workspaces,
        [WorkspaceConfig {
            layout: None,
            name: "coding".into(),
            label: None,
            monitor: Some(1)
        }]
    );
    assert_eq!(parsed.keybindings.len(), 1);
    assert_eq!(
        parsed.keybindings[0].command.to_string(),
        "move-to-workspace 1"
    );
    assert!(
        Config::from_str("[keybindings]")
            .unwrap()
            .keybindings
            .is_empty()
    );
}

#[test]
fn hotkeys_parse_all_key_families_and_modifiers() {
    for c in 'a'..='z' {
        assert_eq!(c.to_string().parse::<Hotkey>().unwrap().key, Key::Letter(c));
    }
    for n in 0..=9 {
        assert_eq!(n.to_string().parse::<Hotkey>().unwrap().key, Key::Digit(n));
    }
    for n in 1..=24 {
        assert_eq!(
            format!("f{n}").parse::<Hotkey>().unwrap().key,
            Key::Function(n)
        );
    }
    use Key::*;
    let keys = [
        ("left", Left),
        ("right", Right),
        ("up", Up),
        ("down", Down),
        ("home", Home),
        ("end", End),
        ("enter", Enter),
        ("space", Space),
        ("tab", Tab),
        ("escape", Escape),
        ("backspace", Backspace),
        ("minus", Minus),
        ("equal", Equal),
        ("comma", Comma),
        ("period", Period),
        ("backquote", Backquote),
        ("slash", Slash),
        ("semicolon", Semicolon),
        ("quote", Quote),
        ("bracketleft", BracketLeft),
        ("bracketright", BracketRight),
        ("backslash", Backslash),
        ("pageup", PageUp),
        ("pagedown", PageDown),
    ];
    for (name, key) in keys {
        assert_eq!(
            format!("alt+ctrl+shift+win+{name}").parse(),
            Ok(Hotkey {
                mods: Modifiers {
                    alt: true,
                    ctrl: true,
                    shift: true,
                    win: true
                },
                key
            })
        );
    }
}

#[test]
fn rejects_hotkeys_and_commands_with_the_offending_input() {
    for (input, invalid) in [
        ("alt+F25", "F25"),
        ("alt+f0", "f0"),
        ("alt+bad-key", "bad-key"),
        ("wrong+a", "wrong"),
        ("alt+alt+a", "alt"),
        ("ctrl+", "\"\""),
        ("alt+a+b", "a"),
    ] {
        assert!(
            input
                .parse::<Hotkey>()
                .unwrap_err()
                .to_string()
                .contains(invalid)
        );
    }
    let error = Config::from_str("[keybindings]\n\"alt+z\" = \"not-a-command\"")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("alt+z") && error.contains("not-a-command"),
        "{error}"
    );
    let error = Config::from_str("[layout]\ncenter = \"somewhere\"")
        .unwrap_err()
        .to_string();
    assert!(error.contains("somewhere"), "{error}");
}

#[test]
fn ignore_and_float_can_be_configured_independently() {
    let config: Config = r#"
        [[rules]]
        match_class = "editor"
        float = true
        ignore = false
        [[rules]]
        match_title = "debug"
        ignore = true
    "#
    .parse()
    .unwrap();
    assert_eq!(config.match_rules("", "Editor", "Debug").float, Some(true));
    assert_eq!(
        config.match_rules("", "Editor", "Debug").ignore,
        Some(false)
    );
    assert_eq!(
        config.match_rules("", "Terminal", "Debug").ignore,
        Some(true)
    );
    assert_eq!(config.match_rules("", "Terminal", "Regular").ignore, None);
}

#[test]
fn every_rule_predicate_must_match_and_first_match_wins_per_field() {
    let config = Config::from_str(
        r#"
        [[rules]]
        match_class = "editor"
        match_process = "tool.exe"
        match_title = "draft"
        float = false
        [[rules]]
        match_title = "DRAFT"
        float = true
        workspace = "3"
        [[rules]]
        match_process = "TOOL.EXE"
        width = 0.33
        workspace = "4"
        [[rules]]
        width = 0.7
    "#,
    )
    .unwrap();
    assert_eq!(
        config.match_rules("C:\\Tool.EXE", "SomeEditor", "A Draft"),
        RuleMatch {
            float: Some(false),
            ignore: None,
            workspace: Some("3"),
            width: Some(0.33)
        }
    );
    assert_eq!(
        config
            .match_rules("C:\\Tool.EXE", "OtherClass", "A Draft")
            .float,
        Some(true)
    );
    assert_eq!(
        config
            .match_rules("OTHER.EXE", "SomeEditor", "A Draft")
            .width,
        Some(0.7)
    );
    assert_eq!(
        config.match_rules("C:\\Tool.EXE", "SomeEditor", "Final"),
        RuleMatch {
            float: None,
            ignore: None,
            workspace: Some("4"),
            width: Some(0.33)
        }
    );
    assert_eq!(
        Config::default().match_rules("", "", ""),
        RuleMatch::default()
    );
}

#[test]
fn match_process_looks_at_the_executable_name_not_the_folders() {
    let config: Config = r#"
        [[rules]]
        match_process = "rio"
        workspace = "2"
    "#
    .parse()
    .unwrap();
    let folder_only = config.match_rules(r"C:\Users\me\Escritorio\tool.exe", "", "");
    assert_eq!(folder_only.workspace, None);
    let exe = config.match_rules(r"C:\Program Files\Rio\rio.exe", "", "");
    assert_eq!(exe.workspace, Some("2"));
}

#[test]
fn input_defaults_to_off() {
    let input = Config::default().input;
    assert_eq!(input, "".parse::<Config>().unwrap().input);
    assert_eq!(input.double_tap_ms, 300);
    assert!(!input.invert_wheel && !input.invert_horizontal_wheel);
    assert!(input.remap.is_empty());
    assert!(Config::default().double_taps.is_empty());
}

#[test]
fn parses_the_input_table_and_remaps() {
    let config: Config = r#"
        [input]
        double_tap_ms = 250
        invert_wheel = true
        invert_horizontal_wheel = true
        [input.remap]
        "capslock" = "ctrl"
        "RAlt" = "f13"
        "insert" = "RWin"
    "#
    .parse()
    .unwrap();
    assert_eq!(config.input.double_tap_ms, 250);
    assert!(config.input.invert_wheel && config.input.invert_horizontal_wheel);
    let remap = |from, to| Remap {
        from,
        to,
        tap: None,
    };
    assert_eq!(
        config.input.remap,
        [
            remap(RemapKey::RAlt, RemapKey::Key(Key::Function(13))),
            remap(RemapKey::CapsLock, RemapKey::LCtrl),
            remap(RemapKey::Insert, RemapKey::RWin),
        ]
    );
}

#[test]
fn malformed_remap_values_name_the_key_and_both_expected_shapes() {
    for value in [
        "7",
        "[]",
        "{ tap = \"escape\" }",
        "{ hold = \"ctrl\" }",
        "{ tap = false, hold = \"ctrl\" }",
        "{ tap = \"escape\", hold = \"ctrl\", extra = true }",
    ] {
        let config = format!("[input.remap]\ncapslock = {value}");
        let error = config.parse::<Config>().unwrap_err();
        assert_eq!(
            error.to_string(),
            "input.remap \"capslock\": expected a string or a table with string tap and hold keys",
            "{value}"
        );
    }
}

#[test]
fn every_documented_remap_key_name_parses() {
    for name in [
        "a",
        "0",
        "f24",
        "space",
        "backquote",
        "capslock",
        "lctrl",
        "rctrl",
        "lalt",
        "ralt",
        "lshift",
        "rshift",
        "lwin",
        "rwin",
        "apps",
        "insert",
        "delete",
        "printscreen",
        "scrolllock",
        "pause",
        "numlock",
        "ctrl",
        "alt",
        "shift",
        "win",
    ] {
        assert!(name.parse::<RemapKey>().is_ok(), "{name}");
    }
}

#[test]
fn rejects_bad_input_config_naming_the_key() {
    for (input, message) in [
        (
            "[input.remap]\n\"capslok\" = \"ctrl\"",
            "input.remap \"capslok\": invalid key name: \"capslok\"",
        ),
        (
            "[input.remap]\n\"capslock\" = \"hyper\"",
            "input.remap \"capslock\": invalid key name: \"hyper\"",
        ),
        (
            "[input.remap]\n\"capslock\" = \"ctrl\"\n\"CapsLock\" = \"alt\"",
            "input.remap \"capslock\": key is remapped twice",
        ),
        (
            "[input]\ndouble_tap_ms = 10",
            "invalid input.double_tap_ms: 10 (expected 50..=2000)",
        ),
    ] {
        let error = input.parse::<Config>().unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn double_tap_bindings_sit_beside_hotkeys() {
    let config: Config = r#"
        [keybindings]
        "double-ctrl" = "toggle-palette"
        "Double-Shift" = "toggle-overview"
        "alt+1" = "workspace 1"
    "#
    .parse()
    .unwrap();
    assert_eq!(config.keybindings.len(), 1);
    assert_eq!(
        config
            .double_taps
            .iter()
            .map(|b| (b.name.as_str(), b.modifier, b.command.clone()))
            .collect::<Vec<_>>(),
        [
            (
                "Double-Shift",
                DoubleTapModifier::Shift,
                Command::ToggleOverview
            ),
            (
                "double-ctrl",
                DoubleTapModifier::Ctrl,
                Command::TogglePalette
            ),
        ]
    );
    for (input, message) in [
        (
            "\"double-ctrl\" = \"toggle-palette\"\n\"DOUBLE-CTRL\" = \"close\"",
            "duplicate hotkey for binding",
        ),
        (
            "\"double-hyper\" = \"close\"",
            "binding \"double-hyper\": invalid double-tap modifier: \"hyper\"",
        ),
        ("\"double-ctrl\" = \"nope\"", "binding \"double-ctrl\""),
    ] {
        let error = format!("[keybindings]\n{input}")
            .parse::<Config>()
            .unwrap_err()
            .to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn insights_are_on_by_default_can_be_turned_off_and_reject_unknown_keys() {
    assert!(Config::default().insights.enabled);
    assert!("".parse::<Config>().unwrap().insights.enabled);
    assert!(
        !"[insights]\nenabled = false"
            .parse::<Config>()
            .unwrap()
            .insights
            .enabled
    );
    let error = "[insights]\nupload = true".parse::<Config>().unwrap_err();
    assert!(error.to_string().contains("upload"), "{error}");
}

#[test]
fn a_user_rule_can_override_a_built_in_launcher_exclusion() {
    let config: Config = "[[rules]]\nmatch_process = \"Listary.exe\"\nignore = false"
        .parse()
        .unwrap();
    assert_eq!(
        config
            .match_rules(r"C:\Program Files\Listary.exe", "", "")
            .ignore,
        Some(false)
    );
    assert_eq!(
        config.match_rules(r"C:\Raycast\Raycast.exe", "", "").ignore,
        Some(true)
    );
}
