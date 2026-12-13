use loom_core::{Direction, MonitorId, Rect, WindowId};

use crate::BarModel;

const EDGE: i32 = 24;
const GAP: i32 = 12;
const HEADING: i32 = 29;
const INSET_WIDTH_DIVISOR: i32 = 4;
const CARD_HEIGHT_DIVISOR: i32 = 4;
const MIN_CARD_WIDTH: i32 = 180;
const MAX_CARD_WIDTH: i32 = 248;
const MIN_CARD_HEIGHT: i32 = 84;
const MAX_CARD_HEIGHT: i32 = 150;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Section {
    pub name: String,
    pub y: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub sections: Vec<Section>,
    pub cards: Vec<(WindowId, Rect)>,
    pub selected: Option<WindowId>,
    pub height: i32,
    pub no_matches: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AfterClose {
    Idle,
    Focus(WindowId),
    Reopen,
}

pub(crate) fn after_close(seen: u64, requests: u64, pending: Option<WindowId>) -> AfterClose {
    if requests.wrapping_sub(seen) % 2 == 1 {
        // A new toggle wins over focus from the previous popup.
        AfterClose::Reopen
    } else {
        pending.map_or(AfterClose::Idle, AfterClose::Focus)
    }
}

pub(crate) fn grid(
    model: &BarModel,
    monitor: MonitorId,
    [width, height]: [i32; 2],
    query: &str,
) -> Grid {
    let query = query.trim().to_lowercase();
    let inset = EDGE.min(width / INSET_WIDTH_DIVISOR).max(0);
    let available = (width - 2 * inset).max(1);
    let columns = ((available + GAP) / (MIN_CARD_WIDTH + GAP)).max(1);
    let w = ((available - (columns - 1) * GAP) / columns).min(MAX_CARD_WIDTH);
    let h = (height / CARD_HEIGHT_DIVISOR).clamp(MIN_CARD_HEIGHT, MAX_CARD_HEIGHT);
    let mut y = GAP;
    let mut sections = Vec::new();
    let mut cards = Vec::new();
    for ws in model
        .snapshot
        .workspaces
        .iter()
        .filter(|ws| ws.monitor == monitor)
    {
        let name = match ws.label.as_deref().filter(|label| !label.is_empty()) {
            Some(label) => format!("{} · {label}", ws.name),
            None => ws.name.clone(),
        };
        sections.push(Section { name, y });
        y += HEADING;
        let start = cards.len();
        for &id in ws.columns.iter().flatten().chain(&ws.floating) {
            let matches = query.is_empty()
                || model.windows.get(&id).is_some_and(|meta| {
                    // Recognize Windows paths even when running the model tests on Unix.
                    let app = meta.process_path.to_string_lossy();
                    let app = app.rsplit(['/', '\\']).next().unwrap_or_default();
                    meta.title.to_lowercase().contains(&query)
                        || app.to_lowercase().contains(&query)
                });
            if matches {
                let index = (cards.len() - start) as i32;
                let x = inset + index % columns * (w + GAP);
                cards.push((id, Rect::new(x, y + index / columns * (h + GAP), w, h)));
            }
        }
        let rows = ((cards.len() - start) as i32 + columns - 1) / columns;
        y += rows * (h + GAP);
    }
    let selected = model
        .snapshot
        .focused_window
        .filter(|&focused| cards.iter().any(|&(id, _)| id == focused))
        .or_else(|| cards.first().map(|&(id, _)| id));
    let no_matches = !query.is_empty() && cards.is_empty();
    Grid {
        sections,
        cards,
        selected,
        height: y + GAP,
        no_matches,
    }
}

pub(crate) fn spatial(
    cards: &[(WindowId, Rect)],
    current: WindowId,
    direction: Direction,
) -> Option<WindowId> {
    let &(_, from) = cards.iter().find(|&&(id, _)| id == current)?;
    cards
        .iter()
        .filter_map(|&(id, to)| {
            let dx = to.x + to.w / 2 - (from.x + from.w / 2);
            let dy = to.y + to.h / 2 - (from.y + from.h / 2);
            // Horizontal keys stay on the row; vertical keys find the next row,
            // favoring the closest column within that row.
            let distance = match direction {
                Direction::Left if dx < 0 && dy == 0 => (-dx, 0),
                Direction::Right if dx > 0 && dy == 0 => (dx, 0),
                Direction::Up if dy < 0 => (-dy, dx.abs()),
                Direction::Down if dy > 0 => (dy, dx.abs()),
                _ => return None,
            };
            Some((distance, id))
        })
        .min_by_key(|&(distance, _)| distance)
        .map(|(_, id)| id)
}

pub(crate) fn thumbnail_destination(
    [x, y, w, h]: [f32; 4],
    scale: f32,
    (sw, sh): (i32, i32),
) -> Option<Rect> {
    if !(w > 0.0 && h > 0.0 && scale > 0.0 && sw > 0 && sh > 0) {
        return None;
    }
    let factor = (w / sw as f32).min(h / sh as f32);
    let (fit_w, fit_h) = (sw as f32 * factor, sh as f32 * factor);
    let left = x + (w - fit_w) / 2.0;
    let top = y + (h - fit_h) / 2.0;
    let physical = |value: f32| (value * scale).round() as i32;
    let (x, y) = (physical(left), physical(top));
    let rect = Rect::new(x, y, physical(left + fit_w) - x, physical(top + fit_h) - y);
    (rect.w > 0 && rect.h > 0).then_some(rect)
}

pub(crate) fn clip_thumbnail(
    destination: Rect,
    clip: Rect,
    source: (i32, i32),
) -> Option<(Rect, Rect)> {
    let x = destination.x.max(clip.x);
    let y = destination.y.max(clip.y);
    let right = destination.right().min(clip.right());
    let bottom = destination.bottom().min(clip.bottom());
    if right <= x || bottom <= y {
        return None;
    }
    let map = |offset: i32, screen: i32, pixels: i32| {
        (offset as f64 * pixels as f64 / screen as f64).round() as i32
    };
    let sx = |px| map(px - destination.x, destination.w, source.0);
    let sy = |py| map(py - destination.y, destination.h, source.1);
    let source = Rect::new(sx(x), sy(y), sx(right) - sx(x), sy(bottom) - sy(y));
    (source.w > 0 && source.h > 0).then_some((Rect::new(x, y, right - x, bottom - y), source))
}

#[cfg(test)]
mod tests;
