use loom_logi::{Action, ControlId, Plan, Settings, SystemAction};
use serde_json::{Value, json};

use super::Mode;

const LIST: &str = "list_logitech_devices";
const PLAN: &str = "plan_logitech_change";
const APPLY: &str = "apply_logitech_change";
const UNDO: &str = "undo_logitech_change";
const NO_PLAN: &str = "a current Logitech plan_token from this session is required";
const RESTART: &str = "Logi Options+ will restart while applying this change.";

pub(super) fn handles(name: &str) -> bool {
    matches!(name, LIST | PLAN | APPLY | UNDO)
}

pub(super) fn definitions() -> [Value; 4] {
    let string = json!({"type":"string"});
    let dry = json!({"type":"boolean","default":true});
    let tool = |name, description, properties, required| {
        json!({"name":name,"description":description,"inputSchema":{
            "type":"object","properties":properties,"required":required,"additionalProperties":false
        }})
    };
    [
        tool(
            LIST,
            "List known Logitech Options+ devices and their existing assignable controls.",
            json!({}),
            json!([]),
        ),
        tool(
            PLAN,
            "Preview one assignment. Use the exact IDs returned by list_logitech_devices. Supply a named action or a USB HID usage (e.g. 6 for C) and modifier usages (224 for left Ctrl).",
            json!({
                "device":string, "profile":string, "slot":string, "arm":string,
                "action":{"type":"string","enum":["copy","paste","cut","undo","redo","back","forward","middle_click","minimize","do_nothing","keystroke"]},
                "hid":{"type":"integer","minimum":0,"maximum":255},
                "modifiers":{"type":"array","items":{"type":"integer","minimum":224,"maximum":231},"maxItems":8}
            }),
            json!(["device", "profile", "slot", "action"]),
        ),
        tool(
            APPLY,
            "Apply a plan from this session after user approval. Restarts Logi Options+ and creates a recovery backup.",
            json!({"plan_token":string,"dry_run":dry}),
            json!(["plan_token"]),
        ),
        tool(
            UNDO,
            "Reverse the last Options+ assignment change in this session without touching other assignments. Restarts Logi Options+.",
            json!({"undo_token":string,"dry_run":dry}),
            json!(["undo_token"]),
        ),
    ]
}

#[derive(Default)]
pub(super) struct Session {
    plan: Option<(String, Plan)>,
    undo: Option<(String, Plan)>,
}

impl Session {
    pub(super) fn call(&mut self, name: &str, args: &Value, mode: Mode) -> Result<Value, String> {
        let args = args.as_object().ok_or("arguments must be an object")?;
        let text = |key| {
            args.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("missing or invalid argument: {key}"))
        };
        let allowed: &[&str] = match name {
            LIST => &[],
            PLAN => &[
                "device",
                "profile",
                "slot",
                "arm",
                "action",
                "hid",
                "modifiers",
            ],
            APPLY => &["plan_token", "dry_run"],
            UNDO => &["undo_token", "dry_run"],
            _ => return Err(format!("unknown tool: {name}")),
        };
        if let Some(key) = args.keys().find(|key| !allowed.contains(&key.as_str())) {
            return Err(format!("unknown argument: {key}"));
        }
        let dry_run = match args.get("dry_run") {
            None => true,
            Some(value) => value.as_bool().ok_or("invalid argument: dry_run")?,
        } || mode == Mode::PreviewOnly;
        match name {
            LIST => with_settings(|settings| {
                let devices = settings.devices().map_err(|error| error.to_string())?;
                Ok(json!({"devices": devices.into_iter().map(|device| json!({
                    "id":device.id, "name":device.name, "model_id":device.model_id,
                    "kind":format!("{:?}", device.kind),
                    "controls":device.controls.into_iter().map(|control| json!({
                        "profile":control.id.profile,"slot":control.id.slot,"arm":control.id.arm,
                        "kind":format!("{:?}", control.kind),"assignment":control.assignment
                    })).collect::<Vec<_>>()
                })).collect::<Vec<_>>() }))
            }),
            PLAN => {
                let device = text("device")?;
                let control = ControlId {
                    profile: text("profile")?.into(),
                    slot: text("slot")?.into(),
                    arm: args
                        .get("arm")
                        .map(|_| text("arm").map(str::to_owned))
                        .transpose()?,
                };
                let action = action(text("action")?, args.get("hid"), args.get("modifiers"))?;
                let plan = with_settings(|settings| {
                    settings
                        .plan_change(device, &control, action)
                        .map_err(|e| e.to_string())
                })?;
                let token = new_token("plan")?;
                let result = preview(plan.diff(), &token);
                self.plan = Some((token, plan));
                Ok(result)
            }
            APPLY => {
                let token = text("plan_token").map_err(|_| NO_PLAN)?;
                let (_, plan) = self
                    .plan
                    .as_ref()
                    .filter(|(expected, _)| expected == token)
                    .ok_or(NO_PLAN)?;
                if dry_run {
                    return Ok(preview(plan.diff(), token));
                }
                let undo = new_token("undo")?;
                let (_, plan) = self.plan.take().expect("validated plan");
                let result = commit(&plan, &undo)?;
                self.undo = Some((undo, plan.reverse()));
                Ok(result)
            }
            UNDO => {
                let token = text("undo_token")?;
                let (_, plan) = self
                    .undo
                    .as_ref()
                    .filter(|(expected, _)| expected == token)
                    .ok_or("a current Logitech undo_token from this session is required")?;
                if dry_run {
                    return Ok(preview(plan.diff(), token));
                }
                let undo = new_token("undo")?;
                let (_, plan) = self.undo.take().expect("validated undo");
                let result = commit(&plan, &undo)?;
                self.undo = Some((undo, plan.reverse()));
                self.plan = None;
                Ok(result)
            }
            _ => unreachable!(),
        }
    }
}

fn new_token(kind: &str) -> Result<String, String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|error| error.to_string())?;
    Ok(format!(
        "logitech-{kind}-{:032x}",
        u128::from_be_bytes(random)
    ))
}

fn preview(diff: &str, token: &str) -> Value {
    json!({"diff":diff,"plan_token":token,"dry_run":true,"applied":false,"notice":RESTART})
}

fn commit(plan: &Plan, token: &str) -> Result<Value, String> {
    with_settings(|settings| settings.apply(plan).map_err(|e| e.to_string()))?;
    Ok(
        json!({"diff":plan.diff(),"undo_token":token,"dry_run":false,"applied":true,"notice":"Settings saved and Logi Options+ restarted."}),
    )
}

fn action(name: &str, hid: Option<&Value>, modifiers: Option<&Value>) -> Result<Action, String> {
    if name == "keystroke" {
        let usage = |value: &Value| value.as_u64().and_then(|n| u8::try_from(n).ok());
        let hid = hid
            .and_then(usage)
            .ok_or("keystroke requires a valid hid usage")?;
        let modifiers = match modifiers {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .filter(|values| values.len() <= 8)
                .and_then(|values| values.iter().map(usage).collect())
                .ok_or("invalid modifiers")?,
        };
        return Ok(Action::Keystroke { hid, modifiers });
    }
    if hid.is_some() || modifiers.is_some() {
        return Err("hid and modifiers require the keystroke action".into());
    }
    Ok(Action::System(match name {
        "copy" => SystemAction::Copy,
        "paste" => SystemAction::Paste,
        "cut" => SystemAction::Cut,
        "undo" => SystemAction::Undo,
        "redo" => SystemAction::Redo,
        "back" => SystemAction::Back,
        "forward" => SystemAction::Forward,
        "middle_click" => SystemAction::MiddleClick,
        "minimize" => SystemAction::MinimizeWindow,
        "do_nothing" => return Ok(Action::DoNothing),
        _ => return Err("unsupported Logitech action".into()),
    }))
}

fn with_settings<T>(f: impl FnOnce(Settings<'_>) -> Result<T, String>) -> Result<T, String> {
    #[cfg(windows)]
    {
        let agent = loom_logi::WindowsAgent::detect()
            .map_err(|e| e.to_string())?
            .ok_or("Logi Options+ is not installed")?;
        f(agent.settings())
    }
    #[cfg(not(windows))]
    {
        drop(f);
        Err("Logi Options+ is only available on Windows".into())
    }
}
