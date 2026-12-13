use loom_core::{Command, LayoutSettings, MonitorId, MonitorInfo, Rect, WindowId, World};

fn world() -> World {
    let area = Rect::new(0, 0, 1000, 600);
    let mut world = World::new(LayoutSettings::default(), vec![]);
    world.set_monitors(vec![MonitorInfo {
        id: MonitorId(1),
        name: "Primary".into(),
        bounds: area,
        work_area: area,
    }]);
    world
}

fn run(world: &mut World, command: &str) -> Option<WindowId> {
    world.execute(&command.parse::<Command>().unwrap()).focus
}

fn visible(world: &mut World) -> Vec<(WindowId, Rect)> {
    world
        .layout()
        .into_iter()
        .filter(|p| p.visible)
        .map(|p| (p.id, p.rect))
        .collect()
}

#[test]
fn both_layouts_apply_independent_inner_and_outer_gaps_without_shrinking_fullscreen() {
    for layout in [loom_core::LayoutKind::Niri, loom_core::LayoutKind::Dwindle] {
        let area = Rect::new(0, 0, 1000, 600);
        let mut world = World::new(
            LayoutSettings {
                default_layout: layout,
                gap: 8,
                outer_gap: Some(24),
                ..LayoutSettings::default()
            },
            vec![],
        );
        world.set_monitors(vec![MonitorInfo {
            id: MonitorId(1),
            name: "Primary".into(),
            bounds: area,
            work_area: area,
        }]);
        assert!(world.add_window(WindowId(1), None));
        assert!(world.add_window(WindowId(2), None));
        assert_eq!(
            visible(&mut world),
            [
                (WindowId(1), Rect::new(24, 24, 472, 552)),
                (WindowId(2), Rect::new(504, 24, 472, 552)),
            ]
        );
        assert_eq!(run(&mut world, "focus left"), Some(WindowId(1)));
        run(&mut world, "toggle-fullscreen");
        assert_eq!(visible(&mut world), [(WindowId(1), area)]);
    }
}

#[test]
fn splits_focused_tiles_by_aspect_ratio_and_collapses_on_removal() {
    let mut world = world();
    run(&mut world, "toggle-layout");
    assert!(world.add_window(WindowId(1), None));
    assert_eq!(
        visible(&mut world),
        [(WindowId(1), Rect::new(16, 16, 968, 568))]
    );
    assert!(world.add_window(WindowId(2), None));
    assert!(world.add_window(WindowId(3), None));
    assert_eq!(
        visible(&mut world),
        [
            (WindowId(1), Rect::new(16, 16, 476, 568)),
            (WindowId(2), Rect::new(508, 16, 476, 276)),
            (WindowId(3), Rect::new(508, 308, 476, 276)),
        ]
    );
    assert!(world.remove_window(WindowId(3)));
    assert_eq!(world.focused_window(), Some(WindowId(2)));
    assert_eq!(
        visible(&mut world)[1],
        (WindowId(2), Rect::new(508, 16, 476, 568))
    );

    assert!(world.on_focus(WindowId(1)));
    assert!(world.add_window(WindowId(4), None));
    assert_eq!(
        visible(&mut world)[1],
        (WindowId(4), Rect::new(16, 308, 476, 276))
    );
}

#[test]
fn spatial_focus_and_swap_follow_the_window_in_all_directions() {
    for (direction, from, to) in [
        ("left", 2, 1),
        ("right", 1, 2),
        ("up", 3, 2),
        ("down", 2, 3),
    ] {
        let mut world = world();
        run(&mut world, "toggle-layout");
        for id in 1..=3 {
            world.add_window(WindowId(id), None);
        }
        let from = WindowId(from);
        let to = WindowId(to);
        assert!(world.on_focus(from));
        assert_eq!(run(&mut world, &format!("focus {direction}")), Some(to));

        assert!(world.on_focus(from));
        let before = visible(&mut world);
        assert_eq!(run(&mut world, &format!("move {direction}")), None);
        let after = visible(&mut world);
        let rect = |layout: &[(WindowId, Rect)], id| layout.iter().find(|p| p.0 == id).unwrap().1;
        assert_eq!(rect(&after, from), rect(&before, to));
        assert_eq!(rect(&after, to), rect(&before, from));
        assert_eq!(world.focused_window(), Some(from));
    }
}

#[test]
fn resize_targets_only_the_parent_grows_the_focus_and_clamps() {
    let mut world = world();
    run(&mut world, "toggle-layout");
    for id in 1..=3 {
        world.add_window(WindowId(id), None);
    }
    let before = visible(&mut world);
    run(&mut world, "resize +1");
    assert_eq!(
        visible(&mut world),
        [
            before[0],
            (WindowId(2), Rect::new(508, 16, 476, 55)),
            (WindowId(3), Rect::new(508, 87, 476, 497))
        ]
    );
    run(&mut world, "resize -2");
    assert_eq!(
        visible(&mut world),
        [
            before[0],
            (WindowId(2), Rect::new(508, 16, 476, 497)),
            (WindowId(3), Rect::new(508, 529, 476, 55))
        ]
    );
}

#[test]
fn conversion_preserves_order_focus_and_workspace_isolation() {
    let mut world = world();
    for id in 1..=3 {
        world.add_window(WindowId(id), None);
    }
    run(&mut world, "move left");
    run(&mut world, "move up");
    let before = world.snapshot();
    let ordered = before.workspaces[0]
        .columns
        .iter()
        .flatten()
        .map(|&id| vec![id])
        .collect::<Vec<_>>();
    run(&mut world, "toggle-layout");
    let after = world.snapshot();
    assert_eq!(after.workspaces[0].columns, ordered);
    assert_eq!(after.workspaces[0].layout, loom_core::LayoutKind::Dwindle);
    assert_eq!(after.focused_window, before.focused_window);
    assert_eq!(&after.workspaces[1..], &before.workspaces[1..]);
    let rects = visible(&mut world);
    for command in [
        "cycle-width next",
        "set-width 0.8",
        "toggle-full-width",
        "focus-column 1",
        "move-column first",
        "focus-first",
        "focus-last",
        "center",
        "balance",
    ] {
        assert_eq!(run(&mut world, command), None);
        assert_eq!(world.snapshot(), after);
        assert_eq!(visible(&mut world), rects);
    }
    run(&mut world, "toggle-fullscreen");
    assert_eq!(
        visible(&mut world),
        [(after.focused_window.unwrap(), Rect::new(0, 0, 1000, 600))]
    );
    run(&mut world, "toggle-fullscreen");
    assert_eq!(visible(&mut world), rects);
    run(&mut world, "toggle-layout");
    assert_eq!(world.snapshot().workspaces[0].columns, ordered);
    assert_eq!(
        world.snapshot().workspaces[0].layout,
        loom_core::LayoutKind::Niri
    );
    assert_eq!(world.focused_window(), before.focused_window);
    run(&mut world, "workspace 2");
    assert_eq!(run(&mut world, "move-to-workspace 1"), None);
    assert!(world.add_window(WindowId(4), None));
    assert!(world.add_window(WindowId(5), None));
    assert_eq!(run(&mut world, "focus left"), Some(WindowId(4)));
    assert_eq!(run(&mut world, "cycle-width next"), None);
    assert_eq!(visible(&mut world)[0].1.w, 640);
}

#[test]
fn floating_and_workspace_moves_keep_membership_and_tile_order() {
    let mut world = world();
    run(&mut world, "toggle-layout");
    assert!(world.add_window(WindowId(1), None));
    assert!(world.add_window(WindowId(2), None));
    run(&mut world, "toggle-floating");
    assert!(world.is_floating(WindowId(2)));
    assert_eq!(world.snapshot().workspaces[0].columns, [vec![WindowId(1)]]);
    assert_eq!(world.snapshot().workspaces[0].floating, [WindowId(2)]);
    run(&mut world, "toggle-floating");
    assert!(!world.is_floating(WindowId(2)));
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(2)]]
    );

    assert_eq!(run(&mut world, "move-to-workspace 2"), Some(WindowId(1)));
    assert_eq!(world.workspace_of(WindowId(2)), Some("2"));
    assert_eq!(
        visible(&mut world),
        [(WindowId(1), Rect::new(16, 16, 968, 568))]
    );
    assert_eq!(run(&mut world, "workspace 2"), Some(WindowId(2)));
    assert_eq!(run(&mut world, "move-to-workspace 1"), None);
    assert_eq!(world.workspace_of(WindowId(2)), Some("1"));
    assert!(visible(&mut world).is_empty());
    assert_eq!(run(&mut world, "workspace 1"), Some(WindowId(2)));
    assert_eq!(
        world.snapshot().workspaces[0].columns,
        [vec![WindowId(1)], vec![WindowId(2)]]
    );
}

#[test]
fn toggle_layout_round_trips_and_rejects_an_argument() {
    assert_eq!(
        "toggle-layout".parse::<Command>().unwrap().to_string(),
        "toggle-layout"
    );
    assert!(
        "toggle-layout niri"
            .parse::<Command>()
            .unwrap_err()
            .to_string()
            .contains("toggle-layout niri")
    );
}
