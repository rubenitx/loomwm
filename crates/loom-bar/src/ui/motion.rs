use std::time::Duration;

pub(crate) fn duration(enabled: bool, system: bool, speed: f32, ms: u64) -> Duration {
    if enabled && system {
        Duration::from_secs_f64(ms as f64 / (1000.0 * f64::from(speed.clamp(0.5, 2.0))))
    } else {
        Duration::ZERO
    }
}

pub(crate) fn quit_duration(enabled: bool, system: bool, speed: f32) -> Duration {
    duration(enabled, system, speed, 120).min(Duration::from_millis(160))
}

pub(crate) fn ease(progress: f32) -> f32 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powi(3)
}

/// Progress of the `index`-th item of a staggered entrance: later items start a little later.
pub(crate) fn stagger(progress: f32, index: usize) -> f32 {
    let delay = (index as f32 * 0.07).min(0.45);
    ease(((progress - delay) / (1.0 - delay)).clamp(0.0, 1.0))
}

pub(crate) fn splash_opacity(progress: f32) -> f32 {
    ease(progress / 0.18) * (1.0 - ease((progress - 0.68) / 0.32))
}

#[test]
fn motion_obeys_both_preferences_and_speed() {
    assert!(duration(false, true, 1.0, 160).is_zero());
    assert!(duration(true, false, 1.0, 160).is_zero());
    assert_eq!(duration(true, true, 2.0, 160), Duration::from_millis(80));
    assert_eq!(duration(true, true, 0.5, 250), Duration::from_millis(500));
    assert_eq!(ease(0.0), 0.0);
    assert_eq!(ease(1.0), 1.0);
    assert!(ease(0.5) > 0.5);
    assert_eq!(splash_opacity(0.0), 0.0);
    assert_eq!(splash_opacity(0.5), 1.0);
    assert_eq!(splash_opacity(1.0), 0.0);
}

#[test]
fn quit_animation_is_short_even_at_the_slowest_speed() {
    assert_eq!(quit_duration(true, true, 1.0), Duration::from_millis(120));
    assert_eq!(quit_duration(true, true, 0.5), Duration::from_millis(160));
    assert_eq!(quit_duration(true, true, 2.0), Duration::from_millis(60));
    assert!(quit_duration(false, true, 1.0).is_zero());
    assert!(quit_duration(true, false, 1.0).is_zero());
}

#[test]
fn staggered_items_start_later_and_all_finish_together() {
    assert_eq!(stagger(0.0, 0), 0.0);
    assert_eq!(stagger(1.0, 0), 1.0);
    assert_eq!(stagger(1.0, 9), 1.0);
    assert!(stagger(0.3, 0) > stagger(0.3, 3));
    assert_eq!(stagger(0.2, 4), 0.0);
}
