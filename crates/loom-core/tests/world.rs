use loom_core::{
    Command, Effects, LayoutSettings, MonitorId, MonitorInfo, MonitorSnapshot, Placement, Rect,
    Snapshot, WindowId, WorkspaceConfig, WorkspaceSnapshot, World,
};

fn monitor(id: u64, x: i32) -> MonitorInfo {
    MonitorInfo {
        id: MonitorId(id),
        name: format!("Display {id}"),
        bounds: Rect::new(x, 0, 1000, 600),
        work_area: Rect::new(x, 10, 1000, 580),
    }
}

fn world(workspaces: &[(&str, Option<usize>)]) -> World {
    let mut world = World::new(
        LayoutSettings {
            gap: 0,
            ..LayoutSettings::default()
        },
        workspaces
            .iter()
            .map(|&(name, monitor)| WorkspaceConfig {
                layout: None,
                name: name.into(),
                label: None,
                monitor,
            })
            .collect(),
    );
    world.set_monitors(vec![monitor(10, 0), monitor(20, 1000)]);
    world
}

fn run(world: &mut World, command: &str) -> Effects {
    world.execute(&command.parse().unwrap())
}

fn placement(world: &mut World, id: u64) -> Placement {
    world
        .layout()
        .into_iter()
        .find(|placement| placement.id == WindowId(id))
        .unwrap()
}

#[test]
fn default_workspaces_cycle_in_monitor_order_for_one_two_or_three_displays() {
    let mut world = World::new(LayoutSettings::default(), vec![]);
    let monitors = [monitor(10, 0), monitor(20, -1000), monitor(30, 1000)];
    for count in [1, 2, 3, 1, 3] {
        world.set_monitors(monitors[..count].to_vec());
        let snapshot = world.snapshot();
        assert_eq!(
            snapshot
                .workspaces
                .iter()
                .map(|ws| ws.name.as_str())
                .collect::<Vec<_>>(),
            ["1", "2", "3", "4", "5", "6", "7", "8", "9"]
        );
        for (index, ws) in snapshot.workspaces.iter().enumerate() {
            assert_eq!(
                ws.monitor,
                monitors[index % count].id,
                "workspace {} with {count} displays",
                ws.name
            );
        }
        for (index, monitor) in snapshot.monitors.iter().enumerate() {
            assert_eq!(monitor.active_workspace, (index + 1).to_string());
        }
    }
}

#[test]
fn pins_do_not_consume_round_robin_slots_and_missing_pins_use_primary() {
    let world = world(&[
        ("pinned", Some(1)),
        ("one", None),
        ("missing", Some(9)),
        ("two", None),
        ("three", None),
    ]);
    let snapshot = world.snapshot();
    assert_eq!(
        snapshot
            .workspaces
            .iter()
            .map(|ws| ws.monitor)
            .collect::<Vec<_>>(),
        [
            MonitorId(20),
            MonitorId(10),
            MonitorId(10),
            MonitorId(20),
            MonitorId(10)
        ]
    );
    assert_eq!(snapshot.monitors[0].active_workspace, "one");
    assert_eq!(snapshot.monitors[1].active_workspace, "pinned");
}

#[test]
fn generated_names_use_the_next_free_number() {
    let sparse = world(&[("2", Some(0)), ("paper", Some(0))]).snapshot();
    assert_eq!(sparse.monitors[0].active_workspace, "2");
    assert_eq!(sparse.monitors[1].active_workspace, "1");
}

#[test]
fn assignment_preserves_valid_active_workspace_and_carries_windows_on_unplug() {
    let mut world = world(&[
        ("mail", Some(1)),
        ("web", None),
        ("code", Some(1)),
        ("chat", Some(9)),
    ]);
    assert!(world.add_window(WindowId(7), Some("code")));
    assert!(world.add_window(WindowId(8), Some("mail")));
    run(&mut world, "workspace code");
    world.set_monitors(vec![monitor(10, 0), monitor(20, 1200)]);
    assert_eq!(
        world.snapshot(),
        Snapshot {
            monitors: vec![
                MonitorSnapshot {
                    id: MonitorId(10),
                    name: "Display 10".into(),
                    bounds: Rect::new(0, 0, 1000, 600),
                    work_area: Rect::new(0, 10, 1000, 580),
                    active_workspace: "web".into(),
                    focused: false
                },
                MonitorSnapshot {
                    id: MonitorId(20),
                    name: "Display 20".into(),
                    bounds: Rect::new(1200, 0, 1000, 600),
                    work_area: Rect::new(1200, 10, 1000, 580),
                    active_workspace: "code".into(),
                    focused: true
                },
            ],
            workspaces: vec![
                WorkspaceSnapshot {
                    layout: loom_core::LayoutKind::Niri,
                    name: "mail".into(),
                    label: None,
                    monitor: MonitorId(20),
                    active: false,
                    focused: false,
                    columns: vec![vec![WindowId(8)]],
                    floating: vec![],
                    focused_window: Some(WindowId(8))
                },
                WorkspaceSnapshot {
                    layout: loom_core::LayoutKind::Niri,
                    name: "web".into(),
                    label: None,
                    monitor: MonitorId(10),
                    active: true,
                    focused: false,
                    columns: vec![],
                    floating: vec![],
                    focused_window: None
                },
                WorkspaceSnapshot {
                    layout: loom_core::LayoutKind::Niri,
                    name: "code".into(),
                    label: None,
                    monitor: MonitorId(20),
                    active: true,
                    focused: true,
                    columns: vec![vec![WindowId(7)]],
                    floating: vec![],
                    focused_window: Some(WindowId(7))
                },
                WorkspaceSnapshot {
                    layout: loom_core::LayoutKind::Niri,
                    name: "chat".into(),
                    label: None,
                    monitor: MonitorId(10),
                    active: false,
                    focused: false,
                    columns: vec![],
                    floating: vec![],
                    focused_window: None
                },
            ],
            focused_window: Some(WindowId(7)),
            scratchpads: (1..=10)
                .map(|slot| loom_core::ScratchpadSnapshot {
                    slot,
                    window: None,
                    visible: false,
                    label: None,
                })
                .collect(),
        }
    );
    world.set_monitors(vec![monitor(10, 0)]);
    let snapshot = world.snapshot();
    assert_eq!(snapshot.monitors[0].active_workspace, "web");
    assert!(snapshot.monitors[0].focused);
    assert!(
        snapshot
            .workspaces
            .iter()
            .all(|ws| ws.monitor == MonitorId(10))
    );
    assert_eq!(world.workspace_of(WindowId(7)), Some("code"));
    assert!(!placement(&mut world, 7).visible);
    assert!(world.on_focus(WindowId(7)));
    assert_eq!(placement(&mut world, 7).rect, Rect::new(0, 10, 1000, 580));
}

#[test]
fn generated_workspace_windows_survive_when_their_monitor_disappears() {
    let mut world = world(&[("primary", None)]);
    assert!(world.add_window(WindowId(1), Some("1")));
    world.set_monitors(vec![monitor(10, 0)]);
    assert_eq!(world.workspace_of(WindowId(1)), Some("1"));
    assert_eq!(world.snapshot().workspaces[1].monitor, MonitorId(10));
}

#[test]
fn reserved_top_is_applied_to_every_work_area_without_accumulating() {
    let mut world = world(&[("left", None), ("right", Some(1))]);
    assert!(world.add_window(WindowId(1), None));
    assert!(world.add_window(WindowId(2), Some("right")));
    world.set_reserved_top(15);
    world.set_reserved_top(30);
    for (index, monitor) in world.snapshot().monitors.iter().enumerate() {
        let x = index as i32 * 1000;
        assert_eq!(monitor.bounds, Rect::new(x, 0, 1000, 600));
        assert_eq!(monitor.work_area, Rect::new(x, 40, 1000, 550));
        assert_eq!(
            placement(&mut world, index as u64 + 1).rect,
            monitor.work_area
        );
    }
    world.set_reserved_top(0);
    assert_eq!(
        placement(&mut world, 2).rect,
        Rect::new(1000, 10, 1000, 580)
    );
}

#[test]
fn add_remove_and_os_focus_keep_visibility_and_focus_consistent() {
    let mut world = world(&[
        ("left", None),
        ("right", Some(1)),
        ("hidden right", Some(1)),
    ]);
    assert!(world.add_window(WindowId(1), None));
    assert!(world.add_window(WindowId(2), Some("right")));
    assert!(world.add_window(WindowId(3), None));
    assert_eq!(world.workspace_of(WindowId(3)), Some("right"));
    assert_eq!(world.focused_window(), Some(WindowId(3)));
    assert!(world.add_window(WindowId(4), Some("new")));
    assert!(world.add_window(WindowId(5), Some("hidden right")));
    assert_eq!(world.workspace_of(WindowId(4)), Some("new"));
    assert_eq!(world.focused_window(), Some(WindowId(3)));
    let before = world.snapshot();
    assert!(!world.add_window(WindowId(3), Some("must not create")));
    assert!(!world.remove_window(WindowId(99)));
    assert!(!world.on_focus(WindowId(99)));
    assert_eq!(world.snapshot(), before);

    assert!(world.on_focus(WindowId(1)));
    assert!(world.on_focus(WindowId(5)));
    let snapshot = world.snapshot();
    assert_eq!(snapshot.focused_window, Some(WindowId(5)));
    assert_eq!(snapshot.monitors[1].active_workspace, "hidden right");
    assert!(snapshot.monitors[1].focused);
    assert!(!placement(&mut world, 3).visible);
    assert!(placement(&mut world, 5).visible);
    assert!(world.on_focus(WindowId(3)));
    assert!(world.remove_window(WindowId(3)));
    assert_eq!(world.focused_window(), Some(WindowId(2)));
    assert_eq!(world.workspace_of(WindowId(3)), None);
}

#[test]
fn workspace_navigation_wraps_and_back_toggles_across_monitors_without_swapping() {
    let mut world = world(&[("first", Some(0)), ("other", Some(1)), ("last", Some(0))]);
    assert!(world.add_window(WindowId(3), Some("last")));
    assert!(world.add_window(WindowId(2), Some("other")));
    assert!(world.add_window(WindowId(1), Some("first")));
    for (cmd, id, left, right) in [
        ("workspace prev", 3, "last", false),
        ("workspace next", 1, "first", false),
        ("workspace back", 3, "last", false),
        ("workspace other", 2, "last", true),
        ("workspace back", 3, "last", false),
        ("workspace back", 2, "last", true),
        ("focus-monitor next", 3, "last", false),
        ("focus-monitor prev", 2, "last", true),
    ] {
        assert_eq!(
            run(&mut world, cmd),
            Effects {
                focus: Some(WindowId(id)),
                ..Effects::default()
            },
            "{cmd}"
        );
        let snapshot = world.snapshot();
        assert_eq!(snapshot.monitors[0].active_workspace, left);
        assert_eq!(snapshot.monitors[1].active_workspace, "other");
        assert_eq!(snapshot.monitors[1].focused, right);
        assert_eq!(snapshot.focused_window, Some(WindowId(id)));
    }
}

#[test]
fn workspace_moves_insert_right_of_target_focus_but_keep_the_source_active() {
    let mut world = world(&[("source", Some(0)), ("target", Some(0)), ("other", Some(1))]);
    for id in 10..=11 {
        assert!(world.add_window(WindowId(id), Some("target")));
    }
    assert!(world.on_focus(WindowId(10)));
    run(&mut world, "workspace source");
    for id in 1..=3 {
        assert!(world.add_window(WindowId(id), None));
    }
    assert_eq!(
        run(&mut world, "move-to-workspace next").focus,
        Some(WindowId(2))
    );
    let snapshot = world.snapshot();
    assert_eq!(snapshot.monitors[0].active_workspace, "source");
    assert_eq!(
        snapshot.workspaces[1].columns,
        [vec![WindowId(10)], vec![WindowId(3)], vec![WindowId(11)]]
    );
    assert_eq!(world.workspace_of(WindowId(3)), Some("target"));
    assert_eq!(
        run(&mut world, "move-to-workspace other").focus,
        Some(WindowId(1))
    );
    assert_eq!(world.workspace_of(WindowId(2)), Some("other"));
    assert!(world.snapshot().monitors[0].focused);
    assert_eq!(run(&mut world, "workspace target").focus, Some(WindowId(3)));
    assert_eq!(
        run(&mut world, "move-to-workspace prev").focus,
        Some(WindowId(11))
    );
    assert_eq!(world.workspace_of(WindowId(3)), Some("source"));
}

#[test]
fn monitor_moves_follow_the_window_and_wrap_in_both_directions() {
    let mut world = world(&[("left", None), ("right", Some(1))]);
    assert!(world.add_window(WindowId(2), Some("right")));
    assert!(world.add_window(WindowId(1), Some("left")));
    assert_eq!(
        run(&mut world, "move-to-monitor next").focus,
        Some(WindowId(1))
    );
    assert_eq!(world.workspace_of(WindowId(1)), Some("right"));
    assert_eq!(
        world.snapshot().workspaces[1].columns,
        [vec![WindowId(2)], vec![WindowId(1)]]
    );
    assert!(world.snapshot().monitors[1].focused);
    assert_eq!(
        run(&mut world, "move-to-monitor next").focus,
        Some(WindowId(1))
    );
    assert_eq!(world.workspace_of(WindowId(1)), Some("left"));
    assert_eq!(
        run(&mut world, "move-to-monitor prev").focus,
        Some(WindowId(1))
    );
    assert_eq!(world.workspace_of(WindowId(1)), Some("right"));
}

#[test]
fn layout_hides_hidden_workspaces_and_rectangles_that_spill_onto_another_monitor() {
    let mut world = world(&[("left", Some(0)), ("hidden", Some(0)), ("right", Some(1))]);
    world.set_monitors(vec![monitor(10, 0), monitor(20, 1000)]);
    for id in 1..=3 {
        assert!(world.add_window(WindowId(id), None));
    }
    run(&mut world, "set-width 0.6");
    run(&mut world, "focus-first");
    run(&mut world, "set-width 0.6");
    assert!(world.add_window(WindowId(4), Some("hidden")));
    assert!(world.add_window(WindowId(5), Some("right")));
    assert!(placement(&mut world, 1).visible);
    assert_eq!(
        placement(&mut world, 2),
        Placement {
            id: WindowId(2),
            rect: Rect::new(600, 10, 500, 580),
            visible: false,
            floating: false,
        }
    );
    assert!(!placement(&mut world, 4).visible);
    assert_eq!(
        placement(&mut world, 5),
        Placement {
            id: WindowId(5),
            rect: Rect::new(1000, 10, 1000, 580),
            visible: true,
            floating: false,
        }
    );
}

#[test]
fn strip_commands_dispatch_to_the_focused_workspace() {
    let mut world = world(&[("left", None), ("right", Some(1))]);
    for id in 1..=3 {
        assert!(world.add_window(WindowId(id), None));
    }
    assert_eq!(run(&mut world, "focus-first").focus, Some(WindowId(1)));
    assert_eq!(run(&mut world, "focus-last").focus, Some(WindowId(3)));
    assert_eq!(run(&mut world, "focus left").focus, Some(WindowId(2)));
    assert_eq!(run(&mut world, "focus right").focus, Some(WindowId(3)));
    assert_eq!(run(&mut world, "focus-column 2").focus, Some(WindowId(2)));
    run(&mut world, "move right");
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(3), WindowId(2)]]
    );
    assert_eq!(run(&mut world, "focus up").focus, Some(WindowId(3)));
    assert_eq!(run(&mut world, "focus down").focus, Some(WindowId(2)));
    run(&mut world, "move up");
    assert_eq!(
        world.snapshot().workspaces[0].columns[1],
        [WindowId(2), WindowId(3)]
    );
    run(&mut world, "move down");
    assert_eq!(
        world.snapshot().workspaces[0].columns[1],
        [WindowId(3), WindowId(2)]
    );
    run(&mut world, "move left");
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(2)], vec![WindowId(3)]]
    );
    for (cmd, index) in [
        ("move-column right", 2),
        ("move-column left", 1),
        ("move-column first", 0),
        ("move-column last", 2),
    ] {
        run(&mut world, cmd);
        assert_eq!(world.snapshot().workspaces[0].columns[index], [WindowId(2)]);
        assert_eq!(world.focused_window(), Some(WindowId(2)));
    }
    for (cmd, width) in [
        ("set-width 0.7", 700),
        ("resize -0.1", 600),
        ("cycle-width next", 667),
        ("cycle-width prev", 500),
        ("toggle-full-width", 1000),
        ("toggle-full-width", 500),
        ("set-width 0.7", 700),
        ("balance", 500),
    ] {
        run(&mut world, cmd);
        assert_eq!(placement(&mut world, 2).rect.w, width, "{cmd}");
    }
    run(&mut world, "center");
    assert_eq!(placement(&mut world, 2).rect.x, 250);
    run(&mut world, "toggle-fullscreen");
    assert_eq!(placement(&mut world, 2).rect, Rect::new(0, 10, 1000, 580));
    assert!(!placement(&mut world, 3).visible);
    run(&mut world, "toggle-fullscreen");
    assert_eq!(placement(&mut world, 2).rect.w, 500);
}

#[test]
fn backend_actions_return_only_their_effect_and_do_not_mutate_the_world() {
    let mut world = world(&[]);
    assert_eq!(run(&mut world, "close"), Effects::default());
    assert!(world.add_window(WindowId(1), None));
    let before = world.snapshot();
    for (cmd, expected) in [
        (
            "close",
            Effects {
                close: Some(WindowId(1)),
                ..Effects::default()
            },
        ),
        (
            "exec app --flag  \"two words\"",
            Effects {
                exec: Some("app --flag  \"two words\"".into()),
                ..Effects::default()
            },
        ),
        (
            "quit",
            Effects {
                quit: true,
                ..Effects::default()
            },
        ),
        (
            "reload",
            Effects {
                reload: true,
                ..Effects::default()
            },
        ),
        (
            "toggle-bar",
            Effects {
                toggle_bar: true,
                ..Effects::default()
            },
        ),
        (
            "toggle-palette",
            Effects {
                toggle_palette: true,
                ..Effects::default()
            },
        ),
        (
            "toggle-overview",
            Effects {
                toggle_overview: true,
                ..Effects::default()
            },
        ),
        (
            "welcome",
            Effects {
                show_welcome: true,
                ..Effects::default()
            },
        ),
        (
            "settings",
            Effects {
                show_settings: true,
                ..Effects::default()
            },
        ),
        (
            "window-switcher next",
            Effects {
                window_switcher: Some(loom_core::Step::Next),
                ..Effects::default()
            },
        ),
        (
            "window-switcher prev",
            Effects {
                window_switcher: Some(loom_core::Step::Prev),
                ..Effects::default()
            },
        ),
        (
            "toggle-dim",
            Effects {
                toggle_dim: true,
                ..Effects::default()
            },
        ),
    ] {
        assert_eq!(run(&mut world, cmd), expected);
        assert_eq!(world.snapshot(), before);
    }
}

#[test]
fn every_command_parses_and_displays_round_trip() {
    for input in [
        "focus left",
        "focus right",
        "focus up",
        "focus down",
        "move left",
        "move right",
        "move up",
        "move down",
        "focus-first",
        "focus-last",
        "focus-column 3",
        "move-column left",
        "move-column right",
        "move-column first",
        "move-column last",
        "workspace code",
        "workspace next",
        "workspace prev",
        "workspace back",
        "move-to-workspace code",
        "move-to-workspace next",
        "move-to-workspace prev",
        "focus-monitor next",
        "focus-monitor prev",
        "move-to-monitor next",
        "move-to-monitor prev",
        "cycle-width next",
        "cycle-width prev",
        "set-width 0.1",
        "set-width 1",
        "resize +0.125",
        "resize -0.1",
        "toggle-full-width",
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
        "exec app --flag  \"two words\"",
    ] {
        let parsed: Command = input.parse().unwrap();
        assert_eq!(parsed.to_string(), input);
        assert_eq!(parsed.to_string().parse::<Command>().unwrap(), parsed);
    }
}

#[test]
fn floating_leaves_the_strip_and_retiles_right_of_the_remaining_focus() {
    let mut world = world(&[("tiles", Some(0)), ("other", Some(1)), ("hidden", Some(0))]);
    for id in 1..=3 {
        assert!(world.add_window(WindowId(id), None));
    }
    assert!(world.on_focus(WindowId(2)));
    run(&mut world, "toggle-floating");
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(3)]]
    );
    assert_eq!(world.focused_window(), Some(WindowId(2)));
    assert_eq!(world.snapshot().workspaces[0].floating, [WindowId(2)]);
    assert_eq!(
        placement(&mut world, 2),
        Placement {
            id: WindowId(2),
            rect: Rect::new(0, 10, 1000, 580),
            visible: true,
            floating: true,
        }
    );
    run(&mut world, "workspace hidden");
    let parked = placement(&mut world, 2);
    assert!(!parked.visible && parked.floating);
    assert_eq!(run(&mut world, "workspace tiles").focus, Some(WindowId(2)));
    assert!(placement(&mut world, 2).visible);
    run(&mut world, "toggle-floating");
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(3)], vec![WindowId(2)]]
    );
    assert_eq!(world.focused_window(), Some(WindowId(2)));
}

#[test]
fn floating_adoption_and_moves_keep_membership_and_do_not_create_tiles() {
    let mut world = world(&[("tiles", Some(0)), ("other", Some(1)), ("hidden", Some(0))]);
    assert_eq!(run(&mut world, "toggle-floating"), Effects::default());
    assert!(world.add_window(WindowId(1), None));
    assert!(world.add_floating_window(WindowId(2), Some("hidden")));
    let before = world.snapshot();
    assert!(!world.add_window(WindowId(2), Some("duplicate")));
    assert!(!world.add_floating_window(WindowId(1), Some("duplicate")));
    assert_eq!(world.snapshot(), before);

    assert_eq!(before.focused_window, Some(WindowId(1)));
    assert!(before.workspaces[2].columns.is_empty());
    assert_eq!(before.workspaces[2].floating, [WindowId(2)]);
    assert!(!placement(&mut world, 2).visible);
    assert!(world.on_focus(WindowId(2)));
    assert!(placement(&mut world, 2).visible);
    assert_eq!(
        run(&mut world, "move-to-monitor next").focus,
        Some(WindowId(2))
    );
    assert_eq!(world.workspace_of(WindowId(2)), Some("other"));
    assert!(world.is_floating(WindowId(2)));
    assert!(world.snapshot().workspaces[2].floating.is_empty());
    assert!(world.remove_window(WindowId(2)));
    assert!(!world.is_floating(WindowId(2)));
    assert!(world.snapshot().workspaces[1].floating.is_empty());
    assert_eq!(world.focused_window(), None);
}

#[test]
fn parse_error_names_the_input() {
    for input in [
        "focus sideways",
        "move-column up",
        "focus-first extra",
        "focus-column nope",
        "workspace",
        "exec",
        "set-width 0.09",
        "set-width 1.01",
        "resize +NaN",
        "quit later",
        "toggle-overview extra",
        "window-switcher",
        "window-switcher up",
        "window-switcher next extra",
        "toggle-dim extra",
    ] {
        assert_eq!(
            input.parse::<Command>().unwrap_err().to_string(),
            format!("invalid command: {input:?}")
        );
    }
}

#[cfg(feature = "serde")]
#[test]
fn public_ids_geometry_and_snapshots_support_serde() {
    fn require_serde<T: serde::Serialize + for<'de> serde::Deserialize<'de>>() {}
    require_serde::<WindowId>();
    require_serde::<MonitorId>();
    require_serde::<Rect>();
    require_serde::<Snapshot>();
    require_serde::<MonitorSnapshot>();
    require_serde::<WorkspaceSnapshot>();
}

#[test]
fn new_settings_apply_to_existing_workspaces() {
    let mut world = world(&[("a", Some(0))]);
    world.add_window(WindowId(1), None);
    world.add_window(WindowId(2), None);
    world.set_settings(LayoutSettings {
        gap: 20,
        ..LayoutSettings::default()
    });
    assert_eq!(placement(&mut world, 2).rect.y, 30);
}

#[test]
fn workspaces_follow_one_two_or_three_monitors() {
    let mut world = World::new(
        LayoutSettings::default(),
        [("1", 0), ("2", 1), ("3", 2), ("4", 0)]
            .into_iter()
            .map(|(name, monitor)| WorkspaceConfig {
                layout: None,
                name: name.into(),
                label: None,
                monitor: Some(monitor),
            })
            .collect(),
    );
    let home = |world: &World, name: &str| {
        world
            .snapshot()
            .workspaces
            .into_iter()
            .find(|ws| ws.name == name)
            .unwrap()
            .monitor
    };

    world.set_monitors(vec![monitor(10, 0), monitor(20, 1000), monitor(30, 2000)]);
    world.add_window(WindowId(1), Some("3"));
    assert_eq!(home(&world, "3"), MonitorId(30));

    world.set_monitors(vec![monitor(10, 0)]);
    assert_eq!(home(&world, "2"), MonitorId(10));
    assert_eq!(home(&world, "3"), MonitorId(10));
    assert_eq!(world.workspace_of(WindowId(1)), Some("3"));

    world.set_monitors(vec![monitor(10, 0), monitor(20, 1000), monitor(30, 2000)]);
    assert_eq!(home(&world, "2"), MonitorId(20));
    assert_eq!(home(&world, "3"), MonitorId(30));
    let snapshot = world.snapshot();
    assert_eq!(snapshot.monitors.len(), 3);
    assert!(
        snapshot
            .monitors
            .iter()
            .all(|m| !m.active_workspace.is_empty())
    );
}

#[test]
fn os_focus_on_another_visible_workspace_does_not_replace_the_back_target() {
    let mut world = world(&[("first", Some(0)), ("other", Some(1)), ("last", Some(0))]);
    assert!(world.add_window(WindowId(3), Some("last")));
    assert!(world.add_window(WindowId(2), Some("other")));
    assert!(world.add_window(WindowId(1), Some("first")));
    run(&mut world, "workspace first");
    run(&mut world, "workspace last");
    assert!(world.on_focus(WindowId(2)));
    assert_eq!(world.snapshot().focused_window, Some(WindowId(2)));
    assert_eq!(run(&mut world, "workspace back").focus, Some(WindowId(1)));
    let snapshot = world.snapshot();
    assert_eq!(snapshot.monitors[0].active_workspace, "first");
    assert!(snapshot.monitors[0].focused);
}
