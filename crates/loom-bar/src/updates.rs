use std::{
    future::{Future, poll_fn},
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

impl<T> State<T> {
    fn register(&mut self, waker: &Waker) {
        if self.waiter.as_ref().is_none_or(|old| !old.will_wake(waker)) {
            self.waiter = Some(waker.clone());
        }
    }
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

    pub async fn wait_for_disconnect(&self, timeout: impl Future<Output = ()>) -> bool {
        let mut timeout = std::pin::pin!(timeout);
        poll_fn(|cx| {
            {
                let mut state = self.0.lock().unwrap();
                if state.latest.is_err() {
                    return Poll::Ready(true);
                }
                state.register(cx.waker());
            }
            if timeout.as_mut().poll(cx).is_ready() {
                Poll::Ready(false)
            } else {
                Poll::Pending
            }
        })
        .await
    }

    pub fn poll(&self, cx: &Context<'_>) -> Poll<Result<Option<T>, Disconnected>> {
        let mut state = self.0.lock().unwrap();
        match &mut state.latest {
            Err(_) => Poll::Ready(Err(Disconnected)),
            Ok(latest) if latest.is_some() => Poll::Ready(Ok(latest.take())),
            Ok(_) => {
                state.register(cx.waker());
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
    fn shutdown_waits_for_disconnect_but_not_past_the_deadline() {
        use std::{
            cell::Cell,
            future::{pending, ready},
        };

        let feed = Latest::default();
        let elapsed = Cell::new(false);
        let timer = poll_fn(|_| {
            if elapsed.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        });
        let mut wait = std::pin::pin!(feed.wait_for_disconnect(timer));
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Pending);
        feed.set(Ok(Some(1)));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Pending);
        elapsed.set(true);
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Ready(false));

        let mut wait = std::pin::pin!(feed.wait_for_disconnect(pending()));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Pending);
        feed.set(Err(Disconnected));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Ready(true));
        let mut wait = std::pin::pin!(feed.wait_for_disconnect(ready(())));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Ready(true));
    }

    #[test]
    fn shutdown_wait_is_woken_by_disconnect_even_with_a_buffered_snapshot() {
        use std::{
            future::pending,
            sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            },
            task::Wake,
        };

        #[derive(Default)]
        struct Notified(AtomicBool);
        impl Wake for Notified {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        let feed = Latest::default();
        feed.set(Ok(Some(1)));
        let notified = Arc::new(Notified::default());
        let waker = Waker::from(Arc::clone(&notified));
        let mut cx = Context::from_waker(&waker);
        let mut wait = std::pin::pin!(feed.wait_for_disconnect(pending()));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Pending);
        feed.set(Err(Disconnected));
        assert!(notified.0.load(Ordering::Relaxed));
        assert_eq!(wait.as_mut().poll(&mut cx), Poll::Ready(true));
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
