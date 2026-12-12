//! Geometry shared by the Windows bar and the layout daemon.

use crate::Rect;

/// Desired top-edge bar rectangle in physical pixels.
pub fn top_bar_rect(bounds: Rect, height: i32, dpi: u32) -> Rect {
    let pixels = (f64::from(height) * f64::from(dpi) / 96.0).round() as i32;
    Rect::new(
        bounds.x,
        bounds.y,
        bounds.w,
        pixels.clamp(1, bounds.h.max(1)),
    )
}

/// If Windows has not applied the AppBar reservation yet, fill the missing space.
/// Without an AppBar, keep the full height on top of any existing shell inset.
pub fn layout_work_area(area: Rect, height: i32, appbar_bottom: Option<i32>, gap: i32) -> Rect {
    let missing = appbar_bottom.map_or(height, |bottom| bottom.saturating_sub(area.y));
    let top = missing.max(0).saturating_add(gap.max(0)).min(area.h.max(0));
    Rect::new(area.x, area.y + top, area.w, area.h - top)
}
