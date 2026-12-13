//! Plumbing shared by the welcome tour and the settings window.

use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use gpui::{App, DisplayId, Pixels, Size, px};
use loom_config::ConfigEdit;

use crate::BarAction;

/// Which window an edit's answer belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Welcome,
    Settings(usize),
}

/// Sends configuration edits and remembers who is waiting for each answer; the window manager
/// answers in the order the edits were sent.
pub(super) struct EditSink {
    actions: Sender<BarAction>,
    pending: RefCell<VecDeque<Target>>,
}

impl EditSink {
    pub fn new(actions: Sender<BarAction>) -> Self {
        Self {
            actions,
            pending: RefCell::default(),
        }
    }

    pub fn send(&self, target: Target, edit: ConfigEdit) -> bool {
        if self.actions.send(BarAction::EditConfig(edit)).is_err() {
            return false;
        }
        self.pending.borrow_mut().push_back(target);
        true
    }

    pub fn next_target(&self) -> Option<Target> {
        self.pending.borrow_mut().pop_front()
    }
}

/// A short message that fades out after a while.
pub(super) struct Toast {
    pub text: String,
    pub error: bool,
    until: Instant,
}

impl Toast {
    pub fn saved() -> Self {
        Self::new("Saved", false, Duration::from_millis(2200))
    }

    /// A confirmation that stays a little longer than "Saved", for results with a path.
    pub fn notice(text: impl Into<String>) -> Self {
        Self::new(text, false, Duration::from_secs(5))
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(text, true, Duration::from_secs(7))
    }

    fn new(text: impl Into<String>, error: bool, lifetime: Duration) -> Self {
        Self {
            text: text.into(),
            error,
            until: Instant::now() + lifetime,
        }
    }

    pub fn expired(&self) -> bool {
        Instant::now() >= self.until
    }
}

/// The window size that fits on the display, leaving some air around it.
pub(super) fn fit_to_display(
    cx: &App,
    display: Option<DisplayId>,
    width: f32,
    height: f32,
) -> Size<Pixels> {
    let available = display
        .and_then(|id| cx.find_display(id))
        .or_else(|| cx.primary_display())
        .map(|display| display.bounds().size);
    let clamp = |wanted: f32, limit: Option<Pixels>| {
        px(limit.map_or(wanted, |limit| wanted.min(f32::from(limit) * 0.94)))
    };
    Size {
        width: clamp(width, available.map(|size| size.width)),
        height: clamp(height, available.map(|size| size.height)),
    }
}
