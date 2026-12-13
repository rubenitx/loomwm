use std::time::{Duration, Instant};

use loom_core::Rect;

#[derive(Default)]
pub(super) struct Motion {
    running: Option<Transition>,
    parked: bool,
    fullscreen: bool,
}

struct Transition {
    from: Rect,
    target: Rect,
    start: Instant,
    duration: Duration,
}

impl Motion {
    pub fn update_visibility(&mut self, visible: bool, fullscreen: bool) -> bool {
        let animate = visible && !self.parked && !self.fullscreen && !fullscreen;
        self.parked = !visible;
        self.fullscreen = fullscreen;
        if !animate {
            self.running = None;
        }
        animate
    }

    /// Returns an immediate placement, or leaves the placement to the frame timer.
    pub fn place(
        &mut self,
        actual: Option<Rect>,
        target: Rect,
        now: Instant,
        duration: Duration,
    ) -> Option<Rect> {
        if let Some(from) = actual.filter(|&rect| rect != target && !duration.is_zero()) {
            if self
                .running
                .as_ref()
                .is_none_or(|running| running.target != target || running.duration != duration)
            {
                self.running = Some(Transition {
                    from,
                    target,
                    start: now,
                    duration,
                });
            }
            None
        } else {
            self.running = None;
            Some(target)
        }
    }

    pub fn frame(&mut self, now: Instant) -> Option<Rect> {
        let running = self.running.as_ref()?;
        let elapsed = now.saturating_duration_since(running.start);
        if elapsed >= running.duration {
            return self.running.take().map(|running| running.target);
        }
        let remaining = 1.0 - elapsed.as_secs_f64() / running.duration.as_secs_f64();
        let eased = 1.0 - remaining.powi(3);
        let lerp = |from: i32, to: i32| {
            (f64::from(from) + (f64::from(to) - f64::from(from)) * eased).round() as i32
        };
        let (a, b) = (running.from, running.target);
        Some(Rect::new(
            lerp(a.x, b.x),
            lerp(a.y, b.y),
            lerp(a.w, b.w),
            lerp(a.h, b.h),
        ))
    }

    #[cfg(windows)]
    pub fn is_active(&self) -> bool {
        self.running.is_some()
    }

    #[cfg(windows)]
    pub fn finish(&mut self) -> Option<Rect> {
        self.running.take().map(|running| running.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Rect = Rect::new(-80, 0, 100, 200);
    const END: Rect = Rect::new(0, 80, 180, 120);
    const DURATION: Duration = Duration::from_millis(160);

    #[test]
    fn eases_out_cubically_and_lands_exactly_at_the_target() {
        let start = Instant::now();
        let mut motion = Motion::default();
        assert_eq!(motion.place(Some(START), END, start, DURATION), None);
        assert_eq!(motion.frame(start), Some(START));
        assert_eq!(
            motion.frame(start + DURATION / 2),
            Some(Rect::new(-10, 70, 170, 130))
        );
        assert_eq!(motion.frame(start + DURATION), Some(END));
        assert_eq!(motion.frame(start + DURATION * 2), None);
    }

    #[test]
    fn unchanged_target_keeps_its_deadline_and_new_target_starts_at_the_actual_rect() {
        let start = Instant::now();
        let halfway = start + DURATION / 2;
        let mut motion = Motion::default();
        motion.place(Some(START), END, start, DURATION);
        let actual = Rect::new(-12, 68, 168, 132);
        motion.place(Some(actual), END, halfway, DURATION);
        assert_eq!(motion.frame(start + DURATION), Some(END));

        motion.place(Some(START), END, start, DURATION);
        motion.place(Some(actual), START, halfway, DURATION);
        assert_eq!(motion.frame(halfway), Some(actual));
        assert_eq!(motion.frame(halfway + DURATION), Some(START));
    }

    #[test]
    fn parking_and_fullscreen_cancel_motion_and_the_return_is_instant() {
        let start = Instant::now();
        for (visible, fullscreen) in [(false, false), (true, true)] {
            let mut motion = Motion::default();
            assert!(motion.update_visibility(true, false));
            assert_eq!(motion.place(Some(START), END, start, DURATION), None);

            assert!(!motion.update_visibility(visible, fullscreen));
            assert_eq!(motion.frame(start), None);
            assert!(!motion.update_visibility(true, false));
            assert!(motion.update_visibility(true, false));
        }
    }

    #[test]
    fn offscreen_and_disabled_requests_cancel_motion_and_apply_instantly() {
        let start = Instant::now();
        let mut motion = Motion::default();
        for (actual, duration) in [(None, DURATION), (Some(START), Duration::ZERO)] {
            motion.place(Some(START), END, start, DURATION);
            assert_eq!(motion.place(actual, END, start, duration), Some(END));
            assert_eq!(motion.frame(start), None);
        }
    }
}
