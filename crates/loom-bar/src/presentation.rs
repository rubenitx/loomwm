use loom_core::{MonitorId, Rect, WindowId};

use crate::{BarConfig, BarModel, WindowMeta};

// GPUI's Windows displays divide absolute virtual-screen coordinates by the
// target monitor's scale, not by the primary monitor's scale.
pub(crate) fn logical_bar_bounds(rect: Rect, dpi: u32) -> [f32; 4] {
    let scale = dpi.max(1) as f32 / 96.0;
    [rect.x, rect.y, rect.w, rect.h].map(|value| value as f32 / scale)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Icon<'a> {
    pub id: WindowId,
    pub meta: Option<&'a WindowMeta>,
    pub focused: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chip<'a> {
    pub name: &'a str,
    pub name_text: &'a str,
    pub label: Option<&'a str>,
    pub focused: bool,
    pub empty: bool,
    pub icons: Vec<Icon<'a>>,
}

pub(crate) fn chips(model: &BarModel, monitor: MonitorId, config: BarConfig) -> Vec<Chip<'_>> {
    model
        .snapshot
        .workspaces
        .iter()
        .filter(|ws| ws.monitor == monitor)
        .filter_map(|ws| {
            let empty = ws.columns.iter().all(Vec::is_empty) && ws.floating.is_empty();
            if empty && config.hide_empty_workspaces {
                return None;
            }
            Some(Chip {
                name: &ws.name,
                name_text: if config.show_labels {
                    &ws.name
                } else if empty {
                    "·"
                } else {
                    ""
                },
                label: ws
                    .label
                    .as_deref()
                    .filter(|label| config.show_labels && !label.is_empty()),
                focused: ws.focused,
                empty,
                icons: ws
                    .columns
                    .iter()
                    .flatten()
                    .chain(&ws.floating)
                    .map(|&id| icon(model, id))
                    .collect(),
            })
        })
        .collect()
}

pub(crate) fn focused_app(model: &BarModel, monitor: MonitorId) -> Option<Icon<'_>> {
    let workspace = model
        .snapshot
        .workspaces
        .iter()
        .find(|ws| ws.monitor == monitor && ws.active)?;
    workspace.focused_window.map(|id| icon(model, id))
}

fn icon(model: &BarModel, id: WindowId) -> Icon<'_> {
    Icon {
        id,
        meta: model.windows.get(&id),
        focused: model.snapshot.focused_window == Some(id),
    }
}

pub(crate) fn clock(hour: u16, minute: u16, weekday: u16, month: u16, day: u16) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let weekday = WEEKDAYS[usize::from(weekday % 7)];
    let month = MONTHS[usize::from(month.clamp(1, 12) - 1)];
    clock_line(
        &format!("{hour:02}:{minute:02}"),
        &format!("{weekday} {day} {month}"),
    )
}

pub(crate) fn clock_line(time: &str, date: &str) -> String {
    format!("{time} · {date}")
}

pub(crate) fn rgb24(value: u32) -> [u8; 3] {
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Snapshot, WorkspaceSnapshot};

    fn workspace(name: &str, monitor: u64, focused: bool, columns: &[&[u64]]) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            layout: loom_core::LayoutKind::Niri,
            name: name.into(),
            label: (name == "Dev").then(|| "Web".to_owned()),
            monitor: MonitorId(monitor),
            active: focused || name == "Other monitor",
            focused,
            columns: columns
                .iter()
                .map(|column| column.iter().copied().map(WindowId).collect())
                .collect(),
            floating: vec![],
            focused_window: columns
                .first()
                .and_then(|col| col.last())
                .copied()
                .map(WindowId),
        }
    }

    fn model() -> BarModel {
        BarModel {
            snapshot: Snapshot {
                scratchpads: vec![],
                monitors: vec![],
                workspaces: vec![
                    workspace("Dev", 1, true, &[&[3, 1], &[2]]),
                    workspace("Other monitor", 2, false, &[&[4]]),
                    workspace("Free", 1, false, &[&[]]),
                    workspace("Mail", 1, false, &[&[5]]),
                ],
                focused_window: Some(WindowId(1)),
            },
            palette_requests: 0,
            overview_requests: 0,
            welcome_requests: 0,
            settings_requests: 0,
            config: Default::default(),
            switcher_requests: [0; 2],
            recent_windows: vec![],
            managed_foreground: None,
            bindings: Default::default(),
            windows: [(
                WindowId(1),
                WindowMeta {
                    title: "Loom notes".into(),
                    process_path: "notepad.exe".into(),
                },
            )]
            .into(),
        }
    }

    #[test]
    fn chips_follow_workspace_then_column_order_and_mark_only_actual_focus() {
        let model = model();
        let chips = chips(&model, MonitorId(1), BarConfig::default());
        assert_eq!(
            chips,
            [
                Chip {
                    name: "Dev",
                    name_text: "Dev",
                    label: Some("Web"),
                    focused: true,
                    empty: false,
                    icons: vec![
                        Icon {
                            id: WindowId(3),
                            meta: None,
                            focused: false
                        },
                        Icon {
                            id: WindowId(1),
                            meta: model.windows.get(&WindowId(1)),
                            focused: true
                        },
                        Icon {
                            id: WindowId(2),
                            meta: None,
                            focused: false
                        },
                    ]
                },
                Chip {
                    name: "Free",
                    name_text: "Free",
                    label: None,
                    focused: false,
                    empty: true,
                    icons: vec![]
                },
                Chip {
                    name: "Mail",
                    name_text: "Mail",
                    label: None,
                    focused: false,
                    empty: false,
                    icons: vec![Icon {
                        id: WindowId(5),
                        meta: None,
                        focused: false
                    },]
                },
            ]
        );
        assert!(!super::chips(&model, MonitorId(2), BarConfig::default())[0].focused);
    }

    #[test]
    fn floating_icons_follow_tiled_ones_and_keep_a_workspace_non_empty() {
        let mut model = model();
        model.snapshot.workspaces[0].floating = vec![WindowId(9)];
        let chips = chips(&model, MonitorId(1), BarConfig::default());
        let ids: Vec<u64> = chips[0].icons.iter().map(|icon| icon.id.0).collect();
        assert_eq!(ids, [3, 1, 2, 9]);

        model.snapshot.workspaces[0].columns.clear();
        let chips = super::chips(&model, MonitorId(1), BarConfig::default());
        assert!(!chips[0].empty);
    }

    #[test]
    fn hide_empty_removes_empty_chips_and_hide_labels_keeps_action_names() {
        let mut model = model();
        model.snapshot.workspaces[0].columns.clear();
        model.snapshot.workspaces[3].label = Some("Inbox".into());
        let config = BarConfig {
            hide_empty_workspaces: true,
            show_labels: false,
            ..BarConfig::default()
        };
        let chips = chips(&model, MonitorId(1), config);
        assert_eq!(chips.len(), 1);
        assert_eq!(
            (chips[0].name, chips[0].name_text, chips[0].label),
            ("Mail", "", None)
        );
    }

    #[test]
    fn focused_app_is_monitor_local_and_keeps_title_metadata() {
        let model = model();
        assert_eq!(
            focused_app(&model, MonitorId(1)),
            Some(Icon {
                id: WindowId(1),
                meta: model.windows.get(&WindowId(1)),
                focused: true
            })
        );
        assert_eq!(
            focused_app(&model, MonitorId(2)),
            Some(Icon {
                id: WindowId(4),
                meta: None,
                focused: false
            })
        );
        assert_eq!(focused_app(&model, MonitorId(9)), None);
    }

    #[test]
    fn clock_formats_local_time_and_date() {
        assert_eq!(clock(0, 5, 0, 1, 1), "00:05 · Sun 1 Jan");
        assert_eq!(clock(23, 59, 6, 12, 31), "23:59 · Sat 31 Dec");
        assert_eq!(clock_line("17:03", "sáb 12 dic"), "17:03 · sáb 12 dic");
    }

    #[test]
    fn bar_bounds_use_the_target_scale_and_keep_signed_virtual_screen_origins() {
        let secondary = Rect::new(-1920, -120, 1920, 32);
        assert_eq!(
            logical_bar_bounds(secondary, 96),
            [-1920.0, -120.0, 1920.0, 32.0]
        );
        assert_eq!(
            logical_bar_bounds(secondary, 144),
            [-1280.0, -80.0, 1280.0, 32.0 / 1.5]
        );
        assert_eq!(
            logical_bar_bounds(Rect::new(0, 28, 1920, 32), 96),
            [0.0, 28.0, 1920.0, 32.0]
        );
    }

    #[test]
    fn accent_is_rgb_and_ignores_high_byte() {
        assert_eq!(rgb24(0xaa17fff9), [0x17, 0xff, 0xf9]);
        assert_eq!(rgb24(0), [0; 3]);
    }
}
