//! Settings window rules: sections, the shortcut list, rebinding and stepper limits.

mod draft;

#[cfg(windows)]
pub(crate) use draft::Draft;

#[cfg(any(windows, test))]
use loom_config::RemapKey;
use loom_config::{Binding, Config, ConfigEdit, Hotkey, bound_command};
use loom_core::Command;

use super::{
    chord::caps,
    titles::{command_group, command_title},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Appearance,
    Shortcuts,
    Layout,
    Bar,
    Input,
    Assistant,
    Taskbar,
    Insights,
    Rules,
    WhatsNew,
    About,
}

impl Section {
    pub const ALL: [Self; 12] = [
        Self::General,
        Self::Appearance,
        Self::Shortcuts,
        Self::Layout,
        Self::Bar,
        Self::Input,
        Self::Assistant,
        Self::Taskbar,
        Self::Insights,
        Self::Rules,
        Self::WhatsNew,
        Self::About,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Shortcuts => "Shortcuts",
            Self::Layout => "Layout",
            Self::Bar => "Bar",
            Self::Input => "Input",
            Self::Assistant => "Assistant",
            Self::Taskbar => "Taskbar",
            Self::Insights => "Insights",
            Self::Rules => "Rules",
            Self::WhatsNew => "What's new",
            Self::About => "About",
        }
    }

    /// The one-line heading and lead shown above the section.
    pub const fn heading(self) -> (&'static str, &'static str) {
        match self {
            Self::General => (
                "Make it yours.",
                "Replay the tour, reload, or open the file behind it all.",
            ),
            Self::Appearance => (
                "Make it look like yours.",
                "Changes apply to your desktop the moment you make them.",
            ),
            Self::Shortcuts => (
                "Click a key, press new ones.",
                "Search by action or key. Conflicts show before anything is saved.",
            ),
            Self::Layout => (
                "How windows line up.",
                "Choose the default layout and the space between windows.",
            ),
            Self::Bar => (
                "Show what you glance at.",
                "Each switch edits [bar] in config.toml.",
            ),
            Self::Input => (
                "Your keyboard, your mouse.",
                "Double-tap speed, key remaps and wheel direction.",
            ),
            Self::Assistant => (
                "Make changes with a conversation.",
                "Use your provider account. Nothing changes until you approve the preview.",
            ),
            Self::Taskbar => (
                "Dress the Windows taskbar.",
                "Clear, blur or acrylic, or hide it while loomwm runs.",
            ),
            Self::Insights => (
                "See how you work.",
                "Private activity stats, kept on this computer for 30 days.",
            ),
            Self::WhatsNew => (
                "What's new.",
                "Everything that changed, version by version.",
            ),
            Self::Rules => (
                "Per-app rules.",
                "Rules live in config.toml. This list is read-only.",
            ),
            Self::About => ("loomwm", "A scrolling tiling window manager for Windows."),
        }
    }
}

/// One line of the shortcut list: a hotkey and what it runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShortcutRow {
    pub hotkey: Option<Hotkey>,
    pub command: Command,
    pub title: String,
    pub group: &'static str,
    pub caps: Vec<String>,
}

const GROUPS: [&str; 4] = ["Windows", "Workspaces", "Layout", "Tools"];

pub(crate) fn shortcut_rows(bindings: &[Binding], actions: &[Command]) -> Vec<ShortcutRow> {
    let mut rows: Vec<_> = bindings
        .iter()
        .map(|binding| ShortcutRow {
            hotkey: Some(binding.hotkey),
            command: binding.command.clone(),
            title: command_title(&binding.command),
            group: command_group(&binding.command),
            caps: caps(binding.hotkey),
        })
        .collect();
    for command in builtin_bindings()
        .iter()
        .map(|binding| &binding.command)
        .chain(actions)
    {
        if rows.iter().all(|row| row.command != *command) {
            rows.push(ShortcutRow {
                hotkey: None,
                command: command.clone(),
                title: command_title(command),
                group: command_group(command),
                caps: vec![],
            });
        }
    }
    rows.sort_by_key(|row| {
        (
            GROUPS.iter().position(|group| *group == row.group),
            row.title.clone(),
        )
    });
    rows
}

/// Indexes of the rows where every word of `query` starts a word of the action, group or key names.
pub(crate) fn filter_shortcuts(rows: &[ShortcutRow], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| {
            let haystack = format!(
                "{} {} {} {}",
                row.title,
                row.group,
                row.hotkey
                    .map_or_else(String::new, |hotkey| hotkey.to_string()),
                row.caps.join(" ")
            )
            .to_lowercase();
            let words: Vec<_> = haystack
                .split(|ch: char| !ch.is_alphanumeric() && !"←→↑↓".contains(ch))
                .collect();
            query
                .split(|ch: char| ch.is_whitespace() || ch == '+')
                .filter(|token| !token.is_empty())
                .all(|token| words.iter().any(|word| word.starts_with(token)))
        })
        .map(|(index, _)| index)
        .collect()
}

/// What to tell the Welcome recorder when a shortcut is already taken.
pub(crate) fn conflict_message(hotkey: Hotkey, other: &Command) -> String {
    format!(
        "{} is already used by {}. Press other keys, or Esc to cancel.",
        caps(hotkey).join("+"),
        command_title(other)
    )
}

#[derive(Debug, PartialEq)]
pub(crate) struct ShortcutConflict {
    pub hotkey: Hotkey,
    pub owner: Command,
}

pub(crate) fn change_shortcut(
    bindings: &[Binding],
    command: &Command,
    old: Option<Hotkey>,
    new: Hotkey,
    replace: bool,
) -> Result<Option<ConfigEdit>, ShortcutConflict> {
    if old == Some(new) {
        return Ok(None);
    }
    let owner = bound_command(bindings, new);
    if let Some(owner) = owner
        && owner != command
        && !replace
    {
        return Err(ShortcutConflict {
            hotkey: new,
            owner: owner.clone(),
        });
    }

    let mut edits = Vec::new();
    if let Some(old) = old.filter(|old| bound_command(bindings, *old) == Some(command)) {
        edits.push(ConfigEdit::UnsetKeybinding(old));
    }
    if owner != Some(command) {
        edits.push(ConfigEdit::SetKeybinding {
            hotkey: new,
            command: command.clone(),
        });
    }
    Ok((!edits.is_empty()).then_some(ConfigEdit::Batch(edits)))
}

fn builtin_bindings() -> &'static [Binding] {
    static DEFAULTS: std::sync::OnceLock<Vec<Binding>> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| Config::default().keybindings)
}

pub(crate) fn default_shortcut(command: &Command) -> Option<Hotkey> {
    builtin_bindings()
        .iter()
        .find(|binding| binding.command == *command)
        .map(|binding| binding.hotkey)
}

pub(crate) const MIN_DOUBLE_TAP_MS: u32 = 50;
pub(crate) const MAX_DOUBLE_TAP_MS: u32 = 2000;
pub(crate) const DOUBLE_TAP_STEP_MS: u32 = 50;
pub(crate) const MAX_GAP: i32 = 64;

/// The double-tap window after pressing − or +, kept inside what the config accepts.
pub(crate) fn step_double_tap(current: u32, direction: i32) -> u32 {
    let next = i64::from(current) + i64::from(direction) * i64::from(DOUBLE_TAP_STEP_MS);
    next.clamp(i64::from(MIN_DOUBLE_TAP_MS), i64::from(MAX_DOUBLE_TAP_MS)) as u32
}

pub(crate) fn step_gap(current: i32, direction: i32) -> i32 {
    (current + direction * 2).clamp(0, MAX_GAP)
}

/// A taskbar tint from the text field: `#RRGGBB` (opaque) or `#RRGGBBAA`, normalized to
/// lowercase. The tint is what `clear` and `acrylic` paint over the taskbar.
pub(crate) fn taskbar_tint(text: &str) -> Result<String, &'static str> {
    let hex = text.trim().trim_start_matches('#');
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) || ![6, 8].contains(&hex.len()) {
        return Err("Use #RRGGBB, or #RRGGBBAA for a translucent tint.");
    }
    Ok(format!("#{}", hex.to_ascii_lowercase()))
}

#[derive(Clone, Copy)]
pub(crate) enum RemapPreset {
    CapsCtrl,
    CapsDual,
    CapsEsc,
    SwapAltWin,
}

impl RemapPreset {
    pub const ALL: [Self; 4] = [
        Self::CapsCtrl,
        Self::CapsDual,
        Self::CapsEsc,
        Self::SwapAltWin,
    ];

    pub fn rules(self) -> Vec<(RemapKey, RemapKey, Option<RemapKey>)> {
        use RemapKey::{CapsLock, LAlt, LCtrl, LWin};
        let escape = RemapKey::Key(loom_config::Key::Escape);
        match self {
            Self::CapsCtrl => vec![(CapsLock, LCtrl, None)],
            Self::CapsDual => vec![(CapsLock, LCtrl, Some(escape))],
            Self::CapsEsc => vec![(CapsLock, escape, None)],
            Self::SwapAltWin => vec![(LAlt, LWin, None), (LWin, LAlt, None)],
        }
    }

    pub fn edit(self) -> ConfigEdit {
        ConfigEdit::Batch(
            self.rules()
                .into_iter()
                .map(|(from, to, tap)| remap_change(from, to, tap))
                .collect(),
        )
    }

    pub fn active(self, config: &Config) -> bool {
        self.rules().iter().all(|&(from, to, tap)| {
            config
                .input
                .remap
                .iter()
                .any(|rule| rule.from == from && rule.to == to && rule.tap == tap)
        })
    }
}

pub(crate) fn remap_change(from: RemapKey, to: RemapKey, tap: Option<RemapKey>) -> ConfigEdit {
    match tap {
        Some(tap) => ConfigEdit::SetTapHold {
            from,
            tap,
            hold: to,
        },
        None => ConfigEdit::SetRemap {
            from: from.name(),
            to: to.name(),
        },
    }
}

/// A one-line description of a rule for the read-only list.
pub(crate) fn rule_summary(rule: &loom_config::Rule) -> (String, String) {
    let matches: Vec<String> = [
        ("process", &rule.match_process),
        ("class", &rule.match_class),
        ("title", &rule.match_title),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name} “{value}”")))
    .collect();
    let mut effects = Vec::new();
    if rule.ignore == Some(true) {
        effects.push("ignored".to_owned());
    }
    if rule.float == Some(true) {
        effects.push("floating".to_owned());
    }
    if let Some(workspace) = &rule.workspace {
        effects.push(format!("workspace {workspace}"));
    }
    if let Some(width) = rule.width {
        effects.push(format!("width {}%", (width * 100.0).round()));
    }
    let matches = if matches.is_empty() {
        "every window".to_owned()
    } else {
        matches.join(" · ")
    };
    let effects = if effects.is_empty() {
        "no effect".to_owned()
    } else {
        effects.join(" · ")
    };
    (matches, effects)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<ShortcutRow> {
        shortcut_rows(&Config::default().keybindings, &[])
    }

    fn hotkey(text: &str) -> Hotkey {
        text.parse().unwrap()
    }

    #[test]
    fn rail_lists_every_section_of_the_spec_in_order() {
        let labels: Vec<_> = Section::ALL.iter().map(|section| section.label()).collect();
        assert_eq!(
            labels,
            [
                "General",
                "Appearance",
                "Shortcuts",
                "Layout",
                "Bar",
                "Input",
                "Assistant",
                "Taskbar",
                "Insights",
                "Rules",
                "What's new",
                "About"
            ]
        );
    }

    #[test]
    fn shortcut_list_is_grouped_and_titled_for_every_binding() {
        let rows = rows();
        assert_eq!(rows.len(), Config::default().keybindings.len());
        assert_eq!(rows[0].group, "Windows");
        assert!(
            rows.iter()
                .any(|row| row.title == "Open command palette"
                    && row.caps == ["Ctrl", "Alt", "Space"])
        );
        let groups: Vec<_> = rows.iter().map(|row| row.group).collect();
        let mut sorted = groups.clone();
        sorted.sort_by_key(|group| GROUPS.iter().position(|g| g == group));
        assert_eq!(groups, sorted);
    }

    #[test]
    fn search_matches_actions_groups_and_keys_case_insensitively() {
        let rows = rows();
        let titles = |query: &str| -> Vec<&str> {
            filter_shortcuts(&rows, query)
                .into_iter()
                .map(|index| rows[index].title.as_str())
                .collect()
        };
        assert_eq!(filter_shortcuts(&rows, "").len(), rows.len());
        assert_eq!(filter_shortcuts(&rows, "   ").len(), rows.len());
        assert!(titles("PALETTE").contains(&"Open command palette"));
        assert_eq!(titles("palette space"), ["Open command palette"]);
        assert!(
            titles("workspaces")
                .iter()
                .all(|title| title.contains("orkspace") || title.contains("monitor"))
        );
        assert!(titles("zzz-nothing").is_empty());
        assert_eq!(titles("alt shift q"), ["Close window", "Quit loomwm"]);
        assert_eq!(titles("ctrl+alt+space"), ["Open command palette"]);
        assert_eq!(
            titles("←"),
            ["Focus left", "Move column left", "Move window left"]
        );
    }

    #[test]
    fn shortcut_conflicts_do_not_mutate_config_and_can_be_replaced() {
        let mut config = Config::default();
        let original = config.clone();
        let command = Command::TogglePalette;
        let old = default_shortcut(&command).unwrap();
        let new = hotkey("alt+1");
        let conflict =
            change_shortcut(&config.keybindings, &command, Some(old), new, false).unwrap_err();
        assert_eq!(conflict.hotkey, new);
        assert_eq!(command_title(&conflict.owner), "Switch to workspace 1");
        assert_eq!(config, original);
        let edits = change_shortcut(&config.keybindings, &command, Some(old), new, true)
            .unwrap()
            .unwrap();
        config.apply_edit(&edits);
        assert_eq!(bound_command(&config.keybindings, old), None);
        assert_eq!(bound_command(&config.keybindings, new), Some(&command));
        assert_eq!(
            change_shortcut(&config.keybindings, &command, Some(new), new, false),
            Ok(None)
        );
        let rows = shortcut_rows(&config.keybindings, &[Command::Settings]);
        assert!(
            rows.iter()
                .any(|row| row.command == conflict.owner && row.hotkey.is_none())
        );
        assert!(
            rows.iter()
                .any(|row| row.command == Command::Settings && row.hotkey.is_none())
        );
    }

    #[test]
    fn add_remove_and_reset_shortcuts_keep_other_bindings_and_persist() {
        let mut editor = loom_config::ConfigEditor::parse("").unwrap();
        let mut config = Config::default();
        let command = Command::Close;
        let default = default_shortcut(&command).unwrap();
        let extra = hotkey("ctrl+alt+q");
        let add = change_shortcut(&config.keybindings, &command, None, extra, false)
            .unwrap()
            .unwrap();
        editor.apply(&add).unwrap();
        config = editor.text().parse().unwrap();
        assert_eq!(bound_command(&config.keybindings, default), Some(&command));
        assert_eq!(bound_command(&config.keybindings, extra), Some(&command));
        editor.apply(&ConfigEdit::UnsetKeybinding(default)).unwrap();
        config = editor.text().parse().unwrap();
        assert_eq!(bound_command(&config.keybindings, default), None);
        let reset = change_shortcut(&config.keybindings, &command, Some(extra), default, false)
            .unwrap()
            .unwrap();
        editor.apply(&reset).unwrap();
        config = editor.text().parse().unwrap();
        assert_eq!(config.keybindings, Config::default().keybindings);
    }

    #[test]
    fn steppers_stay_inside_the_limits_the_config_accepts() {
        assert_eq!(step_double_tap(300, 1), 350);
        assert_eq!(step_double_tap(300, -1), 250);
        assert_eq!(step_double_tap(50, -1), 50);
        assert_eq!(step_double_tap(2000, 1), 2000);
        assert_eq!(step_gap(16, 1), 18);
        assert_eq!(step_gap(0, -1), 0);
        assert_eq!(step_gap(MAX_GAP, 1), MAX_GAP);
    }

    #[test]
    fn taskbar_tints_accept_six_or_eight_digits() {
        assert_eq!(taskbar_tint("#00000000"), Ok("#00000000".into()));
        assert_eq!(taskbar_tint("112233"), Ok("#112233".into()));
        assert_eq!(taskbar_tint(" #AABBCCDD "), Ok("#aabbccdd".into()));
        for bad in ["", "#fff", "#12345", "#1234567", "#gg0000", "blue"] {
            assert!(taskbar_tint(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_remap_preset_is_atomic_and_round_trips_alongside_legacy_keys() {
        let text = "[input.remap]\nrctrl = \"f13\" # keep\n";
        for (preset, expected) in RemapPreset::ALL.into_iter().zip([
            [("capslock", "lctrl", None)].as_slice(),
            &[("capslock", "lctrl", Some("escape"))],
            &[("capslock", "escape", None)],
            &[("lalt", "lwin", None), ("lwin", "lalt", None)],
        ]) {
            let mut editor = loom_config::ConfigEditor::parse(text).unwrap();
            let mut preview: Config = text.parse().unwrap();
            let edit = preset.edit();
            preview.apply_edit(&edit);
            editor.apply(&edit).unwrap();
            let saved = editor.text();
            assert!(saved.contains("rctrl = \"f13\" # keep"));
            let parsed: Config = saved.parse().unwrap();
            assert!(preset.active(&parsed));
            for &(from, to, tap) in expected {
                let rule = parsed
                    .input
                    .remap
                    .iter()
                    .find(|rule| rule.from.name() == from)
                    .unwrap();
                assert_eq!(rule.to.name(), to);
                assert_eq!(rule.tap.map(RemapKey::name).as_deref(), tap);
                assert!(preview.input.remap.contains(rule));
                editor.apply(&ConfigEdit::ClearRemap(from.into())).unwrap();
            }
            assert_eq!(
                editor.text().parse::<Config>().unwrap().input.remap,
                text.parse::<Config>().unwrap().input.remap
            );
        }
    }

    #[test]
    fn supported_virtual_keys_round_trip_by_config_name_without_alias_collisions() {
        for (vk, name) in [
            (0x14, "capslock"),
            (0xa2, "lctrl"),
            (0x5b, "lwin"),
            (0xa4, "lalt"),
            (0x87, "f24"),
            (0xba, "semicolon"),
            (0x41, "a"),
        ] {
            assert_eq!(RemapKey::from_virtual_key(vk).unwrap().name(), name);
        }
        assert_eq!(RemapKey::from_virtual_key(0), None);
        for vk in 0..=u8::MAX {
            if let Some(key) = RemapKey::from_virtual_key(vk) {
                assert_eq!(key.name().parse::<RemapKey>().unwrap().virtual_key(), vk);
            }
        }
    }

    #[test]
    fn rules_read_as_match_and_effect() {
        let config: Config = r#"
            [[rules]]
            match_process = "brave.exe"
            workspace = "1"
            width = 0.5
            [[rules]]
            match_title = "Settings"
            ignore = true
            [[rules]]
            float = true
        "#
        .parse()
        .unwrap();
        let summaries: Vec<_> = config.rules.iter().map(rule_summary).collect();
        assert_eq!(
            summaries,
            [
                (
                    "process “brave.exe”".into(),
                    "workspace 1 · width 50%".into()
                ),
                ("title “Settings”".into(), "ignored".into()),
                ("every window".into(), "floating".into()),
            ]
        );
    }
}
