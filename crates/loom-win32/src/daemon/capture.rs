use std::time::{Duration, Instant};

pub(super) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn start_lease<T>(
    now: Instant,
    arm: impl FnOnce() -> Option<T>,
) -> (Instant, Option<T>) {
    (now + CAPTURE_TIMEOUT, arm())
}

pub(super) fn end_reason(
    deadline: Option<Instant>,
    now: Instant,
    connected: bool,
) -> Option<&'static str> {
    let deadline = deadline?;
    if !connected {
        Some("UI disconnected")
    } else {
        (now >= deadline).then_some("lease expired")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_expires_at_its_latest_renewal_deadline_even_without_input() {
        let start = Instant::now();
        let initial = start + CAPTURE_TIMEOUT;
        let renewed = initial + Duration::from_secs(5);
        assert_eq!(end_reason(None, initial, true), None);
        assert_eq!(
            end_reason(Some(initial), initial - Duration::from_millis(1), true),
            None
        );
        assert_eq!(end_reason(Some(renewed), initial, true), None);
        assert_eq!(
            end_reason(Some(renewed), renewed, true),
            Some("lease expired")
        );
    }

    #[test]
    fn failed_timer_still_starts_a_lease_checked_by_the_message_loop() {
        let now = Instant::now();
        let (deadline, timer) = start_lease(now, || None::<()>);
        assert_eq!(timer, None);
        assert_eq!(deadline, now + CAPTURE_TIMEOUT);
        assert_eq!(end_reason(Some(deadline), now, true), None);
        assert_eq!(
            end_reason(Some(deadline), now + CAPTURE_TIMEOUT, true),
            Some("lease expired")
        );
    }

    #[test]
    fn active_capture_ends_immediately_when_the_ui_disconnects() {
        let now = Instant::now();
        assert_eq!(
            end_reason(Some(now + CAPTURE_TIMEOUT), now, false),
            Some("UI disconnected")
        );
        assert_eq!(end_reason(None, now, false), None);
    }
}
