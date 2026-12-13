use loom_core::{Command, LayoutSettings, MonitorId, MonitorInfo, Rect, WindowId, World};

fn world() -> World {
    let mut world = World::new(LayoutSettings::default(), vec![]);
    world.set_monitors(vec![
        MonitorInfo {
            id: MonitorId(1),
            name: "One".into(),
            bounds: Rect::new(0, 0, 1000, 800),
            work_area: Rect::new(0, 20, 1000, 780),
        },
        MonitorInfo {
            id: MonitorId(2),
            name: "Two".into(),
            bounds: Rect::new(-800, 0, 800, 600),
            work_area: Rect::new(-800, 20, 800, 580),
        },
    ]);
    world
}

fn command(input: &str) -> Command {
    let cmd: Command = input.parse().unwrap();
    assert_eq!(cmd.to_string(), input);
    cmd
}

#[test]
fn scratchpad_parks_and_summons_on_the_focused_monitors_workspace() {
    let mut world = world();
    let pad = WindowId(1);
    let other = WindowId(2);
    world.add_window(other, Some("1"));
    world.add_window(pad, Some("1"));
    assert_eq!(
        world.execute(&command("scratchpad-assign 10")).focus,
        Some(other)
    );
    let placement = world.layout().into_iter().find(|p| p.id == pad).unwrap();
    assert!(!placement.visible);
    assert!(placement.floating);
    assert!(!world.on_focus(pad));
    assert!(!world.add_window(pad, None));
    assert!(world.is_floating(pad));
    assert_eq!(world.snapshot().scratchpads[9].window, Some(pad));
    assert!(!world.snapshot().scratchpads[9].visible);

    world.execute(&command("focus-monitor next"));
    assert_eq!(world.execute(&command("scratchpad 10")).focus, Some(pad));
    assert_eq!(world.workspace_of(pad), Some("2"));
    assert!(world.snapshot().scratchpads[9].visible);
    world.execute(&command("toggle-floating"));
    assert!(world.is_floating(pad));
    let placement = world.layout().into_iter().find(|p| p.id == pad).unwrap();
    assert!(placement.visible);
    assert!(placement.floating);
    assert_eq!(placement.rect, Rect::new(-800, 20, 800, 580));
    assert_eq!(world.execute(&command("scratchpad 10")).focus, None);
    assert!(
        !world
            .layout()
            .into_iter()
            .find(|p| p.id == pad)
            .unwrap()
            .visible
    );

    world.execute(&command("scratchpad 10"));
    world.execute(&command("scratchpad-assign 10"));
    assert_eq!(world.snapshot().scratchpads[9].window, None);
    assert!(world.is_floating(pad));
    assert_eq!(world.execute(&command("scratchpad 10")).focus, None);
    assert!(
        world
            .layout()
            .into_iter()
            .find(|p| p.id == pad)
            .unwrap()
            .visible
    );
}

#[test]
fn closing_an_assigned_window_frees_its_slot() {
    let mut world = world();
    let pad = WindowId(1);
    world.add_floating_window(pad, None);
    world.execute(&command("scratchpad-assign 1"));
    assert!(world.remove_window(pad));
    assert_eq!(world.execute(&command("scratchpad 1")).focus, None);
    assert!(world.layout().is_empty());
    assert_eq!(world.snapshot().scratchpads[0].window, None);
}

#[test]
fn label_assignment_collision_and_invalid_slots_leave_the_existing_pad_unchanged() {
    let mut world = world();
    world.set_scratchpad_labels([(1, "Notes".to_owned())].into());
    let notes = WindowId(1);
    let editor = WindowId(2);
    world.add_window(notes, None);
    world.execute(&command("scratchpad-assign 1"));
    world.add_window(editor, None);
    let before = world.snapshot();
    assert_eq!(before.scratchpads.len(), 10);
    assert_eq!(before.scratchpads[0].label.as_deref(), Some("Notes"));
    assert_eq!(before.scratchpads[0].window, Some(notes));
    for cmd in [
        Command::ScratchpadAssign(1),
        Command::ScratchpadAssign(0),
        Command::Scratchpad(11),
    ] {
        assert_eq!(world.execute(&cmd), loom_core::Effects::default());
        assert_eq!(before, world.snapshot());
    }

    world.execute(&command("scratchpad 1"));
    world.execute(&command("scratchpad-assign 2"));
    let after = world.snapshot();
    assert_eq!(after.scratchpads[0].window, None);
    assert_eq!(after.scratchpads[1].window, Some(notes));
    assert!(!after.scratchpads[1].visible);
}

#[test]
fn quake_launches_only_when_enabled_and_redocks_on_the_next_monitor() {
    let mut world = world();
    let toggle = command("toggle-quake");
    let terminal = WindowId(1);
    assert_eq!(world.execute(&toggle), loom_core::Effects::default());
    assert!(!world.adopt_quake(terminal));

    world.set_reserved_top(40);
    world.set_quake_height(Some(0.45));
    assert!(world.execute(&toggle).launch_quake);
    assert!(world.adopt_quake(terminal));
    assert!(!world.adopt_quake(WindowId(2)));
    assert_eq!(world.focused_window(), Some(terminal));
    let placement = world.layout()[0];
    assert!(placement.visible && placement.floating);
    assert_eq!(placement.rect, Rect::new(16, 76, 968, 333));

    assert_eq!(world.execute(&toggle), loom_core::Effects::default());
    assert!(!world.layout()[0].visible);
    assert!(!world.on_focus(terminal));

    world.execute(&command("focus-monitor next"));
    let effect = world.execute(&toggle);
    assert_eq!(effect.focus, Some(terminal));
    assert!(!effect.launch_quake);
    assert_eq!(world.workspace_of(terminal), Some("2"));
    assert_eq!(world.layout()[0].rect, Rect::new(-784, 76, 768, 243));
    world.set_quake_height(None);
    assert!(!world.layout()[0].visible);
    assert!(!world.execute(&toggle).launch_quake);
    assert!(world.remove_window(terminal));
    assert!(world.layout().is_empty());
    world.set_quake_height(Some(0.45));
    assert!(world.execute(&toggle).launch_quake);
}

#[test]
fn overlay_commands_validate_slot_bounds_without_changing_column_commands() {
    assert_eq!(command("focus-column 10"), Command::FocusColumn(10));
    for input in [
        "scratchpad 0",
        "scratchpad 11",
        "scratchpad-assign 0",
        "scratchpad-assign 11",
        "toggle-quake 1",
    ] {
        assert_eq!(
            input.parse::<Command>().unwrap_err().to_string(),
            format!("invalid command: {input:?}")
        );
    }
    command("toggle-quake");
}
