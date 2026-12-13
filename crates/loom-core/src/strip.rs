use crate::{LayoutKind, Rect};

/// Opaque identifier of a managed window (an `HWND` on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowId(pub u64);

/// When the viewport centres the focused column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CenterMode {
    /// Scroll only as much as needed to show the focused column.
    #[default]
    Never,
    /// Always centre the focused column.
    Always,
    /// Centre the focused column only when it would not fit next to the previous view.
    OnOverflow,
}

/// Layout tunables shared by every strip.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutSettings {
    /// Layout used when creating workspaces without an override.
    pub default_layout: LayoutKind,
    /// Gap in pixels between columns and stacked windows.
    pub gap: i32,
    /// Perimeter gap; when omitted it follows the inner gap.
    pub outer_gap: Option<i32>,
    /// Width of a new column as a fraction of the viewport.
    pub default_width: f32,
    /// Widths visited by [`Strip::cycle_width`], ascending.
    pub width_presets: Vec<f32>,
    /// A lone column fills the whole viewport.
    pub single_window_fill: bool,
    pub center: CenterMode,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            default_layout: LayoutKind::Niri,
            gap: 16,
            outer_gap: None,
            default_width: 0.5,
            width_presets: vec![1.0 / 3.0, 0.5, 2.0 / 3.0],
            single_window_fill: true,
            center: CenterMode::Never,
        }
    }
}

impl LayoutSettings {
    pub(crate) fn tiled_gap(&self) -> i32 {
        self.gap.clamp(0, 200)
    }

    pub fn perimeter_gap(&self) -> i32 {
        self.outer_gap.unwrap_or(self.gap).clamp(0, 200)
    }

    /// Returns a copy with every value forced into its valid range.
    pub fn sanitized(mut self) -> Self {
        self.gap = self.tiled_gap();
        self.default_width = clamp_width(self.default_width);
        self.width_presets.retain(|w| w.is_finite());
        for width in &mut self.width_presets {
            *width = clamp_width(*width);
        }
        self.width_presets.sort_by(f32::total_cmp);
        self.width_presets.dedup();
        if self.width_presets.is_empty() {
            self.width_presets.push(self.default_width);
        }
        self
    }
}

/// A vertical stack of windows sharing one width.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    windows: Vec<WindowId>,
    focused: usize,
    /// Width as a fraction of the usable viewport width (`0.1..=1.0`).
    width: f32,
    /// Temporarily spans the whole viewport; `width` is kept for restoring.
    full_width: bool,
}

impl Column {
    fn new(id: WindowId, width: f32) -> Self {
        Self {
            windows: vec![id],
            focused: 0,
            width,
            full_width: false,
        }
    }

    pub fn windows(&self) -> &[WindowId] {
        &self.windows
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn is_full_width(&self) -> bool {
        self.full_width
    }

    pub fn focused_window(&self) -> WindowId {
        self.windows[self.focused]
    }

    fn effective_width(&self) -> f32 {
        if self.full_width { 1.0 } else { self.width }
    }
}

/// Where a window must be placed after a layout pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub id: WindowId,
    /// Tile frame for tiled windows; workspace work area for floating windows.
    pub rect: Rect,
    /// Floating windows have no tile geometry. The backend preserves their own rect.
    pub floating: bool,
    /// `false` when the window must be hidden (outside the viewport or on a
    /// workspace that is not shown).
    pub visible: bool,
}

/// An infinite horizontal strip of columns seen through a scrolling viewport.
#[derive(Debug, Clone)]
pub struct Strip {
    columns: Vec<Column>,
    focused: usize,
    /// Horizontal viewport offset in strip coordinates.
    scroll: i32,
    fullscreen: Option<WindowId>,
    settings: LayoutSettings,
}

impl Default for Strip {
    fn default() -> Self {
        Self::new(LayoutSettings::default())
    }
}

impl Strip {
    pub fn new(settings: LayoutSettings) -> Self {
        Self {
            columns: Vec::new(),
            focused: 0,
            scroll: 0,
            fullscreen: None,
            settings: settings.sanitized(),
        }
    }

    pub fn settings(&self) -> &LayoutSettings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: LayoutSettings) {
        self.settings = settings.sanitized();
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn focused_column(&self) -> Option<usize> {
        (!self.columns.is_empty()).then_some(self.focused)
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn len(&self) -> usize {
        self.columns.iter().map(|c| c.windows.len()).sum()
    }

    pub fn windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.columns.iter().flat_map(|c| c.windows.iter().copied())
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.columns.get(self.focused).map(Column::focused_window)
    }

    pub fn fullscreen_window(&self) -> Option<WindowId> {
        self.fullscreen
    }

    pub fn contains(&self, id: WindowId) -> bool {
        self.position_of(id).is_some()
    }

    /// Opens `id` in a new column to the right of the focused one and focuses it.
    /// Returns `false` (and changes nothing) if the window is already managed.
    pub fn add_window(&mut self, id: WindowId) -> bool {
        self.add_window_with_width(id, self.settings.default_width)
    }

    /// Like [`Strip::add_window`] with an explicit column width.
    pub fn add_window_with_width(&mut self, id: WindowId, width: f32) -> bool {
        if self.contains(id) {
            return false;
        }
        let index = if self.columns.is_empty() {
            0
        } else {
            self.focused + 1
        };
        self.columns
            .insert(index, Column::new(id, clamp_width(width)));
        self.focused = index;
        self.fullscreen = None;
        true
    }

    /// Stops managing `id`. Empty columns disappear and focus stays nearby.
    pub fn remove_window(&mut self, id: WindowId) -> bool {
        let Some((col, row)) = self.position_of(id) else {
            return false;
        };
        if self.fullscreen == Some(id) {
            self.fullscreen = None;
        }
        let column = &mut self.columns[col];
        column.windows.remove(row);
        if column.windows.is_empty() {
            self.columns.remove(col);
            if col < self.focused || self.focused >= self.columns.len() {
                self.focused = self.focused.saturating_sub(1);
            }
        } else if column.focused >= column.windows.len() || row < column.focused {
            column.focused = column.focused.saturating_sub(1);
        }
        true
    }

    /// Focuses `id` if it lives in this strip.
    pub fn focus_window(&mut self, id: WindowId) -> bool {
        let Some((col, row)) = self.position_of(id) else {
            return false;
        };
        self.focused = col;
        self.columns[col].focused = row;
        true
    }

    pub fn focus_left(&mut self) {
        self.focused = self.focused.saturating_sub(1);
    }

    pub fn focus_right(&mut self) {
        if self.focused + 1 < self.columns.len() {
            self.focused += 1;
        }
    }

    pub fn focus_up(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.focused = column.focused.saturating_sub(1);
        }
    }

    pub fn focus_down(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused)
            && column.focused + 1 < column.windows.len()
        {
            column.focused += 1;
        }
    }

    pub fn focus_first(&mut self) {
        self.focused = 0;
    }

    pub fn focus_last(&mut self) {
        self.focused = self.columns.len().saturating_sub(1);
    }

    /// Focuses the column at 1-based `index`; out-of-range indexes are ignored.
    pub fn focus_column(&mut self, index: usize) {
        if (1..=self.columns.len()).contains(&index) {
            self.focused = index - 1;
        }
    }

    pub fn move_column_left(&mut self) {
        if self.focused > 0 {
            self.columns.swap(self.focused, self.focused - 1);
            self.focused -= 1;
        }
    }

    pub fn move_column_right(&mut self) {
        if self.focused + 1 < self.columns.len() {
            self.columns.swap(self.focused, self.focused + 1);
            self.focused += 1;
        }
    }

    pub fn move_column_first(&mut self) {
        if self.focused < self.columns.len() {
            let column = self.columns.remove(self.focused);
            self.columns.insert(0, column);
            self.focused = 0;
        }
    }

    pub fn move_column_last(&mut self) {
        if self.focused < self.columns.len() {
            let column = self.columns.remove(self.focused);
            self.columns.push(column);
            self.focused = self.columns.len() - 1;
        }
    }

    /// Moves the focused window one step left: out of a shared column into a
    /// new column on its left, or into the column on its left when alone.
    pub fn move_window_left(&mut self) {
        if self
            .columns
            .get(self.focused)
            .is_some_and(|c| c.windows.len() > 1)
        {
            self.expel(false);
        } else {
            self.consume_into_left();
        }
    }

    /// Mirror of [`Strip::move_window_left`].
    pub fn move_window_right(&mut self) {
        if self
            .columns
            .get(self.focused)
            .is_some_and(|c| c.windows.len() > 1)
        {
            self.expel(true);
        } else {
            self.consume_into_right();
        }
    }

    /// Swaps the focused window with the one above it in its column.
    pub fn move_window_up(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused)
            && column.focused > 0
        {
            column.windows.swap(column.focused, column.focused - 1);
            column.focused -= 1;
        }
    }

    /// Swaps the focused window with the one below it in its column.
    pub fn move_window_down(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused)
            && column.focused + 1 < column.windows.len()
        {
            column.windows.swap(column.focused, column.focused + 1);
            column.focused += 1;
        }
    }

    /// Moves the focused window into the bottom of the column on its left
    /// (niri's `consume-into-column`).
    pub fn consume_into_left(&mut self) {
        if self.focused == 0 || self.columns.is_empty() {
            return;
        }
        self.consume_into(self.focused - 1);
    }

    /// Moves the focused window into the bottom of the column on its right.
    pub fn consume_into_right(&mut self) {
        if self.focused + 1 >= self.columns.len() {
            return;
        }
        self.consume_into(self.focused + 1);
    }

    /// Pulls the focused window out of its column into a new column on the right.
    pub fn expel_right(&mut self) {
        self.expel(true);
    }

    /// Pulls the focused window out of its column into a new column on the left.
    pub fn expel_left(&mut self) {
        self.expel(false);
    }

    /// Sets the focused column width as a fraction of the viewport.
    pub fn set_column_width(&mut self, width: f32) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.width = clamp_width(width);
            column.full_width = false;
        }
    }

    /// Changes the focused column width by `delta` (a fraction of the viewport).
    pub fn resize_column(&mut self, delta: f32) {
        if let Some(column) = self.columns.get(self.focused) {
            let width = column.effective_width() + delta;
            self.set_column_width(width);
        }
    }

    /// Steps the focused column through the width presets (OmniWM's
    /// "cycle size"), wrapping around at either end.
    pub fn cycle_width(&mut self, forward: bool) {
        let Some(column) = self.columns.get(self.focused) else {
            return;
        };
        let current = column.effective_width();
        let presets = &self.settings.width_presets;
        const EPSILON: f32 = 0.01;
        let next = if forward {
            presets
                .iter()
                .copied()
                .find(|w| *w > current + EPSILON)
                .unwrap_or(presets[0])
        } else {
            presets
                .iter()
                .rev()
                .copied()
                .find(|w| *w < current - EPSILON)
                .unwrap_or(presets[presets.len() - 1])
        };
        self.set_column_width(next);
    }

    /// Makes the focused column span the whole viewport, or restores it.
    pub fn toggle_full_width(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.full_width = !column.full_width;
        }
    }

    /// Resets every column to the default width.
    pub fn balance(&mut self) {
        let width = self.settings.default_width;
        for column in &mut self.columns {
            column.width = width;
            column.full_width = false;
        }
    }

    /// Fills the whole monitor with the focused window, or leaves fullscreen.
    pub fn toggle_fullscreen(&mut self) {
        let focused = self.focused_window();
        self.fullscreen = if self.fullscreen.is_some() && self.fullscreen == focused {
            None
        } else {
            focused
        };
    }

    /// Scrolls the viewport so the focused column sits in the middle.
    pub fn center_focused(&mut self, viewport_width: i32) {
        let (starts, widths) = self.geometry(viewport_width);
        if let (Some(start), Some(width)) = (starts.get(self.focused), widths.get(self.focused)) {
            self.scroll = start + width / 2 - viewport_width / 2;
        }
    }

    /// Computes window rectangles for `area` (the monitor work area) and
    /// scrolls the viewport so the focused column is visible.
    pub fn layout(&mut self, area: Rect) -> Vec<Placement> {
        let gap = self.settings.gap;
        let usable = area.inset(self.settings.perimeter_gap());
        let (starts, widths) = self.geometry(usable.w);
        self.scroll_to_focus(&starts, &widths, usable.w);

        let mut placements = Vec::with_capacity(self.len());
        for ((column, start), width) in self.columns.iter().zip(&starts).zip(&widths) {
            let x = usable.x + start - self.scroll;
            let count = column.windows.len() as i32;
            let height = ((usable.h - gap * (count - 1)) / count).max(1);
            for (row, id) in column.windows.iter().enumerate() {
                let y = usable.y + row as i32 * (height + gap);
                let rect = Rect::new(x, y, *width, height);
                placements.push(Placement {
                    floating: false,
                    id: *id,
                    rect,
                    visible: self.fullscreen.is_none() && rect.intersects(&usable),
                });
            }
        }
        if let Some(id) = self.fullscreen
            && let Some(placement) = placements.iter_mut().find(|p| p.id == id)
        {
            placement.rect = area;
            placement.visible = true;
        }
        placements
    }

    fn geometry(&self, viewport_width: i32) -> (Vec<i32>, Vec<i32>) {
        let gap = self.settings.gap;
        let lone = self.settings.single_window_fill && self.columns.len() == 1;
        let widths: Vec<i32> = self
            .columns
            .iter()
            .map(|c| {
                let fraction = if lone { 1.0 } else { c.effective_width() };
                // A fraction of the viewport, minus its share of the gap so
                // that two half-width columns fit side by side exactly.
                let share = (fraction * (viewport_width + gap) as f32).round() as i32 - gap;
                share.clamp(1, viewport_width.max(1))
            })
            .collect();
        let mut starts = Vec::with_capacity(widths.len());
        let mut cursor = 0;
        for width in &widths {
            starts.push(cursor);
            cursor += width + gap;
        }
        (starts, widths)
    }

    fn scroll_to_focus(&mut self, starts: &[i32], widths: &[i32], viewport: i32) {
        let (Some(&start), Some(&width)) = (starts.get(self.focused), widths.get(self.focused))
        else {
            self.scroll = 0;
            return;
        };
        let fits = start >= self.scroll && start + width <= self.scroll + viewport;
        match self.settings.center {
            CenterMode::Always => self.scroll = start + width / 2 - viewport / 2,
            CenterMode::OnOverflow if !fits => {
                self.scroll = start + width / 2 - viewport / 2;
            }
            _ if start < self.scroll => self.scroll = start,
            _ if start + width > self.scroll + viewport => self.scroll = start + width - viewport,
            _ => {}
        }
        let total = starts.last().zip(widths.last()).map_or(0, |(s, w)| s + w);
        if total <= viewport && self.settings.center == CenterMode::Never {
            self.scroll = 0;
        }
    }

    fn consume_into(&mut self, target_index: usize) {
        let id = self.columns[self.focused].focused_window();
        let source_index = self.focused;
        let source_len = self.columns[source_index].windows.len();
        self.columns[source_index].windows.retain(|w| *w != id);
        let target_index = if source_len == 1 {
            self.columns.remove(source_index);
            if target_index > source_index {
                target_index - 1
            } else {
                target_index
            }
        } else {
            let source = &mut self.columns[source_index];
            source.focused = source.focused.min(source.windows.len() - 1);
            target_index
        };
        let target = &mut self.columns[target_index];
        target.windows.push(id);
        target.focused = target.windows.len() - 1;
        self.focused = target_index;
    }

    fn expel(&mut self, to_right: bool) {
        let Some(column) = self.columns.get_mut(self.focused) else {
            return;
        };
        if column.windows.len() < 2 {
            return;
        }
        let id = column.windows.remove(column.focused);
        column.focused = column.focused.min(column.windows.len() - 1);
        let width = column.width;
        let index = if to_right {
            self.focused + 1
        } else {
            self.focused
        };
        self.columns.insert(index, Column::new(id, width));
        self.focused = index;
    }

    fn position_of(&self, id: WindowId) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(col, column)| {
            column
                .windows
                .iter()
                .position(|w| *w == id)
                .map(|row| (col, row))
        })
    }
}

fn clamp_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(0.1, 1.0)
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1000, 600);

    fn settings(gap: i32) -> LayoutSettings {
        LayoutSettings {
            gap,
            single_window_fill: false,
            ..LayoutSettings::default()
        }
    }

    fn strip_with(n: u64) -> Strip {
        let mut strip = Strip::new(settings(0));
        for i in 1..=n {
            strip.add_window(WindowId(i));
        }
        strip
    }

    fn rect_of(placements: &[Placement], id: u64) -> Placement {
        *placements.iter().find(|p| p.id == WindowId(id)).unwrap()
    }

    fn shape(strip: &Strip) -> Vec<Vec<u64>> {
        strip
            .columns()
            .iter()
            .map(|c| c.windows().iter().map(|w| w.0).collect())
            .collect()
    }

    #[test]
    fn new_window_opens_right_of_focus_and_takes_focus() {
        let mut strip = strip_with(2);
        strip.focus_left();
        strip.add_window(WindowId(3));
        assert_eq!(shape(&strip), [vec![1], vec![3], vec![2]]);
        assert_eq!(strip.focused_window(), Some(WindowId(3)));
    }

    #[test]
    fn adding_a_managed_window_twice_is_rejected() {
        let mut strip = strip_with(1);
        assert!(!strip.add_window(WindowId(1)));
        assert_eq!(strip.columns().len(), 1);
    }

    #[test]
    fn viewport_scrolls_to_keep_focused_column_visible() {
        let mut strip = strip_with(3);
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 3).rect, Rect::new(500, 0, 500, 600));
        assert_eq!(rect_of(&placements, 2).rect, Rect::new(0, 0, 500, 600));
        assert!(!rect_of(&placements, 1).visible);

        strip.focus_left();
        strip.focus_left();
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 1).rect, Rect::new(0, 0, 500, 600));
        assert!(!rect_of(&placements, 3).visible);
    }

    #[test]
    fn gaps_surround_and_separate_columns() {
        let mut strip = Strip::new(settings(10));
        strip.add_window(WindowId(1));
        strip.add_window(WindowId(2));
        strip.focus_left();
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 1).rect, Rect::new(10, 10, 485, 580));
        assert_eq!(rect_of(&placements, 2).rect, Rect::new(505, 10, 485, 580));
    }

    #[test]
    fn lone_window_fills_the_viewport_when_enabled() {
        let mut strip = Strip::new(LayoutSettings {
            gap: 10,
            ..LayoutSettings::default()
        });
        strip.add_window(WindowId(1));
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 1).rect, Rect::new(10, 10, 980, 580));
    }

    #[test]
    fn windows_in_a_column_split_height_evenly() {
        let mut strip = strip_with(2);
        strip.consume_into_left();
        assert_eq!(strip.columns().len(), 1);
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 1).rect, Rect::new(0, 0, 500, 300));
        assert_eq!(rect_of(&placements, 2).rect, Rect::new(0, 300, 500, 300));
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
    }

    #[test]
    fn expel_moves_window_back_to_its_own_column() {
        let mut strip = strip_with(2);
        strip.consume_into_left();
        strip.expel_right();
        assert_eq!(shape(&strip), [vec![1], vec![2]]);
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
    }

    #[test]
    fn move_window_consumes_when_alone_and_expels_when_stacked() {
        let mut strip = strip_with(3);
        strip.move_window_left();
        assert_eq!(shape(&strip), [vec![1], vec![2, 3]]);
        strip.move_window_left();
        assert_eq!(shape(&strip), [vec![1], vec![3], vec![2]]);
        strip.move_window_right();
        assert_eq!(shape(&strip), [vec![1], vec![2, 3]]);
        strip.move_window_right();
        assert_eq!(shape(&strip), [vec![1], vec![2], vec![3]]);
        assert_eq!(strip.focused_window(), Some(WindowId(3)));
    }

    #[test]
    fn move_window_up_and_down_reorder_inside_the_column() {
        let mut strip = strip_with(2);
        strip.consume_into_left();
        strip.move_window_up();
        assert_eq!(shape(&strip), [vec![2, 1]]);
        strip.move_window_down();
        assert_eq!(shape(&strip), [vec![1, 2]]);
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
    }

    #[test]
    fn removing_focused_column_keeps_focus_on_a_neighbour() {
        let mut strip = strip_with(3);
        assert!(strip.remove_window(WindowId(3)));
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
        assert!(!strip.remove_window(WindowId(42)));
        strip.remove_window(WindowId(1));
        strip.remove_window(WindowId(2));
        assert!(strip.is_empty());
        assert_eq!(strip.focused_window(), None);
        assert!(strip.layout(AREA).is_empty());
    }

    #[test]
    fn moving_columns_reorders_and_keeps_focus() {
        let mut strip = strip_with(3);
        strip.move_column_left();
        strip.move_column_left();
        strip.move_column_left();
        assert_eq!(shape(&strip), [vec![3], vec![1], vec![2]]);
        assert_eq!(strip.focused_window(), Some(WindowId(3)));
        strip.move_column_last();
        assert_eq!(shape(&strip), [vec![1], vec![2], vec![3]]);
        strip.move_column_first();
        assert_eq!(shape(&strip), [vec![3], vec![1], vec![2]]);
    }

    #[test]
    fn focus_first_last_and_by_index() {
        let mut strip = strip_with(4);
        strip.focus_first();
        assert_eq!(strip.focused_window(), Some(WindowId(1)));
        strip.focus_last();
        assert_eq!(strip.focused_window(), Some(WindowId(4)));
        strip.focus_column(2);
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
        strip.focus_column(9);
        assert_eq!(strip.focused_window(), Some(WindowId(2)));
        assert!(strip.focus_window(WindowId(3)));
        assert_eq!(strip.focused_window(), Some(WindowId(3)));
        assert!(!strip.focus_window(WindowId(99)));
    }

    #[test]
    fn column_width_is_clamped() {
        let mut strip = strip_with(1);
        strip.set_column_width(5.0);
        assert_eq!(strip.columns()[0].width(), 1.0);
        strip.set_column_width(f32::NAN);
        assert_eq!(strip.columns()[0].width(), 0.5);
        strip.set_column_width(0.0);
        assert_eq!(strip.columns()[0].width(), 0.1);
    }

    #[test]
    fn cycle_width_walks_presets_and_wraps() {
        let mut strip = strip_with(1);
        strip.cycle_width(true);
        assert!((strip.columns()[0].width() - 2.0 / 3.0).abs() < 1e-6);
        strip.cycle_width(true);
        assert!((strip.columns()[0].width() - 1.0 / 3.0).abs() < 1e-6);
        strip.cycle_width(false);
        assert!((strip.columns()[0].width() - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn full_width_toggles_and_balance_resets() {
        let mut strip = strip_with(2);
        strip.toggle_full_width();
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 2).rect, Rect::new(0, 0, 1000, 600));
        strip.toggle_full_width();
        strip.set_column_width(0.8);
        strip.balance();
        assert!(strip.columns().iter().all(|c| c.width() == 0.5));
    }

    #[test]
    fn fullscreen_fills_the_area_and_hides_the_rest() {
        let mut strip = Strip::new(settings(10));
        strip.add_window(WindowId(1));
        strip.add_window(WindowId(2));
        strip.toggle_fullscreen();
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 2).rect, AREA);
        assert!(rect_of(&placements, 2).visible);
        assert!(!rect_of(&placements, 1).visible);
        strip.toggle_fullscreen();
        assert_eq!(strip.fullscreen_window(), None);
    }

    #[test]
    fn centering_puts_the_focused_column_in_the_middle() {
        let mut strip = Strip::new(LayoutSettings {
            gap: 0,
            center: CenterMode::Always,
            single_window_fill: false,
            ..LayoutSettings::default()
        });
        strip.add_window(WindowId(1));
        strip.add_window(WindowId(2));
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 2).rect.x, 250);
    }

    #[test]
    fn settings_are_sanitized() {
        let settings = LayoutSettings {
            gap: -5,
            default_width: 7.0,
            width_presets: vec![f32::NAN, 0.9, 0.2, 0.9],
            ..LayoutSettings::default()
        }
        .sanitized();
        assert_eq!(settings.gap, 0);
        assert_eq!(settings.default_width, 1.0);
        assert_eq!(settings.width_presets, vec![0.2, 0.9]);
    }
}
