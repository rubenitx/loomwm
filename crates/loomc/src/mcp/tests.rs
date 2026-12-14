use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};

use super::{Mode, ReloadPhase, serve};

struct Fixture {
    dir: PathBuf,
    path: PathBuf,
    reloads: usize,
    mode: Mode,
    check_error: Option<&'static str>,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "loomc-mcp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "[bar]\naccent = '#abcdef' # keep me\n").unwrap();
        Self {
            dir,
            path,
            reloads: 0,
            mode: Mode::External,
            check_error: None,
        }
    }

    fn session(&mut self, requests: &str) -> Vec<Value> {
        let mut output = Vec::new();
        serve(
            Cursor::new(requests.as_bytes()),
            &mut output,
            Some(&self.path),
            self.mode,
            || Ok(json!({"state": {"focused_window": null}})),
            |path, phase| {
                assert_eq!(path, self.path);
                if phase == ReloadPhase::Reload {
                    self.reloads += 1;
                } else if let Some(error) = self.check_error {
                    return Err(error.into());
                }
                Ok(())
            },
        )
        .unwrap();
        assert!(output.is_empty() || output.ends_with(b"\n"));
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn call(&mut self, name: &str, arguments: Value) -> (bool, Value) {
        let out = self.session(&format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                "params": {"name": name, "arguments": arguments}
            })
        ));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 7);
        let result = &out[0]["result"];
        assert_eq!(result["content"][0]["type"], "text");
        let text = result["content"][0]["text"].as_str().unwrap();
        let error = result["isError"] == true;
        (
            error,
            if error {
                json!(text)
            } else {
                serde_json::from_str(text).unwrap()
            },
        )
    }

    fn disk(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.dir)
            .unwrap()
            .map(Result::unwrap)
            .filter(|entry| entry.file_name() != "config.toml.loomc.lock")
            .count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

#[test]
fn stdio_frames_dispatches_and_advertises_only_scoped_tools() {
    let mut f = Fixture::new();
    let responses = f.session(concat!(
        "{bad json}\n",
        r#"{"jsonrpc":"2.0","id":"init","method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#, "\r\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "\n",
        r#"{"jsonrpc":"2.0","id":null,"method":"unknown"}"#, "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#, "\n",
    ));
    assert_eq!(responses.len(), 4);
    assert_eq!(
        responses[0],
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
    );
    assert_eq!(responses[1]["id"], "init");
    assert_eq!(responses[1]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(responses[1]["result"]["capabilities"], json!({"tools":{}}));
    assert_eq!(
        responses[2],
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32601,"message":"Method not found"}})
    );
    assert_eq!(responses[3]["id"], 3);
    let tools = responses[3]["result"]["tools"].as_array().unwrap();
    let expected = [
        "apply_logitech_change",
        "get_config",
        "get_state",
        "list_input_devices",
        "list_key_remaps",
        "list_logitech_devices",
        "list_mouse_buttons",
        "list_shortcuts",
        "plan_logitech_change",
        "remove_key_remap",
        "remove_shortcut",
        "set_appearance",
        "set_bar_modules",
        "set_key_remap",
        "set_layout",
        "set_mouse_button",
        "set_shortcut",
        "undo_last_change",
        "undo_logitech_change",
    ];
    let mut names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, expected);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert!(!tool["description"].as_str().unwrap().is_empty());
        let name = tool["name"].as_str().unwrap();
        if name.starts_with("set_") || name.starts_with("remove_") || name.starts_with("undo_") {
            assert_eq!(
                tool["inputSchema"]["properties"]["dry_run"]["default"],
                true
            );
        }
    }
    assert_eq!(
        f.call("get_state", json!({})),
        (false, json!({"state":{"focused_window":null}}))
    );
    assert_eq!(f.reloads, 0);
    assert_eq!(f.files(), 1);
}

#[test]
fn previews_commits_and_undoes_without_losing_comments_or_other_edits() {
    let mut f = Fixture::new();
    let original = f.disk();
    let (_, preview) = f.call("set_appearance", json!({"accent":"#123456"}));
    assert_eq!(preview["dry_run"], true);
    assert!(preview["undo_token"].is_null());
    let diff = preview["diff"].as_str().unwrap();
    assert!(diff.contains("-accent = '#abcdef' # keep me"));
    assert!(diff.contains("+accent = \"#123456\" # keep me"));
    assert_eq!(f.disk(), original);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);

    let (_, applied) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    assert_eq!(applied["diff"], preview["diff"]);
    let token = applied["undo_token"].as_str().unwrap();
    let changed = f.disk();
    assert_ne!(changed, original);
    assert_eq!(f.files(), 2);
    assert_eq!(f.reloads, 1);

    let (_, undo) = f.call("undo_last_change", json!({"undo_token":token}));
    assert_eq!(undo["dry_run"], true);
    assert_eq!(f.disk(), changed);
    assert_eq!(f.files(), 2);
    assert_eq!(f.reloads, 1);

    fs::write(&f.path, format!("{changed}# independent edit\n")).unwrap();
    let stale = f.call(
        "undo_last_change",
        json!({"undo_token":token,"dry_run":false}),
    );
    assert_eq!(
        stale,
        (
            true,
            json!("config changed since this backup; refusing to overwrite it")
        )
    );
    assert_eq!(f.disk(), format!("{changed}# independent edit\n"));
    assert_eq!(f.files(), 2);
    assert_eq!(f.reloads, 1);

    fs::write(&f.path, changed).unwrap();
    let (error, result) = f.call(
        "undo_last_change",
        json!({"undo_token":token,"dry_run":false}),
    );
    assert!(!error, "{result}");
    assert_eq!(result["diff"], undo["diff"]);
    assert_eq!(f.disk(), original);
    assert_eq!(f.reloads, 2);
    assert_eq!(
        f.call("undo_last_change", json!({"undo_token":token})),
        (true, json!("undo token is not the latest backup"))
    );
}

#[test]
fn config_tools_list_their_edits_and_can_restore_defaults() {
    let mut f = Fixture::new();
    let (_, mut sections) = f.call("get_config", json!({"section":"bar"}));
    assert_eq!(sections["sections"].as_object_mut().unwrap().len(), 1);
    assert_eq!(sections["sections"]["bar"]["explicit"], true);
    assert!(
        sections["sections"]["bar"]["toml"]
            .as_str()
            .unwrap()
            .contains("# keep me")
    );
    for (name, args) in [
        (
            "set_shortcut",
            json!({"hotkey":"alt+left","command":"focus right","replace":true,"dry_run":false}),
        ),
        (
            "set_key_remap",
            json!({"from":"capslock","to":"ctrl","dry_run":false}),
        ),
        (
            "set_key_remap",
            json!({"from":"capslock","tap":"escape","hold":"ctrl","dry_run":false}),
        ),
        (
            "set_mouse_button",
            json!({"button":"x1","key":"ctrl+tab","dry_run":false}),
        ),
        (
            "set_mouse_button",
            json!({"button":"tilt-left","command":"focus left","dry_run":false}),
        ),
        (
            "set_bar_modules",
            json!({"left":["workspaces"],"center":[],"right":["clock"],"dry_run":false}),
        ),
        (
            "set_layout",
            json!({"default":"dwindle","gap":8,"outer_gap":16,"dry_run":false}),
        ),
    ] {
        let (error, change) = f.call(name, args);
        assert!(!error, "{name}: {change}");
        assert_eq!(change["applied"], true);
        assert_eq!(change["reload_requested"], true);
    }
    assert_eq!(f.files(), 6, "only the latest five backups remain");
    assert_eq!(f.reloads, 7);
    let (_, shortcuts) = f.call("list_shortcuts", json!({}));
    assert!(
        shortcuts["shortcuts"]
            .as_array()
            .unwrap()
            .contains(&json!({"hotkey":"alt+left","command":"focus right"}))
    );
    assert_eq!(
        f.call("list_key_remaps", json!({})).1,
        json!({"remaps":[{"from":"capslock","tap":"escape","hold":"lctrl"}]})
    );
    let (_, buttons) = f.call("list_mouse_buttons", json!({}));
    assert_eq!(
        buttons["buttons"][0],
        json!({"button":"x1","action":{"key":"ctrl+tab"}})
    );
    assert_eq!(
        buttons["buttons"][3],
        json!({"button":"tilt-left","action":{"command":"focus left"}})
    );
    for (name, args) in [
        (
            "remove_shortcut",
            json!({"hotkey":"alt+left","dry_run":false}),
        ),
        (
            "remove_key_remap",
            json!({"from":"capslock","dry_run":false}),
        ),
        (
            "set_mouse_button",
            json!({"button":"x1","clear":true,"dry_run":false}),
        ),
    ] {
        let (error, change) = f.call(name, args);
        assert!(!error, "{name}: {change}");
        assert_eq!(change["applied"], true);
    }
    let (_, shortcuts) = f.call("list_shortcuts", json!({}));
    assert!(
        !shortcuts["shortcuts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|binding| binding["hotkey"] == "alt+left")
    );
    assert_eq!(f.call("list_key_remaps", json!({})).1, json!({"remaps":[]}));
    assert_eq!(
        f.call("list_mouse_buttons", json!({})).1["buttons"][0]["action"],
        Value::Null
    );
    assert_eq!(f.reloads, 10);
    assert_eq!(f.files(), 6);
}

fn assert_aliased_input_noop(name: &str, args: Value) {
    let mut f = Fixture::new();
    let original = concat!(
        "[input.remap]\n",
        "\"capslock\" = \"ctrl\" # preserve the original alias\n",
        "'shift' = { tap = 'ESCAPE', hold = 'alt' }\n",
        "[input.mouse_buttons]\n",
        "x1 = { key = 'CTRL + TAB' }\n",
    );
    fs::write(&f.path, original).unwrap();
    assert_eq!(
        f.call("list_key_remaps", json!({})),
        (
            false,
            json!({"remaps":[{"from":"capslock","to":"lctrl"},
                                  {"from":"lshift","tap":"escape","hold":"lalt"}]})
        )
    );
    for dry_run in [true, false] {
        let mut args = args.clone();
        args["dry_run"] = json!(dry_run);
        let response = f.call(name, args);
        assert_eq!(f.disk(), original);
        assert_eq!(f.files(), 1);
        assert!(!f.path.with_file_name("config.toml.loomc.lock").exists());
        assert_eq!(f.reloads, 0);
        assert_eq!(
            response,
            (
                false,
                json!({"dry_run":dry_run,"applied":false,"diff":"No changes."})
            )
        );
    }
}

#[test]
fn aliased_key_remap_does_not_write() {
    assert_aliased_input_noop("set_key_remap", json!({"from":"capslock","to":"ctrl"}));
}

#[test]
fn aliased_tap_hold_remap_does_not_write() {
    assert_aliased_input_noop(
        "set_key_remap",
        json!({"from":"lshift","tap":"escape","hold":"lalt"}),
    );
}

#[test]
fn equivalent_mouse_chord_does_not_write() {
    assert_aliased_input_noop("set_mouse_button", json!({"button":"x1","key":"ctrl+tab"}));
}

#[test]
fn distinct_mouse_key_and_key_remap_targets_still_save() {
    let mut f = Fixture::new();
    fs::write(
        &f.path,
        "[input.remap]\ncapslock = 'ctrl'\n[input.mouse_buttons]\nx1 = { key = 'CTRL' }\n",
    )
    .unwrap();
    for (name, args, expected) in [
        (
            "set_key_remap",
            json!({"from":"capslock","to":"rctrl","dry_run":false}),
            "+capslock = \"rctrl\"\n",
        ),
        (
            "set_mouse_button",
            json!({"button":"x1","key":"ctrl+tab","dry_run":false}),
            "+x1 = { key = \"ctrl+tab\" }\n",
        ),
    ] {
        let (error, change) = f.call(name, args);
        assert!(!error, "{change}");
        assert_eq!(change["applied"], true);
        assert!(change["diff"].as_str().unwrap().ends_with(expected));
    }
    assert_eq!(f.reloads, 2);
    assert_eq!(f.files(), 3);
}

#[test]
fn aliased_appearance_fields_only_preview_the_changed_setting() {
    let mut f = Fixture::new();
    let original = "[bar]\naccent = '#ABC' # keep alias\n[border]\ncolor = '#112233'\n";
    fs::write(&f.path, original).unwrap();
    assert_eq!(
        f.call(
            "set_appearance",
            json!({"accent":"#aabbcc","border_color":"#112233","dry_run":false})
        ),
        (
            false,
            json!({"dry_run":false,"applied":false,"diff":"No changes."})
        )
    );
    assert_eq!(
        f.call(
            "set_appearance",
            json!({"accent":"#aabbcc","border_color":"#445566"})
        ),
        (
            false,
            json!({"dry_run":true,"applied":false,"diff":concat!(
                "--- config.toml (current)\n+++ config.toml (proposed)\n@@ line 4 @@\n",
                "-color = '#112233'\n+color = \"#445566\"\n"
            )})
        )
    );
    assert_eq!(f.disk(), original);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);
}

#[test]
fn preview_only_never_commits_or_creates_a_backup() {
    let mut f = Fixture::new();
    f.mode = Mode::PreviewOnly;
    let original = f.disk();
    let (error, preview) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    assert!(!error, "{preview}");
    let mut preview = preview;
    assert!(
        preview
            .as_object_mut()
            .unwrap()
            .remove("plan_token")
            .unwrap()
            .is_string()
    );
    assert_eq!(
        preview,
        json!({
            "dry_run": true, "applied": false,
            "diff": "--- config.toml (current)\n+++ config.toml (proposed)\n@@ line 2 @@\n-accent = '#abcdef' # keep me\n+accent = \"#123456\" # keep me\n"
        })
    );
    assert_eq!(f.disk(), original);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);
}

#[test]
fn preview_only_cannot_undo_an_existing_backup() {
    let mut f = Fixture::new();
    let (_, applied) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    let current = f.disk();
    f.mode = Mode::PreviewOnly;
    let (error, preview) = f.call(
        "undo_last_change",
        json!({"undo_token":applied["undo_token"],"dry_run":false}),
    );
    assert!(!error);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["applied"], false);
    assert_eq!(
        preview["diff"],
        "--- config.toml (current)\n+++ config.toml (proposed)\n@@ line 2 @@\n-accent = \"#123456\" # keep me\n+accent = '#abcdef' # keep me\n"
    );
    assert!(preview["plan_token"].is_string());
    assert_eq!(f.disk(), current);
    assert_eq!(f.files(), 2);
    assert_eq!(f.reloads, 1);
}

#[test]
fn logitech_apply_requires_a_plan_from_this_session_before_accessing_options() {
    let mut f = Fixture::new();
    let before = f.disk();
    for mode in [Mode::External, Mode::PreviewOnly, Mode::Approval] {
        f.mode = mode;
        for args in [
            json!({"dry_run":false}),
            json!({"plan_token":"logitech-plan-1","dry_run":false}),
        ] {
            assert_eq!(
                f.call("apply_logitech_change", args),
                (
                    true,
                    json!("a current Logitech plan_token from this session is required")
                )
            );
        }
    }
    assert_eq!(f.disk(), before);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);
}

#[test]
fn settings_approval_applies_only_the_configuration_that_was_previewed() {
    let mut f = Fixture::new();
    f.mode = Mode::PreviewOnly;
    let (_, preview) = f.call("set_appearance", json!({"accent":"#123456"}));
    let token = preview["plan_token"].as_str().unwrap();
    f.mode = Mode::Approval;
    assert_eq!(
        f.call(
            "set_appearance",
            json!({"accent":"#123456","dry_run":false})
        ),
        (true, json!("an approved plan_token is required"))
    );
    let original = f.disk();
    let modified = format!("{original}# intervening change\n");
    fs::write(&f.path, &modified).unwrap();
    let args = json!({"accent":"#123456","dry_run":false,"plan_token":token});
    assert_eq!(
        f.call("set_appearance", args.clone()),
        (
            true,
            json!("config changed since this plan; make a new preview")
        )
    );
    assert_eq!(f.disk(), modified);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);
    fs::write(&f.path, original).unwrap();
    let (error, applied) = f.call("set_appearance", args);
    assert!(!error);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["diff"], preview["diff"]);
    assert_eq!(applied["undo_token"], "00000000000000000001");
    assert!(f.disk().contains("#123456"));
    assert_eq!(f.files(), 2);
    assert_eq!(f.reloads, 1);
}

#[test]
fn a_daemon_using_another_config_does_not_allow_a_live_write() {
    let mut f = Fixture::new();
    let before = f.disk();
    f.check_error = Some("daemon is using a different config");
    assert_eq!(
        f.call(
            "set_appearance",
            json!({"accent":"#123456","dry_run":false})
        ),
        (true, json!("daemon is using a different config"))
    );
    assert_eq!(f.disk(), before);
    assert_eq!(f.files(), 1);
    assert_eq!(f.reloads, 0);
}

#[test]
fn rejects_conflicting_shortcuts_invalid_values_and_shell_commands_without_writing() {
    let mut f = Fixture::new();
    let original = f.disk();
    for (name, args, expected) in [
        (
            "set_shortcut",
            json!({"hotkey":"alt+left","command":"focus right","dry_run":false}),
            "alt+left is already bound to focus left; confirm with replace: true",
        ),
        (
            "set_shortcut",
            json!({"hotkey":"ctrl+f12","command":"exec calc.exe","dry_run":false}),
            "exec is not available through MCP",
        ),
        (
            "set_appearance",
            json!({"accent":"red","dry_run":false}),
            "invalid color \"red\": expected #RRGGBB",
        ),
        (
            "set_key_remap",
            json!({"from":"capslock","tap":"escape","dry_run":false}),
            "provide either to, or both tap and hold",
        ),
        (
            "set_mouse_button",
            json!({"button":"x1","command":"exec calc.exe","dry_run":false}),
            "exec is not available through MCP",
        ),
        (
            "set_mouse_button",
            json!({"button":"left","key":"ctrl+tab","dry_run":false}),
            "invalid mouse button: \"left\"",
        ),
    ] {
        assert_eq!(f.call(name, args), (true, json!(expected)));
        assert_eq!(f.disk(), original);
        assert_eq!(f.files(), 1);
        assert_eq!(f.reloads, 0);
    }
}

#[test]
fn abandoned_write_lock_does_not_block_mcp_apply() {
    for record in [
        format!(
            "{} {}",
            u32::MAX,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        ),
        format!("{} 1", std::process::id()),
        String::new(),
    ] {
        let mut f = Fixture::new();
        let lock = f.dir.join("config.toml.loomc.lock");
        fs::write(&lock, record).unwrap();
        let (error, result) = f.call(
            "set_appearance",
            json!({"accent":"#123456","dry_run":false}),
        );
        assert!(!error, "{result}");
        assert_eq!(result["applied"], true);
        assert!(f.disk().contains("#123456"));
        assert_eq!(f.reloads, 1);
        let metadata = fs::read_to_string(lock).unwrap();
        let (pid, acquired) = metadata.trim().split_once(' ').unwrap();
        assert_eq!(pid.parse::<u32>().unwrap(), std::process::id());
        assert!(acquired.parse::<u64>().unwrap() > 1);
    }
}

#[test]
fn a_failed_atomic_save_leaves_the_original_and_never_touches_an_existing_temp() {
    let mut f = Fixture::new();
    let before = f.disk();
    let temp = f
        .dir
        .join(format!(".config.toml.{}.tmp", std::process::id()));
    fs::write(&temp, "unrelated contents").unwrap();
    let (error, result) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    assert!(error, "{result}");
    assert_eq!(f.disk(), before);
    assert_eq!(fs::read_to_string(temp).unwrap(), "unrelated contents");
    assert_eq!(f.reloads, 0);
    assert!(
        !f.dir
            .join("config.toml.loomc-00000000000000000001.bak.json")
            .exists()
    );
}

#[test]
fn failed_save_preserves_the_backup_if_the_current_file_cannot_be_confirmed() {
    for changed in [false, true] {
        let f = Fixture::new();
        let before = f.disk();
        let backup = f
            .dir
            .join("config.toml.loomc-00000000000000000001.bak.json");
        fs::write(&backup, &before).unwrap();
        if changed {
            fs::write(&f.path, "concurrent edit").unwrap();
        } else {
            fs::rename(&f.path, f.dir.join("external-config")).unwrap();
        }
        let error = super::store::save_failure(&f.path, &before, &backup, "save failed");
        assert!(
            error.starts_with("save failed; recovery backup retained at "),
            "{error}"
        );
        assert_eq!(fs::read_to_string(backup).unwrap(), before);
        if changed {
            assert_eq!(f.disk(), "concurrent edit");
        } else {
            assert!(!f.path.exists());
        }
    }
}

#[test]
fn a_live_writer_keeps_its_lock_even_if_the_record_is_old() {
    let mut f = Fixture::new();
    let before = f.disk();
    let lock = f.dir.join("config.toml.loomc.lock");
    let record = format!("{} 1", std::process::id());
    fs::write(&lock, &record).unwrap();
    let owner = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    owner.try_lock().unwrap();
    let (error, result) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    assert!(error, "{result}");
    assert!(
        result
            .as_str()
            .unwrap()
            .starts_with("could not lock config: ")
    );
    assert_eq!(f.disk(), before);
    assert_eq!(f.reloads, 0);
    assert_eq!(f.files(), 1);
    drop(owner);
    assert_eq!(fs::read_to_string(&lock).unwrap(), record);
    let (error, result) = f.call(
        "set_appearance",
        json!({"accent":"#123456","dry_run":false}),
    );
    assert!(!error, "{result}");
    assert_eq!(f.reloads, 1);
}
