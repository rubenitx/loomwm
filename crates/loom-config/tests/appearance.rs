use loom_config::{BarModule::*, BarZone, ClockFormat, Config, DateFormat, WorkspaceLabel};

#[test]
fn customization_accepts_supported_values() {
    let input = r#"
[layout]
gap = 8
outer_gap = 24
[bar]
left = ["date", "workspaces"]
center = []
right = ["battery", "clock", "cpu"]
hidden_monitors = [0, 2]
height = 48
radius = 18
background_opacity = 0.75
blur = false
font_size = 14
icon_size = 18
workspace_label = "name"
show_app_icons = false
max_icons = 2
clock_format = "12h"
clock_seconds = true
date_format = "iso"
[border]
width = 4
[dim]
strength = 0.3
[animations]
speed = 2.0
"#;
    let config: Config = input.parse().unwrap();
    let bar = &config.bar;
    let modules = bar.modules();
    assert_eq!(modules.zone(BarZone::Left), &[Date, Workspaces]);
    assert!(modules.zone(BarZone::Center).is_empty());
    assert_eq!(modules.zone(BarZone::Right), &[Battery, Clock, Cpu]);
    assert!(!bar.monitor_enabled(0));
    assert!(bar.monitor_enabled(1));
    assert!(!bar.monitor_enabled(2));
    assert_eq!(
        (bar.height, bar.radius, bar.font_size, bar.icon_size),
        (48, 18, 14, 18)
    );
    assert_eq!(bar.background_opacity, 0.75);
    assert!(!bar.blur);
    assert_eq!(bar.workspace_label, WorkspaceLabel::Name);
    assert_eq!(bar.max_icons, Some(2));
    assert!(!bar.show_app_icons);
    assert_eq!(bar.clock_format, ClockFormat::Hour12);
    assert!(bar.clock_seconds);
    assert_eq!(bar.date_format, DateFormat::Iso);
    assert_eq!(config.layout.gap, 8);
    assert_eq!(config.layout.perimeter_gap(), 24);
    assert_eq!(config.border.width, 4);
    assert_eq!(config.dim.strength, 0.3);
    assert_eq!(config.animations.speed, 2.0);
}

#[test]
fn modules_move_in_each_direction_change_zones_and_can_be_disabled_then_restored() {
    let legacy: Config = "[bar]\nshow_focused_title = false\nshow_stats = false"
        .parse()
        .unwrap();
    let mut modules = legacy.bar.modules();
    assert_eq!(modules.zone(BarZone::Left), &[]);
    assert_eq!(modules.zone(BarZone::Center), &[Workspaces]);
    assert_eq!(modules.zone(BarZone::Right), &[Clock, Date]);
    modules.place(Clock, Some((BarZone::Right, 1)));
    assert_eq!(modules.zone(BarZone::Right), &[Date, Clock]);
    modules.place(Clock, Some((BarZone::Right, 0)));
    assert_eq!(modules.zone(BarZone::Right), &[Clock, Date]);
    modules.place(Date, Some((BarZone::Left, usize::MAX)));
    assert_eq!(modules.zone(BarZone::Left), &[Date]);
    assert_eq!(modules.zone(BarZone::Right), &[Clock]);
    modules.place(Date, None);
    assert!(!modules.contains(Date));
    modules.place(Date, Some((BarZone::Center, 0)));
    assert_eq!(modules.zone(BarZone::Center), &[Date, Workspaces]);
}

#[test]
fn legacy_gap_and_border_color_load_without_rewriting_the_file() {
    let input = "[layout]\ngap = 410\n[border]\ncolor = 'purple'\nwidth = 4";
    let directory = std::env::temp_dir().join(format!("loomwm-legacy-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("config.toml");
    std::fs::write(&path, input).unwrap();
    let parsed = Config::load(&path);
    let stored = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(directory).unwrap();
    assert_eq!(stored, input);
    let config = parsed.unwrap();
    assert_eq!(config.layout.gap, 200);
    assert_eq!(config.border.color, Config::default().border.color);
    assert_eq!(config.border.width, 4);
    let negative: Config = "[layout]\ngap = -1".parse().unwrap();
    assert_eq!(negative.layout.gap, 0);
    assert!("[layout]\ngap = 'many'".parse::<Config>().is_err());
    assert!("[border]\ncolor = 123".parse::<Config>().is_err());
    assert!("[layout".parse::<Config>().is_err());
}

#[test]
fn invalid_customization_names_the_offending_key() {
    for (input, field) in [
        ("[bar]\nleft = ['clock']", "bar.right"),
        ("[bar]\nleft = ['media']", "left"),
        ("[bar]\nhidden_monitors = [2, 2]", "bar.hidden_monitors"),
        ("[bar]\nheight = 0", "bar.height"),
        ("[bar]\nradius = 33", "bar.radius"),
        ("[bar]\nbackground_opacity = nan", "bar.background_opacity"),
        ("[bar]\nfont_size = 7", "bar.font_size"),
        ("[bar]\nicon_size = 25", "bar.icon_size"),
        ("[bar]\nmax_icons = 17", "bar.max_icons"),
        ("[bar]\nclock_format = '13h'", "clock_format"),
        ("[bar]\ndate_format = 'year'", "date_format"),
        ("[bar]\nworkspace_label = 'caption'", "workspace_label"),
        ("[layout]\nouter_gap = 201", "layout.outer_gap"),
        ("[border]\nwidth = 0", "border.width"),
        ("[dim]\nstrength = -0.5", "dim.strength"),
        ("[animations]\nspeed = 2.01", "animations.speed"),
    ] {
        let error = input.parse::<Config>().unwrap_err().to_string();
        assert!(error.contains(field), "{input}: {error}");
    }
}
