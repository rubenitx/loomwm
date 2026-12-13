//! Workspace and monitor state for the tiled layout engines.

use std::collections::BTreeMap;

use crate::{
    ColumnDirection, Command, Direction, LayoutKind, LayoutSettings, Placement, Rect, Step, Strip,
    WindowId, WorkspaceTarget, command::SCRATCHPAD_SLOTS, dwindle::Dwindle,
};

/// Stable identifier of a backend monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MonitorId(pub u64);

/// Monitor geometry before the world reserves space for the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub name: String,
    pub bounds: Rect,
    pub work_area: Rect,
}

/// Workspace command name, optional display label and optional monitor pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceConfig {
    pub name: String,
    pub label: Option<String>,
    pub monitor: Option<usize>,
    pub layout: Option<LayoutKind>,
}

/// Actions the backend should perform after a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    pub focus: Option<WindowId>,
    pub close: Option<WindowId>,
    pub exec: Option<String>,
    pub quit: bool,
    pub reload: bool,
    pub toggle_bar: bool,
    pub toggle_palette: bool,
    pub toggle_overview: bool,
    pub show_welcome: bool,
    pub show_settings: bool,
    pub window_switcher: Option<Step>,
    pub toggle_dim: bool,
    pub launch_quake: bool,
}

/// Read-only state for UI and IPC clients.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Snapshot {
    pub monitors: Vec<MonitorSnapshot>,
    pub workspaces: Vec<WorkspaceSnapshot>,
    pub focused_window: Option<WindowId>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub scratchpads: Vec<ScratchpadSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScratchpadSnapshot {
    pub slot: u8,
    pub window: Option<WindowId>,
    pub visible: bool,
    pub label: Option<String>,
}

/// Placement policy for a managed window floating outside the tiled layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatingMode {
    Workspace,
    Scratchpad,
    Quake,
}

/// Monitor state including the effective work area and displayed workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MonitorSnapshot {
    pub id: MonitorId,
    pub name: String,
    pub bounds: Rect,
    pub work_area: Rect,
    pub active_workspace: String,
    pub focused: bool,
}

/// Workspace state including its columns and local focus, even when hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorkspaceSnapshot {
    pub name: String,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub label: Option<String>,
    /// `MonitorId(0)` when there are no monitors.
    pub monitor: MonitorId,
    pub active: bool,
    pub focused: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub layout: LayoutKind,
    pub columns: Vec<Vec<WindowId>>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub floating: Vec<WindowId>,
    pub focused_window: Option<WindowId>,
}

/// Which monitor a workspace belongs to.
#[derive(Debug, Clone, Copy)]
enum Home {
    /// A configured workspace without a pin.
    RoundRobin,
    /// A position in the current list; ad hoc named workspaces use the primary.
    Index(usize),
    /// A specific monitor; workspaces generated for a monitor that had none.
    Monitor(MonitorId),
}

#[derive(Debug)]
enum Tiling {
    Niri(Strip),
    Dwindle(Dwindle),
}

impl Tiling {
    fn new(kind: LayoutKind, settings: &LayoutSettings) -> Self {
        match kind {
            LayoutKind::Niri => Self::Niri(Strip::new(settings.clone())),
            LayoutKind::Dwindle => Self::Dwindle(Dwindle::default()),
        }
    }

    fn kind(&self) -> LayoutKind {
        match self {
            Self::Niri(_) => LayoutKind::Niri,
            Self::Dwindle(_) => LayoutKind::Dwindle,
        }
    }

    fn contains(&self, id: WindowId) -> bool {
        match self {
            Self::Niri(strip) => strip.contains(id),
            Self::Dwindle(tree) => tree.contains(id),
        }
    }

    fn windows(&self) -> Vec<WindowId> {
        match self {
            Self::Niri(strip) => strip.windows().collect(),
            Self::Dwindle(tree) => tree.windows(),
        }
    }

    fn columns(&self) -> Vec<Vec<WindowId>> {
        match self {
            Self::Niri(strip) => strip
                .columns()
                .iter()
                .map(|column| column.windows().to_vec())
                .collect(),
            Self::Dwindle(tree) => tree.windows().into_iter().map(|id| vec![id]).collect(),
        }
    }

    fn focused_window(&self) -> Option<WindowId> {
        match self {
            Self::Niri(strip) => strip.focused_window(),
            Self::Dwindle(tree) => tree.focused_window(),
        }
    }

    fn fullscreen_window(&self) -> Option<WindowId> {
        match self {
            Self::Niri(strip) => strip.fullscreen_window(),
            Self::Dwindle(tree) => tree.fullscreen_window(),
        }
    }

    fn focus_window(&mut self, id: WindowId) {
        match self {
            Self::Niri(strip) => {
                strip.focus_window(id);
            }
            Self::Dwindle(tree) => tree.focus_window(id),
        }
    }

    fn add_window(&mut self, id: WindowId, area: Rect, gap: i32) -> bool {
        match self {
            Self::Niri(strip) => strip.add_window(id),
            Self::Dwindle(tree) => tree.add_window_in(id, area, gap),
        }
    }

    fn remove_window(&mut self, id: WindowId) -> bool {
        match self {
            Self::Niri(strip) => strip.remove_window(id),
            Self::Dwindle(tree) => tree.remove_window(id),
        }
    }

    fn layout(&mut self, area: Rect, settings: &LayoutSettings) -> Vec<Placement> {
        match self {
            Self::Niri(strip) => strip.layout(area),
            Self::Dwindle(tree) => tree.layout_in(
                area,
                area.inset(settings.perimeter_gap()),
                settings.tiled_gap(),
            ),
        }
    }

    fn toggle(&mut self, area: Rect, settings: &LayoutSettings) {
        let kind = match self.kind() {
            LayoutKind::Niri => LayoutKind::Dwindle,
            LayoutKind::Dwindle => LayoutKind::Niri,
        };
        let mut next = Self::new(kind, settings);
        for id in self.windows() {
            next.add_window(
                id,
                area.inset(settings.perimeter_gap()),
                settings.tiled_gap(),
            );
        }
        let focused = self.focused_window();
        if let Some(fullscreen) = self.fullscreen_window() {
            next.focus_window(fullscreen);
            match &mut next {
                Self::Niri(strip) => strip.toggle_fullscreen(),
                Self::Dwindle(tree) => tree.toggle_fullscreen(),
            }
        }
        if let Some(id) = focused {
            next.focus_window(id);
        }
        *self = next;
    }
}

#[derive(Debug)]
struct Workspace {
    name: String,
    label: Option<String>,
    home: Home,
    monitor: Option<usize>,
    tiling: Tiling,
    floating: Vec<WindowId>,
    focused_float: Option<WindowId>,
}

impl Workspace {
    fn focused_window(&self) -> Option<WindowId> {
        self.focused_float
            .or_else(|| self.tiling.focused_window())
            .or_else(|| self.floating.last().copied())
    }

    fn add_window(&mut self, id: WindowId, floating: bool, area: Rect, gap: i32) -> bool {
        if floating {
            self.floating.push(id);
            self.focused_float = Some(id);
            true
        } else {
            self.focused_float = None;
            self.tiling.add_window(id, area, gap)
        }
    }

    fn remove_window(&mut self, id: WindowId) -> bool {
        if let Some(index) = self.floating.iter().position(|&window| window == id) {
            self.floating.remove(index);
            if self.focused_float == Some(id) {
                self.focused_float = None;
            }
            true
        } else {
            self.tiling.remove_window(id)
        }
    }

    fn focus_window(&mut self, id: WindowId) {
        if self.floating.contains(&id) {
            self.focused_float = Some(id);
        } else {
            self.focused_float = None;
            self.tiling.focus_window(id);
        }
    }

    fn toggle_floating(&mut self, area: Rect, gap: i32) {
        if let Some(id) = self.focused_window() {
            let floating = self.floating.contains(&id);
            self.remove_window(id);
            self.add_window(id, !floating, area, gap);
        }
    }
}

#[derive(Debug)]
struct Monitor {
    info: MonitorInfo,
    active: usize,
}

/// Platform-independent state for all monitors and workspaces.
#[derive(Debug)]
pub struct World {
    settings: LayoutSettings,
    workspaces: Vec<Workspace>,
    monitors: Vec<Monitor>,
    focused_monitor: Option<usize>,
    previous_workspace: Option<usize>,
    reserved_top: i32,
    scratchpads: [Option<WindowId>; SCRATCHPAD_SLOTS as usize],
    scratchpad_labels: BTreeMap<u8, String>,
    quake: Option<WindowId>,
    quake_height: Option<f32>,
}

impl World {
    /// Creates configured workspaces, or workspaces `1` through `9` if omitted.
    pub fn new(settings: LayoutSettings, workspaces: Vec<WorkspaceConfig>) -> Self {
        let mut world = Self {
            settings,
            workspaces: Vec::new(),
            monitors: Vec::new(),
            focused_monitor: None,
            previous_workspace: None,
            reserved_top: 0,
            scratchpads: [None; SCRATCHPAD_SLOTS as usize],
            scratchpad_labels: BTreeMap::new(),
            quake: None,
            quake_height: None,
        };
        if workspaces.is_empty() {
            for i in 1..=9 {
                world.push_workspace(i.to_string(), None, Home::RoundRobin, None, None);
            }
        } else {
            for config in workspaces {
                let home = config.monitor.map_or(Home::RoundRobin, Home::Index);
                world.push_workspace(config.name, config.label, home, None, config.layout);
            }
        }
        world
    }

    /// Reassigns workspaces to the current monitors, with the primary first.
    pub fn set_monitors(&mut self, monitors: Vec<MonitorInfo>) {
        let previous = self.active_workspace();
        let focused_id = self.focused_monitor.map(|i| self.monitors[i].info.id);
        let primary = (!monitors.is_empty()).then_some(0);
        let mut unpinned = (0..monitors.len()).cycle();
        for workspace in &mut self.workspaces {
            // An out-of-range pin or vanished home falls back to the primary.
            workspace.monitor = match workspace.home {
                Home::RoundRobin => unpinned.next(),
                Home::Index(index) => (index < monitors.len()).then_some(index),
                Home::Monitor(id) => monitors.iter().position(|monitor| monitor.id == id),
            }
            .or(primary);
        }

        let mut current = Vec::with_capacity(monitors.len());
        for (index, info) in monitors.into_iter().enumerate() {
            let active = self
                .monitors
                .iter()
                .find(|monitor| monitor.info.id == info.id)
                .map(|monitor| monitor.active)
                .filter(|&workspace| self.workspaces[workspace].monitor == Some(index))
                .or_else(|| {
                    self.workspaces
                        .iter()
                        .position(|ws| ws.monitor == Some(index))
                })
                .unwrap_or_else(|| {
                    let name = self.next_workspace_name();
                    self.push_workspace(name, None, Home::Monitor(info.id), Some(index), None)
                });
            current.push(Monitor { info, active });
        }
        self.focused_monitor = current
            .iter()
            .position(|monitor| Some(monitor.info.id) == focused_id)
            .or(primary);
        self.monitors = current;
        self.remember_previous(previous);
    }

    /// Applies new layout settings to every workspace (config reload).
    pub fn set_settings(&mut self, settings: LayoutSettings) {
        for workspace in &mut self.workspaces {
            if let Tiling::Niri(strip) = &mut workspace.tiling {
                strip.set_settings(settings.clone());
            }
        }
        self.settings = settings;
    }

    /// Reserves pixels at the top of each monitor's original work area.
    pub fn set_reserved_top(&mut self, px: i32) {
        self.reserved_top = px.max(0);
    }

    pub fn set_scratchpad_labels(&mut self, labels: BTreeMap<u8, String>) {
        self.scratchpad_labels = labels;
    }

    /// Enables Quake at the given height, or disables and parks it.
    pub fn set_quake_height(&mut self, height: Option<f32>) {
        self.quake_height = height.filter(|height| *height > 0.0 && *height <= 1.0);
        if self.quake_height.is_none()
            && let Some(id) = self.quake
        {
            self.park_overlay(id);
        }
    }

    /// Adopts one newly launched terminal into the current workspace.
    pub fn adopt_quake(&mut self, id: WindowId) -> bool {
        if self.quake_height.is_none()
            || self.quake.is_some()
            || !self.add_floating_window(id, None)
        {
            return false;
        }
        self.quake = Some(id);
        true
    }

    pub fn floating_mode(&self, id: WindowId) -> FloatingMode {
        if self.quake == Some(id) {
            FloatingMode::Quake
        } else if self.scratchpads.contains(&Some(id)) {
            FloatingMode::Scratchpad
        } else {
            FloatingMode::Workspace
        }
    }

    /// Hides a special window without forgetting it (for instance on OS minimize).
    pub fn park_overlay(&mut self, id: WindowId) {
        if self.floating_mode(id) != FloatingMode::Workspace {
            self.detach_window(id);
        }
    }

    /// Opens a window on a named workspace or the focused workspace.
    /// Unknown names are created on the primary monitor.
    pub fn add_window(&mut self, id: WindowId, workspace: Option<&str>) -> bool {
        self.add_window_in_mode(id, workspace, false)
    }

    /// Opens a managed floating window without inserting it into a column.
    pub fn add_floating_window(&mut self, id: WindowId, workspace: Option<&str>) -> bool {
        self.add_window_in_mode(id, workspace, true)
    }

    /// Whether a managed window currently floats above its workspace's tiles.
    pub fn is_floating(&self, id: WindowId) -> bool {
        self.floating_mode(id) != FloatingMode::Workspace
            || self
                .window_workspace(id)
                .is_some_and(|index| self.workspaces[index].floating.contains(&id))
    }

    fn add_window_in_mode(
        &mut self,
        id: WindowId,
        workspace: Option<&str>,
        floating: bool,
    ) -> bool {
        if self.window_workspace(id).is_some() || self.floating_mode(id) != FloatingMode::Workspace
        {
            return false;
        }
        let workspace = match workspace {
            Some(name) => self.named_workspace(name).unwrap_or_else(|| {
                let monitor = (!self.monitors.is_empty()).then_some(0);
                self.push_workspace(name.into(), None, Home::Index(0), monitor, None)
            }),
            None => match self.active_workspace() {
                Some(index) => index,
                None => return false,
            },
        };
        let added = self.insert_window(workspace, id, floating);
        if added && self.is_active(workspace) {
            self.activate(workspace);
        }
        added
    }

    /// Stops managing a window, returning whether it was managed.
    pub fn remove_window(&mut self, id: WindowId) -> bool {
        let special = self.floating_mode(id) != FloatingMode::Workspace;
        if self.quake == Some(id) {
            self.quake = None;
        }
        if let Some(slot) = self.scratchpads.iter_mut().find(|slot| **slot == Some(id)) {
            *slot = None;
        }
        self.detach_window(id) || special
    }

    fn detach_window(&mut self, id: WindowId) -> bool {
        self.window_workspace(id)
            .is_some_and(|index| self.workspaces[index].remove_window(id))
    }

    fn overlay_visible(&self, id: WindowId) -> bool {
        self.window_workspace(id)
            .is_some_and(|index| self.is_active(index))
    }

    fn toggle_overlay(&mut self, id: WindowId) -> Option<WindowId> {
        let target = self.active_workspace()?;
        let visible = self.overlay_visible(id);
        self.detach_window(id);
        if !visible {
            self.insert_window(target, id, true);
        }
        self.focused_window()
    }

    fn assign_scratchpad(&mut self, slot: usize) -> Option<WindowId> {
        let id = self.focused_window()?;
        if self.quake == Some(id) {
            return None;
        }
        match self.scratchpads[slot] {
            Some(window) if window == id => self.scratchpads[slot] = None,
            Some(_) => return None,
            None => {
                if let Some(previous) = self.scratchpads.iter_mut().find(|item| **item == Some(id))
                {
                    *previous = None;
                }
                self.scratchpads[slot] = Some(id);
                self.park_overlay(id);
            }
        }
        self.focused_window()
    }

    /// Synchronizes an OS focus event, showing the window's workspace if necessary.
    pub fn on_focus(&mut self, id: WindowId) -> bool {
        let Some(index) = self.window_workspace(id) else {
            return false;
        };
        self.workspaces[index].focus_window(id);
        if self.is_active(index) {
            self.focused_monitor = self.workspaces[index].monitor;
        } else {
            self.activate(index);
        }
        true
    }

    /// Applies a command and returns any requested backend actions.
    pub fn execute(&mut self, command: &Command) -> Effects {
        use Command::*;

        let mut effects = Effects::default();
        match command {
            Workspace(target) => {
                effects.focus = self
                    .resolve_workspace(target)
                    .and_then(|ws| self.activate(ws));
            }
            WorkspaceBack => {
                effects.focus = self.previous_workspace.and_then(|ws| self.activate(ws));
            }
            MoveToWorkspace(target) => {
                if let Some(target) = self.resolve_workspace(target)
                    && self.move_window(target)
                {
                    effects.focus = self.focused_window();
                }
            }
            FocusMonitor(step) => {
                effects.focus = self
                    .adjacent_monitor(*step)
                    .and_then(|ws| self.activate(ws));
            }
            MoveToMonitor(step) => {
                if let Some(target) = self.adjacent_monitor(*step)
                    && self.move_window(target)
                {
                    effects.focus = self.activate(target);
                }
            }
            Close => effects.close = self.focused_window(),
            Exec(command_line) => effects.exec = Some(command_line.clone()),
            Quit => effects.quit = true,
            Reload => effects.reload = true,
            ToggleBar => effects.toggle_bar = true,
            TogglePalette => effects.toggle_palette = true,
            ToggleOverview => effects.toggle_overview = true,
            Welcome => effects.show_welcome = true,
            Settings => effects.show_settings = true,
            WindowSwitcher(step) => effects.window_switcher = Some(*step),
            ToggleDim => effects.toggle_dim = true,
            Scratchpad(slot) => {
                if let Some(id) = scratchpad_index(*slot).and_then(|index| self.scratchpads[index])
                {
                    effects.focus = self.toggle_overlay(id);
                }
            }
            ScratchpadAssign(slot) => {
                effects.focus =
                    scratchpad_index(*slot).and_then(|index| self.assign_scratchpad(index));
            }
            ToggleQuake => {
                if self.quake_height.is_some() && self.active_workspace().is_some() {
                    if let Some(id) = self.quake {
                        effects.focus = self.toggle_overlay(id);
                    } else {
                        effects.launch_quake = true;
                    }
                }
            }
            ToggleFloating => {
                if let Some(index) = self.active_workspace()
                    && self
                        .focused_window()
                        .is_some_and(|id| self.floating_mode(id) == FloatingMode::Workspace)
                {
                    let area = self.workspace_area(index);
                    self.workspaces[index].toggle_floating(
                        area.inset(self.settings.perimeter_gap()),
                        self.settings.tiled_gap(),
                    );
                }
            }
            ToggleLayout => {
                if let Some(index) = self.active_workspace() {
                    let area = self.workspace_area(index);
                    self.workspaces[index].tiling.toggle(area, &self.settings);
                }
            }
            _ => effects.focus = self.execute_tiling(command),
        }
        effects
    }

    /// Lays out visible workspaces, including hide requests for all other windows.
    pub fn layout(&mut self) -> Vec<Placement> {
        let mut placements = Vec::new();
        for (index, workspace) in self.workspaces.iter_mut().enumerate() {
            let monitor = workspace.monitor;
            let area = monitor.map_or_else(Rect::default, |i| {
                work_area(&self.monitors[i].info, self.reserved_top)
            });
            let visible = monitor.is_some_and(|i| self.monitors[i].active == index);
            if let Some(monitor) = monitor.filter(|_| visible) {
                placements.extend(
                    workspace
                        .tiling
                        .layout(area, &self.settings)
                        .into_iter()
                        .map(|mut p| {
                            p.visible &= !self.monitors.iter().enumerate().any(|(i, other)| {
                                i != monitor && p.rect.intersects(&other.info.bounds)
                            });
                            p
                        }),
                );
            } else {
                placements.extend(workspace.tiling.windows().into_iter().map(|id| Placement {
                    id,
                    rect: Rect::default(),
                    visible: false,
                    floating: false,
                }));
            }
            placements.extend(workspace.floating.iter().map(|&id| Placement {
                id,
                rect: if self.quake == Some(id) {
                    quake_rect(
                        area,
                        self.settings.perimeter_gap(),
                        self.quake_height.unwrap_or(0.45),
                    )
                } else {
                    area
                },
                visible,
                floating: true,
            }));
        }
        placements.extend(
            self.scratchpads
                .iter()
                .flatten()
                .copied()
                .chain(self.quake)
                .filter(|&id| self.window_workspace(id).is_none())
                .map(|id| Placement {
                    id,
                    rect: Rect::default(),
                    visible: false,
                    floating: true,
                }),
        );
        placements
    }

    /// Captures workspaces, monitor geometry and the current focus.
    pub fn snapshot(&self) -> Snapshot {
        let focused = self.active_workspace();
        Snapshot {
            monitors: self
                .monitors
                .iter()
                .enumerate()
                .map(|(index, monitor)| MonitorSnapshot {
                    id: monitor.info.id,
                    name: monitor.info.name.clone(),
                    bounds: monitor.info.bounds,
                    work_area: work_area(&monitor.info, self.reserved_top),
                    active_workspace: self.workspaces[monitor.active].name.clone(),
                    focused: self.focused_monitor == Some(index),
                })
                .collect(),
            workspaces: self
                .workspaces
                .iter()
                .enumerate()
                .map(|(index, workspace)| WorkspaceSnapshot {
                    name: workspace.name.clone(),
                    label: workspace.label.clone(),
                    monitor: workspace
                        .monitor
                        .map_or(MonitorId(0), |i| self.monitors[i].info.id),
                    active: self.is_active(index),
                    focused: focused == Some(index),
                    layout: workspace.tiling.kind(),
                    columns: workspace.tiling.columns(),
                    floating: workspace.floating.clone(),
                    focused_window: workspace.focused_window(),
                })
                .collect(),
            focused_window: self.focused_window(),
            scratchpads: (1..=SCRATCHPAD_SLOTS)
                .zip(self.scratchpads)
                .map(|(slot, window)| ScratchpadSnapshot {
                    slot,
                    window,
                    visible: window.is_some_and(|id| self.overlay_visible(id)),
                    label: self.scratchpad_labels.get(&slot).cloned(),
                })
                .collect(),
        }
    }

    /// Returns the focused window on the focused monitor, if any.
    pub fn focused_window(&self) -> Option<WindowId> {
        self.active_workspace()
            .and_then(|index| self.workspaces[index].focused_window())
    }

    /// Returns the name of the workspace containing a managed window.
    pub fn workspace_of(&self, id: WindowId) -> Option<&str> {
        self.window_workspace(id)
            .map(|index| self.workspaces[index].name.as_str())
    }

    fn execute_tiling(&mut self, command: &Command) -> Option<WindowId> {
        use Command::*;

        let index = self.active_workspace()?;
        let area = self.workspace_area(index);
        let workspace = &mut self.workspaces[index];
        if let Tiling::Dwindle(tree) = &mut workspace.tiling {
            let gap = self.settings.tiled_gap();
            let tiles = area.inset(self.settings.perimeter_gap());
            return match *command {
                Focus(direction) => {
                    let id = tree.navigate_in(direction, tiles, gap, false)?;
                    workspace.focused_float = None;
                    Some(id)
                }
                Move(direction) if workspace.focused_float.is_none() => {
                    tree.navigate_in(direction, tiles, gap, true)
                }
                Resize(delta) if workspace.focused_float.is_none() => {
                    tree.resize(delta);
                    None
                }
                ToggleFullscreen if workspace.focused_float.is_none() => {
                    tree.toggle_fullscreen();
                    None
                }
                _ => None,
            };
        }
        let changes_focus = matches!(command, Focus(_) | FocusFirst | FocusLast | FocusColumn(_));
        if !changes_focus && workspace.focused_float.is_some() {
            return None;
        }
        let Tiling::Niri(strip) = &mut workspace.tiling else {
            unreachable!()
        };
        match *command {
            Focus(direction) => match direction {
                Direction::Left => strip.focus_left(),
                Direction::Right => strip.focus_right(),
                Direction::Up => strip.focus_up(),
                Direction::Down => strip.focus_down(),
            },
            FocusFirst => strip.focus_first(),
            FocusLast => strip.focus_last(),
            FocusColumn(index) => strip.focus_column(index),
            Move(direction) => match direction {
                Direction::Left => strip.move_window_left(),
                Direction::Right => strip.move_window_right(),
                Direction::Up => strip.move_window_up(),
                Direction::Down => strip.move_window_down(),
            },
            MoveColumn(direction) => match direction {
                ColumnDirection::Left => strip.move_column_left(),
                ColumnDirection::Right => strip.move_column_right(),
                ColumnDirection::First => strip.move_column_first(),
                ColumnDirection::Last => strip.move_column_last(),
            },
            CycleWidth(step) => strip.cycle_width(step == Step::Next),
            SetWidth(width) => strip.set_column_width(width),
            Resize(delta) => strip.resize_column(delta),
            ToggleFullWidth => strip.toggle_full_width(),
            ToggleFullscreen => strip.toggle_fullscreen(),
            Balance => strip.balance(),
            Center => {
                strip.center_focused(area.inset(strip.settings().perimeter_gap()).w);
            }
            _ => unreachable!("non-strip command"),
        }
        if changes_focus {
            let id = strip.focused_window()?;
            workspace.focused_float = None;
            Some(id)
        } else {
            None
        }
    }

    fn push_workspace(
        &mut self,
        name: String,
        label: Option<String>,
        home: Home,
        monitor: Option<usize>,
        layout: Option<LayoutKind>,
    ) -> usize {
        let index = self.workspaces.len();
        self.workspaces.push(Workspace {
            name,
            label,
            home,
            monitor,
            tiling: Tiling::new(
                layout.unwrap_or(self.settings.default_layout),
                &self.settings,
            ),
            floating: Vec::new(),
            focused_float: None,
        });
        index
    }

    fn next_workspace_name(&self) -> String {
        (1..)
            .map(|i| i.to_string())
            .find(|name| self.named_workspace(name).is_none())
            .unwrap()
    }

    fn named_workspace(&self, name: &str) -> Option<usize> {
        self.workspaces.iter().position(|ws| ws.name == name)
    }

    fn window_workspace(&self, id: WindowId) -> Option<usize> {
        self.workspaces
            .iter()
            .position(|workspace| workspace.tiling.contains(id) || workspace.floating.contains(&id))
    }

    fn active_workspace(&self) -> Option<usize> {
        self.focused_monitor
            .map(|index| self.monitors[index].active)
    }

    fn is_active(&self, workspace: usize) -> bool {
        self.workspaces[workspace]
            .monitor
            .is_some_and(|i| self.monitors[i].active == workspace)
    }

    fn remember_previous(&mut self, previous: Option<usize>) {
        if previous.is_some() && self.active_workspace() != previous {
            self.previous_workspace = previous;
        }
    }

    fn activate(&mut self, workspace: usize) -> Option<WindowId> {
        let previous = self.active_workspace();
        let monitor = self.workspaces[workspace].monitor?;
        self.monitors[monitor].active = workspace;
        self.focused_monitor = Some(monitor);
        self.remember_previous(previous);
        self.focused_window()
    }

    fn resolve_workspace(&self, target: &WorkspaceTarget) -> Option<usize> {
        match target {
            WorkspaceTarget::Named(name) => self.named_workspace(name),
            WorkspaceTarget::Relative(step) => {
                let monitor = self.focused_monitor?;
                let candidates: Vec<_> = self
                    .workspaces
                    .iter()
                    .enumerate()
                    .filter(|(_, ws)| ws.monitor == Some(monitor))
                    .map(|(index, _)| index)
                    .collect();
                let current = candidates
                    .iter()
                    .position(|&i| i == self.monitors[monitor].active)?;
                Some(candidates[wrapped(current, candidates.len(), *step)])
            }
        }
    }

    fn adjacent_monitor(&self, step: Step) -> Option<usize> {
        let current = self.focused_monitor?;
        Some(self.monitors[wrapped(current, self.monitors.len(), step)].active)
    }

    /// Whether this window is the fullscreen tile in its workspace.
    pub fn is_fullscreen(&self, id: WindowId) -> bool {
        self.window_workspace(id)
            .is_some_and(|index| self.workspaces[index].tiling.fullscreen_window() == Some(id))
    }

    fn workspace_area(&self, index: usize) -> Rect {
        self.workspaces[index]
            .monitor
            .or((!self.monitors.is_empty()).then_some(0))
            .map_or_else(Rect::default, |i| {
                work_area(&self.monitors[i].info, self.reserved_top)
            })
    }

    fn insert_window(&mut self, index: usize, id: WindowId, floating: bool) -> bool {
        let area = self.workspace_area(index);
        self.workspaces[index].add_window(
            id,
            floating,
            area.inset(self.settings.perimeter_gap()),
            self.settings.tiled_gap(),
        )
    }

    fn move_window(&mut self, target: usize) -> bool {
        let Some(source) = self.active_workspace().filter(|&source| source != target) else {
            return false;
        };
        let Some(id) = self.workspaces[source].focused_window() else {
            return false;
        };
        let floating = self.workspaces[source].floating.contains(&id);
        self.workspaces[source].remove_window(id);
        self.insert_window(target, id, floating)
    }
}

fn scratchpad_index(slot: u8) -> Option<usize> {
    (1..=SCRATCHPAD_SLOTS)
        .contains(&slot)
        .then(|| usize::from(slot - 1))
}

fn quake_rect(area: Rect, gap: i32, height: f32) -> Rect {
    let x_gap = gap.clamp(0, (area.w.saturating_sub(1) / 2).max(0));
    let y_gap = gap.clamp(0, area.h.saturating_sub(1).max(0));
    let h = (area.h as f32 * height).round() as i32;
    Rect::new(
        area.x + x_gap,
        area.y + y_gap,
        area.w - 2 * x_gap,
        h.clamp(0, (area.h - y_gap).max(0)),
    )
}

fn wrapped(index: usize, len: usize, step: Step) -> usize {
    match step {
        Step::Next => (index + 1) % len,
        Step::Prev => index.checked_sub(1).unwrap_or(len - 1),
    }
}

fn work_area(info: &MonitorInfo, reserved_top: i32) -> Rect {
    let mut area = info.work_area;
    let top = reserved_top.min(area.h.max(0));
    area.y += top;
    area.h -= top;
    area
}
