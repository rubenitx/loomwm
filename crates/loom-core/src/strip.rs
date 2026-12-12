use crate::Rect;

/// Opaque identifier of a managed window (an `HWND` on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// A vertical stack of windows sharing one width.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    windows: Vec<WindowId>,
    focused: usize,
    /// Width as a fraction of the usable viewport width (`0.0..=1.0`).
    width: f32,
}

impl Column {
    fn new(id: WindowId, width: f32) -> Self {
        Self {
            windows: vec![id],
            focused: 0,
            width,
        }
    }

    pub fn windows(&self) -> &[WindowId] {
        &self.windows
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn focused_window(&self) -> WindowId {
        self.windows[self.focused]
    }
}

/// Where a window must be placed after a layout pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub id: WindowId,
    pub rect: Rect,
    /// `false` when the window lies completely outside the viewport.
    pub visible: bool,
}

/// An infinite horizontal strip of columns seen through a scrolling viewport.
#[derive(Debug, Clone)]
pub struct Strip {
    columns: Vec<Column>,
    focused: usize,
    /// Horizontal viewport offset in strip coordinates.
    scroll: i32,
    gap: i32,
    default_width: f32,
}

impl Strip {
    pub fn new(gap: i32, default_width: f32) -> Self {
        Self {
            columns: Vec::new(),
            focused: 0,
            scroll: 0,
            gap: gap.max(0),
            default_width: clamp_width(default_width),
        }
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.columns.get(self.focused).map(Column::focused_window)
    }

    pub fn contains(&self, id: WindowId) -> bool {
        self.position_of(id).is_some()
    }

    /// Opens `id` in a new column to the right of the focused one and focuses it.
    /// Returns `false` (and changes nothing) if the window is already managed.
    pub fn add_window(&mut self, id: WindowId) -> bool {
        if self.contains(id) {
            return false;
        }
        let index = if self.columns.is_empty() {
            0
        } else {
            self.focused + 1
        };
        self.columns
            .insert(index, Column::new(id, self.default_width));
        self.focused = index;
        true
    }

    /// Stops managing `id`. Empty columns disappear and focus stays nearby.
    pub fn remove_window(&mut self, id: WindowId) -> bool {
        let Some((col, row)) = self.position_of(id) else {
            return false;
        };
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

    /// Moves the focused window into the bottom of the column on its left
    /// (niri's `consume-into-column`).
    pub fn consume_into_left(&mut self) {
        if self.focused == 0 || self.columns.is_empty() {
            return;
        }
        let target_index = self.focused - 1;
        let id = self.columns[self.focused].focused_window();
        self.remove_window(id);
        let target = &mut self.columns[target_index];
        target.windows.push(id);
        target.focused = target.windows.len() - 1;
        self.focused = target_index;
    }

    /// Pulls the focused window out of its column into a new column on the right.
    pub fn expel_right(&mut self) {
        let Some(column) = self.columns.get_mut(self.focused) else {
            return;
        };
        if column.windows.len() < 2 {
            return;
        }
        let id = column.windows.remove(column.focused);
        column.focused = column.focused.min(column.windows.len() - 1);
        let width = column.width;
        self.columns
            .insert(self.focused + 1, Column::new(id, width));
        self.focused += 1;
    }

    /// Sets the focused column width as a fraction of the viewport.
    pub fn set_column_width(&mut self, width: f32) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.width = clamp_width(width);
        }
    }

    /// Computes window rectangles for `area` (the monitor work area) and
    /// scrolls the viewport just enough to keep the focused column visible.
    pub fn layout(&mut self, area: Rect) -> Vec<Placement> {
        let usable = area.inset(self.gap);
        let widths: Vec<i32> = self
            .columns
            .iter()
            .map(|c| (c.width * usable.w as f32).round() as i32)
            .collect();

        let mut starts = Vec::with_capacity(widths.len());
        let mut cursor = 0;
        for width in &widths {
            starts.push(cursor);
            cursor += width + self.gap;
        }

        if let (Some(&start), Some(&width)) = (starts.get(self.focused), widths.get(self.focused)) {
            if start < self.scroll {
                self.scroll = start;
            } else if start + width > self.scroll + usable.w {
                self.scroll = start + width - usable.w;
            }
        } else {
            self.scroll = 0;
        }

        let mut placements = Vec::new();
        for ((column, start), width) in self.columns.iter().zip(&starts).zip(&widths) {
            let x = usable.x + start - self.scroll;
            let count = column.windows.len() as i32;
            let height = (usable.h - self.gap * (count - 1)) / count;
            for (row, id) in column.windows.iter().enumerate() {
                let y = usable.y + row as i32 * (height + self.gap);
                let rect = Rect::new(x, y, *width, height);
                placements.push(Placement {
                    id: *id,
                    rect,
                    visible: rect.intersects(&usable),
                });
            }
        }
        placements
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

    fn strip_with(n: u64) -> Strip {
        let mut strip = Strip::new(0, 0.5);
        for i in 1..=n {
            strip.add_window(WindowId(i));
        }
        strip
    }

    fn rect_of(placements: &[Placement], id: u64) -> Placement {
        *placements.iter().find(|p| p.id == WindowId(id)).unwrap()
    }

    #[test]
    fn new_window_opens_right_of_focus_and_takes_focus() {
        let mut strip = strip_with(2);
        strip.focus_left();
        strip.add_window(WindowId(3));
        let order: Vec<u64> = strip.columns().iter().map(|c| c.windows()[0].0).collect();
        assert_eq!(order, [1, 3, 2]);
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
        let mut strip = Strip::new(10, 0.5);
        strip.add_window(WindowId(1));
        strip.add_window(WindowId(2));
        strip.focus_left();
        let placements = strip.layout(AREA);
        assert_eq!(rect_of(&placements, 1).rect, Rect::new(10, 10, 490, 580));
        assert_eq!(rect_of(&placements, 2).rect, Rect::new(510, 10, 490, 580));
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
        let order: Vec<Vec<u64>> = strip
            .columns()
            .iter()
            .map(|c| c.windows().iter().map(|w| w.0).collect())
            .collect();
        assert_eq!(order, [vec![1], vec![2]]);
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
        let order: Vec<u64> = strip.columns().iter().map(|c| c.windows()[0].0).collect();
        assert_eq!(order, [3, 1, 2]);
        assert_eq!(strip.focused_window(), Some(WindowId(3)));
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
}
