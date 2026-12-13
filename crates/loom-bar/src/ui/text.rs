//! A single-line text field without a caret: type, backspace, paste, select-all-and-replace.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TextInput {
    pub text: String,
    /// The next typed character replaces the whole text (after select-all or on first focus).
    pub selected: bool,
}

impl TextInput {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            selected: false,
        }
    }

    /// Handles one key press. `key` is GPUI's key name, `typed` the text it produces.
    /// Returns whether the text changed; other keys are left to the caller.
    pub fn key(
        &mut self,
        key: &str,
        typed: Option<&str>,
        control: bool,
        pasted: Option<&str>,
    ) -> bool {
        match key {
            "a" if control => {
                self.selected = !self.text.is_empty();
                false
            }
            "v" if control => pasted.is_some_and(|text| self.insert(text)),
            "backspace" => {
                let changed = !self.text.is_empty();
                if self.selected {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
                self.selected = false;
                changed
            }
            _ if control => false,
            _ => typed.is_some_and(|text| self.insert(text)),
        }
    }

    fn insert(&mut self, text: &str) -> bool {
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if text.is_empty() {
            return false;
        }
        if self.selected {
            self.text.clear();
        }
        self.selected = false;
        self.text.push_str(&text);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_appends_and_backspace_removes_one_character() {
        let mut input = TextInput::default();
        assert!(input.key("a", Some("a"), false, None));
        assert!(input.key("é", Some("é"), false, None));
        assert_eq!(input.text, "aé");
        assert!(input.key("backspace", None, false, None));
        assert_eq!(input.text, "a");
        assert!(input.key("backspace", None, false, None));
        assert!(!input.key("backspace", None, false, None));
        assert_eq!(input.text, "");
    }

    #[test]
    fn select_all_is_replaced_by_the_next_character_or_cleared_by_backspace() {
        let mut input = TextInput::new("old");
        assert!(!input.key("a", Some("a"), true, None));
        assert!(input.selected);
        assert!(input.key("x", Some("x"), false, None));
        assert_eq!(input.text, "x");

        let mut input = TextInput::new("old");
        input.key("a", None, true, None);
        assert!(input.key("backspace", None, false, None));
        assert_eq!(input.text, "");
        assert!(!input.selected);
    }

    #[test]
    fn paste_inserts_text_without_control_characters_and_ignores_empty_clipboards() {
        let mut input = TextInput::new("#");
        assert!(input.key("v", None, true, Some("f4\n38 88")));
        assert_eq!(input.text, "#f438 88");
        assert!(!input.key("v", None, true, None));
        assert!(!input.key("v", None, true, Some("\n")));
    }

    #[test]
    fn control_chords_and_navigation_keys_do_not_type() {
        let mut input = TextInput::new("ab");
        assert!(!input.key("c", Some("c"), true, None));
        assert!(!input.key("left", None, false, None));
        assert_eq!(input.text, "ab");
    }
}
