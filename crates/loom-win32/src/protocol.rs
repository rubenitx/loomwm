//! JSON request objects and response payloads shared by loomwm and loomc.

use std::collections::HashMap;

use loom_core::{Snapshot, WindowId};

pub use loom_config as config;
pub use loom_core::{Command, LayoutKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::daemon::{Update, WindowMeta};

pub const PIPE_PATH: &str = r"\\.\pipe\loomwm";

#[derive(Debug, PartialEq)]
pub enum Request {
    Command(Command),
    State,
    ConfigPath,
    Subscribe,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WireRequest {
    Command(String),
    Query(String),
    Subscribe(bool),
}

pub fn parse_request(line: &[u8]) -> Result<Request, String> {
    let request =
        serde_json::from_slice(line).map_err(|_| match serde_json::from_slice::<Value>(line) {
            Ok(_) => "unknown request".into(),
            Err(error) => format!("invalid JSON: {error}"),
        })?;
    match request {
        WireRequest::Command(text) => match text.parse::<Command>() {
            // A pipe client may run at a lower integrity level than the daemon,
            // so it must not be able to start processes with the daemon's token.
            Ok(Command::Exec(_)) => Err("exec is only allowed from keybindings".into()),
            Ok(command) => Ok(Request::Command(command)),
            Err(error) => Err(error.to_string()),
        },
        WireRequest::Query(query) if query == "state" => Ok(Request::State),
        WireRequest::Query(query) if query == "config-path" => Ok(Request::ConfigPath),
        WireRequest::Subscribe(true) => Ok(Request::Subscribe),
        _ => Err("unknown request".into()),
    }
}

/// Whether a complete reply explicitly acknowledges a request.
pub fn reply_ok(line: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
    }

    serde_json::from_slice::<Reply>(line).is_ok_and(|reply| reply.ok)
}

/// Try one bounded Settings handoff to an existing daemon.
#[cfg(windows)]
pub fn open_running_settings() -> bool {
    crate::daemon::platform::settings_reply().is_ok_and(|reply| reply_ok(&reply))
}

pub fn ok() -> String {
    r#"{"ok":true}"#.into()
}

pub fn error(message: &str) -> String {
    #[derive(Serialize)]
    struct Failure<'a> {
        ok: bool,
        error: &'a str,
    }

    serde_json::to_string(&Failure {
        ok: false,
        error: message,
    })
    .expect("error strings serialize to JSON")
}

pub fn state(update: &Update) -> String {
    #[derive(Serialize)]
    struct State<'a> {
        ok: bool,
        state: &'a Snapshot,
        windows: &'a HashMap<WindowId, WindowMeta>,
    }

    serde_json::to_string(&State {
        ok: true,
        state: &update.snapshot,
        windows: &update.windows,
    })
    .expect("snapshots and window metadata serialize to JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::WindowMeta;
    use loom_core::{Direction, Snapshot, WindowId};
    use serde_json::{Value, json};

    #[test]
    fn exec_is_refused_over_ipc() {
        assert_eq!(
            parse_request(br#"{"command":"exec calc.exe"}"#),
            Err("exec is only allowed from keybindings".into())
        );
    }

    #[test]
    fn parses_each_request() {
        assert_eq!(
            parse_request(br#"{"command":"focus left"}"#),
            Ok(Request::Command(Command::Focus(Direction::Left)))
        );
        assert_eq!(
            parse_request(br#"{"command":"toggle-palette"}"#),
            Ok(Request::Command(Command::TogglePalette))
        );
        assert_eq!(
            parse_request(br#"{"command":"toggle-overview"}"#),
            Ok(Request::Command(Command::ToggleOverview))
        );
        assert_eq!(
            parse_request(br#"{"command":"window-switcher next"}"#),
            Ok(Request::Command(Command::WindowSwitcher(
                loom_core::Step::Next
            )))
        );
        assert_eq!(
            parse_request(br#"{"command":"window-switcher prev"}"#),
            Ok(Request::Command(Command::WindowSwitcher(
                loom_core::Step::Prev
            )))
        );
        assert_eq!(
            parse_request(br#"{"command":"toggle-dim"}"#),
            Ok(Request::Command(Command::ToggleDim))
        );
        assert_eq!(
            parse_request(br#"{"command":"toggle-layout"}"#),
            Ok(Request::Command(Command::ToggleLayout))
        );
        assert_eq!(parse_request(br#"{"query":"state"}"#), Ok(Request::State));
        assert_eq!(
            parse_request(br#"{"query":"config-path"}"#),
            Ok(Request::ConfigPath)
        );
        assert_eq!(
            parse_request(br#"{"subscribe":true}"#),
            Ok(Request::Subscribe)
        );
    }

    #[test]
    fn rejects_malformed_and_unknown_requests_and_reports_command_errors() {
        assert!(
            parse_request(br#"{"command":"#)
                .unwrap_err()
                .starts_with("invalid JSON:")
        );
        assert!(
            parse_request(b"\xff")
                .unwrap_err()
                .starts_with("invalid JSON:")
        );
        for line in [
            r#"{"query":"other"}"#,
            r#"{"subscribe":false}"#,
            r#"{"subscribe":1}"#,
            r#"{"command":"quit","query":"state"}"#,
            r#"{"command":"quit","command":"close"}"#,
            r#"{"nope":true}"#,
            "[]",
        ] {
            assert_eq!(
                parse_request(line.as_bytes()),
                Err("unknown request".into())
            );
        }
        assert_eq!(
            parse_request(br#"{"command":"focus sideways"}"#),
            Err(r#"invalid command: "focus sideways""#.into())
        );
    }

    #[test]
    fn serializes_compact_response_objects() {
        assert_eq!(ok(), r#"{"ok":true}"#);
        assert_eq!(
            error("bad\ncommand"),
            r#"{"ok":false,"error":"bad\ncommand"}"#
        );
        let update = Update {
            // UI-only metadata must never change the wire response.
            palette_requests: 1,
            overview_requests: 1,
            welcome_requests: 1,
            settings_requests: 1,
            config: Default::default(),
            switcher_requests: [3, 5],
            recent_windows: vec![WindowId(42)],
            managed_foreground: Some(WindowId(42)),
            bindings: loom_config::Config::default().keybindings.into(),
            snapshot: Snapshot {
                monitors: vec![],
                workspaces: vec![loom_core::WorkspaceSnapshot {
                    name: "1".into(),
                    label: None,
                    monitor: loom_core::MonitorId(1),
                    active: true,
                    focused: true,
                    layout: loom_core::LayoutKind::Dwindle,
                    columns: vec![vec![WindowId(42)]],
                    floating: vec![],
                    focused_window: Some(WindowId(42)),
                }],
                focused_window: Some(WindowId(42)),
                scratchpads: vec![loom_core::ScratchpadSnapshot {
                    slot: 1,
                    window: Some(WindowId(7)),
                    visible: false,
                    label: Some("Notes".into()),
                }],
            },
            windows: HashMap::from([(
                WindowId(42),
                WindowMeta {
                    title: "Editor\nDocument".into(),
                    process_path: r"C:\editor.exe".into(),
                },
            )])
            .into(),
        };
        let response = state(&update);
        assert!(!response.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Value>(&response).unwrap(),
            json!({
                "ok": true,
                "state": {
                    "monitors": [], "focused_window": 42,
                    "workspaces": [{
                        "name": "1", "monitor": 1, "active": true, "focused": true,
                        "layout": "dwindle", "columns": [[42]], "floating": [], "focused_window": 42
                    }],
                    "scratchpads": [{"slot": 1, "window": 7, "visible": false, "label": "Notes"}]
                },
                "windows": {"42": {"title": "Editor\nDocument", "process_path": r"C:\editor.exe"}}
            })
        );
    }
}
