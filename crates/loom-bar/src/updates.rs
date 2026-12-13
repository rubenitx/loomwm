use std::{
    rc::Rc,
    sync::Mutex,
    task::{Context, Poll, Waker},
    time::Duration,
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Disconnected;

/// The blocking channel reader and GPUI share just the newest complete snapshot.
pub(super) struct Latest<T>(Mutex<State<T>>);

struct State<T> {
    latest: Result<Option<T>, Disconnected>,
    waiter: Option<Waker>,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self(Mutex::new(State {
            latest: Ok(None),
            waiter: None,
        }))
    }
}

impl<T> Latest<T> {
    pub fn set(&self, latest: Result<Option<T>, Disconnected>) {
        let waiter = {
            let mut state = self.0.lock().unwrap();
            state.latest = latest;
            state.waiter.take()
        };
        if let Some(waiter) = waiter {
            waiter.wake();
        }
    }

    pub fn poll(&self, cx: &Context<'_>) -> Poll<Result<Option<T>, Disconnected>> {
        let mut state = self.0.lock().unwrap();
        match &mut state.latest {
            Err(_) => Poll::Ready(Err(Disconnected)),
            Ok(latest) if latest.is_some() => Poll::Ready(Ok(latest.take())),
            Ok(_) => {
                if state
                    .waiter
                    .as_ref()
                    .is_none_or(|old| !old.will_wake(cx.waker()))
                {
                    state.waiter = Some(cx.waker().clone());
                }
                Poll::Pending
            }
        }
    }
}

pub(super) fn until_clock_tick(second: u16, millisecond: u16, tick_seconds: bool) -> Duration {
    let period = if tick_seconds { 1_000 } else { 60_000 };
    let elapsed = u64::from(second) * 1_000 + u64::from(millisecond);
    Duration::from_millis(period - elapsed % period)
}

pub(super) fn replace_changed<T: PartialEq>(current: &mut Option<Rc<T>>, update: T) -> bool {
    if current.as_deref() == Some(&update) {
        return false;
    }
    *current = Some(Rc::new(update));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_the_next_minute_from_the_sampled_wall_clock() {
        assert_eq!(until_clock_tick(0, 0, false), Duration::from_secs(60));
        assert_eq!(
            until_clock_tick(20, 250, false),
            Duration::from_millis(39_750)
        );
        assert_eq!(until_clock_tick(59, 999, false), Duration::from_millis(1));
        assert_eq!(until_clock_tick(20, 250, true), Duration::from_millis(750));
        assert_eq!(until_clock_tick(20, 0, true), Duration::from_secs(1));
    }

    #[test]
    fn equal_updates_keep_the_existing_model() {
        let mut current = Some(Rc::new(vec![1, 2]));
        let original = current.clone().unwrap();
        assert!(!replace_changed(&mut current, vec![1, 2]));
        assert!(Rc::ptr_eq(current.as_ref().unwrap(), &original));
        assert!(replace_changed(&mut current, vec![2, 1]));
        assert_eq!(current.unwrap().as_slice(), [2, 1]);
    }

    #[test]
    fn disconnect_takes_precedence_over_the_last_snapshot() {
        let latest = Latest::default();
        latest.set(Ok(Some("open Settings")));
        latest.set(Err(Disconnected));
        assert_eq!(
            latest.poll(&Context::from_waker(Waker::noop())),
            Poll::Ready(Err(Disconnected))
        );
    }

    #[test]
    fn a_connected_feed_coalesces_updates_and_stays_open_when_idle() {
        let latest = Latest::default();
        let context = Context::from_waker(Waker::noop());
        latest.set(Ok(Some(1)));
        latest.set(Ok(Some(2)));
        assert_eq!(latest.poll(&context), Poll::Ready(Ok(Some(2))));
        assert_eq!(latest.poll(&context), Poll::Pending);
    }
}
