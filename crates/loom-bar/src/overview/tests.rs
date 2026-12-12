use std::path::PathBuf;

use loom_core::{Snapshot, WorkspaceSnapshot};

use super::*;

#[test]
fn closing_overview_reopens_on_a_new_toggle_instead_of_dispatching_stale_focus() {
    let target = Some(WindowId(7));
    assert_eq!(after_close(11, 12, target), AfterClose::Reopen);
    assert_eq!(after_close(11, 11, target), AfterClose::Focus(WindowId(7)));
    assert_eq!(after_close(11, 13, target), AfterClose::Focus(WindowId(7)));
    assert_eq!(after_close(11, 11, None), AfterClose::Idle);
    assert_eq!(after_close(u64::MAX, 0, target), AfterClose::Reopen);
}
use crate::WindowMeta;

fn model() -> BarModel {
    let workspace =
        |name: &str, monitor, columns: Vec<Vec<u64>>, floating: Vec<u64>| WorkspaceSnapshot {
            layout: loom_core::LayoutKind::Niri,
            name: name.into(),
            label: (name == "Dev").then(|| "Web".to_owned()),
            monitor: MonitorId(monitor),
            active: name == "Dev",
            focused: name == "Dev",
            columns: columns
                .into_iter()
                .map(|column| column.into_iter().map(WindowId).collect())
                .collect(),
            floating: floating.into_iter().map(WindowId).collect(),
            focused_window: (name == "Dev").then_some(WindowId(2)),
        };
    BarModel {
        snapshot: Snapshot {
            scratchpads: vec![],
            monitors: vec![],
            workspaces: vec![
                workspace("Dev", 1, vec![vec![3, 2], vec![1]], vec![4]),
                workspace("Empty", 1, vec![], vec![]),
                workspace("Other", 2, vec![vec![5]], vec![]),
            ],
            focused_window: Some(WindowId(2)),
        },
        windows: [
            (3, "Release notes", "Notepad.exe"),
            (2, "Dashboard", "Edge.exe"),
        ]
        .into_iter()
        .map(|(id, title, process)| {
            (
                WindowId(id),
                WindowMeta {
                    title: title.into(),
                    process_path: PathBuf::from(format!(r"C:\Apps\{process}")),
                },
            )
        })
        .collect(),
        palette_requests: 0,
        overview_requests: 0,
        welcome_requests: 0,
        settings_requests: 0,
        config: Default::default(),
        switcher_requests: [0; 2],
        recent_windows: vec![],
        managed_foreground: None,
        bindings: Default::default(),
    }
}

#[test]
fn sections_include_empty_workspaces_and_keep_column_order_and_focus() {
    let grid = grid(&model(), MonitorId(1), [650, 540], "");
    assert_eq!(
        grid.sections
            .iter()
            .map(|section| section.name.as_str())
            .collect::<Vec<_>>(),
        ["Dev · Web", "Empty"]
    );
    assert!(grid.height > grid.sections[1].y);
    assert_eq!(
        grid.cards.iter().map(|(id, _)| id.0).collect::<Vec<_>>(),
        [3, 2, 1, 4]
    );
    assert_eq!(grid.selected, Some(WindowId(2)));
    assert_eq!(grid.cards[0].1.y, grid.cards[1].1.y);
    assert!(grid.cards[0].1.x < grid.cards[1].1.x);
    assert!(grid.cards[0].1.y < grid.cards[3].1.y);
    for &(_, rect) in &grid.cards {
        assert!(rect.x >= 0 && rect.x + rect.w <= 650);
    }
}

#[test]
fn filters_case_insensitively_by_title_and_executable_name_but_not_path() {
    let model = model();
    for (query, expected) in [
        (" RELEASE NOTE ", Some(3)),
        ("notePAD", Some(3)),
        ("edge", Some(2)),
        ("apps", None),
        ("impossible", None),
    ] {
        let grid = grid(&model, MonitorId(1), [270, 540], query);
        assert_eq!(
            grid.cards.iter().map(|(id, _)| id.0).collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        assert_eq!(grid.selected, expected.map(WindowId));
        assert_eq!(grid.no_matches, expected.is_none());
    }
}

#[test]
fn overview_distinguishes_a_missing_search_match_from_an_empty_workspace() {
    let mut model = model();
    let workspaces = &mut model.snapshot.workspaces;
    workspaces[0].name = "2".into();
    workspaces[0].label = Some("Term".into());
    workspaces[0].layout = loom_core::LayoutKind::Dwindle;
    workspaces[0].columns = vec![vec![WindowId(3)], vec![WindowId(2)]];
    workspaces[0].floating.clear();
    workspaces[1].name = "3".into();
    workspaces[1].label = Some("Comms".into());
    workspaces[2].name = "1".into();
    for (id, title, process) in [
        (3, "PowerShell", "pwsh.exe"),
        (2, "WezTerm", "wezterm-gui.exe"),
    ] {
        model.windows.insert(
            WindowId(id),
            WindowMeta {
                title: title.into(),
                process_path: PathBuf::from(process),
            },
        );
    }
    let monitor = MonitorId(1);
    let viewport = [1280, 656];

    let filtered = grid(&model, monitor, viewport, "ecta");
    assert!(filtered.no_matches);
    assert!(filtered.cards.is_empty());
    assert_eq!(filtered.selected, None);

    let reopened = grid(&model, monitor, viewport, "");
    assert!(!reopened.no_matches);
    assert_eq!(filtered.sections[0].name, "2 · Term");
    assert_eq!(reopened.sections[1].name, "3 · Comms");
    assert_eq!(reopened.selected, Some(WindowId(2)));
    assert_eq!(
        reopened.cards.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [WindowId(3), WindowId(2)],
    );
    let clip = Rect::new(0, 0, viewport[0], viewport[1]);
    for &(_, card) in &reopened.cards {
        assert!(card.w > 0 && card.h > 0 && card.intersects(&clip));
    }

    model.snapshot.workspaces[0].columns.clear();
    let empty = grid(&model, monitor, viewport, "  ");
    assert!(empty.cards.is_empty());
    assert!(!empty.no_matches);
}

#[test]
fn arrows_follow_card_positions_across_uneven_rows_without_wrapping() {
    let cards = [
        (WindowId(1), Rect::new(0, 0, 100, 50)),
        (WindowId(2), Rect::new(110, 0, 100, 50)),
        (WindowId(3), Rect::new(0, 70, 100, 50)),
        (WindowId(4), Rect::new(0, 140, 100, 50)),
        (WindowId(5), Rect::new(110, 140, 100, 50)),
    ];
    for (id, dir, expected) in [
        (1, Direction::Right, Some(2)),
        (2, Direction::Down, Some(3)),
        (5, Direction::Up, Some(3)),
        (3, Direction::Right, None),
        (1, Direction::Up, None),
        (5, Direction::Left, Some(4)),
    ] {
        assert_eq!(spatial(&cards, WindowId(id), dir), expected.map(WindowId));
    }
}

#[test]
fn previews_are_centered_in_physical_client_pixels_without_stretching() {
    assert_eq!(
        thumbnail_destination([10.0, 20.0, 200.0, 100.0], 1.5, (900, 900)),
        Some(Rect::new(90, 30, 150, 150))
    );
    assert_eq!(
        thumbnail_destination([10.0, 20.0, 200.0, 100.0], 1.0, (1920, 480)),
        Some(Rect::new(10, 45, 200, 50))
    );
    assert_eq!(
        thumbnail_destination([0.0, 0.0, 0.0, 5.0], 1.0, (900, 900)),
        None
    );
    assert_eq!(
        thumbnail_destination([0.0, 0.0, 100.0, 50.0], 1.0, (0, 900)),
        None
    );
}

#[test]
fn partially_scrolled_previews_crop_the_source_instead_of_stretching() {
    let dest = Rect::new(10, -20, 200, 100);
    let clip = Rect::new(0, 0, 300, 70);
    assert_eq!(
        clip_thumbnail(dest, clip, (400, 200)),
        Some((Rect::new(10, 0, 200, 70), Rect::new(0, 40, 400, 140)))
    );
    assert_eq!(
        clip_thumbnail(dest, Rect::new(0, 80, 300, 70), (400, 200)),
        None
    );
}
