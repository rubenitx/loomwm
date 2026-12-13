use loom_config::Config;

#[test]
fn layout_defaults_overrides_and_animations_parse_without_changing_other_settings() {
    let config: Config = r#"
[layout]
default = "dwindle"
[animations]
enabled = false
duration_ms = 80
[[workspaces]]
name = "web"
layout = "niri"
[[workspaces]]
name = "code"
"#
    .parse()
    .unwrap();
    use loom_core::{LayoutKind, World};
    assert_eq!(config.layout.gap, Config::default().layout.gap);
    assert!(!config.animations.enabled);
    assert_eq!(config.animations.duration_ms, 80);
    let world = World::new(config.layout, config.workspaces);
    let snapshot = world.snapshot();
    assert_eq!(snapshot.workspaces[0].layout, LayoutKind::Niri);
    assert_eq!(snapshot.workspaces[1].layout, LayoutKind::Dwindle);

    let defaults = Config::default();
    assert!(defaults.animations.enabled);
    assert_eq!(defaults.animations.duration_ms, 160);
    assert!(Config::default().keybindings.iter().any(|binding| {
        binding.name == "alt+shift+l" && binding.command.to_string() == "toggle-layout"
    }));
    assert!(
        "[layout]\ndefault = \"grid\""
            .parse::<Config>()
            .unwrap_err()
            .to_string()
            .contains("grid")
    );
    assert!(
        "[[workspaces]]\nname = \"code\"\nlayout = \"grid\""
            .parse::<Config>()
            .unwrap_err()
            .to_string()
            .contains("grid")
    );
}
