//! TOML configuration and platform-independent hotkeys for loomwm.

mod appearance;
mod editor;
mod hotkey;
mod input;
pub mod taskbar;

use std::{
    collections::{BTreeMap, HashSet},
    fmt, fs,
    path::{Path, PathBuf},
    str::FromStr,
};

use loom_core::{CenterMode, Command, LayoutKind, LayoutSettings, WorkspaceConfig};
use serde::Deserialize;

pub use appearance::{BarModule, BarModules, BarZone, ClockFormat, DateFormat, WorkspaceLabel};
pub use editor::{BarToggle, ConfigEdit, ConfigEditor, bound_command};
pub use hotkey::{Hotkey, Key, Modifiers, ParseHotkeyError};
pub use input::{
    DUAL_ROLE_HOLD_MS, DoubleTapBinding, DoubleTapModifier, InputConfig, MouseAction, MouseButton,
    Remap, RemapKey,
};
pub use taskbar::{TaskbarConfig, TaskbarStyle};

pub const DEFAULT_TOML: &str = include_str!("../default.toml");

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub layout: LayoutSettings,
    pub bar: BarConfig,
    pub animations: AnimationsConfig,
    pub border: BorderConfig,
    pub dim: DimConfig,
    pub scratchpads: ScratchpadConfig,
    pub quake: QuakeConfig,
    pub workspaces: Vec<WorkspaceConfig>,
    pub keybindings: Vec<Binding>,
    /// Bindings such as `"double-ctrl"`, which are fired by the input hooks, not `RegisterHotKey`.
    pub double_taps: Vec<DoubleTapBinding>,
    pub input: InputConfig,
    pub taskbar: TaskbarConfig,
    pub welcome: WelcomeConfig,
    pub insights: InsightsConfig,
    pub rules: Vec<Rule>,
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        fs::read_to_string(path)
            .map_err(|error| Error(error.to_string()))
            .and_then(|input| input.parse())
            .map_err(|error| Error(format!("{}: {error}", path.display())))
    }

    /// The standard per-user Windows configuration path, when APPDATA is set.
    pub fn default_path() -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .filter(|p| !p.is_empty())
            .map(|p| PathBuf::from(p).join("loomwm").join("config.toml"))
    }

    pub fn match_rules(&self, process_path: &str, class: &str, title: &str) -> RuleMatch<'_> {
        // Only the executable name counts, so folder names never match by accident.
        let process_path = process_path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(process_path)
            .to_lowercase();
        let class = class.to_lowercase();
        let title = title.to_lowercase();
        let mut matched = RuleMatch::default();
        for rule in &self.rules {
            if contains(&process_path, &rule.match_process)
                && contains(&class, &rule.match_class)
                && contains(&title, &rule.match_title)
            {
                matched.float = matched.float.or(rule.float);
                matched.ignore = matched.ignore.or(rule.ignore);
                matched.workspace = matched.workspace.or(rule.workspace.as_deref());
                matched.width = matched.width.or(rule.width);
            }
        }
        // Built-in launcher exclusions apply last, so a user rule can still override them.
        if matched.ignore.is_none()
            && default_rules()
                .iter()
                .any(|rule| contains(&process_path, &rule.match_process))
        {
            matched.ignore = Some(true);
        }
        matched
    }
}

fn contains(value: &str, pattern: &Option<String>) -> bool {
    pattern
        .as_ref()
        .is_none_or(|pattern| value.contains(&pattern.to_lowercase()))
}

impl Default for Config {
    fn default() -> Self {
        Self {
            layout: LayoutSettings::default(),
            bar: BarConfig::default(),
            animations: AnimationsConfig::default(),
            border: BorderConfig::default(),
            dim: DimConfig::default(),
            scratchpads: ScratchpadConfig::default(),
            quake: QuakeConfig::default(),
            workspaces: default_workspaces(),
            keybindings: default_bindings(),
            double_taps: Vec::new(),
            input: InputConfig::default(),
            taskbar: TaskbarConfig::default(),
            welcome: WelcomeConfig::default(),
            insights: InsightsConfig::default(),
            rules: Vec::new(),
        }
    }
}

impl FromStr for Config {
    type Err = Error;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut raw: RawConfig = toml::from_str(input).map_err(|error| Error(error.to_string()))?;
        let labels = raw
            .scratchpads
            .labels
            .into_iter()
            .map(|(key, label)| {
                let slot = key
                    .parse::<u8>()
                    .ok()
                    .filter(|slot| {
                        (1..=loom_core::SCRATCHPAD_SLOTS).contains(slot) && key == slot.to_string()
                    })
                    .ok_or_else(|| {
                        Error(format!(
                            "invalid scratchpad label slot: {key:?} (expected 1..=10)"
                        ))
                    })?;
                Ok((slot, label))
            })
            .collect::<Result<_, Error>>()?;
        if !(raw.quake.height > 0.0 && raw.quake.height <= 1.0) {
            return Err(Error(format!(
                "invalid quake.height: {} (expected 0 < height <= 1)",
                raw.quake.height
            )));
        }
        raw.bar.validate()?;
        let gap = raw.layout.gap.clamp(0, 200);
        if raw.layout.gap != gap {
            log::warn!(
                "layout.gap {} is outside 0..=200; clamping to {gap}",
                raw.layout.gap
            );
            raw.layout.gap = gap;
        }
        if let Some(gap) = raw.layout.outer_gap {
            appearance::range("layout.outer_gap", gap, 0, 200)?;
        }
        appearance::range("border.width", raw.border.width, 1, 8)?;
        if normalize_hex_rgb(&raw.border.color).is_none() {
            log::warn!(
                "invalid border.color {:?}; using the default",
                raw.border.color
            );
            raw.border.color = BorderConfig::default().color;
        }
        appearance::range("dim.strength", raw.dim.strength, 0.0, 1.0)?;
        appearance::range("animations.speed", raw.animations.speed, 0.5, 2.0)?;
        let input = InputConfig::from_raw(raw.input)?;
        raw.taskbar.rgba().map_err(Error)?;
        let (keybindings, double_taps) = match raw.keybindings {
            Some(bindings) => parse_bindings(bindings)?,
            None => (default_bindings(), Vec::new()),
        };
        Ok(Self {
            layout: raw.layout.into(),
            bar: raw.bar,
            animations: raw.animations,
            border: raw.border,
            dim: raw.dim,
            scratchpads: ScratchpadConfig { labels },
            quake: raw.quake,
            workspaces: raw
                .workspaces
                .map_or_else(default_workspaces, |workspaces| {
                    workspaces
                        .into_iter()
                        .map(|w| WorkspaceConfig {
                            name: w.name,
                            label: w.label,
                            monitor: w.monitor,
                            layout: w.layout,
                        })
                        .collect()
                }),
            keybindings,
            double_taps,
            input,
            taskbar: raw.taskbar,
            welcome: raw.welcome,
            insights: raw.insights,
            rules: raw.rules,
        })
    }
}

fn default_rules() -> &'static [Rule] {
    static DEFAULT_RULES: std::sync::OnceLock<Vec<Rule>> = std::sync::OnceLock::new();
    DEFAULT_RULES.get_or_init(|| {
        toml::from_str::<RawConfig>(DEFAULT_TOML)
            .expect("embedded default.toml is valid")
            .rules
    })
}

fn default_workspaces() -> Vec<WorkspaceConfig> {
    (1..=9)
        .map(|name| WorkspaceConfig {
            name: name.to_string(),
            label: None,
            monitor: None,
            layout: None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub name: String,
    pub hotkey: Hotkey,
    pub command: Command,
}

fn default_bindings() -> Vec<Binding> {
    let raw: RawConfig = toml::from_str(DEFAULT_TOML).expect("embedded default.toml is valid");
    parse_bindings(raw.keybindings.expect("embedded keybindings are present"))
        .expect("embedded keybindings are valid")
        .0
}

fn parse_bindings(
    bindings: BTreeMap<String, String>,
) -> Result<(Vec<Binding>, Vec<DoubleTapBinding>), Error> {
    let mut seen = HashSet::new();
    let mut seen_taps = HashSet::new();
    let mut hotkeys = Vec::new();
    let mut double_taps = Vec::new();
    for (name, input) in bindings {
        let command = |error: &dyn fmt::Display| Error(format!("binding {name:?}: {error}"));
        if let Some(modifier) = DoubleTapModifier::from_binding(&name) {
            let modifier = modifier.map_err(|error| command(&error))?;
            if !seen_taps.insert(modifier) {
                return Err(Error(format!("duplicate hotkey for binding {name:?}")));
            }
            let parsed = input.parse().map_err(|error| command(&error))?;
            double_taps.push(DoubleTapBinding {
                name,
                modifier,
                command: parsed,
            });
            continue;
        }
        let hotkey = name.parse().map_err(|error| command(&error))?;
        if !seen.insert(hotkey) {
            return Err(Error(format!("duplicate hotkey for binding {name:?}")));
        }
        let parsed = input.parse().map_err(|error| command(&error))?;
        hotkeys.push(Binding {
            name,
            hotkey,
            command: parsed,
        });
    }
    Ok((hotkeys, double_taps))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BarConfig {
    pub enabled: bool,
    pub height: i32,
    pub show_labels: bool,
    pub hide_empty_workspaces: bool,
    pub background_opacity: f32,
    pub accent: String,
    pub show_clock: bool,
    pub show_focused_title: bool,
    pub show_stats: bool,
    pub left: Option<Vec<BarModule>>,
    pub center: Option<Vec<BarModule>>,
    pub right: Option<Vec<BarModule>>,
    pub hidden_monitors: Vec<usize>,
    pub radius: i32,
    pub blur: bool,
    pub font_size: i32,
    pub icon_size: i32,
    pub workspace_label: WorkspaceLabel,
    pub show_app_icons: bool,
    pub max_icons: Option<usize>,
    pub clock_format: ClockFormat,
    pub clock_seconds: bool,
    pub date_format: DateFormat,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            height: 32,
            show_labels: true,
            hide_empty_workspaces: false,
            background_opacity: 0.91,
            accent: "#17fff9".into(),
            show_clock: true,
            show_focused_title: true,
            show_stats: true,
            left: None,
            center: None,
            right: None,
            hidden_monitors: Vec::new(),
            radius: 10,
            blur: false,
            font_size: 12,
            icon_size: 18,
            workspace_label: WorkspaceLabel::Both,
            show_app_icons: true,
            max_icons: None,
            clock_format: ClockFormat::Locale,
            clock_seconds: false,
            date_format: DateFormat::Short,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BorderConfig {
    pub enabled: bool,
    pub color: String,
    pub width: i32,
}

impl Default for BorderConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            color: "#17fff9".into(),
            width: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DimConfig {
    pub enabled: bool,
    pub strength: f32,
}

impl Default for DimConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 0.05,
        }
    }
}

/// First-run state: the welcome tour opens until `done` is true.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WelcomeConfig {
    pub done: bool,
}

/// Local activity statistics. They never leave the computer; `enabled = false` stops collecting.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InsightsConfig {
    pub enabled: bool,
}

impl Default for InsightsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Normalizes `#rrggbb`, `rrggbb`, `#rgb` or `rgb` to the lowercase `#rrggbb` the file uses.
pub fn normalize_hex_rgb(input: &str) -> Option<String> {
    let hex = input.trim().trim_start_matches('#');
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        3 => Some(format!(
            "#{}",
            hex.chars()
                .flat_map(|digit| [digit, digit])
                .collect::<String>()
                .to_ascii_lowercase()
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScratchpadConfig {
    pub labels: BTreeMap<u8, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuakeConfig {
    pub command: String,
    pub height: f32,
}

impl Default for QuakeConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            height: 0.45,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub match_process: Option<String>,
    pub match_class: Option<String>,
    pub match_title: Option<String>,
    pub float: Option<bool>,
    pub ignore: Option<bool>,
    pub workspace: Option<String>,
    pub width: Option<f32>,
}

#[derive(Debug, Default, PartialEq)]
pub struct RuleMatch<'a> {
    pub float: Option<bool>,
    pub ignore: Option<bool>,
    pub workspace: Option<&'a str>,
    pub width: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationsConfig {
    pub enabled: bool,
    pub duration_ms: u32,
    pub speed: f32,
}

impl Default for AnimationsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration_ms: 160,
            speed: 1.0,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawConfig {
    layout: Layout,
    bar: BarConfig,
    animations: AnimationsConfig,
    border: BorderConfig,
    dim: DimConfig,
    input: input::RawInput,
    taskbar: TaskbarConfig,
    welcome: WelcomeConfig,
    insights: InsightsConfig,
    scratchpads: RawScratchpads,
    quake: QuakeConfig,
    workspaces: Option<Vec<Workspace>>,
    keybindings: Option<BTreeMap<String, String>>,
    rules: Vec<Rule>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawScratchpads {
    labels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspace {
    name: String,
    label: Option<String>,
    monitor: Option<usize>,
    layout: Option<LayoutKind>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layout {
    default: LayoutKind,
    gap: i32,
    outer_gap: Option<i32>,
    default_width: f32,
    width_presets: Vec<f32>,
    single_window_fill: bool,
    center: Center,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Center {
    Never,
    Always,
    OnOverflow,
}

impl Default for Layout {
    fn default() -> Self {
        let LayoutSettings {
            gap,
            default_width,
            width_presets,
            single_window_fill,
            ..
        } = LayoutSettings::default();
        Self {
            default: LayoutKind::Niri,
            gap,
            outer_gap: None,
            default_width,
            width_presets,
            single_window_fill,
            center: Center::Never,
        }
    }
}

impl From<Layout> for LayoutSettings {
    fn from(layout: Layout) -> Self {
        Self {
            default_layout: layout.default,
            gap: layout.gap,
            outer_gap: layout.outer_gap,
            default_width: layout.default_width,
            width_presets: layout.width_presets,
            single_window_fill: layout.single_window_fill,
            center: match layout.center {
                Center::Never => CenterMode::Never,
                Center::Always => CenterMode::Always,
                Center::OnOverflow => CenterMode::OnOverflow,
            },
        }
    }
}

#[cfg(test)]
mod tests;
