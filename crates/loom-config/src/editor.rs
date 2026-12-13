//! Comment-preserving edits of `config.toml`, validated before anything is written.

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    str::FromStr,
};

use loom_core::{Command, LayoutKind};
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

use crate::{
    BarModules, BarZone, Binding, ClockFormat, Config, DateFormat, Error, Hotkey, MouseAction,
    MouseButton, RemapKey, TaskbarStyle, WorkspaceLabel, default_bindings, normalize_hex_rgb,
};

/// A boolean setting of the `[bar]` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarToggle {
    Enabled,
    ShowLabels,
    HideEmptyWorkspaces,
    ShowClock,
    ShowFocusedTitle,
    ShowStats,
}

impl BarToggle {
    const fn key(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::ShowLabels => "show_labels",
            Self::HideEmptyWorkspaces => "hide_empty_workspaces",
            Self::ShowClock => "show_clock",
            Self::ShowFocusedTitle => "show_focused_title",
            Self::ShowStats => "show_stats",
        }
    }
}

/// One typed change to the configuration file.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigEdit {
    /// `[bar] accent`, as `#rrggbb`.
    Accent(String),
    /// `[border] color`, as `#rrggbb`.
    BorderColor(String),
    BorderEnabled(bool),
    Bar(BarToggle, bool),
    LayoutDefault(LayoutKind),
    LayoutGap(i32),
    LayoutOuterGap(i32),
    BarModuleLayout(BarModules),
    BarHiddenMonitors(Vec<usize>),
    BarHeight(i32),
    BarRadius(i32),
    BarOpacity(f32),
    BarBlur(bool),
    BarFontSize(i32),
    BarIconSize(i32),
    WorkspaceLabelMode(WorkspaceLabel),
    BarIcons(bool),
    BarMaxIcons(Option<usize>),
    BarClockFormat(ClockFormat),
    BarClockSeconds(bool),
    BarDateFormat(DateFormat),
    BorderWidth(i32),
    DimStrength(f32),
    AnimationSpeed(f32),
    AnimationsEnabled(bool),
    DimEnabled(bool),
    DoubleTapMs(u32),
    InvertWheel(bool),
    InvertHorizontalWheel(bool),
    /// `[input.remap] from = to`; both are key names such as `capslock` or `ctrl`.
    SetRemap {
        from: String,
        to: String,
    },
    SetTapHold {
        from: RemapKey,
        tap: RemapKey,
        hold: RemapKey,
    },
    ClearRemap(String),
    SetMouseButton(MouseButton, Option<MouseAction>),
    TaskbarStyle(TaskbarStyle),
    /// `[taskbar] color`, as `#rrggbb` or `#rrggbbaa`.
    TaskbarColor(String),
    TaskbarHide(bool),
    /// Binds `hotkey` to `command`, replacing whatever the hotkey ran before.
    SetKeybinding {
        hotkey: Hotkey,
        command: Command,
    },
    UnsetKeybinding(Hotkey),
    WelcomeDone(bool),
    InsightsEnabled(bool),
    /// Applied in order; the file only changes if the final result is valid.
    Batch(Vec<ConfigEdit>),
}

/// The command already bound to `hotkey`, if any.
pub fn bound_command(bindings: &[Binding], hotkey: Hotkey) -> Option<&Command> {
    bindings
        .iter()
        .find(|binding| binding.hotkey == hotkey)
        .map(|binding| &binding.command)
}

impl Config {
    /// Applies `edit` to the parsed configuration, mirroring what [`ConfigEditor`] writes to
    /// the file, so a UI can preview a change before the daemon reloads.
    pub fn apply_edit(&mut self, edit: &ConfigEdit) {
        use ConfigEdit::*;
        match edit {
            Accent(color) => self.bar.accent = normalize_hex_rgb(color).unwrap_or_default(),
            BorderColor(color) => self.border.color = normalize_hex_rgb(color).unwrap_or_default(),
            BorderEnabled(on) => self.border.enabled = *on,
            Bar(toggle, on) => match toggle {
                BarToggle::Enabled => self.bar.enabled = *on,
                BarToggle::ShowLabels => self.bar.show_labels = *on,
                BarToggle::HideEmptyWorkspaces => self.bar.hide_empty_workspaces = *on,
                BarToggle::ShowClock => self.bar.show_clock = *on,
                BarToggle::ShowFocusedTitle => self.bar.show_focused_title = *on,
                BarToggle::ShowStats => self.bar.show_stats = *on,
            },
            LayoutDefault(kind) => self.layout.default_layout = *kind,
            LayoutGap(gap) => self.layout.gap = *gap,
            LayoutOuterGap(gap) => self.layout.outer_gap = Some(*gap),
            BarModuleLayout(BarModules([left, center, right])) => {
                self.bar.left = Some(left.clone());
                self.bar.center = Some(center.clone());
                self.bar.right = Some(right.clone());
            }
            BarHiddenMonitors(monitors) => self.bar.hidden_monitors.clone_from(monitors),
            BarHeight(value) => self.bar.height = *value,
            BarRadius(value) => self.bar.radius = *value,
            BarOpacity(value) => self.bar.background_opacity = *value,
            BarBlur(value) => self.bar.blur = *value,
            BarFontSize(value) => self.bar.font_size = *value,
            BarIconSize(value) => self.bar.icon_size = *value,
            WorkspaceLabelMode(value) => self.bar.workspace_label = *value,
            BarIcons(value) => self.bar.show_app_icons = *value,
            BarMaxIcons(value) => self.bar.max_icons = *value,
            BarClockFormat(value) => self.bar.clock_format = *value,
            BarClockSeconds(value) => self.bar.clock_seconds = *value,
            BarDateFormat(value) => self.bar.date_format = *value,
            BorderWidth(value) => self.border.width = *value,
            DimStrength(value) => self.dim.strength = *value,
            AnimationSpeed(value) => self.animations.speed = *value,
            AnimationsEnabled(on) => self.animations.enabled = *on,
            DimEnabled(on) => self.dim.enabled = *on,
            DoubleTapMs(ms) => self.input.double_tap_ms = *ms,
            InvertWheel(on) => self.input.invert_wheel = *on,
            InvertHorizontalWheel(on) => self.input.invert_horizontal_wheel = *on,
            SetRemap { from, to } => {
                if let (Ok(from), Ok(to)) = (from.parse::<RemapKey>(), to.parse::<RemapKey>()) {
                    self.input.remap.retain(|remap| remap.from != from);
                    self.input.remap.push(crate::Remap {
                        from,
                        to,
                        tap: None,
                    });
                }
            }
            SetTapHold { from, tap, hold } => {
                self.input.remap.retain(|remap| remap.from != *from);
                self.input.remap.push(crate::Remap {
                    from: *from,
                    to: *hold,
                    tap: Some(*tap),
                });
            }
            ClearRemap(from) => {
                if let Ok(from) = from.parse::<RemapKey>() {
                    self.input.remap.retain(|remap| remap.from != from);
                }
            }
            SetMouseButton(button, action) => match action {
                Some(action) if action.validate().is_ok() => {
                    self.input.mouse_buttons.insert(*button, action.clone());
                }
                None => {
                    self.input.mouse_buttons.remove(button);
                }
                Some(_) => {}
            },
            TaskbarStyle(style) => self.taskbar.style = *style,
            TaskbarColor(color) => self.taskbar.color = color.trim().to_owned(),
            TaskbarHide(on) => self.taskbar.hide = *on,
            SetKeybinding { hotkey, command } => {
                let name = self
                    .keybindings
                    .iter()
                    .find(|binding| binding.hotkey == *hotkey)
                    .map_or_else(|| hotkey.to_string(), |binding| binding.name.clone());
                self.keybindings.retain(|binding| binding.hotkey != *hotkey);
                self.keybindings.push(Binding {
                    name,
                    hotkey: *hotkey,
                    command: command.clone(),
                });
                self.keybindings.sort_by(|a, b| a.name.cmp(&b.name));
            }
            UnsetKeybinding(hotkey) => self.keybindings.retain(|binding| binding.hotkey != *hotkey),
            WelcomeDone(done) => self.welcome.done = *done,
            InsightsEnabled(on) => self.insights.enabled = *on,
            Batch(edits) => edits.iter().for_each(|edit| self.apply_edit(edit)),
        }
    }
}

/// An in-memory `config.toml` that keeps its comments and formatting across edits.
#[derive(Debug, Clone)]
pub struct ConfigEditor {
    doc: DocumentMut,
}

impl ConfigEditor {
    pub fn parse(text: &str) -> Result<Self, Error> {
        text.parse::<DocumentMut>()
            .map(|doc| Self { doc })
            .map_err(|error| Error(error.to_string()))
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|error| Error(format!("{}: {error}", path.display())))?;
        Self::parse(&text).map_err(|error| Error(format!("{}: {error}", path.display())))
    }

    /// Applies `edit`. A result that [`Config::from_str`] would reject is an error and leaves
    /// the document unchanged.
    pub fn apply(&mut self, edit: &ConfigEdit) -> Result<(), Error> {
        let mut doc = self.doc.clone();
        apply(&mut doc, edit)?;
        Config::from_str(&doc.to_string())?;
        self.doc = doc;
        Ok(())
    }

    /// Returns one top-level item as TOML, without reformatting the file.
    pub fn section(&self, name: &str) -> Option<String> {
        self.doc.get(name).map(ToString::to_string)
    }

    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    /// Writes the document next to `path` and renames it over the original, so a crash never
    /// leaves a half-written configuration.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();
        write_atomic(path, &self.text())
            .map_err(|error| Error(format!("{}: {error}", path.display())))
    }

    /// Opens `path`, applies every edit and saves; nothing is written unless all of them are valid.
    pub fn update_file(path: impl AsRef<Path>, edits: &[ConfigEdit]) -> Result<(), Error> {
        let path = path.as_ref();
        let mut editor = Self::open(path)?;
        edits.iter().try_for_each(|edit| editor.apply(edit))?;
        editor.save(path)
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    // Write the file a symlink points at, so dotfile-managed links survive the rename.
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = resolved.as_path();
    let permissions = fs::metadata(path).map(|meta| meta.permissions()).ok();
    let name = path.file_name().map_or_else(
        || "config.toml".into(),
        |name| name.to_string_lossy().into_owned(),
    );
    let temporary: PathBuf = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temporary)?;
    let result = (|| {
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        written?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temporary, permissions)?;
        }
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn color(input: &str) -> Result<String, Error> {
    normalize_hex_rgb(input)
        .ok_or_else(|| Error(format!("invalid color {input:?}: expected #RRGGBB")))
}

fn apply(doc: &mut DocumentMut, edit: &ConfigEdit) -> Result<(), Error> {
    use ConfigEdit::*;
    if let Batch(edits) = edit {
        return edits.iter().try_for_each(|edit| apply(doc, edit));
    }
    let root = doc.as_table_mut();
    match edit {
        Accent(value) => set(table(root, "bar")?, "accent", color(value)?.into()),
        BorderColor(value) => set(table(root, "border")?, "color", color(value)?.into()),
        BorderEnabled(on) => set(table(root, "border")?, "enabled", (*on).into()),
        Bar(toggle, on) => set(table(root, "bar")?, toggle.key(), (*on).into()),
        LayoutDefault(kind) => set(
            table(root, "layout")?,
            "default",
            match kind {
                LayoutKind::Niri => "niri",
                LayoutKind::Dwindle => "dwindle",
            }
            .into(),
        ),
        LayoutGap(gap) => {
            if !(0..=200).contains(gap) {
                return Err(Error(format!(
                    "invalid layout.gap: {gap} (expected 0..=200)"
                )));
            }
            set(table(root, "layout")?, "gap", i64::from(*gap).into());
        }
        LayoutOuterGap(gap) => set(table(root, "layout")?, "outer_gap", i64::from(*gap).into()),
        BarModuleLayout(modules) => {
            let bar = table(root, "bar")?;
            for zone in BarZone::ALL {
                let array: toml_edit::Array = modules
                    .zone(zone)
                    .iter()
                    .map(|module| module.as_str())
                    .collect();
                set(bar, zone.key(), Value::Array(array));
            }
        }
        BarHiddenMonitors(monitors) => {
            let array: toml_edit::Array = monitors
                .iter()
                .map(|&index| {
                    i64::try_from(index)
                        .map_err(|_| Error(format!("invalid bar.hidden_monitors index: {index}")))
                })
                .collect::<Result<_, _>>()?;
            set(table(root, "bar")?, "hidden_monitors", Value::Array(array));
        }
        BarHeight(value) => set(table(root, "bar")?, "height", i64::from(*value).into()),
        BarRadius(value) => set(table(root, "bar")?, "radius", i64::from(*value).into()),
        BarOpacity(value) => set(
            table(root, "bar")?,
            "background_opacity",
            f64::from(*value).into(),
        ),
        BarBlur(value) => set(table(root, "bar")?, "blur", (*value).into()),
        BarFontSize(value) => set(table(root, "bar")?, "font_size", i64::from(*value).into()),
        BarIconSize(value) => set(table(root, "bar")?, "icon_size", i64::from(*value).into()),
        WorkspaceLabelMode(value) => set(
            table(root, "bar")?,
            "workspace_label",
            value.as_str().into(),
        ),
        BarIcons(value) => set(table(root, "bar")?, "show_app_icons", (*value).into()),
        BarMaxIcons(value) => {
            let bar = table(root, "bar")?;
            if let Some(value) = value {
                set(
                    bar,
                    "max_icons",
                    i64::try_from(*value)
                        .map_err(|_| Error(format!("invalid bar.max_icons: {value}")))?
                        .into(),
                );
            } else {
                bar.remove("max_icons");
            }
        }
        BarClockFormat(value) => set(table(root, "bar")?, "clock_format", value.as_str().into()),
        BarClockSeconds(value) => set(table(root, "bar")?, "clock_seconds", (*value).into()),
        BarDateFormat(value) => set(table(root, "bar")?, "date_format", value.as_str().into()),
        BorderWidth(value) => set(table(root, "border")?, "width", i64::from(*value).into()),
        DimStrength(value) => set(table(root, "dim")?, "strength", f64::from(*value).into()),
        AnimationSpeed(value) => set(
            table(root, "animations")?,
            "speed",
            f64::from(*value).into(),
        ),
        AnimationsEnabled(on) => set(table(root, "animations")?, "enabled", (*on).into()),
        DimEnabled(on) => set(table(root, "dim")?, "enabled", (*on).into()),
        DoubleTapMs(ms) => set(
            table(root, "input")?,
            "double_tap_ms",
            i64::from(*ms).into(),
        ),
        InvertWheel(on) => set(table(root, "input")?, "invert_wheel", (*on).into()),
        InvertHorizontalWheel(on) => {
            set(
                table(root, "input")?,
                "invert_horizontal_wheel",
                (*on).into(),
            );
        }
        SetRemap { from, to } => {
            set_remap(root, from, to.to_ascii_lowercase().into())?;
        }
        SetTapHold { from, tap, hold } => {
            let mut value = InlineTable::new();
            value.insert("tap", tap.name().into());
            value.insert("hold", hold.name().into());
            set_remap(root, &from.name(), Value::InlineTable(value))?;
        }
        ClearRemap(from) => {
            let remap = table(table(root, "input")?, "remap")?;
            if let Some(key) = find_key(remap, from, |name| name.parse::<RemapKey>().ok()) {
                remap.remove(&key);
            }
        }
        SetMouseButton(button, action) => {
            let buttons = table(table(root, "input")?, "mouse_buttons")?;
            if let Some(action) = action {
                action.validate()?;
                let (field, text) = action.field();
                let mut value = InlineTable::new();
                value.insert(field, text.into());
                set(buttons, button.name(), Value::InlineTable(value));
            } else {
                buttons.remove(button.name());
            }
        }
        TaskbarStyle(style) => set(table(root, "taskbar")?, "style", style.as_str().into()),
        TaskbarColor(value) => set(table(root, "taskbar")?, "color", value.trim().into()),
        TaskbarHide(on) => set(table(root, "taskbar")?, "hide", (*on).into()),
        SetKeybinding { hotkey, command } => {
            let bindings = keybindings(root)?;
            let key = find_key(bindings, &hotkey.to_string(), |name| {
                name.parse::<Hotkey>().ok()
            })
            .unwrap_or_else(|| hotkey.to_string());
            set(bindings, &key, command.to_string().into());
        }
        UnsetKeybinding(hotkey) => {
            let bindings = keybindings(root)?;
            while let Some(key) = find_key(bindings, &hotkey.to_string(), |name| {
                name.parse::<Hotkey>().ok()
            }) {
                bindings.remove(&key);
            }
        }
        WelcomeDone(done) => set(table(root, "welcome")?, "done", (*done).into()),
        InsightsEnabled(on) => set(table(root, "insights")?, "enabled", (*on).into()),
        Batch(_) => unreachable!("handled above"),
    }
    Ok(())
}

fn set_remap(root: &mut Table, from: &str, value: Value) -> Result<(), Error> {
    let remap = table(table(root, "input")?, "remap")?;
    let key = find_key(remap, from, |name| name.parse::<RemapKey>().ok());
    set(
        remap,
        &key.unwrap_or_else(|| from.to_ascii_lowercase()),
        value,
    );
    Ok(())
}

/// The sub-table `key`, created when missing.
fn table<'a>(parent: &'a mut Table, key: &str) -> Result<&'a mut Table, Error> {
    parent
        .entry(key)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| Error(format!("[{key}] must be a regular table to be edited")))
}

/// `[keybindings]`. When the file omits it the defaults apply, so they are written out first:
/// a single new entry must not silently discard every other shortcut.
fn keybindings(root: &mut Table) -> Result<&mut Table, Error> {
    if !root.contains_key("keybindings") {
        let mut defaults = Table::new();
        for binding in default_bindings() {
            defaults.insert(
                &binding.name,
                Item::Value(binding.command.to_string().into()),
            );
        }
        root.insert("keybindings", Item::Table(defaults));
    }
    table(root, "keybindings")
}

/// The spelling in `table` of the key that `wanted` also names, comparing parsed meanings.
fn find_key<T: PartialEq>(
    table: &Table,
    wanted: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<String> {
    let wanted = parse(wanted)?;
    table
        .iter()
        .map(|(key, _)| key)
        .find(|key| parse(key).is_some_and(|parsed| parsed == wanted))
        .map(str::to_owned)
}

/// Sets `key`, keeping the surrounding whitespace and trailing comment of an existing value.
fn set(table: &mut Table, key: &str, mut value: Value) {
    if let Some(Item::Value(old)) = table.get_mut(key) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        table.insert(key, Item::Value(value));
    }
}

#[cfg(test)]
mod tests;
