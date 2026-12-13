use std::time::Duration;

pub(crate) fn duration(enabled: bool, system: bool, speed: f32, ms: u64) -> Duration {
    if enabled && system {
        Duration::from_secs_f64(ms as f64 / (1000.0 * f64::from(speed.clamp(0.5, 2.0))))
    } else {
        Duration::ZERO
    }
}

pub(crate) fn ease(progress: f32) -> f32 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powi(3)
}

pub(crate) fn splash_opacity(progress: f32) -> f32 {
    ease(progress / 0.18) * (1.0 - ease((progress - 0.68) / 0.32))
}

#[test]
fn motion_obeys_both_preferences_and_speed_and_fits_the_exit_budget() {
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
