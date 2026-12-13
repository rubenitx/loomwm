use loom_config::{Config, ConfigEdit};

#[derive(Default)]
pub(crate) struct Draft {
    edits: Vec<(ConfigEdit, bool)>,
}

impl Draft {
    pub fn push(&mut self, edit: ConfigEdit) {
        self.edits.push((edit, false));
    }

    pub fn finish_write(&mut self, saved: bool) {
        let Some(index) = self.edits.iter().position(|(_, saved)| !saved) else {
            return;
        };
        if saved {
            self.edits[index].1 = true;
        } else {
            self.edits.remove(index);
        }
    }

    pub fn preview(&mut self, published: &Config) -> Config {
        let mut preview = published.clone();
        for (edit, _) in &self.edits {
            preview.apply_edit(edit);
        }
        // A successful write is not yet a reload. Keep optimistic values until the
        // published configuration reflects the whole batch, even if updates coalesce.
        if preview == *published && self.edits.iter().all(|(_, saved)| *saved) {
            self.edits.clear();
        }
        preview
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_intermediate_reload_does_not_roll_back_more_recent_preview_changes() {
        let mut published = Config::default();
        let mut draft = Draft::default();
        draft.push(ConfigEdit::BarHeight(40));
        draft.push(ConfigEdit::BarHeight(42));
        assert_eq!(draft.preview(&published).bar.height, 42);
        draft.finish_write(true);
        published.bar.height = 40;
        assert_eq!(draft.preview(&published).bar.height, 42);
        draft.finish_write(true);
        published.bar.height = 42;
        assert_eq!(draft.preview(&published).bar.height, 42);
        published.bar.height = 55;
        assert_eq!(draft.preview(&published).bar.height, 55);
    }

    #[test]
    fn a_rejected_write_rolls_back_only_that_edit() {
        let mut published = Config::default();
        let mut draft = Draft::default();
        draft.push(ConfigEdit::BarHeight(44));
        draft.push(ConfigEdit::BarRadius(15));
        draft.finish_write(false);
        let preview = draft.preview(&published);
        assert_eq!(preview.bar.height, published.bar.height);
        assert_eq!(preview.bar.radius, 15);
        draft.finish_write(true);
        published.bar.radius = 15;
        assert_eq!(draft.preview(&published), published);
    }
}
