//! Settings window rules: sections, the shortcut list, rebinding and stepper limits.

mod draft;

#[cfg(windows)]
pub(crate) use draft::Draft;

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
    Taskbar,
    Insights,
    Rules,
    WhatsNew,
    About,
}

impl Section {
    pub const ALL: [Self; 11] = [
        Self::General,
        Self::Appearance,
        Self::Shortcuts,
        Self::Layout,
        Self::Bar,
        Self::Input,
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
    pub hotkey: Hotkey,
    pub command: Command,
    pub title: String,
    pub group: &'static str,
    pub caps: Vec<String>,
}

const GROUPS: [&str; 4] = ["Windows", "Workspaces", "Layout", "Tools"];

pub(crate) fn shortcut_rows(bindings: &[Binding]) -> Vec<ShortcutRow> {
    let mut rows: Vec<_> = bindings
        .iter()
        .map(|binding| ShortcutRow {
            hotkey: binding.hotkey,
            command: binding.command.clone(),
            title: command_title(&binding.command),
            group: command_group(&binding.command),
            caps: caps(binding.hotkey),
        })
        .collect();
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
                row.hotkey,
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

/// What to tell the user when `hotkey` already runs `other`.
pub(crate) fn conflict_message(hotkey: Hotkey, other: &Command) -> String {
    format!(
        "{} is already used by {}. Press other keys, or Esc to cancel.",
        caps(hotkey).join("+"),
        command_title(other)
    )
}

/// Moves `command` from `old` to `new`, or explains the conflict. Rebinding to the same keys
/// changes nothing.
pub(crate) fn rebind(
    bindings: &[Binding],
    old: Hotkey,
    new: Hotkey,
    command: &Command,
) -> Result<Option<ConfigEdit>, String> {
    if new == old {
        return Ok(None);
    }
    if let Some(other) = bound_command(bindings, new) {
        return Err(conflict_message(new, other));
    }
    Ok(Some(ConfigEdit::Batch(vec![
        ConfigEdit::UnsetKeybinding(old),
        ConfigEdit::SetKeybinding {
            hotkey: new,
            command: command.clone(),
        },
    ])))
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

/// An `[input.remap]` edit from two text fields.
pub(crate) fn remap_edit(from: &str, to: &str) -> Result<ConfigEdit, &'static str> {
    let (from, to) = (from.trim(), to.trim());
    if from.is_empty() || to.is_empty() {
        return Err("Type both keys, for example capslock and ctrl.");
    }
    Ok(ConfigEdit::SetRemap {
        from: from.to_owned(),
        to: to.to_owned(),
    })
}

/// `(from, to)` names of every configured remap.
pub(crate) fn remap_rows(config: &Config) -> Vec<(String, String)> {
    config
        .input
        .remap
        .iter()
        .map(|remap| (remap.from.name(), remap.to.name()))
        .collect()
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
        shortcut_rows(&Config::default().keybindings)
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
    fn rebinding_moves_the_command_and_same_keys_are_a_no_op() {
        let bindings = Config::default().keybindings;
        let command: Command = "toggle-palette".parse().unwrap();
        assert_eq!(
            rebind(
                &bindings,
                hotkey("ctrl+alt+space"),
                hotkey("ctrl+alt+p"),
                &command
            ),
            Ok(Some(ConfigEdit::Batch(vec![
                ConfigEdit::UnsetKeybinding(hotkey("ctrl+alt+space")),
                ConfigEdit::SetKeybinding {
                    hotkey: hotkey("ctrl+alt+p"),
                    command: command.clone()
                },
            ])))
        );
        assert_eq!(
            rebind(
                &bindings,
                hotkey("ctrl+alt+space"),
                hotkey("ctrl+alt+space"),
                &command
            ),
            Ok(None)
        );
    }

    #[test]
    fn rebinding_onto_a_used_hotkey_names_the_command_that_owns_it() {
        let bindings = Config::default().keybindings;
        let command: Command = "toggle-palette".parse().unwrap();
        assert_eq!(
            rebind(&bindings, hotkey("ctrl+alt+space"), hotkey("alt+1"), &command),
            Err("Alt+1 is already used by Switch to workspace 1. Press other keys, or Esc to cancel."
                .into())
        );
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
    fn remap_fields_need_both_keys() {
        assert_eq!(
            remap_edit(" capslock ", "ctrl"),
            Ok(ConfigEdit::SetRemap {
                from: "capslock".into(),
                to: "ctrl".into()
            })
        );
        assert!(remap_edit("capslock", "  ").is_err());
        assert!(remap_edit("", "ctrl").is_err());
    }

    #[test]
    fn configured_remaps_are_listed_by_name() {
        let config: Config = "[input.remap]\n\"capslock\" = \"ctrl\"\n\"rctrl\" = \"f13\"\n"
            .parse()
            .unwrap();
        assert_eq!(
            remap_rows(&config),
            [
                ("capslock".to_owned(), "lctrl".to_owned()),
                ("rctrl".to_owned(), "f13".to_owned())
            ]
        );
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
