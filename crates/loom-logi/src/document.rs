use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde_json::{Value, json};

use crate::{
    Action, Control, ControlId, ControlKind, Device, DeviceKind, Error, SCHEMA_VERSION,
    SystemAction,
};

pub(crate) fn schema(document: &Value) -> Result<u64, Error> {
    match document["schema_version"].as_u64() {
        Some(SCHEMA_VERSION) => Ok(SCHEMA_VERSION),
        Some(other) => Err(Error::SchemaVersion(other.to_string())),
        None => Err(Error::SchemaVersion("missing or unrecognized".into())),
    }
}

fn string<'a>(value: &'a Value, key: &'static str) -> Result<&'a str, Error> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .ok_or(Error::Format(key))
}

fn array<'a>(value: &'a Value, key: &'static str) -> Result<&'a [Value], Error> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::Format(key))
}

fn profiles(document: &Value) -> Result<Vec<(&str, &[Value])>, Error> {
    let mut keys = BTreeSet::new();
    array(document, "profile_keys")?
        .iter()
        .map(|value| {
            let key = value
                .as_str()
                .filter(|key| key.starts_with("profile-") && !key.chars().any(char::is_control))
                .ok_or(Error::Format("profile key"))?;
            if !keys.insert(key) {
                return Err(Error::Format("duplicate profile key"));
            }
            let assignments = array(&document[key], "assignments")?;
            let mut slots = BTreeSet::new();
            for assignment in assignments {
                if !slots.insert(string(assignment, "slotId")?) {
                    return Err(Error::Format("duplicate slot"));
                }
                if string(assignment, "cardId")? != string(&assignment["card"], "id")? {
                    return Err(Error::Format("cardId does not match card.id"));
                }
            }
            Ok((key, assignments))
        })
        .collect()
}

pub(crate) fn inventory(document: &Value) -> Result<Vec<Device>, Error> {
    let profiles = profiles(document)?;
    let entries = array(&document["ever_connected_devices"], "devices")?;
    let mut seen = BTreeSet::new();
    let mut devices = Vec::new();
    for entry in entries {
        let id = string(entry, "slotPrefix")?;
        // The sample contains historical VID/PID discovery aliases for the same devices.
        if id.starts_with("046d_") {
            continue;
        }
        let kind = match entry["deviceType"].as_str() {
            Some("MOUSE") => DeviceKind::Mouse,
            Some("KEYBOARD") => DeviceKind::Keyboard,
            Some("CONTEXTUAL_KEYS") => DeviceKind::Keypad,
            _ => continue,
        };
        if !seen.insert(id) {
            return Err(Error::Format("duplicate device prefix"));
        }
        let model_id = string(entry, "deviceModel")?;
        let name = match model_id {
            "2b034_ext3" | "2b034" => "MX Master 3S",
            "8c354_ext2" | "8c354" => "MX Creative Console Keypad",
            _ => model_id,
        };
        let prefix = format!("{id}_");
        let mut controls = Vec::new();
        for (profile, assignments) in &profiles {
            for assignment in *assignments {
                let slot = string(assignment, "slotId")?;
                if !slot.starts_with(&prefix) {
                    continue;
                }
                let card = &assignment["card"];
                let mut add = |arm: Option<&str>, kind, card: &Value| {
                    controls.push(Control {
                        id: ControlId {
                            profile: (*profile).into(),
                            slot: slot.into(),
                            arm: arm.map(str::to_owned),
                        },
                        kind,
                        assignment: label(card),
                    });
                };
                if let Some((kind, branch)) = adapter(slot, card) {
                    for arm in ["click", "up", "down", "left", "right"] {
                        if let Some(leaf) = branch["nestedCards"].get(arm)
                            && leaf["attribute"] == "MACRO_PLAYBACK"
                        {
                            add(Some(arm), kind, leaf);
                        }
                    }
                } else if card["attribute"] == "MACRO_PLAYBACK"
                    && assignment["tags"]
                        .as_array()
                        .is_some_and(|tags| tags.iter().any(|tag| tag == "UI_PAGE_BUTTONS"))
                {
                    add(
                        None,
                        if kind == DeviceKind::Mouse {
                            ControlKind::Button
                        } else {
                            ControlKind::Key
                        },
                        card,
                    );
                }
            }
        }
        devices.push(Device {
            id: id.into(),
            name: name.into(),
            model_id: model_id.into(),
            kind,
            controls,
        });
    }
    Ok(devices)
}

fn adapter<'a>(slot: &str, card: &'a Value) -> Option<(ControlKind, &'a Value)> {
    match card["attribute"].as_str()? {
        "ONE_OF" if card["selectedNestedCard"] == "custom_gesture" => {
            let branch = &card["nestedCards"]["custom_gesture"];
            (branch["attribute"] == "ADAPTER_4WAYS").then_some((ControlKind::Gesture, branch))
        }
        "ADAPTER_2WAYS" if slot.ends_with("_thumb_wheel_adapter") => {
            Some((ControlKind::ThumbWheel, card))
        }
        _ => None,
    }
}

pub(crate) fn assignment<'a>(
    document: &'a Value,
    id: &ControlId,
) -> Result<(usize, &'a Value), Error> {
    profiles(document)?
        .into_iter()
        .find(|(key, _)| *key == id.profile)
        .and_then(|(_, assignments)| {
            assignments
                .iter()
                .enumerate()
                .find(|(_, value)| value["slotId"] == id.slot)
        })
        .ok_or(Error::UnknownControl)
}

pub(crate) fn replacement(
    document: &Value,
    id: &ControlId,
    original: &Value,
    action: Action,
) -> Result<(Value, String), Error> {
    let source = if let Some(arm) = &id.arm {
        let (_, branch) = adapter(&id.slot, &original["card"]).ok_or(Error::UnknownControl)?;
        &branch["nestedCards"][arm]
    } else {
        &original["card"]
    };
    let card = action_card(document, action, id.arm.is_some())?;
    let mut updated = original.clone();
    if let Some(arm) = &id.arm {
        let root = &mut updated["card"];
        let branch = if root["attribute"] == "ONE_OF" {
            &mut root["nestedCards"]["custom_gesture"]
        } else {
            root
        };
        branch["nestedCards"][arm] = card.clone();
    } else {
        updated["cardId"] = card["id"].clone();
        updated["card"] = card.clone();
    }
    if source == &card {
        return Err(Error::Unchanged);
    }
    Ok((updated, label(&card)))
}

static PRESETS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("presets.json")).expect("built-in Logi presets")
});

fn action_card(document: &Value, action: Action, nested: bool) -> Result<Value, Error> {
    match action {
        Action::System(action) => {
            let id = match action {
                SystemAction::MiddleClick => "middle_button",
                SystemAction::Back => "win_back",
                SystemAction::Forward => "win_forward",
                SystemAction::Copy => "win_copy",
                SystemAction::Paste => "win_paste",
                SystemAction::Cut => "win_cut",
                SystemAction::Undo => "win_undo",
                SystemAction::Redo => "win_redo",
                SystemAction::MinimizeWindow => "minimize_window",
            };
            Ok(PRESETS[id].clone())
        }
        Action::DoNothing => {
            for (_, assignments) in profiles(document)? {
                if let Some(card) = assignments
                    .iter()
                    .find_map(|assignment| find_noop(&assignment["card"], nested))
                {
                    return Ok(card.clone());
                }
            }
            Err(Error::NoActionTemplate)
        }
        Action::Keystroke { hid, modifiers } => {
            let (display, vk) = key(hid).ok_or(Error::InvalidKeystroke)?;
            let mut used = BTreeSet::new();
            if !modifiers
                .iter()
                .all(|m| (224..=231).contains(m) && used.insert(*m))
            {
                return Err(Error::InvalidKeystroke);
            }
            Ok(json!({
                "attribute":"MACRO_PLAYBACK", "continuous":false,
                "id": if nested {"inner_card_keyboard_shortcut"} else {"card_global_presets_keyboard_shortcut"},
                "macro":{"actionName":"keyboard_none", "icon":"", "keystroke":{"code":hid,"displayCharacter":display,"modifiers":modifiers,"virtualKeyId":vk},"onboardable":false,"type":"KEYSTROKE"},
                "name":"ASSIGNMENT_NAME_KEYBOARD_SHORTCUT", "nestedCards":{}, "readOnly":false,
                "tags":["PRESET_TAG_KEY_OR_BUTTON"], "taskId":65536
            }))
        }
    }
}

fn find_noop(card: &Value, nested: bool) -> Option<&Value> {
    // Never reinterpret a missing assignment or an arbitrary macro as a no-op.
    if card["name"] == "ASSIGNMENT_NAME_DO_NOTHING"
        && card["attribute"] == "MACRO_PLAYBACK"
        && card["macro"].is_null()
    {
        return Some(card);
    }
    if nested {
        card["nestedCards"]
            .as_object()?
            .values()
            .find_map(|child| find_noop(child, true))
    } else {
        None
    }
}

fn key(code: u8) -> Option<(String, String)> {
    let (display, vk) = match code {
        4..=29 => {
            let letter = char::from(b'A' + code - 4);
            return Some((letter.to_string(), format!("VK_{letter}")));
        }
        30..=39 => {
            let digit = (code - 29) % 10;
            return Some((digit.to_string(), format!("VK_{digit}")));
        }
        58..=69 => {
            let name = format!("F{}", code - 57);
            return Some((name.clone(), format!("VK_{name}")));
        }
        40 => ("Enter", "VK_RETURN"),
        41 => ("Escape", "VK_ESCAPE"),
        42 => ("Backspace", "VK_BACK"),
        43 => ("Tab", "VK_TAB"),
        44 => ("Space", "VK_SPACE"),
        76 => ("Delete", "VK_DELETE"),
        79 => ("Right", "VK_RIGHT"),
        80 => ("Left", "VK_LEFT"),
        81 => ("Down", "VK_DOWN"),
        82 => ("Up", "VK_UP"),
        _ => return None,
    };
    Some((display.into(), vk.into()))
}

fn label(card: &Value) -> String {
    match card["name"].as_str() {
        Some("ASSIGNMENT_NAME_BACK") => "Back".into(),
        Some("ASSIGNMENT_NAME_FORWARD") => "Forward".into(),
        Some("ASSIGNMENT_NAME_MIDDLE_BUTTON") => "Middle click".into(),
        Some("ASSIGNMENT_NAME_DO_NOTHING") => "Do nothing".into(),
        Some("ASSIGNMENT_NAME_MINIMIZE_WINDOW") => "Minimize window".into(),
        Some("ASSIGNMENT_NAME_COPY") => "Copy".into(),
        Some("ASSIGNMENT_NAME_PASTE") => "Paste".into(),
        Some("ASSIGNMENT_NAME_CUT") => "Cut".into(),
        Some("ASSIGNMENT_NAME_UNDO") => "Undo".into(),
        Some("ASSIGNMENT_NAME_REDO") => "Redo".into(),
        Some("ASSIGNMENT_NAME_KEYBOARD_SHORTCUT") => {
            let chord = &card["macro"]["keystroke"];
            let modifier_labels = [
                "Left Ctrl",
                "Left Shift",
                "Left Alt",
                "Left Win",
                "Right Ctrl",
                "Right Shift",
                "Right Alt",
                "Right Win",
            ];
            let mut parts = Vec::new();
            if let Some(modifiers) = chord["modifiers"].as_array() {
                for modifier in modifiers {
                    let Some(name) = modifier
                        .as_u64()
                        .and_then(|n| n.checked_sub(224))
                        .and_then(|n| modifier_labels.get(n as usize))
                    else {
                        return "Keyboard shortcut".into();
                    };
                    parts.push((*name).to_owned());
                }
            }
            if let Some(code) = chord["code"].as_u64() {
                parts.push(
                    u8::try_from(code)
                        .ok()
                        .and_then(key)
                        .map(|(name, _)| name)
                        .unwrap_or_else(|| format!("HID {code}")),
                );
            }
            if parts.is_empty() {
                "Keyboard shortcut".into()
            } else {
                parts.join(" + ")
            }
        }
        _ => string(card, "name")
            .unwrap_or("Unknown assignment")
            .trim_start_matches("ASSIGNMENT_NAME_")
            .replace('_', " "),
    }
}
