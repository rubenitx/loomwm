//! The first-run tour: step navigation, the practice sandbox, shortcut rebinding and the edits
//! it finally writes.

use std::collections::BTreeSet;

use loom_config::{
    Binding, Config, ConfigEdit, Hotkey, Modifiers, bound_command, normalize_hex_rgb,
};
use loom_core::{Command, LayoutKind, WorkspaceTarget};

use super::{
    chord::{self, ChordError},
    color,
    settings::conflict_message,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Hello,
    Workflow,
    Accent,
    Practice,
    Shortcuts,
    Ready,
}

impl Step {
    pub const ALL: [Self; 6] = [
        Self::Hello,
        Self::Workflow,
        Self::Accent,
        Self::Practice,
        Self::Shortcuts,
        Self::Ready,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|step| *step == self).unwrap_or(0)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Hello => "Welcome",
            Self::Workflow => "Workflow",
            Self::Accent => "Accent",
            Self::Practice => "Practice",
            Self::Shortcuts => "Shortcuts",
            Self::Ready => "Ready",
        }
    }

    fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    fn previous(self) -> Option<Self> {
        self.index().checked_sub(1).map(|index| Self::ALL[index])
    }
}

/// The modifier that most shortcuts are built on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modifier {
    Alt,
    Win,
    CtrlAlt,
}

impl Modifier {
    pub const ALL: [Self; 3] = [Self::Alt, Self::Win, Self::CtrlAlt];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Alt => "Alt",
            Self::Win => "Win",
            Self::CtrlAlt => "Ctrl+Alt",
        }
    }

    pub const fn note(self) -> &'static str {
        match self {
            Self::Alt => "OmniWM style",
            Self::Win => "Windows key",
            Self::CtrlAlt => "Two-key modifier",
        }
    }
}

/// Moves every Alt-based shortcut onto `modifier`. A shortcut that is already on the target
/// keys trades places with the one moving in, so nothing is lost and no key is bound twice.
/// The window switcher keeps Alt because it relies on holding it.
pub(crate) fn apply_modifier(bindings: &[Binding], modifier: Modifier) -> Vec<Binding> {
    let moves = |binding: &Binding| {
        let mods = binding.hotkey.mods;
        mods.alt
            && !mods.ctrl
            && !mods.win
            && !matches!(binding.command, Command::WindowSwitcher(_))
    };
    let target = |hotkey: Hotkey| {
        let mut mods = hotkey.mods;
        match modifier {
            Modifier::Alt => return hotkey,
            Modifier::Win => {
                mods.alt = false;
                mods.win = true;
            }
            Modifier::CtrlAlt => mods.ctrl = true,
        }
        Hotkey { mods, ..hotkey }
    };
    let mut result: Vec<(Hotkey, Command)> = Vec::new();
    let mut displaced: Vec<(Hotkey, Hotkey)> = Vec::new();
    for binding in bindings.iter().filter(|binding| moves(binding)) {
        let to = target(binding.hotkey);
        if to != binding.hotkey {
            displaced.push((to, binding.hotkey));
        }
    }
    for binding in bindings {
        let hotkey = if moves(binding) {
            target(binding.hotkey)
        } else if let Some(&(_, back)) = displaced.iter().find(|(to, _)| *to == binding.hotkey) {
            back
        } else {
            binding.hotkey
        };
        result.push((hotkey, binding.command.clone()));
    }
    result
        .into_iter()
        .map(|(hotkey, command)| Binding {
            name: hotkey.to_string(),
            hotkey,
            command,
        })
        .collect()
}

/// The edits that turn `original` into `draft`: unbind what disappeared, bind what is new.
pub(crate) fn diff_bindings(original: &[Binding], draft: &[Binding]) -> Vec<ConfigEdit> {
    let unchanged = |binding: &Binding, in_: &[Binding]| {
        bound_command(in_, binding.hotkey) == Some(&binding.command)
    };
    let mut edits: Vec<_> = original
        .iter()
        .filter(|binding| bound_command(draft, binding.hotkey).is_none())
        .map(|binding| ConfigEdit::UnsetKeybinding(binding.hotkey))
        .collect();
    edits.extend(
        draft
            .iter()
            .filter(|binding| !unchanged(binding, original))
            .map(|binding| ConfigEdit::SetKeybinding {
                hotkey: binding.hotkey,
                command: binding.command.clone(),
            }),
    );
    edits
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum App {
    Editor,
    Web,
    Term,
    Notes,
    Files,
}

impl App {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Editor => "Cursor",
            Self::Web => "Brave",
            Self::Term => "WezTerm",
            Self::Notes => "Notes",
            Self::Files => "Explorer",
        }
    }

    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Editor => "◈",
            Self::Web => "◉",
            Self::Term => "›",
            Self::Notes => "≡",
            Self::Files => "▤",
        }
    }

    /// The tile and icon colour of the mock app, as `0xRRGGBB`.
    pub const fn tint(self) -> u32 {
        match self {
            Self::Editor => 0xc1b6ff,
            Self::Web => 0xffbc9b,
            Self::Term => 0x9befcb,
            Self::Notes | Self::Files => 0xf8cb7f,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PracticeAction {
    FocusLeft,
    FocusRight,
    MoveRight,
    Workspace2,
    Palette,
    MoveLeft,
    Workspace1,
}

impl PracticeAction {
    /// The five rows of the checklist, in order.
    pub const CHECKLIST: [Self; 5] = [
        Self::FocusLeft,
        Self::FocusRight,
        Self::MoveRight,
        Self::Workspace2,
        Self::Palette,
    ];

    const ALL: [Self; 7] = [
        Self::FocusLeft,
        Self::FocusRight,
        Self::MoveRight,
        Self::Workspace2,
        Self::Palette,
        Self::MoveLeft,
        Self::Workspace1,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::FocusLeft => "Focus left",
            Self::FocusRight => "Focus right",
            Self::MoveRight | Self::MoveLeft => "Move a window",
            Self::Workspace2 | Self::Workspace1 => "Switch workspace",
            Self::Palette => "Open palette",
        }
    }

    /// The real command whose shortcut triggers this action.
    fn command(self) -> Command {
        let workspace = |name: &str| Command::Workspace(WorkspaceTarget::Named(name.into()));
        match self {
            Self::FocusLeft => Command::Focus(loom_core::Direction::Left),
            Self::FocusRight => Command::Focus(loom_core::Direction::Right),
            Self::MoveRight => Command::Move(loom_core::Direction::Right),
            Self::MoveLeft => Command::Move(loom_core::Direction::Left),
            Self::Workspace2 => workspace("2"),
            Self::Workspace1 => workspace("1"),
            Self::Palette => Command::TogglePalette,
        }
    }
}

/// A mock desktop that reacts to the tour's shortcuts without touching real windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Practice {
    /// 1 or 2.
    pub workspace: u8,
    order: [Vec<App>; 2],
    selected: [App; 2],
    hits: BTreeSet<PracticeAction>,
    pub overlay: bool,
    pub feedback: String,
}

impl Default for Practice {
    fn default() -> Self {
        Self {
            workspace: 1,
            order: [
                vec![App::Web, App::Editor, App::Term],
                vec![App::Term, App::Files, App::Notes],
            ],
            selected: [App::Editor, App::Term],
            hits: BTreeSet::new(),
            overlay: false,
            feedback: "Ready when you are.".into(),
        }
    }
}

impl Practice {
    fn slot(&self) -> usize {
        usize::from(self.workspace) - 1
    }

    pub fn windows(&self) -> &[App] {
        &self.order[self.slot()]
    }

    pub fn focused(&self) -> App {
        self.selected[self.slot()]
    }

    pub fn tried(&self, action: PracticeAction) -> bool {
        self.hits.contains(&action)
    }

    /// How many of the five checklist actions have been tried.
    pub fn tried_count(&self) -> usize {
        PracticeAction::CHECKLIST
            .iter()
            .filter(|action| self.hits.contains(action))
            .count()
    }

    pub fn run(&mut self, action: PracticeAction) {
        let slot = self.slot();
        let focused = self.selected[slot];
        let index = self.order[slot]
            .iter()
            .position(|app| *app == focused)
            .unwrap_or(0);
        let last = self.order[slot].len() - 1;
        let mut tried = true;
        match action {
            PracticeAction::FocusLeft => {
                self.selected[slot] = self.order[slot][index.saturating_sub(1)];
                self.feedback = format!("Focus moved left: {}.", self.selected[slot].name());
            }
            PracticeAction::FocusRight => {
                self.selected[slot] = self.order[slot][(index + 1).min(last)];
                self.feedback = format!("Focus moved right: {}.", self.selected[slot].name());
            }
            PracticeAction::MoveRight => {
                if index < last {
                    self.order[slot].swap(index, index + 1);
                }
                self.feedback = format!("Moved {} one column right.", focused.name());
            }
            PracticeAction::MoveLeft => {
                if index > 0 {
                    self.order[slot].swap(index, index - 1);
                }
                self.feedback = format!("Moved {} one column left.", focused.name());
                tried = false;
            }
            PracticeAction::Workspace2 => {
                self.workspace = 2;
                self.feedback = "Workspace 2 · Term is now active.".into();
            }
            PracticeAction::Workspace1 => {
                self.workspace = 1;
                self.feedback = "Back on workspace 1 · Web.".into();
                tried = false;
            }
            PracticeAction::Palette => {
                self.overlay = !self.overlay;
                self.feedback = if self.overlay {
                    "Palette open. Esc or Close hides it.".into()
                } else {
                    tried = false;
                    "Palette closed.".into()
                };
            }
        }
        if tried {
            self.hits.insert(action);
        }
    }

    pub fn close_overlay(&mut self) -> bool {
        std::mem::take(&mut self.overlay)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Step(Step),
    /// After Skip: the defaults stay and the tour can be restarted.
    Skipped,
}

/// What `Welcome::next` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Advance {
    Moved,
    /// The last step was confirmed: write the edits and close.
    Finished,
}

/// The shortcuts that can be rebound in the tour.
pub(crate) const REBINDABLE: [(&str, &str, Command); 3] = [
    (
        "Open command palette",
        "Search every window and command",
        Command::TogglePalette,
    ),
    (
        "Open overview",
        "See every workspace at once",
        Command::ToggleOverview,
    ),
    (
        "Toggle floating",
        "Pop a window out of its column",
        Command::ToggleFloating,
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Welcome {
    pub screen: Screen,
    pub modifier: Modifier,
    pub layout: LayoutKind,
    pub accent: String,
    pub accent_text: String,
    pub accent_error: Option<&'static str>,
    pub rebinding: Option<Command>,
    pub rebind_error: Option<String>,
    pub practice: Practice,
    original: Config,
    overrides: Vec<(Command, Hotkey)>,
}

impl Welcome {
    pub fn new(config: &Config) -> Self {
        let accent = normalize_hex_rgb(&config.bar.accent).unwrap_or_else(|| "#17fff9".into());
        Self {
            screen: Screen::Step(Step::Hello),
            modifier: Modifier::Alt,
            layout: config.layout.default_layout,
            accent_text: accent.clone(),
            accent,
            accent_error: None,
            rebinding: None,
            rebind_error: None,
            practice: Practice::default(),
            original: config.clone(),
            overrides: Vec::new(),
        }
    }

    pub fn step(&self) -> Option<Step> {
        match self.screen {
            Screen::Step(step) => Some(step),
            Screen::Skipped => None,
        }
    }

    pub fn next(&mut self) -> Advance {
        self.cancel_rebind();
        match self.step().and_then(Step::next) {
            Some(step) => {
                self.screen = Screen::Step(step);
                Advance::Moved
            }
            None => Advance::Finished,
        }
    }

    pub fn back(&mut self) {
        self.cancel_rebind();
        if let Some(step) = self.step().and_then(Step::previous) {
            self.screen = Screen::Step(step);
        }
    }

    /// Leaves the tour with the defaults; only `[welcome] done = true` is written.
    pub fn skip(&mut self) -> Vec<ConfigEdit> {
        self.cancel_rebind();
        self.practice.close_overlay();
        self.screen = Screen::Skipped;
        vec![ConfigEdit::WelcomeDone(true)]
    }

    pub fn restart(&mut self) {
        self.screen = Screen::Step(Step::Hello);
    }

    pub fn select_modifier(&mut self, modifier: Modifier) {
        self.modifier = modifier;
        self.cancel_rebind();
    }

    pub fn select_accent(&mut self, hex: &str) {
        if let Ok(hex) = color::validate(hex) {
            self.accent_text.clone_from(&hex);
            self.accent = hex;
            self.accent_error = None;
        }
    }

    /// Typing in the custom colour field: a valid colour applies at once.
    pub fn set_accent_text(&mut self, text: &str) {
        self.accent_text = text.to_owned();
        match color::validate(text) {
            Ok(hex) => {
                self.accent = hex;
                self.accent_error = None;
            }
            Err(error) => self.accent_error = Some(error),
        }
    }

    /// The bindings as they will be after the tour, for practice and for the diff.
    pub fn bindings(&self) -> Vec<Binding> {
        let mut bindings = apply_modifier(&self.original.keybindings, self.modifier);
        for (command, hotkey) in &self.overrides {
            bindings.retain(|binding| binding.command != *command);
            bindings.push(Binding {
                name: hotkey.to_string(),
                hotkey: *hotkey,
                command: command.clone(),
            });
        }
        bindings
    }

    pub fn hotkey_of(&self, command: &Command) -> Option<Hotkey> {
        self.bindings()
            .into_iter()
            .find(|binding| binding.command == *command)
            .map(|binding| binding.hotkey)
    }

    /// Every practice action with the shortcut that triggers it, if one is bound.
    pub fn practice_hotkeys(&self) -> Vec<(PracticeAction, Hotkey)> {
        let bindings = self.bindings();
        PracticeAction::ALL
            .into_iter()
            .filter_map(|action| {
                let command = action.command();
                bindings
                    .iter()
                    .find(|binding| binding.command == command)
                    .map(|binding| (action, binding.hotkey))
            })
            .collect()
    }

    /// A real key press during the practice step. Returns whether it triggered an action.
    pub fn press(&mut self, hotkey: Hotkey) -> Option<PracticeAction> {
        if self.step() != Some(Step::Practice) {
            return None;
        }
        let action = self
            .practice_hotkeys()
            .into_iter()
            .find(|(_, bound)| *bound == hotkey)
            .map(|(action, _)| action)?;
        self.practice.run(action);
        Some(action)
    }

    /// A click on a checklist row.
    pub fn try_action(&mut self, action: PracticeAction) {
        if self.step() == Some(Step::Practice) {
            self.practice.run(action);
        }
    }

    pub fn reset_practice(&mut self) {
        self.practice = Practice::default();
    }

    pub fn start_rebind(&mut self, command: Command) {
        self.rebinding = Some(command);
        self.rebind_error = None;
    }

    pub fn cancel_rebind(&mut self) {
        self.rebinding = None;
        self.rebind_error = None;
    }

    /// A chord pressed while rebinding. Conflicts and unusable chords stay in rebinding mode
    /// with the reason in `rebind_error`.
    pub fn capture(&mut self, mods: Modifiers, key: &str) {
        let Some(command) = self.rebinding.clone() else {
            return;
        };
        let hotkey = match chord::capture(mods, key) {
            Ok(hotkey) => hotkey,
            Err(error @ (ChordError::NeedsModifier | ChordError::UnsupportedKey)) => {
                self.rebind_error = Some(error.to_string());
                return;
            }
        };
        if let Some(other) = bound_command(&self.bindings(), hotkey)
            && *other != command
        {
            self.rebind_error = Some(conflict_message(hotkey, other));
            return;
        }
        self.overrides.retain(|(existing, _)| *existing != command);
        self.overrides.push((command, hotkey));
        self.cancel_rebind();
    }

    /// Everything the tour changes, ending with `[welcome] done = true`.
    pub fn finish_edits(&self) -> Vec<ConfigEdit> {
        let mut edits = Vec::new();
        let original_accent = normalize_hex_rgb(&self.original.bar.accent);
        if original_accent.as_deref() != Some(self.accent.as_str()) {
            edits.push(ConfigEdit::Accent(self.accent.clone()));
            // The border follows the accent unless the user chose a different border colour.
            if normalize_hex_rgb(&self.original.border.color) == original_accent {
                edits.push(ConfigEdit::BorderColor(self.accent.clone()));
            }
        }
        if self.layout != self.original.layout.default_layout {
            edits.push(ConfigEdit::LayoutDefault(self.layout));
        }
        edits.extend(diff_bindings(&self.original.keybindings, &self.bindings()));
        edits.push(ConfigEdit::WelcomeDone(true));
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(text: &str) -> Hotkey {
        text.parse().unwrap()
    }

    fn welcome() -> Welcome {
        Welcome::new(&Config::default())
    }

    fn mods(alt: bool, ctrl: bool, shift: bool, win: bool) -> Modifiers {
        Modifiers {
            alt,
            ctrl,
            shift,
            win,
        }
    }

    fn command(text: &str) -> Command {
        text.parse().unwrap()
    }

    fn bound(bindings: &[Binding], command: &Command) -> Vec<Hotkey> {
        bindings
            .iter()
            .filter(|binding| binding.command == *command)
            .map(|binding| binding.hotkey)
            .collect()
    }

    #[test]
    fn the_tour_has_six_steps_in_the_documented_order() {
        let titles: Vec<_> = Step::ALL.iter().map(|step| step.title()).collect();
        assert_eq!(
            titles,
            [
                "Welcome",
                "Workflow",
                "Accent",
                "Practice",
                "Shortcuts",
                "Ready"
            ]
        );
    }

    #[test]
    fn next_and_back_walk_the_steps_and_the_last_next_finishes() {
        let mut tour = welcome();
        assert_eq!(tour.step(), Some(Step::Hello));
        tour.back();
        assert_eq!(tour.step(), Some(Step::Hello));
        for expected in &Step::ALL[1..] {
            assert_eq!(tour.next(), Advance::Moved);
            assert_eq!(tour.step(), Some(*expected));
        }
        assert_eq!(tour.next(), Advance::Finished);
        assert_eq!(tour.step(), Some(Step::Ready));
        tour.back();
        assert_eq!(tour.step(), Some(Step::Shortcuts));
    }

    #[test]
    fn skipping_writes_only_the_done_flag_and_can_restart() {
        let mut tour = welcome();
        tour.select_modifier(Modifier::Win);
        tour.set_accent_text("#f43888");
        assert_eq!(tour.skip(), [ConfigEdit::WelcomeDone(true)]);
        assert_eq!(tour.screen, Screen::Skipped);
        assert_eq!(tour.step(), None);
        tour.restart();
        assert_eq!(tour.step(), Some(Step::Hello));
    }

    #[test]
    fn a_valid_custom_colour_applies_at_once_and_an_invalid_one_is_explained() {
        let mut tour = welcome();
        assert_eq!(tour.accent, "#17fff9");
        tour.set_accent_text("F43888");
        assert_eq!((tour.accent.as_str(), tour.accent_error), ("#f43888", None));
        tour.set_accent_text("F4388");
        assert_eq!(tour.accent, "#f43888");
        assert_eq!(tour.accent_error, Some(color::INVALID_HEX));
        tour.select_accent("#AE9BFF");
        assert_eq!(tour.accent_text, "#ae9bff");
        assert_eq!(tour.accent_error, None);
        tour.select_accent("nope");
        assert_eq!(tour.accent, "#ae9bff");
    }

    #[test]
    fn modifier_choices_rebase_shortcuts_without_losing_or_duplicating_any() {
        let original = Config::default().keybindings;
        for modifier in Modifier::ALL {
            let moved = apply_modifier(&original, modifier);
            assert_eq!(moved.len(), original.len());
            let mut hotkeys: Vec<_> = moved.iter().map(|binding| binding.hotkey).collect();
            hotkeys.sort_by_key(|hotkey| hotkey.to_string());
            hotkeys.dedup();
            assert_eq!(
                hotkeys.len(),
                original.len(),
                "{modifier:?} duplicates a key"
            );
            for binding in &original {
                assert!(bound(&moved, &binding.command).len() == 1, "{binding:?}");
            }
        }
        assert_eq!(
            apply_modifier(&original, Modifier::Alt)
                .iter()
                .map(|b| (b.hotkey, b.command.clone()))
                .collect::<Vec<_>>(),
            original
                .iter()
                .map(|b| (b.hotkey, b.command.clone()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn win_moves_alt_shortcuts_and_keeps_the_window_switcher_on_alt() {
        let moved = apply_modifier(&Config::default().keybindings, Modifier::Win);
        assert_eq!(bound(&moved, &command("focus left")), [hotkey("win+left")]);
        assert_eq!(
            bound(&moved, &command("move-to-workspace 1")),
            [hotkey("win+shift+1")]
        );
        assert_eq!(
            bound(&moved, &command("window-switcher next")),
            [hotkey("alt+backquote")]
        );
        assert_eq!(
            bound(&moved, &command("toggle-palette")),
            [hotkey("ctrl+alt+space")]
        );
        assert_eq!(
            bound(&moved, &command("focus-monitor next")),
            [hotkey("ctrl+win+tab")]
        );
    }

    #[test]
    fn ctrl_alt_trades_places_with_the_shortcuts_already_there() {
        let moved = apply_modifier(&Config::default().keybindings, Modifier::CtrlAlt);
        assert_eq!(
            bound(&moved, &command("workspace 1")),
            [hotkey("ctrl+alt+1")]
        );
        assert_eq!(bound(&moved, &command("focus-column 1")), [hotkey("alt+1")]);
        assert_eq!(
            bound(&moved, &command("focus left")),
            [hotkey("ctrl+alt+left")]
        );
        assert_eq!(
            bound(&moved, &command("window-switcher next")),
            [hotkey("alt+backquote")]
        );
    }

    #[test]
    fn practice_reacts_to_the_real_shortcuts_of_the_chosen_modifier() {
        let mut tour = welcome();
        for _ in 0..3 {
            tour.next();
        }
        assert_eq!(tour.step(), Some(Step::Practice));
        assert_eq!(tour.practice.focused(), App::Editor);
        assert_eq!(
            tour.press(hotkey("alt+left")),
            Some(PracticeAction::FocusLeft)
        );
        assert_eq!(tour.practice.focused(), App::Web);
        assert_eq!(tour.press(hotkey("alt+q")), None);
        assert_eq!(tour.practice.tried_count(), 1);

        tour.back();
        tour.back();
        tour.select_modifier(Modifier::Win);
        tour.next();
        tour.next();
        assert_eq!(
            tour.press(hotkey("alt+right")),
            None,
            "old keys no longer apply"
        );
        assert_eq!(
            tour.press(hotkey("win+right")),
            Some(PracticeAction::FocusRight)
        );
    }

    #[test]
    fn keys_outside_the_practice_step_do_nothing() {
        let mut tour = welcome();
        assert_eq!(tour.press(hotkey("alt+left")), None);
        tour.try_action(PracticeAction::FocusLeft);
        assert_eq!(tour.practice.tried_count(), 0);
    }

    #[test]
    fn practice_follows_the_sandbox_rules() {
        let mut practice = Practice::default();
        assert_eq!(practice.windows(), [App::Web, App::Editor, App::Term]);
        practice.run(PracticeAction::FocusRight);
        assert_eq!(practice.focused(), App::Term);
        practice.run(PracticeAction::FocusRight);
        assert_eq!(practice.focused(), App::Term, "stops at the last column");
        practice.run(PracticeAction::MoveRight);
        assert_eq!(practice.windows(), [App::Web, App::Editor, App::Term]);
        practice.run(PracticeAction::MoveLeft);
        assert_eq!(practice.windows(), [App::Web, App::Term, App::Editor]);
        assert_eq!(practice.feedback, "Moved WezTerm one column left.");
        practice.run(PracticeAction::Workspace2);
        assert_eq!(practice.workspace, 2);
        assert_eq!(practice.focused(), App::Term);
        practice.run(PracticeAction::Workspace1);
        assert_eq!(practice.workspace, 1);
        assert_eq!(practice.tried_count(), 3, "extras are not checklist rows");
    }

    #[test]
    fn the_palette_toggles_and_only_counts_when_it_opens() {
        let mut practice = Practice::default();
        practice.run(PracticeAction::Palette);
        assert!(practice.overlay && practice.tried(PracticeAction::Palette));
        assert!(practice.close_overlay());
        assert!(!practice.close_overlay());
        let mut practice = Practice::default();
        practice.run(PracticeAction::Palette);
        practice.run(PracticeAction::Palette);
        assert!(!practice.overlay);
        assert_eq!(practice.feedback, "Palette closed.");
    }

    #[test]
    fn checklist_rows_are_clickable_and_reset_clears_progress() {
        let mut tour = welcome();
        for _ in 0..3 {
            tour.next();
        }
        for action in PracticeAction::CHECKLIST {
            tour.try_action(action);
        }
        assert_eq!(tour.practice.tried_count(), 5);
        tour.reset_practice();
        assert_eq!(tour.practice.tried_count(), 0);
        assert_eq!(tour.practice.workspace, 1);
    }

    #[test]
    fn rebinding_accepts_a_free_chord_and_replaces_the_old_one() {
        let mut tour = welcome();
        let palette = command("toggle-palette");
        tour.start_rebind(palette.clone());
        tour.capture(mods(true, true, false, false), "p");
        assert_eq!(tour.rebinding, None);
        assert_eq!(tour.rebind_error, None);
        assert_eq!(tour.hotkey_of(&palette), Some(hotkey("ctrl+alt+p")));
        assert_eq!(bound(&tour.bindings(), &palette).len(), 1);
    }

    #[test]
    fn rebinding_warns_inline_about_conflicts_and_missing_modifiers() {
        let mut tour = welcome();
        let palette = command("toggle-palette");
        tour.start_rebind(palette.clone());
        tour.capture(mods(true, false, false, false), "1");
        assert_eq!(
            tour.rebind_error.as_deref(),
            Some(
                "Alt+1 is already used by Switch to workspace 1. Press other keys, or Esc to cancel."
            )
        );
        assert_eq!(tour.rebinding, Some(palette.clone()));
        tour.capture(mods(false, false, false, false), "p");
        assert_eq!(
            tour.rebind_error.as_deref(),
            Some("Add a modifier (Ctrl, Alt, Shift or Win) so typing never triggers it.")
        );
        assert_eq!(tour.hotkey_of(&palette), Some(hotkey("ctrl+alt+space")));
        tour.capture(mods(true, false, false, false), "insert");
        assert!(
            tour.rebind_error
                .as_deref()
                .unwrap()
                .contains("cannot be used")
        );
        tour.cancel_rebind();
        assert_eq!((tour.rebinding, tour.rebind_error), (None, None));
    }

    #[test]
    fn rebinding_to_the_command_s_own_keys_is_accepted() {
        let mut tour = welcome();
        tour.start_rebind(command("toggle-palette"));
        tour.capture(mods(true, true, false, false), "space");
        assert_eq!(tour.rebinding, None);
        assert_eq!(tour.finish_edits(), [ConfigEdit::WelcomeDone(true)]);
    }

    #[test]
    fn capture_outside_rebinding_is_ignored() {
        let mut tour = welcome();
        tour.capture(mods(true, true, false, false), "p");
        assert_eq!(
            tour.hotkey_of(&command("toggle-palette")),
            Some(hotkey("ctrl+alt+space"))
        );
    }

    #[test]
    fn finishing_with_no_choices_writes_only_the_done_flag() {
        assert_eq!(welcome().finish_edits(), [ConfigEdit::WelcomeDone(true)]);
    }

    #[test]
    fn finishing_writes_the_accent_layout_modifier_and_rebinds_and_applies_cleanly() {
        let mut tour = welcome();
        tour.select_accent("#f43888");
        tour.layout = LayoutKind::Dwindle;
        tour.select_modifier(Modifier::CtrlAlt);
        tour.start_rebind(command("toggle-overview"));
        tour.capture(mods(true, true, true, false), "o");
        let edits = tour.finish_edits();
        assert_eq!(edits[0], ConfigEdit::Accent("#f43888".into()));
        assert_eq!(edits[1], ConfigEdit::BorderColor("#f43888".into()));
        assert_eq!(edits[2], ConfigEdit::LayoutDefault(LayoutKind::Dwindle));
        assert_eq!(edits.last(), Some(&ConfigEdit::WelcomeDone(true)));

        let mut editor = loom_config::ConfigEditor::parse(loom_config::DEFAULT_TOML).unwrap();
        editor.apply(&ConfigEdit::Batch(edits)).unwrap();
        let written: Config = editor.text().parse().unwrap();
        assert_eq!(written.bar.accent, "#f43888");
        assert_eq!(written.border.color, "#f43888");
        assert_eq!(written.layout.default_layout, LayoutKind::Dwindle);
        assert!(written.welcome.done);
        let mut expected = tour.bindings();
        expected.sort_by_key(|binding| binding.hotkey.to_string());
        let mut actual = written.keybindings.clone();
        actual.sort_by_key(|binding| binding.hotkey.to_string());
        let pairs = |bindings: &[Binding]| -> Vec<_> {
            bindings
                .iter()
                .map(|b| (b.hotkey.to_string(), b.command.to_string()))
                .collect()
        };
        assert_eq!(pairs(&actual), pairs(&expected));
    }

    #[test]
    fn a_custom_border_colour_is_left_alone() {
        let config: Config = "[bar]\naccent = \"#17fff9\"\n[border]\ncolor = \"#ffffff\"\n"
            .parse()
            .unwrap();
        let mut tour = Welcome::new(&config);
        tour.select_accent("#f43888");
        assert_eq!(
            tour.finish_edits(),
            [
                ConfigEdit::Accent("#f43888".into()),
                ConfigEdit::WelcomeDone(true)
            ]
        );
    }

    #[test]
    fn diff_unbinds_what_vanished_and_binds_what_is_new() {
        let original = Config::default().keybindings;
        let mut draft = original.clone();
        draft.retain(|binding| binding.hotkey != hotkey("alt+c"));
        draft.push(Binding {
            name: "alt+shift+c".into(),
            hotkey: hotkey("alt+shift+c"),
            command: command("center"),
        });
        assert_eq!(
            diff_bindings(&original, &draft),
            [
                ConfigEdit::UnsetKeybinding(hotkey("alt+c")),
                ConfigEdit::SetKeybinding {
                    hotkey: hotkey("alt+shift+c"),
                    command: command("center")
                }
            ]
        );
        assert!(diff_bindings(&original, &original).is_empty());
    }
}
