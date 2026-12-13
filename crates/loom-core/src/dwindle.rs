use crate::{Direction, Placement, Rect, WindowId};

/// Tiled layout used by a workspace.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum LayoutKind {
    #[default]
    Niri,
    Dwindle,
}

#[derive(Debug, Default)]
pub(crate) struct Dwindle {
    root: Option<Tile>,
    focused: Option<WindowId>,
    fullscreen: Option<WindowId>,
}

#[derive(Debug)]
enum Tile {
    Leaf(WindowId),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<Tile>,
        second: Box<Tile>,
    },
}

#[derive(Debug, Clone, Copy)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn split(self, rect: Rect, ratio: f32, gap: i32) -> (Rect, Rect) {
        let span = match self {
            Self::X => rect.w,
            Self::Y => rect.h,
        };
        let gap = gap.min((span - 2).max(0));
        let span = span - gap;
        let min = i32::from(span >= 2);
        let first = ((span as f32 * ratio).round() as i32).clamp(min, span - min);
        let second = span - first;
        match self {
            Self::X => (
                Rect::new(rect.x, rect.y, first, rect.h),
                Rect::new(rect.x + first + gap, rect.y, second, rect.h),
            ),
            Self::Y => (
                Rect::new(rect.x, rect.y, rect.w, first),
                Rect::new(rect.x, rect.y + first + gap, rect.w, second),
            ),
        }
    }
}

impl Tile {
    fn first_window(&self) -> WindowId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { first, .. } => first.first_window(),
        }
    }

    fn is_leaf(&self, id: WindowId) -> bool {
        matches!(self, Self::Leaf(window) if *window == id)
    }

    fn insert(&mut self, focus: WindowId, id: WindowId, rect: Rect, gap: i32) -> bool {
        match self {
            Self::Leaf(window) if *window == focus => {
                *self = Self::Split {
                    axis: if rect.w >= rect.h { Axis::X } else { Axis::Y },
                    ratio: 0.5,
                    first: Box::new(Self::Leaf(focus)),
                    second: Box::new(Self::Leaf(id)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (a, b) = axis.split(rect, *ratio, gap);
                first.insert(focus, id, a, gap) || second.insert(focus, id, b, gap)
            }
        }
    }

    fn remove(&mut self, id: WindowId) -> Option<WindowId> {
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        let sibling = if first.is_leaf(id) {
            second
        } else if second.is_leaf(id) {
            first
        } else {
            return first.remove(id).or_else(|| second.remove(id));
        };
        *self = std::mem::replace(sibling.as_mut(), Self::Leaf(id));
        Some(self.first_window())
    }

    fn resize(&mut self, id: WindowId, delta: f32) -> bool {
        let Self::Split {
            ratio,
            first,
            second,
            ..
        } = self
        else {
            return false;
        };
        if first.is_leaf(id) {
            *ratio = (*ratio + delta).clamp(0.1, 0.9);
        } else if second.is_leaf(id) {
            *ratio = (*ratio - delta).clamp(0.1, 0.9);
        } else {
            return first.resize(id, delta) || second.resize(id, delta);
        }
        true
    }

    fn contains(&self, id: WindowId) -> bool {
        match self {
            Self::Leaf(window) => *window == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    fn visit(&self, visit: &mut impl FnMut(WindowId)) {
        match self {
            Self::Leaf(id) => visit(*id),
            Self::Split { first, second, .. } => {
                first.visit(visit);
                second.visit(visit);
            }
        }
    }

    fn swap(&mut self, a: WindowId, b: WindowId) {
        match self {
            Self::Leaf(id) if *id == a => *id = b,
            Self::Leaf(id) if *id == b => *id = a,
            Self::Leaf(_) => {}
            Self::Split { first, second, .. } => {
                first.swap(a, b);
                second.swap(a, b);
            }
        }
    }

    fn place(&self, rect: Rect, gap: i32, visit: &mut impl FnMut(WindowId, Rect)) {
        match self {
            Self::Leaf(id) => visit(*id, rect),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (a, b) = axis.split(rect, *ratio, gap);
                first.place(a, gap, visit);
                second.place(b, gap, visit);
            }
        }
    }
}

impl Dwindle {
    pub fn contains(&self, id: WindowId) -> bool {
        self.root.as_ref().is_some_and(|root| root.contains(id))
    }

    pub fn windows(&self) -> Vec<WindowId> {
        let mut windows = Vec::new();
        if let Some(root) = &self.root {
            root.visit(&mut |id| windows.push(id));
        }
        windows
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.focused
    }

    pub fn fullscreen_window(&self) -> Option<WindowId> {
        self.fullscreen
    }

    pub fn focus_window(&mut self, id: WindowId) {
        if self.contains(id) {
            self.focused = Some(id);
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = self.focused.filter(|&id| self.fullscreen != Some(id));
    }

    pub(crate) fn add_window_in(&mut self, id: WindowId, area: Rect, gap: i32) -> bool {
        if self.contains(id) {
            return false;
        }
        if let Some(root) = &mut self.root {
            if !root.insert(
                self.focused.unwrap_or_else(|| root.first_window()),
                id,
                area,
                gap,
            ) {
                return false;
            }
        } else {
            self.root = Some(Tile::Leaf(id));
        }
        self.focused = Some(id);
        self.fullscreen = None;
        true
    }

    pub fn remove_window(&mut self, id: WindowId) -> bool {
        let Some(root) = &mut self.root else {
            return false;
        };
        let neighbour = if root.is_leaf(id) {
            self.root = None;
            None
        } else if let Some(neighbour) = root.remove(id) {
            Some(neighbour)
        } else {
            return false;
        };
        if self.focused == Some(id) {
            self.focused = neighbour;
        }
        if self.fullscreen == Some(id) {
            self.fullscreen = None;
        }
        true
    }

    pub fn resize(&mut self, delta: f32) {
        if let (Some(root), Some(id)) = (&mut self.root, self.focused)
            && delta.is_finite()
        {
            root.resize(id, delta);
        }
    }

    pub(crate) fn navigate_in(
        &mut self,
        direction: Direction,
        area: Rect,
        gap: i32,
        swap: bool,
    ) -> Option<WindowId> {
        let focused = self.focused?;
        let root = self.root.as_mut()?;
        let mut rects = Vec::new();
        root.place(area, gap, &mut |id, rect| rects.push((id, rect)));
        let (_, origin) = rects.iter().find(|&&(id, _)| id == focused).copied()?;
        let neighbour = rects
            .into_iter()
            .filter(|&(id, _)| id != focused)
            .filter_map(|(id, rect)| Some((id, neighbour_score(origin, rect, direction)?)))
            .min_by_key(|&(_, score)| score)
            .map(|(id, _)| id);
        if swap {
            if let Some(neighbour) = neighbour {
                root.swap(focused, neighbour);
            }
            None
        } else {
            self.focused = neighbour.or(Some(focused));
            self.focused
        }
    }

    pub(crate) fn layout_in(&self, area: Rect, tiles: Rect, gap: i32) -> Vec<Placement> {
        let mut placements = Vec::new();
        if let Some(root) = &self.root {
            root.place(tiles, gap, &mut |id, rect| {
                let fullscreen = self.fullscreen == Some(id);
                placements.push(Placement {
                    id,
                    rect: if fullscreen { area } else { rect },
                    visible: fullscreen || (self.fullscreen.is_none() && rect.w > 0 && rect.h > 0),
                    floating: false,
                });
            });
        }
        placements
    }
}

// Ordering prefers an overlapping lane, then the closest edge, then the closest center.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct NeighbourScore {
    outside_lane: bool,
    edge_distance: i64,
    center_offset_twice: i64,
}

fn neighbour_score(a: Rect, b: Rect, direction: Direction) -> Option<NeighbourScore> {
    if b.w <= 0 || b.h <= 0 {
        return None;
    }
    let (near, far, lo, hi, other_lo, other_hi) = match direction {
        Direction::Left => (b.right(), a.x, a.y, a.bottom(), b.y, b.bottom()),
        Direction::Right => (a.right(), b.x, a.y, a.bottom(), b.y, b.bottom()),
        Direction::Up => (b.bottom(), a.y, a.x, a.right(), b.x, b.right()),
        Direction::Down => (a.bottom(), b.y, a.x, a.right(), b.x, b.right()),
    };
    (near <= far).then(|| {
        let outside_lane = lo >= other_hi || hi <= other_lo;
        let distance = i64::from(far) - i64::from(near);
        let offset =
            (i64::from(lo) + i64::from(hi) - i64::from(other_lo) - i64::from(other_hi)).abs();
        NeighbourScore {
            outside_lane,
            edge_distance: distance,
            center_offset_twice: offset,
        }
    })
}
