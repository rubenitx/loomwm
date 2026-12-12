use std::sync::mpsc::{Receiver, TryRecvError};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Disconnected;

/// Coalesce snapshots without monopolizing the UI. Once disconnected, quit
/// instead of rendering a stale snapshot that could reopen a window.
pub(super) fn poll_updates<T>(updates: &Receiver<T>) -> Result<Option<T>, Disconnected> {
    let mut latest = None;
    for _ in 0..128 {
        match updates.try_recv() {
            Ok(update) => latest = Some(update),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => return Err(Disconnected),
        }
    }
    Ok(latest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn disconnect_takes_precedence_over_the_last_snapshot() {
        let (send, receive) = mpsc::channel();
        send.send("open Settings").unwrap();
        drop(send);
        assert_eq!(poll_updates(&receive), Err(Disconnected));
    }

    #[test]
    fn a_connected_feed_coalesces_updates_and_stays_open_when_idle() {
        let (send, receive) = mpsc::channel();
        send.send(1).unwrap();
        send.send(2).unwrap();
        assert_eq!(poll_updates(&receive), Ok(Some(2)));
        assert_eq!(poll_updates(&receive), Ok(None));
    }
}
