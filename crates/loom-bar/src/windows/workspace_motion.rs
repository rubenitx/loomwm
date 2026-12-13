use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{Bounds, Pixels, point, px, size};
use loom_core::MonitorId;

use crate::{BarConfig, BarModel, presentation::chips, ui::motion::ease};

use super::motion::{Flight, timing};

#[derive(Default)]
pub(super) struct WorkspaceMotion {
    pub painted: Rc<Cell<Option<Bounds<Pixels>>>>,
    from: Option<Bounds<Pixels>>,
    highlight: Option<Flight>,
    icons: Option<(Rc<BarModel>, Flight)>,
}

impl WorkspaceMotion {
    pub fn update(
        &mut self,
        monitor: MonitorId,
        old: &Rc<BarModel>,
        new: &Rc<BarModel>,
        config: &BarConfig,
    ) {
        if old.snapshot.workspaces == new.snapshot.workspaces {
            return;
        }
        let before = chips(old, monitor, config);
        let after = chips(new, monitor, config);
        let active =
            |chips: &[crate::presentation::Chip<'_>]| chips.iter().position(|chip| chip.focused);
        let focus_changed = match (active(&before), active(&after)) {
            (Some(a), Some(b)) => before[a].name != after[b].name,
            (a, b) => a != b,
        };
        let icons_changed = before.iter().any(|old| {
            after
                .iter()
                .find(|new| new.name == old.name)
                .is_none_or(|new| {
                    !old.icons
                        .iter()
                        .map(|icon| icon.id)
                        .eq(new.icons.iter().map(|icon| icon.id))
                })
        }) || after
            .iter()
            .any(|new| !new.icons.is_empty() && !before.iter().any(|old| old.name == new.name));
        if !(focus_changed || icons_changed) {
            return;
        }
        let duration = timing(&new.config.animations, 170);
        if duration.is_zero() {
            *self = Self::default();
            return;
        }
        let flight = Flight {
            start: Instant::now(),
            duration,
        };
        if focus_changed {
            self.from = self.painted.get();
            self.highlight = Some(flight);
        }
        if icons_changed {
            self.icons = Some((Rc::clone(old), flight));
        }
    }

    pub fn advance(&mut self, window: &gpui::Window) {
        if self
            .highlight
            .is_some_and(|flight| flight.progress() >= 1.0)
        {
            self.highlight = None;
            self.from = None;
        }
        if self
            .icons
            .as_ref()
            .is_some_and(|(_, flight)| flight.progress() >= 1.0)
        {
            self.icons = None;
        }
        if self.highlight.is_some() || self.icons.is_some() {
            window.request_animation_frame();
        }
    }

    pub fn highlight(&self) -> Option<(Bounds<Pixels>, f32)> {
        Some((self.from?, ease(self.highlight?.progress())))
    }

    pub fn icons(&self) -> Option<(&BarModel, f32)> {
        let (old, flight) = self.icons.as_ref()?;
        Some((old, ease(flight.progress())))
    }
}

pub(super) fn interpolate(from: Bounds<Pixels>, to: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let lerp = |a: Pixels, b: Pixels| a + px(f32::from(b - a) * t);
    Bounds::new(
        point(
            lerp(from.origin.x, to.origin.x),
            lerp(from.origin.y, to.origin.y),
        ),
        size(
            lerp(from.size.width, to.size.width),
            lerp(from.size.height, to.size.height),
        ),
    )
}
