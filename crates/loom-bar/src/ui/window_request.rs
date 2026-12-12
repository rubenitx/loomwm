#[derive(Default)]
pub(crate) struct WindowRequest {
    startup: bool,
    seen: u64,
}

impl WindowRequest {
    pub fn new(startup: bool) -> Self {
        Self { startup, seen: 0 }
    }

    pub fn pending(&self, current: u64) -> bool {
        self.startup || current != self.seen
    }

    pub fn take(&mut self, current: u64, interactive: impl FnOnce() -> bool) -> bool {
        if !self.pending(current) || !interactive() {
            return false;
        }
        self.startup = false;
        self.seen = current;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_consumes_startup_and_command_requests_on_the_interactive_desktop() {
        let mut welcome = WindowRequest::new(true);
        let mut settings = WindowRequest::default();
        for _ in 0..2 {
            assert!(!welcome.take(0, || false));
            assert!(!settings.take(1, || false));
        }
        assert!(welcome.take(0, || true));
        assert!(settings.take(1, || true));
        assert!(!welcome.take(0, || panic!("idle hosts must not poll the desktop")));
        assert!(!settings.take(1, || panic!("idle hosts must not poll the desktop")));
        assert!(settings.take(2, || true));
    }
}
