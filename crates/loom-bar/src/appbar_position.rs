use loom_core::Rect;

pub(crate) fn needs_setpos(previous: Option<Rect>, queried: Rect, work: Option<Rect>) -> bool {
    previous != Some(queried) || !covers_reservation(work, queried)
}

fn covers_reservation(work: Option<Rect>, reserved: Rect) -> bool {
    work.is_some_and(|work| work.y >= reserved.bottom())
}

#[derive(Default)]
pub(crate) struct WorkChanges {
    sampled: Option<Option<Rect>>,
}

impl WorkChanges {
    pub fn changed(&self, work: Option<Rect>) -> bool {
        self.sampled != Some(work)
    }

    pub fn record(
        &mut self,
        work: Option<Rect>,
        reserved: Option<Rect>,
        newly_registered: bool,
    ) -> bool {
        // Give a newly registered bar one more pass if Explorer hasn't reflected SETPOS yet.
        let retry =
            newly_registered && reserved.is_some_and(|rect| !covers_reservation(work, rect));
        self.sampled = (!retry).then_some(work);
        retry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Rect = Rect::new(-1920, 0, 1920, 40);
    const FULL: Rect = Rect::new(-1920, 0, 1920, 1080);
    const INSET: Rect = Rect::new(-1920, 40, 1920, 1040);

    #[test]
    fn new_or_unapplied_reservations_cannot_skip_setpos() {
        assert!(needs_setpos(None, BAR, Some(INSET)));
        assert!(needs_setpos(Some(BAR), BAR, Some(FULL)));
        assert!(needs_setpos(Some(BAR), BAR, None));
        assert!(!needs_setpos(Some(BAR), BAR, Some(INSET)));
        assert!(needs_setpos(
            Some(BAR),
            Rect::new(-1920, 8, 1920, 40),
            Some(INSET)
        ));
    }

    #[test]
    fn duplicate_notifications_do_not_renegotiate_the_same_work_area() {
        let mut changes = WorkChanges::default();
        assert!(!changes.record(Some(INSET), Some(BAR), true));
        assert!(!changes.changed(Some(INSET)));
        assert!(changes.changed(Some(FULL)));
        assert!(!changes.record(Some(FULL), Some(BAR), false));
        assert!(!changes.changed(Some(FULL)));
    }

    #[test]
    fn new_reservation_without_an_os_inset_gets_one_verification_pass() {
        let mut changes = WorkChanges::default();
        assert!(changes.record(Some(FULL), Some(BAR), true));
        assert!(changes.changed(Some(FULL)));
        assert!(!changes.record(Some(FULL), Some(BAR), false));
        assert!(!changes.changed(Some(FULL)));
        assert!(changes.changed(Some(INSET)));
    }
}
