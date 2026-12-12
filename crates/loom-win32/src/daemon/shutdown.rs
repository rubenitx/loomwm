use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Default)]
pub(super) struct Completion {
    listeners: Vec<Sender<()>>,
    complete: bool,
}

impl Completion {
    pub fn subscribe(&mut self) -> Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        if self.complete {
            let _ = sender.send(());
        } else {
            self.listeners.push(sender);
        }
        receiver
    }

    pub fn complete(&mut self) {
        self.complete = true;
        for listener in self.listeners.drain(..) {
            let _ = listener.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::TryRecvError;

    #[test]
    fn restoration_notifies_early_and_late_subscribers() {
        let mut restoration = Completion::default();
        let watchdog = restoration.subscribe();
        let ui = restoration.subscribe();
        assert_eq!(watchdog.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(ui.try_recv(), Err(TryRecvError::Empty));

        restoration.complete();

        assert_eq!(watchdog.try_recv(), Ok(()));
        assert_eq!(ui.try_recv(), Ok(()));
        assert_eq!(restoration.subscribe().try_recv(), Ok(()));
    }

    #[test]
    fn dropping_before_restoration_does_not_signal_success() {
        let mut restoration = Completion::default();
        let watchdog = restoration.subscribe();
        drop(restoration);
        assert_eq!(watchdog.try_recv(), Err(TryRecvError::Disconnected));
    }
}
