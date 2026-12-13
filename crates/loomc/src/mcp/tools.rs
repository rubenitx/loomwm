use std::path::Path;

use loom_win32::protocol::{
    Command, LayoutKind,
    config::{
        BarModule, BarModules, Config, ConfigEdit, ConfigEditor, DEFAULT_TOML, MouseAction,
        MouseButton, Remap, RemapKey, bound_command, normalize_hex_rgb,
    },
};
use serde_json::{Value, json};

use super::{Mode, ReloadPhase, logitech, store};

const SECTIONS: &[&str] = &[
    "layout",
    "bar",
    "border",
    "dim",
    "animations",
    "input",
    "keybindings",
    "taskbar",
    "workspaces",
    "rules",
];

pub(super) fn definitions() -> Vec<Value> {
    let string = || json!({"type":"string"});
    let boolean = || json!({"type":"boolean"});
    let color = || json!({"type":"string", "pattern":"^#[0-9a-fA-F]{6}$"});
    let gap = || json!({"type":"integer", "minimum":0, "maximum":200});
    let modules = || {
        json!({"type":"array", "items":{"type":"string", "enum":
        BarModule::ALL.iter().map(|module| module.as_str()).collect::<Vec<_>>()}, "uniqueItems":true})
    };
    let mut list = Vec::new();
    let mut add = |name: &str,
                   description: &str,
                   mut properties: Value,
                   required: &[&str],
                   write| {
        if write {
            properties["dry_run"] = json!({"type":"boolean","default":true,
                "description":"Preview without saving (default). Set false only after the user approves the diff."});
        }
        list.push(json!({"name":name, "description":description, "inputSchema":{
            "type":"object", "properties":properties, "required":required, "additionalProperties":false
        }}));
    };
    add(
        "get_config",
        "Read one config section as TOML, e.g. {\"section\":\"layout\"}; omit section to read all supported sections. For effective shortcuts or remaps, use the corresponding list tool.",
        json!({"section":{"type":"string","enum": SECTIONS}}),
        &[],
        false,
    );
    add(
        "list_shortcuts",
        "Read configured keyboard chords and their loomwm commands, including default chords when no keybindings table is present. Use before changing a shortcut.",
        json!({}),
        &[],
        false,
    );
    add(
        "set_shortcut",
        "Bind a chord to a loomwm command, e.g. {\"hotkey\":\"ctrl+alt+j\",\"command\":\"focus left\"}. If occupied, preview with replace:true only after confirming the old action can be replaced. Shell commands are not allowed.",
        json!({"hotkey":string(),"command":string(),"replace":boolean()}),
        &["hotkey", "command"],
        true,
    );
    add(
        "remove_shortcut",
        "Unbind one keyboard chord entirely, e.g. {\"hotkey\":\"alt+left\"}. List shortcuts first to verify its current action.",
        json!({"hotkey":string()}),
        &["hotkey"],
        true,
    );
    add(
        "list_key_remaps",
        "Read physical-key remaps. A simple remap has 'to'; a dual-role remap has 'tap' and 'hold'.",
        json!({}),
        &[],
        false,
    );
    add(
        "set_key_remap",
        "Map a physical key to another key, e.g. {\"from\":\"capslock\",\"to\":\"ctrl\"}, or supply both tap and hold instead, e.g. {\"from\":\"capslock\",\"tap\":\"escape\",\"hold\":\"ctrl\"}. An equivalent mapping returns No changes.",
        json!({"from":string(),"to":string(),"tap":string(),"hold":string()}),
        &["from"],
        true,
    );
    add(
        "remove_key_remap",
        "Restore the normal behavior of a physical key, e.g. {\"from\":\"capslock\"}.",
        json!({"from":string()}),
        &["from"],
        true,
    );
    add(
        "set_appearance",
        "Set the bar accent, window border color or border visibility. Supply at least one field; colors are #RRGGBB, e.g. {\"accent\":\"#8090ff\",\"border_enabled\":true}. Equivalent color spellings are not rewritten.",
        json!({"accent":color(),"border_color":color(),"border_enabled":boolean()}),
        &[],
        true,
    );
    add(
        "set_layout",
        "Set layout defaults and window/outer gaps in pixels (0–200), e.g. {\"default\":\"dwindle\",\"gap\":8}. Supply at least one field; this is not a switch for the focused workspace.",
        json!({"default":{"type":"string","enum":["niri","dwindle"]},"gap":gap(),"outer_gap":gap()}),
        &[],
        true,
    );
    add(
        "set_bar_modules",
        "Replace the complete ordered bar module layout; use [] to leave a zone empty. Each module may appear once, e.g. {\"left\":[\"workspaces\"],\"center\":[],\"right\":[\"clock\"]}.",
        json!({"left":modules(),"center":modules(),"right":modules()}),
        &["left", "center", "right"],
        true,
    );
    add(
        "get_state",
        "Read the running daemon's window, workspace and monitor state via the normal loomc IPC query.",
        json!({}),
        &[],
        false,
    );
    add(
        "list_input_devices",
        "List Windows Raw Input keyboards, mice and touchpads with friendly names, representative interface paths as IDs, known vendor and VID/PID metadata, and internal-device markers. Collections of the same device are grouped when identifiable. Button remaps apply to all mice.",
        json!({}),
        &[],
        false,
    );
    add(
        "list_mouse_buttons",
        "Read the global mapping of each supported mouse input: x1, x2, middle, tilt-left and tilt-right. A null action means use normal Windows behavior.",
        json!({}),
        &[],
        false,
    );
    add(
        "set_mouse_button",
        "Assign a mouse button to one key/chord or loomwm command, e.g. {\"button\":\"x1\",\"key\":\"ctrl+tab\"} or {\"button\":\"tilt-left\",\"command\":\"focus left\"}. An equivalent mapping returns No changes. Use {\"button\":\"x1\",\"clear\":true} to restore normal behavior.",
        json!({"button":{"type":"string","enum":MouseButton::ALL.map(MouseButton::name)},"key":string(),"command":string(),"clear":boolean()}),
        &["button"],
        true,
    );
    add(
        "undo_last_change",
        "Preview or restore the config before the most recent MCP write. Use its undo_token; refuses to overwrite intervening edits. The undo is itself backed up.",
        json!({"undo_token":string()}),
        &["undo_token"],
        true,
    );
    list.extend(logitech::definitions());
    list
}

fn validate(name: &str, arguments: &Value) -> Result<(), String> {
    let definition = definitions()
        .into_iter()
        .find(|def| def["name"] == name)
        .ok_or_else(|| format!("unknown tool: {name}"))?;
    let schema = &definition["inputSchema"];
    let provided = arguments.as_object().ok_or("arguments must be an object")?;
    for key in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !provided.contains_key(key) {
            return Err(format!("missing argument: {key}"));
        }
    }
    for (key, value) in provided {
        let property = schema["properties"]
            .get(key)
            .ok_or_else(|| format!("unknown argument: {key}"))?;
        let valid = match property["type"].as_str() {
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value
                .as_i64()
                .is_some_and(|number| (0..=200).contains(&number)),
            Some("array") => value
                .as_array()
                .is_some_and(|values| values.iter().all(Value::is_string)),
            _ => false,
        };
        if !valid {
            return Err(format!("invalid argument: {key}"));
        }
    }
    Ok(())
}

pub(super) fn call(
    name: &str,
    args: &Value,
    path: Option<&Path>,
    mode: Mode,
    logitech: &mut logitech::Session,
    state: &mut impl FnMut() -> Result<Value, String>,
    reload: &mut impl FnMut(&Path, ReloadPhase) -> Result<(), String>,
) -> Result<Value, String> {
    if logitech::handles(name) {
        return logitech.call(name, args, mode);
    }
    let mut args = args.clone();
    let expected_token = if mode == Mode::Approval {
        args.as_object_mut()
            .and_then(|object| object.remove("plan_token"))
    } else {
        None
    };
    let args = &args;
    validate(name, args)?;
    match name {
        "get_state" => return state(),
        "list_input_devices" => return devices(),
        _ => {}
    }
    let path = path.ok_or("loomwm config path is unavailable (APPDATA is not set)")?;
    let dry_run = mode == Mode::PreviewOnly || args["dry_run"].as_bool().unwrap_or(true);
    let expected_token = if mode == Mode::Approval && !dry_run {
        Some(
            expected_token
                .as_ref()
                .and_then(Value::as_str)
                .ok_or("an approved plan_token is required")?,
        )
    } else {
        None
    };
    let policy = store::Policy {
        dry_run,
        include_token: mode != Mode::External,
        expected_token,
    };
    if name == "undo_last_change" {
        return store::undo(path, text(args, "undo_token")?, policy, reload);
    }
    let before = store::read(path)?;
    if name == "get_config" {
        return sections(&before, args["section"].as_str());
    }
    let config = before
        .parse::<Config>()
        .map_err(|error| error.to_string())?;
    let edit = match name {
        "list_shortcuts" => {
            return Ok(json!({"shortcuts": config.keybindings.iter().map(|binding|
            json!({"hotkey":binding.hotkey.to_string(),"command":binding.command.to_string()})).collect::<Vec<_>>(),
            "double_taps": config.double_taps.iter().map(|binding|
            json!({"hotkey":binding.name,"command":binding.command.to_string()})).collect::<Vec<_>>() }));
        }
        "list_key_remaps" => {
            return Ok(json!({"remaps": config.input.remap.iter().map(|rule| {
            if let Some(tap) = rule.tap {
                json!({"from":rule.from.name(),"tap":tap.name(),"hold":rule.to.name()})
            } else {
                json!({"from":rule.from.name(),"to":rule.to.name()})
            }
        }).collect::<Vec<_>>() }));
        }
        "list_mouse_buttons" => {
            return Ok(json!({"buttons": MouseButton::ALL.map(|button| {
                let action = config.input.mouse_buttons.get(&button).map(|action| {
                    let (field, value) = action.field();
                    json!({(field):value})
                });
                json!({"button":button.name(),"action":action})
            })}));
        }
        "set_shortcut" => {
            let hotkey = parse(args, "hotkey")?;
            let command = command(text(args, "command")?)?;
            match bound_command(&config.keybindings, hotkey) {
                Some(owner) if *owner == command => ConfigEdit::Batch(vec![]),
                Some(owner) if args["replace"] != true => {
                    return Err(format!(
                        "{hotkey} is already bound to {owner}; confirm with replace: true"
                    ));
                }
                _ => ConfigEdit::SetKeybinding { hotkey, command },
            }
        }
        "remove_shortcut" => {
            let hotkey = parse(args, "hotkey")?;
            if bound_command(&config.keybindings, hotkey).is_some() {
                ConfigEdit::UnsetKeybinding(hotkey)
            } else {
                ConfigEdit::Batch(vec![])
            }
        }
        "set_key_remap" => {
            let from: RemapKey = parse(args, "from")?;
            let (to, tap) = match (
                args["to"].as_str(),
                args["tap"].as_str(),
                args["hold"].as_str(),
            ) {
                (Some(_), None, None) => (parse(args, "to")?, None),
                (None, Some(_), Some(_)) => (parse(args, "hold")?, Some(parse(args, "tap")?)),
                _ => return Err("provide either to, or both tap and hold".into()),
            };
            if config.input.remap.contains(&Remap { from, to, tap }) {
                ConfigEdit::Batch(vec![])
            } else if let Some(tap) = tap {
                ConfigEdit::SetTapHold {
                    from,
                    tap,
                    hold: to,
                }
            } else {
                ConfigEdit::SetRemap {
                    from: from.name(),
                    to: to.name(),
                }
            }
        }
        "remove_key_remap" => {
            let from: RemapKey = parse(args, "from")?;
            if config.input.remap.iter().any(|rule| rule.from == from) {
                ConfigEdit::ClearRemap(from.name())
            } else {
                ConfigEdit::Batch(vec![])
            }
        }
        "set_appearance" => {
            let accent = args["accent"].as_str();
            let border = args["border_color"].as_str();
            let enabled = args["border_enabled"].as_bool();
            if accent.is_none() && border.is_none() && enabled.is_none() {
                return Err("provide at least one setting".into());
            }
            ConfigEdit::Batch(
                [
                    accent
                        .filter(|color| !same_color(color, &config.bar.accent))
                        .map(|color| ConfigEdit::Accent(color.into())),
                    border
                        .filter(|color| !same_color(color, &config.border.color))
                        .map(|color| ConfigEdit::BorderColor(color.into())),
                    enabled.map(ConfigEdit::BorderEnabled),
                ]
                .into_iter()
                .flatten()
                .collect(),
            )
        }
        "set_layout" => {
            let kind = match args["default"].as_str() {
                Some("niri") => Some(LayoutKind::Niri),
                Some("dwindle") => Some(LayoutKind::Dwindle),
                Some(_) => return Err("default must be niri or dwindle".into()),
                None => None,
            };
            batch([
                kind.map(ConfigEdit::LayoutDefault),
                args["gap"]
                    .as_i64()
                    .map(|gap| ConfigEdit::LayoutGap(gap as i32)),
                args["outer_gap"]
                    .as_i64()
                    .map(|gap| ConfigEdit::LayoutOuterGap(gap as i32)),
            ])?
        }
        "set_bar_modules" => {
            let zone = |key| {
                serde_json::from_value::<Vec<BarModule>>(args[key].clone())
                    .map_err(|error| format!("invalid bar zone {key}: {error}"))
            };
            ConfigEdit::BarModuleLayout(BarModules([
                zone("left")?,
                zone("center")?,
                zone("right")?,
            ]))
        }
        "set_mouse_button" => {
            let button = parse(args, "button")?;
            let clear = args["clear"] == true;
            let action = match (args["key"].as_str(), args["command"].as_str(), clear) {
                (Some(key), None, false) => {
                    Some(MouseAction::parse_key(key).map_err(|e| e.to_string())?)
                }
                (None, Some(value), false) => Some(MouseAction::Command(command(value)?)),
                (None, None, true) if config.input.mouse_buttons.contains_key(&button) => None,
                (None, None, true) => {
                    return Ok(json!({"dry_run":dry_run,"applied":false,"diff":"No changes."}));
                }
                _ => return Err("provide exactly one of key, command, or clear: true".into()),
            };
            if action
                .as_ref()
                .is_some_and(|action| config.input.mouse_buttons.get(&button) == Some(action))
            {
                ConfigEdit::Batch(vec![])
            } else {
                ConfigEdit::SetMouseButton(button, action)
            }
        }
        _ => return Err(format!("unknown tool: {name}")),
    };
    store::edit(path, &before, &edit, policy, reload)
}

fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("expected string argument {name}"))
}

fn parse<T: std::str::FromStr>(args: &Value, name: &str) -> Result<T, String>
where
    T::Err: std::fmt::Display,
{
    text(args, name)?
        .parse::<T>()
        .map_err(|error| error.to_string())
}

fn command(text: &str) -> Result<Command, String> {
    match text.parse::<Command>() {
        Ok(Command::Exec(_)) => Err("exec is not available through MCP".into()),
        Ok(command) => Ok(command),
        Err(error) => Err(error.to_string()),
    }
}

fn same_color(requested: &str, current: &str) -> bool {
    normalize_hex_rgb(requested).is_some_and(|color| Some(color) == normalize_hex_rgb(current))
}

fn batch<const N: usize>(edits: [Option<ConfigEdit>; N]) -> Result<ConfigEdit, String> {
    let edits: Vec<_> = edits.into_iter().flatten().collect();
    if edits.is_empty() {
        return Err("provide at least one setting".into());
    }
    Ok(ConfigEdit::Batch(edits))
}

fn sections(text: &str, requested: Option<&str>) -> Result<Value, String> {
    if let Some(name) = requested
        && !SECTIONS.contains(&name)
    {
        return Err(format!("unknown config section: {name}"));
    }
    let editor = ConfigEditor::parse(text).map_err(|error| error.to_string())?;
    let defaults = ConfigEditor::parse(DEFAULT_TOML).map_err(|error| error.to_string())?;
    let mut sections = serde_json::Map::new();
    for &section in SECTIONS
        .iter()
        .filter(|&&section| requested.is_none_or(|name| name == section))
    {
        let explicit = editor.section(section);
        let stored = explicit.is_some();
        sections.insert(
            section.into(),
            json!({"explicit":stored,"toml":explicit.or_else(|| defaults.section(section))}),
        );
    }
    Ok(json!({"sections":sections}))
}

#[cfg(windows)]
fn devices() -> Result<Value, String> {
    let devices = loom_win32::raw_input::list().map_err(|error| error.to_string())?;
    Ok(json!({"devices": devices}))
}

#[cfg(not(windows))]
fn devices() -> Result<Value, String> {
    Err("Raw Input devices are only available on Windows".into())
}
